//! Real-Time 2048-pt Hann-Windowed FFT & Spectral-Flux Beat Onset Analyzer.
//!
//! Reads mono PCM from a lock-free SPSC `ringbuf` tap fed by either the real-time
//! audio playback thread (post-EQ, pre-mute) or the optional live microphone tap,
//! producing `<8ms` latency `AudioMetrics` (`64` Zwicker Bark perceptual bands,
//! 6 macro envelopes, adaptive spectral-flux `beat_pulse`, `flux`, `centroid`, `rms`)
//! plus graceful subtle organic breathing when paused.

use parking_lot::{Condvar, Mutex, RwLock};
use ringbuf::traits::Consumer;
use ringbuf::HeapCons;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use zeflux_core::AudioMetrics;

/// FFT analysis window size (42.67 ms @ 48 kHz, Δf = 23.4375 Hz).
pub const FFT_SIZE: usize = 2048;

/// Sliding window hop size (5.33 ms @ 48 kHz -> 187.5 Hz update rate, < 8 ms latency).
pub const FFT_HOP_SIZE: usize = 256;

const NUM_BINS: usize = FFT_SIZE / 2 + 1; // 1025 bins
const FLUX_HISTORY_LEN: usize = 43; // ~230 ms at 187.5 Hz

#[derive(Clone, Copy, Debug)]
struct BarkBandSpec {
    bin_start: usize,
    bin_end: usize,
    tilt_gain: f32,
}

#[inline]
fn hz_to_bark(f: f32) -> f32 {
    13.0 * (0.00076 * f).atan() + 3.5 * ((f / 7500.0).powi(2)).atan()
}

