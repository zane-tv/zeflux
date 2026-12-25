//! Real-Time 2048-pt Hann-Windowed FFT & Spectral-Flux Beat Onset Analyzer.
//!
//! Reads mono PCM from a lock-free SPSC `ringbuf` tap fed by either the real-time
//! audio playback thread (post-EQ, pre-mute) or the optional live microphone tap,
//! producing `<8ms` latency `AudioMetrics` (`64` Zwicker Bark perceptual bands,
//! 6 macro envelopes, adaptive spectral-flux `beat_pulse`, `flux`, `centroid`, `rms`)
//! plus graceful subtle organic breathing when paused.

use crate::dsp::madd_f32 as madd;
use parking_lot::{Condvar, Mutex, RwLock};
use ringbuf::traits::Consumer;
use ringbuf::HeapCons;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::f32::consts::{PI, TAU};
use std::ops::Range;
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

/// Points of the complex transform that carries the real window as `x[2n] + i * x[2n + 1]`.
const HALF_SIZE: usize = FFT_SIZE / 2;

#[derive(Clone, Copy, Debug)]
struct BarkBandSpec {
    bin_start: usize,
    bin_end: usize,
    tilt_gain: f32,
}

/// Macro envelope edges: sub-bass, bass, low-mid, mid, vocal, treble.
const MACRO_BANDS_HZ: [(f32, f32); 6] = [
    (20.0, 80.0),
    (80.0, 250.0),
    (250.0, 500.0),
    (500.0, 1200.0),
    (1200.0, 4000.0),
    (4000.0, 18_000.0),
];

/// `20 * log10(x)` within `1e-4 dB` for positive normal `x`, branch-free so band loops vectorize: the
/// exponent comes from the bits, a minimax polynomial covers the mantissa.
#[inline(always)]
fn decibels(x: f32) -> f32 {
    let exponent = (x.to_bits() as i32 - std::f32::consts::FRAC_1_SQRT_2.to_bits() as i32) >> 23;
    let t = f32::from_bits((x.to_bits() as i32 - (exponent << 23)) as u32) - 1.0;
    let p = madd(t, 0.170_658_5, -0.272_686_6);
    let p = madd(t, p, 0.297_250_45);
    let p = madd(t, p, -0.358_963_2);
    let p = madd(t, p, 0.480_466_25);
    let p = madd(t, p, -0.721_375_8);
    let p = madd(t, p, 1.442_699_7);
    6.020_6 * madd(t, p, exponent as f32)
}

/// Sum of a power-of-two number of accumulator lanes.
///
/// Float reductions keep their written order, so loops accumulate into explicit lanes. This and
/// [`lane_max`] stay out of line because storing the lanes for the call is what makes the compiler
/// hold them in vector registers inside the loop.
#[inline(never)]
fn lane_sum<const N: usize>(lanes: &[f32; N]) -> f32 {
    let mut lanes = *lanes;
    let mut half = N / 2;
    while half > 0 {
        for i in 0..half {
            lanes[i] += lanes[i + half];
        }
        half /= 2;
    }
    lanes[0]
}

/// Largest of non-negative accumulator lanes.
#[inline(never)]
fn lane_max<const N: usize>(lanes: &[f32; N]) -> f32 {
    lanes.iter().copied().fold(0.0, f32::max)
}

/// Largest magnitude and mean square of a non-empty bin range, accumulated in `N` lanes.
fn peak_and_mean_square<const N: usize>(mags: &[f32]) -> (f32, f32) {
    let mut peak = [0.0f32; N];
    let mut energy = [0.0f32; N];
    let (chunks, rest) = mags.as_chunks::<N>();
    for chunk in chunks {
        for i in 0..N {
            peak[i] = peak[i].max(chunk[i]);
            energy[i] = madd(chunk[i], chunk[i], energy[i]);
        }
    }
    let (mut rest_peak, mut rest_energy) = (0.0f32, 0.0f32);
    for &mag in rest {
        rest_peak = rest_peak.max(mag);
        rest_energy = madd(mag, mag, rest_energy);
    }
    if !chunks.is_empty() {
        rest_peak = rest_peak.max(lane_max(&peak));
        rest_energy += lane_sum(&energy);
    }
    (rest_peak, rest_energy / mags.len() as f32)
}

/// Bins strictly between DC and the middle of the half-size transform, each paired with its mirror.
const PAIRED_BINS: usize = HALF_SIZE / 2 - 1;