fn build_bark_filterbank(sample_rate: f32) -> [BarkBandSpec; 64] {
    let min_hz = 20.0_f32;
    let max_hz = (sample_rate * 0.45).min(20_000.0);
    let bark_min = hz_to_bark(min_hz);
    let bark_max = hz_to_bark(max_hz);
    let df = sample_rate / FFT_SIZE as f32;

    // Invert Bark scale via binary search for exact bin edge frequencies
    let bark_to_hz = |z: f32| -> f32 {
        let mut lo = min_hz;
        let mut hi = max_hz;
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            if hz_to_bark(mid) < z {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    };

    std::array::from_fn(|i| {
        let z0 = bark_min + (bark_max - bark_min) * (i as f32 / 64.0);
        let z1 = bark_min + (bark_max - bark_min) * ((i + 1) as f32 / 64.0);
        let f0 = bark_to_hz(z0);
        let f1 = bark_to_hz(z1);
        let fc = (f0 * f1).sqrt();

        let bin_start = ((f0 / df).floor() as usize).clamp(1, NUM_BINS - 1);
        let bin_end = ((f1 / df).ceil() as usize).clamp(bin_start + 1, NUM_BINS);

        // Pink-spectrum perceptual tilt (+3 dB/octave pivoted around 1 kHz)
        let octaves_from_1k = (fc / 1000.0).log2();
        let tilt_db = (octaves_from_1k * 3.0).clamp(-6.0, 9.0);
        let tilt_gain = 10.0_f32.powf(tilt_db / 20.0);

        BarkBandSpec {
            bin_start,
            bin_end,
            tilt_gain,
        }
    })
}

/// Pure, pre-allocated 2048-pt Hann `rustfft` analyzer (zero allocations per frame).
pub struct FftAnalyzer {
    sample_rate: f32,
    ring: [f32; FFT_SIZE],
    ring_pos: usize,
    hop_accum: usize,
    hann: [f32; FFT_SIZE],
    bark_bands: [BarkBandSpec; 64],
    fft: Arc<dyn Fft<f32>>,
    fft_buf: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    prev_mags: Vec<f32>,
    flux_history: [f32; FLUX_HISTORY_LEN],
    flux_hist_pos: usize,
    flux_hist_count: usize,
    beat_pulse: f32,
    refractory_sec: f32,
    idle_phase: f32,
    peak_freq_hz: f32,
    metrics: AudioMetrics,
}

impl FftAnalyzer {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let scratch_len = fft.get_inplace_scratch_len();

        let hann = std::array::from_fn(|n| {
            0.5 * (1.0 - (2.0 * PI * n as f32 / (FFT_SIZE - 1) as f32).cos())
        });

        Self {
            sample_rate: sr,
            ring: [0.0; FFT_SIZE],
            ring_pos: 0,
            hop_accum: 0,
            hann,
            bark_bands: build_bark_filterbank(sr),
            fft,
            fft_buf: vec![Complex::new(0.0, 0.0); FFT_SIZE],
            scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            prev_mags: vec![0.0; NUM_BINS],
            flux_history: [0.0; FLUX_HISTORY_LEN],
            flux_hist_pos: 0,
            flux_hist_count: 0,
            beat_pulse: 0.0,
            refractory_sec: 0.0,
            idle_phase: 0.0,
            peak_freq_hz: 0.0,
            metrics: AudioMetrics::default(),
        }
    }

    /// Reset ringbuffer and spectral history cleanly on track switch or seek.
    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.ring_pos = 0;
        self.hop_accum = 0;
        self.prev_mags.fill(0.0);
        self.flux_history.fill(0.0);
        self.flux_hist_pos = 0;
        self.flux_hist_count = 0;
        self.beat_pulse = 0.0;
        self.refractory_sec = 0.0;
        self.peak_freq_hz = 0.0;
        self.metrics = AudioMetrics::default();
    }

    /// Push incoming mono samples; runs a 2048-pt FFT analysis every `FFT_HOP_SIZE` (256) samples.
    /// Sanitizes non-finite (`NaN`/`Inf`) samples so spectrum state can never be poisoned.
    /// Returns `true` if at least one new FFT frame was computed.
    pub fn push_samples(&mut self, samples: &[f32]) -> bool {
        let mut ran = false;
        for &raw in samples {
            let s = if raw.is_finite() {
                raw.clamp(-4.0, 4.0)
            } else {
                0.0
            };
            self.ring[self.ring_pos] = s;
            self.ring_pos = (self.ring_pos + 1) & (FFT_SIZE - 1);
            self.hop_accum += 1;
            if self.hop_accum >= FFT_HOP_SIZE {
                self.hop_accum = 0;
                self.run_fft_frame(FFT_HOP_SIZE as f32 / self.sample_rate);
                ran = true;
            }
        }
        ran
    }

    /// Immediately execute a 2048-pt FFT pass on the current sliding window (useful for tests & benchmarks).
    pub fn analyze_window_now(&mut self) -> AudioMetrics {
        self.run_fft_frame(FFT_HOP_SIZE as f32 / self.sample_rate);
        self.metrics
    }

    /// Current dominant frequency bin in Hz from the most recent FFT pass.
    pub fn peak_frequency_hz(&self) -> f32 {
        self.peak_freq_hz
    }

    /// Latest computed `AudioMetrics`.
    pub fn metrics(&self) -> AudioMetrics {
        self.metrics
    }

    /// Smoothly transition into subtle low-frequency organic breathing while paused/idle.
    pub fn step_idle(&mut self, dt_sec: f32) -> AudioMetrics {
        let dt = dt_sec.clamp(0.001, 0.1);
        self.idle_phase = (self.idle_phase + TAU * 0.22 * dt) % TAU;
        let breath = 0.5 + 0.5 * self.idle_phase.sin();
        let decay = (-dt / 0.28).exp();

        let target_rms = 0.055 + 0.035 * breath;
        let target_sub = 0.06 + 0.045 * breath;
        let target_bass = 0.05 + 0.035 * (self.idle_phase + 0.6).sin().mul_add(0.5, 0.5);
        let target_mid = 0.035 + 0.025 * (self.idle_phase + 1.3).sin().mul_add(0.5, 0.5);

        let lerp_to = |cur: f32, target: f32| target + (cur - target) * decay;

        self.metrics.sub_bass = lerp_to(self.metrics.sub_bass, target_sub);
        self.metrics.bass = lerp_to(self.metrics.bass, target_bass);
        self.metrics.low_mid = lerp_to(self.metrics.low_mid, target_mid * 0.9);
        self.metrics.mid = lerp_to(self.metrics.mid, target_mid);
        self.metrics.vocal = lerp_to(self.metrics.vocal, target_mid * 0.7);
        self.metrics.treble = lerp_to(self.metrics.treble, 0.018 + 0.012 * breath);
        self.metrics.rms = lerp_to(self.metrics.rms, target_rms);
        self.metrics.beat_pulse *= (-dt / 0.18).exp();
        self.metrics.flux *= decay;
        self.metrics.centroid = lerp_to(self.metrics.centroid, 0.28 + 0.06 * breath);

        for (i, b) in self.metrics.bands.iter_mut().enumerate() {
            let t = i as f32 / 63.0;
            let wave = 0.5 + 0.5 * (self.idle_phase + t * 2.6).sin();
            let target = (0.075 * (1.0 - 0.65 * t)) * (0.55 + 0.45 * wave);
            *b = lerp_to(*b, target);
        }

        self.metrics
    }

    fn run_fft_frame(&mut self, dt_sec: f32) {
        // 1. Copy ring buffer chronologically, compute RMS & apply Hann window
        let mut sum_sq = 0.0f32;
        for i in 0..FFT_SIZE {
            let idx = (self.ring_pos + i) & (FFT_SIZE - 1);
            let sample = self.ring[idx];
            sum_sq += sample * sample;
            self.fft_buf[i] = Complex::new(sample * self.hann[i], 0.0);
        }
        let raw_rms = (sum_sq / FFT_SIZE as f32).sqrt().clamp(0.0, 1.0);

        // 2. In-place 2048-pt FFT (zero heap allocations)
        self.fft
            .process_with_scratch(&mut self.fft_buf, &mut self.scratch);

        // Coherent Hann amplitude normalization for real one-sided spectrum:
        // A pure sine of amplitude A yields |X[k]| = A * N / 4.
        let norm_scale = 4.0 / FFT_SIZE as f32;
        let df = self.sample_rate / FFT_SIZE as f32;

        // 3. Extract bin magnitudes, dominant frequency, centroid & weighted spectral flux
        let mut mags = [0.0f32; NUM_BINS];
        let mut peak_bin = 0usize;
        let mut peak_mag = 0.0f32;
        let mut centroid_num = 0.0f32;
        let mut centroid_den = 1e-7f32;
        let mut flux_sum = 0.0f32;

        for (k, mag_slot) in mags.iter_mut().enumerate().take(NUM_BINS).skip(1) {
            let mag = self.fft_buf[k].norm() * norm_scale;
            *mag_slot = mag;

            if mag > peak_mag {
                peak_mag = mag;
                peak_bin = k;
            }

            let freq = k as f32 * df;
            centroid_num += freq * mag;
            centroid_den += mag;

            // Half-wave rectified spectral flux weighted toward rhythmic impact band (30 - 400 Hz)
            let diff = (mag - self.prev_mags[k]).max(0.0);
            let weight = if (30.0..=400.0).contains(&freq) {
                1.5
            } else {
                0.5
            };
            flux_sum += diff * weight;
            self.prev_mags[k] = mag;
        }
        self.peak_freq_hz = peak_bin as f32 * df;

        // 4. 64 Zwicker Bark perceptual bands mapped [-72 dB, -3 dB] -> [0.0, 1.0]
        let mut next_bands = [0.0f32; 64];
        for (i, spec) in self.bark_bands.iter().enumerate() {
            let mut energy = 0.0f32;
            let mut count = 0usize;
            let mut max_m = 0.0f32;
            for &m in mags.iter().take(spec.bin_end).skip(spec.bin_start) {
                energy += m * m;
                if m > max_m {
                    max_m = m;
                }
                count += 1;
            }
            let rms_bin = (energy / count.max(1) as f32).sqrt();
            // Blend RMS + peak inside band so pure tones & rich broadband signals both register crisply
            let band_mag = (0.55 * max_m + 0.45 * rms_bin) * spec.tilt_gain;
            let db = 20.0 * (band_mag + 1e-7).log10();
            next_bands[i] = ((db + 72.0) / 69.0).clamp(0.0, 1.0);
        }

        // 5. Macro frequency envelopes with fast attack (12ms) / natural release (140ms)
        let band_energy = |f_lo: f32, f_hi: f32| -> f32 {
            let k0 = ((f_lo / df).floor() as usize).clamp(1, NUM_BINS - 1);
            let k1 = ((f_hi / df).ceil() as usize).clamp(k0 + 1, NUM_BINS);
            let mut sum_sq = 0.0f32;
            let mut max_m = 0.0f32;
            for &m in &mags[k0..k1] {
                sum_sq += m * m;
                if m > max_m {
                    max_m = m;
                }
            }
            let rms_band = (sum_sq / (k1 - k0).max(1) as f32).sqrt();
            let combined = 0.65 * max_m + 0.35 * rms_band;
            let db = 20.0 * (combined + 1e-7).log10();
            ((db + 66.0) / 63.0).clamp(0.0, 1.0)
        };

        let raw_sub = band_energy(20.0, 80.0);
        let raw_bass = band_energy(80.0, 250.0);
        let raw_low_mid = band_energy(250.0, 500.0);
        let raw_mid = band_energy(500.0, 1200.0);
        let raw_vocal = band_energy(1200.0, 4000.0);
        let raw_treble = band_energy(4000.0, 18_000.0);

        let attack_alpha = 1.0 - (-dt_sec / 0.012).exp();
        let release_alpha = 1.0 - (-dt_sec / 0.140).exp();
        let smooth_ar = |cur: f32, target: f32| -> f32 {
            let a = if target > cur {
                attack_alpha
            } else {
                release_alpha
            };
            cur + a * (target - cur)
        };

        self.metrics.sub_bass = smooth_ar(self.metrics.sub_bass, raw_sub);
        self.metrics.bass = smooth_ar(self.metrics.bass, raw_bass);
        self.metrics.low_mid = smooth_ar(self.metrics.low_mid, raw_low_mid);
        self.metrics.mid = smooth_ar(self.metrics.mid, raw_mid);
        self.metrics.vocal = smooth_ar(self.metrics.vocal, raw_vocal);
        self.metrics.treble = smooth_ar(self.metrics.treble, raw_treble);
        self.metrics.rms = smooth_ar(self.metrics.rms, (raw_rms * 1.45).clamp(0.0, 1.0));

        for (band, &target) in self.metrics.bands.iter_mut().zip(next_bands.iter()) {
            *band = smooth_ar(*band, target);
        }

        // 6. Adaptive Spectral-Flux Beat Onset Detector (43-frame sliding mean + 1.65*sigma)
        let norm_flux = (flux_sum * 0.25).clamp(0.0, 1.0);
        self.flux_history[self.flux_hist_pos] = norm_flux;
        self.flux_hist_pos = (self.flux_hist_pos + 1) % FLUX_HISTORY_LEN;
        if self.flux_hist_count < FLUX_HISTORY_LEN {
            self.flux_hist_count += 1;
        }

        let n = self.flux_hist_count.max(1) as f32;
        let mean: f32 = self.flux_history[..self.flux_hist_count].iter().sum::<f32>() / n;
        let var: f32 = self.flux_history[..self.flux_hist_count]
            .iter()
            .map(|&v| {
                let d = v - mean;
                d * d
            })
            .sum::<f32>()
            / n;
        let sigma = var.sqrt();
        let threshold = mean + 1.65 * sigma + 0.015;

        self.refractory_sec = (self.refractory_sec - dt_sec).max(0.0);
        if norm_flux > threshold && raw_rms > 0.015 && self.refractory_sec <= 0.0 {
            self.beat_pulse = 1.0;
            self.refractory_sec = 0.140; // 140 ms minimum inter-beat refractory period
        } else {
            self.beat_pulse *= (-dt_sec / 0.18).exp();
        }

        self.metrics.beat_pulse = self.beat_pulse.clamp(0.0, 1.0);
        self.metrics.flux = smooth_ar(self.metrics.flux, norm_flux);

        // 7. Log-normalized Spectral Centroid in [0.0, 1.0]
        let centroid_hz = (centroid_num / centroid_den).clamp(20.0, 20_000.0);
        let centroid_norm = ((centroid_hz / 20.0).ln() / (20_000.0_f32 / 20.0).ln()).clamp(0.0, 1.0);
        self.metrics.centroid = smooth_ar(self.metrics.centroid, centroid_norm);
    }
}

/// Contention-free 2-slot double-buffered `AudioMetrics` publisher.
///
/// The single background `zeflux-fft-worker` always writes into the inactive back slot
/// (`1 - active`) and atomically flips `active`, while 120Hz UI readers read the active
/// front slot — eliminating reader/writer lock contention with zero `unsafe`.
struct DoubleBufferedMetrics {
    slots: [RwLock<AudioMetrics>; 2],
    active: AtomicUsize,
}

impl DoubleBufferedMetrics {
    fn new() -> Self {
        Self {
            slots: [
                RwLock::new(AudioMetrics::default()),
                RwLock::new(AudioMetrics::default()),
            ],
            active: AtomicUsize::new(0),
        }
    }

    #[inline]
    fn publish(&self, metrics: AudioMetrics) {
        let back = self.active.load(Ordering::Relaxed) ^ 1;
        *self.slots[back].write() = metrics;
        self.active.store(back, Ordering::Release);
    }

    #[inline]
    fn load(&self) -> AudioMetrics {
        let front = self.active.load(Ordering::Acquire);
        *self.slots[front].read()
    }
}

/// Dedicated lightweight background worker reading lock-free SPSC PCM taps
/// (playback tap or live mic tap) and publishing fresh `AudioMetrics` at `<8ms` latency.
///
/// When `set_active(false)` is called (off-Stage / unfocused), drains residual samples and
/// parks on a `Condvar` at true `0.0%` CPU (zero FFT computations, zero timer wakeups).
pub struct FftWorker {
    shared_metrics: Arc<DoubleBufferedMetrics>,
    fft_active: Arc<AtomicBool>,
    wake: Arc<(Mutex<()>, Condvar)>,
    stop_flag: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl FftWorker {
    pub fn spawn(
        sample_rate: f32,
        mut playback_tap: HeapCons<f32>,
        mut mic_tap: HeapCons<f32>,
        is_playing: Arc<AtomicBool>,
        mic_active: Arc<AtomicBool>,
        fft_reset_epoch: Arc<AtomicU64>,
        fft_active: Arc<AtomicBool>,
    ) -> Self {
        let shared_metrics = Arc::new(DoubleBufferedMetrics::new());
        let metrics_writer = Arc::clone(&shared_metrics);
        let wake = Arc::new((Mutex::new(()), Condvar::new()));
        let wake_worker = Arc::clone(&wake);
        let fft_active_worker = Arc::clone(&fft_active);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_reader = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("zeflux-fft-worker".into())
            .spawn(move || {
                let mut analyzer = FftAnalyzer::new(sample_rate);
                let mut scratch = [0.0f32; 1024];
                let mut last_active_audio = Instant::now();
                let mut last_tick = Instant::now();
                let mut observed_reset_epoch = fft_reset_epoch.load(Ordering::Acquire);

                while !stop_reader.load(Ordering::Acquire) {
                    // Gate FFT completely when off-Stage / window inactive -> true 0.0% CPU!
                    if !fft_active_worker.load(Ordering::Acquire) {
                        while playback_tap.pop_slice(&mut scratch) > 0 {}
                        while mic_tap.pop_slice(&mut scratch) > 0 {}
                        analyzer.reset();
                        metrics_writer.publish(analyzer.metrics());
                        let (lock, cvar) = &*wake_worker;
                        let mut guard = lock.lock();
                        while !stop_reader.load(Ordering::Acquire)
                            && !fft_active_worker.load(Ordering::Acquire)
                        {
                            cvar.wait(&mut guard);
                        }
                        drop(guard);
                        while playback_tap.pop_slice(&mut scratch) > 0 {}
                        while mic_tap.pop_slice(&mut scratch) > 0 {}
                        observed_reset_epoch = fft_reset_epoch.load(Ordering::Acquire);
                        last_tick = Instant::now();
                        continue;
                    }

                    let now = Instant::now();
                    let dt = now.duration_since(last_tick).as_secs_f32();
                    last_tick = now;

                    // On track switch / seek, drain stale playback tap & reset 2048-pt FFT history
                    let cur_reset = fft_reset_epoch.load(Ordering::Acquire);
                    if cur_reset != observed_reset_epoch {
                        observed_reset_epoch = cur_reset;
                        while playback_tap.pop_slice(&mut scratch) > 0 {}
                        analyzer.reset();
                        metrics_writer.publish(analyzer.metrics());
                    }

                    let use_mic = mic_active.load(Ordering::Relaxed);
                    let mut got_samples = false;
                    let mut updated = false;

                    if use_mic {
                        // Drain playback tap silently so it never stalls/accumulates while mic is active
                        while playback_tap.pop_slice(&mut scratch) > 0 {}
                        loop {
                            let n = mic_tap.pop_slice(&mut scratch);
                            if n == 0 {
                                break;
                            }
                            got_samples = true;
                            if analyzer.push_samples(&scratch[..n]) {
                                updated = true;
                            }
                        }
                    } else {
                        // Drain mic tap if any trailing samples exist
                        while mic_tap.pop_slice(&mut scratch) > 0 {}
                        loop {
                            let n = playback_tap.pop_slice(&mut scratch);
                            if n == 0 {
                                break;
                            }
                            got_samples = true;
                            if analyzer.push_samples(&scratch[..n]) {
                                updated = true;
                            }
                        }
                    }

                    if updated {
                        metrics_writer.publish(analyzer.metrics());
                    }

                    let playing_now = is_playing.load(Ordering::Relaxed) || use_mic;
                    if got_samples && playing_now {
                        last_active_audio = Instant::now();
                    } else if !playing_now
                        || last_active_audio.elapsed() > Duration::from_millis(250)
                    {
                        let idle = analyzer.step_idle(dt.max(0.004));
                        metrics_writer.publish(idle);
                    }

                    // 3 ms active cadence keeps audio-to-metrics latency <8 ms; relax to 33 ms (~30 Hz)
                    // for smooth 0.22 Hz idle breathing when paused on Stage (with instant Condvar wake).
                    let sleep_ms = if playing_now || got_samples { 3 } else { 33 };
                    let (lock, cvar) = &*wake_worker;
                    let mut guard = lock.lock();
                    if !stop_reader.load(Ordering::Acquire) {
                        cvar.wait_for(&mut guard, Duration::from_millis(sleep_ms));
                    }
                }
            })
            .map_err(|e| {
                tracing::error!(error = %e, "failed to spawn zeflux-fft-worker thread");
                e
            })
            .ok();

        Self {
            shared_metrics,
            fft_active,
            wake,
            stop_flag,
            handle: Mutex::new(handle),
        }
    }

    /// Enable or pause FFT computation & RT tap pushing (`false` parks worker at true `0.0%` CPU).
    pub fn set_active(&self, active: bool) {
        let prev = self.fft_active.swap(active, Ordering::AcqRel);
        if prev != active {
            let (lock, cvar) = &*self.wake;
            let _guard = lock.lock();
            cvar.notify_all();
        }
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.fft_active.load(Ordering::Acquire)
    }

    #[inline]
    pub fn latest_metrics(&self) -> AudioMetrics {
        self.shared_metrics.load()
    }

    /// Gracefully stop the background FFT analysis thread (idempotent).
    pub fn shutdown(&self) {
        self.stop_flag.store(true, Ordering::Release);
        {
            let (lock, cvar) = &*self.wake;
            let _guard = lock.lock();
            cvar.notify_all();
        }
        if let Some(h) = self.handle.lock().take() {
            let _ = h.join();
        }
    }
}

impl Drop for FftWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generate_sine(freq_hz: f32, sample_rate: f32, len: usize, amp: f32) -> Vec<f32> {
        (0..len)
            .map(|n| (TAU * freq_hz * n as f32 / sample_rate).sin() * amp)
            .collect()
    }