/// Turn the packed half-size spectrum `z` into the magnitudes of the real window's bins
/// `1..=PAIRED_BINS` (`low`) and `HALF_SIZE - PAIRED_BINS..HALF_SIZE` (`high`).
///
/// Bin `k` and its mirror `HALF_SIZE - k` are the sum and difference of the same two terms: the
/// spectrum of the even samples and the twiddled spectrum of the odd samples.
fn unpack_magnitudes(
    z: &[Complex<f32>; HALF_SIZE],
    twiddles: &[Complex<f32>; PAIRED_BINS],
    low: &mut [f32; PAIRED_BINS],
    high: &mut [f32; PAIRED_BINS],
    scale: f32,
) {
    let half = 0.5 * scale;
    for i in 0..PAIRED_BINS {
        let mirror = PAIRED_BINS - 1 - i;
        let (a, b, w) = (z[1 + i], z[HALF_SIZE - PAIRED_BINS + mirror], twiddles[i]);
        let (even_re, even_im) = (a.re + b.re, a.im - b.im);
        let (odd_re, odd_im) = (a.im + b.im, b.re - a.re);
        let turned_re = madd(odd_re, w.re, -(odd_im * w.im));
        let turned_im = madd(odd_re, w.im, odd_im * w.re);
        let (sum_re, sum_im) = (even_re + turned_re, even_im + turned_im);
        let (diff_re, diff_im) = (even_re - turned_re, even_im - turned_im);
        low[i] = madd(sum_re, sum_re, sum_im * sum_im).sqrt() * half;
        high[mirror] = madd(diff_re, diff_re, diff_im * diff_im).sqrt() * half;
    }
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
    /// Sliding window written twice, `FFT_SIZE` apart, so the newest samples are always contiguous
    /// from `ring_pos`.
    ring: [f32; FFT_SIZE * 2],
    ring_pos: usize,
    hop_accum: usize,
    hann: [f32; FFT_SIZE],
    bark_bands: [BarkBandSpec; 64],
    macro_bands: [Range<usize>; 6],
    /// Bins of the rhythmic impact band (30 - 400 Hz) that dominates spectral flux.
    rhythm_bins: Range<usize>,
    bin_hz: Box<[f32; NUM_BINS]>,
    /// Half-size transform of the packed real window, with `e^(-2 * pi * i * k / FFT_SIZE)` for
    /// `k = 1, 2, ..` to unpack its spectrum.
    fft: Arc<dyn Fft<f32>>,
    unpack_twiddles: Box<[Complex<f32>; PAIRED_BINS]>,
    packed: Vec<Complex<f32>>,
    spectrum: Box<[Complex<f32>; HALF_SIZE]>,
    scratch: Vec<Complex<f32>>,
    mags: Box<[f32; NUM_BINS]>,
    prev_mags: Box<[f32; NUM_BINS]>,
    flux_history: [f32; FLUX_HISTORY_LEN],
    flux_hist_pos: usize,
    flux_hist_count: usize,
    beat_pulse: f32,
    refractory_sec: f32,
    idle_phase: f32,
    peak_freq_hz: f32,
    /// Per-hop smoothing factors: 12ms attack, 140ms release, 180ms beat decay.
    attack_alpha: f32,
    release_alpha: f32,
    beat_decay: f32,
    metrics: AudioMetrics,
}

impl FftAnalyzer {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let fft = FftPlanner::<f32>::new().plan_fft_forward(HALF_SIZE);
        let scratch_len = fft.get_immutable_scratch_len();
        let zero = Complex::new(0.0, 0.0);

        let hann = std::array::from_fn(|n| {
            0.5 * (1.0 - (2.0 * PI * n as f32 / (FFT_SIZE - 1) as f32).cos())
        });

        let df = sr / FFT_SIZE as f32;
        let hop_sec = FFT_HOP_SIZE as f32 / sr;
        let bin_hz: Box<[f32; NUM_BINS]> = Box::new(std::array::from_fn(|k| k as f32 * df));
        let rhythm_start = bin_hz.iter().take_while(|&&hz| hz < 30.0).count();
        let rhythm_end = bin_hz.iter().take_while(|&&hz| hz <= 400.0).count();