    #[test]
    fn rustfft_detects_sine_wave_peaks_across_sub_bass_vocal_and_treble() {
        let sr = 48_000.0;

        // 1. 60 Hz Sub-Bass sine wave
        let mut sub_analyzer = FftAnalyzer::new(sr);
        let sine_60 = generate_sine(60.0, sr, 4096, 0.85);
        assert!(sub_analyzer.push_samples(&sine_60));
        let m_sub = sub_analyzer.metrics();
        assert!(
            (sub_analyzer.peak_frequency_hz() - 60.0).abs() < 25.0,
            "expected ~60 Hz peak, got {} Hz",
            sub_analyzer.peak_frequency_hz()
        );
        assert!(
            m_sub.sub_bass > 0.65 && m_sub.sub_bass > m_sub.vocal * 2.0,
            "60 Hz sine should strongly excite sub_bass ({:.3}) over vocal ({:.3})",
            m_sub.sub_bass,
            m_sub.vocal
        );

        // 2. 2000 Hz Vocal sine wave
        let mut vocal_analyzer = FftAnalyzer::new(sr);
        let sine_2k = generate_sine(2000.0, sr, 4096, 0.85);
        assert!(vocal_analyzer.push_samples(&sine_2k));
        let m_voc = vocal_analyzer.metrics();
        assert!(
            (vocal_analyzer.peak_frequency_hz() - 2000.0).abs() < 25.0,
            "expected ~2000 Hz peak, got {} Hz",
            vocal_analyzer.peak_frequency_hz()
        );
        assert!(
            m_voc.vocal > 0.65 && m_voc.vocal > m_voc.sub_bass * 2.0,
            "2 kHz sine should strongly excite vocal ({:.3}) over sub_bass ({:.3})",
            m_voc.vocal,
            m_voc.sub_bass
        );

        // 3. 10 kHz Treble sine wave
        let mut treble_analyzer = FftAnalyzer::new(sr);
        let sine_10k = generate_sine(10_000.0, sr, 4096, 0.85);
        assert!(treble_analyzer.push_samples(&sine_10k));
        let m_treb = treble_analyzer.metrics();
        assert!(
            (treble_analyzer.peak_frequency_hz() - 10_000.0).abs() < 25.0,
            "expected ~10000 Hz peak, got {} Hz",
            treble_analyzer.peak_frequency_hz()
        );
        assert!(
            m_treb.treble > 0.65 && m_treb.centroid > m_sub.centroid + 0.4,
            "10 kHz sine should excite treble ({:.3}) and higher centroid ({:.3} vs {:.3})",
            m_treb.treble,
            m_treb.centroid,
            m_sub.centroid
        );
    }