        Self {
            sample_rate: sr,
            ring: [0.0; FFT_SIZE * 2],
            ring_pos: 0,
            hop_accum: 0,
            hann,
            bark_bands: build_bark_filterbank(sr),
            macro_bands: MACRO_BANDS_HZ.map(|(f_lo, f_hi)| {
                let k0 = ((f_lo / df).floor() as usize).clamp(1, NUM_BINS - 1);
                let k1 = ((f_hi / df).ceil() as usize).clamp(k0 + 1, NUM_BINS);
                k0..k1
            }),
            rhythm_bins: rhythm_start.max(1)..rhythm_end.max(rhythm_start.max(1)),
            bin_hz,
            fft,
            unpack_twiddles: Box::new(std::array::from_fn(|i| {
                let turns = (i + 1) as f64 / FFT_SIZE as f64;
                let (sin, cos) = (-std::f64::consts::TAU * turns).sin_cos();
                Complex::new(cos as f32, sin as f32)
            })),
            packed: vec![zero; HALF_SIZE],
            spectrum: Box::new([zero; HALF_SIZE]),
            scratch: vec![zero; scratch_len],
            mags: Box::new([0.0; NUM_BINS]),
            prev_mags: Box::new([0.0; NUM_BINS]),
            flux_history: [0.0; FLUX_HISTORY_LEN],
            flux_hist_pos: 0,
            flux_hist_count: 0,
            beat_pulse: 0.0,
            refractory_sec: 0.0,
            idle_phase: 0.0,
            peak_freq_hz: 0.0,
            attack_alpha: 1.0 - (-hop_sec / 0.012).exp(),
            release_alpha: 1.0 - (-hop_sec / 0.140).exp(),
            beat_decay: (-hop_sec / 0.18).exp(),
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
    pub fn push_samples(&mut self, mut samples: &[f32]) -> bool {
        let mut ran = false;
        while !samples.is_empty() {
            let run = samples
                .len()
                .min(FFT_HOP_SIZE - self.hop_accum)
                .min(FFT_SIZE - self.ring_pos);
            let (chunk, rest) = samples.split_at(run);
            let (first, second) = self.ring.split_at_mut(FFT_SIZE);
            let first = first[self.ring_pos..].iter_mut();
            let second = second[self.ring_pos..].iter_mut();
            for ((a, b), &raw) in first.zip(second).zip(chunk) {
                let s = if raw.is_finite() {
                    raw.clamp(-4.0, 4.0)
                } else {
                    0.0
                };
                *a = s;
                *b = s;
            }
            samples = rest;
            self.ring_pos = (self.ring_pos + run) & (FFT_SIZE - 1);
            self.hop_accum += run;
            if self.hop_accum >= FFT_HOP_SIZE {
                self.hop_accum = 0;
                self.run_fft_frame();
                ran = true;
            }
        }
        ran
    }

    /// Immediately execute a 2048-pt FFT pass on the current sliding window (useful for tests & benchmarks).
    pub fn analyze_window_now(&mut self) -> AudioMetrics {
        self.run_fft_frame();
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

    fn run_fft_frame(&mut self) {
        // 1. Compute RMS, apply Hann window & pack sample pairs into the half-size transform
        let window = &self.ring[self.ring_pos..self.ring_pos + FFT_SIZE];
        let mut energy = [0.0f32; 32];
        for x in window.as_chunks::<32>().0 {
            for i in 0..32 {
                energy[i] = madd(x[i], x[i], energy[i]);
            }
        }
        let raw_rms = (lane_sum(&energy) / FFT_SIZE as f32).sqrt().clamp(0.0, 1.0);

        let window = window.as_chunks::<2>().0;
        let hann = self.hann.as_chunks::<2>().0;
        for ((packed, x), hann) in self.packed.iter_mut().zip(window).zip(hann) {
            *packed = Complex::new(x[0] * hann[0], x[1] * hann[1]);
        }

        // 2. 2048-pt real FFT (zero heap allocations)
        self.fft.process_immutable_with_scratch(
            &self.packed,
            self.spectrum.as_mut_slice(),
            &mut self.scratch,
        );

        // Coherent Hann amplitude normalization for real one-sided spectrum:
        // A pure sine of amplitude A yields |X[k]| = A * N / 4.
        let scale = 4.0 / FFT_SIZE as f32;
        let z = &self.spectrum;
        let (low, high) = self.mags.split_at_mut(HALF_SIZE / 2);
        if let (Some(low), Some(high)) = (low[1..].first_chunk_mut(), high[1..].first_chunk_mut()) {
            unpack_magnitudes(z, &self.unpack_twiddles, low, high, scale);
        }
        high[0] = z[HALF_SIZE / 2].norm() * scale;
        high[HALF_SIZE / 2] = (z[0].re - z[0].im).abs() * scale;

        // 3. Extract dominant frequency, centroid & weighted spectral flux
        let mags = self.mags[1..].as_chunks::<16>().0;
        let prev = self.prev_mags[1..].as_chunks::<16>().0;
        let hz = self.bin_hz[1..].as_chunks::<16>().0;
        let mut peak = [0.0f32; 16];
        let mut centroid_num = [0.0f32; 16];
        let mut centroid_den = [0.0f32; 16];
        let mut rise = [0.0f32; 16];
        for ((mag, prev), hz) in mags.iter().zip(prev).zip(hz) {
            for i in 0..16 {
                peak[i] = peak[i].max(mag[i]);
                centroid_num[i] = madd(hz[i], mag[i], centroid_num[i]);
                centroid_den[i] += mag[i];
                rise[i] += (mag[i] - prev[i]).max(0.0);
            }
        }
        let peak_mag = lane_max(&peak);
        self.peak_freq_hz = if peak_mag > 0.0 {
            let peak_bin = self.mags.iter().skip(1).position(|&mag| mag == peak_mag);
            peak_bin.map_or(0.0, |k| self.bin_hz[k + 1])
        } else {
            0.0
        };
        let centroid_num = lane_sum(&centroid_num);
        let centroid_den = 1e-7 + lane_sum(&centroid_den);

        // Half-wave rectified spectral flux weighted 3:1 toward the rhythmic impact band (30 - 400 Hz)
        let rhythm = self.rhythm_bins.clone();
        let rhythm_rise: f32 = self.mags[rhythm.clone()]
            .iter()
            .zip(&self.prev_mags[rhythm])
            .map(|(mag, prev)| (mag - prev).max(0.0))
            .sum();
        let flux_sum = 0.5 * lane_sum(&rise) + rhythm_rise;

        // 4. 64 Zwicker Bark perceptual bands mapped [-72 dB, -3 dB] -> [0.0, 1.0]
        // Blend RMS + peak inside band so pure tones & rich broadband signals both register crisply
        let mut next_bands = self.bark_bands.map(|spec| {
            let bins = &self.mags[spec.bin_start..spec.bin_end];
            let (peak, mean_square) = peak_and_mean_square::<8>(bins);
            (0.55 * peak + 0.45 * mean_square.sqrt()) * spec.tilt_gain
        });
        for band in &mut next_bands {
            *band = ((decibels(*band + 1e-7) + 72.0) / 69.0).clamp(0.0, 1.0);
        }

        // 5. Macro frequency envelopes with fast attack (12ms) / natural release (140ms)
        let raw_macro = self.macro_bands.each_ref().map(|bins| {
            let (peak, mean_square) = peak_and_mean_square::<16>(&self.mags[bins.clone()]);
            let combined = 0.65 * peak + 0.35 * mean_square.sqrt();
            ((decibels(combined + 1e-7) + 66.0) / 63.0).clamp(0.0, 1.0)
        });
        std::mem::swap(&mut self.mags, &mut self.prev_mags);

        let (attack_alpha, release_alpha) = (self.attack_alpha, self.release_alpha);
        let smooth_ar = |cur: f32, target: f32| -> f32 {
            let a = if target > cur {
                attack_alpha
            } else {
                release_alpha
            };
            cur + a * (target - cur)
        };

        let [raw_sub, raw_bass, raw_low_mid, raw_mid, raw_vocal, raw_treble] = raw_macro;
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

        let hop_sec = FFT_HOP_SIZE as f32 / self.sample_rate;
        self.refractory_sec = (self.refractory_sec - hop_sec).max(0.0);
        if norm_flux > threshold && raw_rms > 0.015 && self.refractory_sec <= 0.0 {
            self.beat_pulse = 1.0;
            self.refractory_sec = 0.140; // 140 ms minimum inter-beat refractory period
        } else {
            self.beat_pulse *= self.beat_decay;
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
    fn hop_analysis_is_independent_of_how_samples_are_split() {
        let sr = 48_000.0;
        let mut samples = generate_sine(220.0, sr, 6_000, 0.4);
        for (n, s) in samples.iter_mut().enumerate() {
            *s += 0.3 * (TAU * 3_100.0 * n as f32 / sr).sin() * (n / 1_500) as f32;
        }
        let mut whole = FftAnalyzer::new(sr);
        assert!(whole.push_samples(&samples));
        for chunk in [1, 7, 255, 1_024] {
            let mut split = FftAnalyzer::new(sr);
            for part in samples.chunks(chunk) {
                split.push_samples(part);
            }
            assert_eq!(split.metrics(), whole.metrics(), "chunks of {chunk}");
        }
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