    #[test]
    fn spectral_flux_triggers_beat_pulse_on_percussive_onset() {
        let sr = 48_000.0;
        let mut analyzer = FftAnalyzer::new(sr);

        // Feed quiet ambient baseline for ~300 ms
        let quiet = vec![0.0f32; 16_384];
        analyzer.push_samples(&quiet);
        assert!(analyzer.metrics().beat_pulse < 0.05);

        // Sudden 90 Hz kick-drum burst
        let kick = generate_sine(90.0, sr, 2048, 0.95);
        analyzer.push_samples(&kick);
        assert!(
            analyzer.metrics().beat_pulse > 0.5,
            "expected strong beat_pulse on percussive kick onset, got {}",
            analyzer.metrics().beat_pulse
        );
    }

    #[test]
    fn idle_breathing_stays_gentle_and_bounded() {
        let mut analyzer = FftAnalyzer::new(48_000.0);
        for _ in 0..120 {
            let m = analyzer.step_idle(0.016);
            assert!(m.rms >= 0.0 && m.rms <= 0.15);
            assert!(m.sub_bass >= 0.0 && m.sub_bass <= 0.2);
            for b in m.bands {
                assert!((0.0..=1.0).contains(&b));
            }
        }
    }

    #[test]
    fn double_buffered_metrics_publishes_and_reads_latest_cleanly() {
        let db = DoubleBufferedMetrics::new();
        assert_eq!(db.load().rms, 0.0);

        for step in 1..=20 {
            let mut m = AudioMetrics::default();
            let v = step as f32 * 0.04;
            m.rms = v;
            m.sub_bass = v * 0.5;
            m.bands.fill(v);
            db.publish(m);

            let read = db.load();
            assert!((read.rms - v).abs() < 1e-6);
            assert!((read.sub_bass - v * 0.5).abs() < 1e-6);
            assert!((read.bands[63] - v).abs() < 1e-6);
        }
    }
}
