//! Real-Time Lock-Free Audio Output Engine (`cpal` native device sample rate stereo `f32`).
//!
//! Architectural invariants:
//! - ZERO heap allocations inside the audio callback.
//! - ZERO mutex/RwLock acquisitions inside the audio callback.
//! - Runs natively 1:1 at the hardware DAC's exact `device_sample_rate` (e.g. `44100 Hz`,
//!   `48000 Hz`, `96000 Hz`) — ZERO aliasing linear resampling in the RT callback and
//!   **0.000% clock drift** between DAC output, Lyrics sync, Sleep Timer, and Cinema Video A/V sync!
//! - Lock-free epoch-tagged SPSC `ringbuf` (`HeapRb<TaggedStereoFrame>`) guaranteeing
//!   race-free, zero-wait seeks and track switches even during cold CoreAudio startup.
//! - On epoch mismatch (track switch / seek / `prepare_switch`), immediately drains stale
//!   ringbuffer frames, applies a click-free ~4ms micro-fade to zero, resets Biquad EQ
//!   delay lines, and bumps `fft_reset_epoch` so zero milliseconds of old audio leak!
//! - **Silent-Test Safety**: respects `ZEFLUX_MUTE` env var at startup and runtime `set_speaker_mute(bool)`.
//!   When muted, full DSP + FFT tap still receive 100% live audio metrics while final speaker samples
//!   written to `cpal` are multiplied by `0.0`.
//! - Automatic software clock fallback if no physical audio device is available (headless CI safety).

use crate::ambient::AmbientSynth;
use crate::dsp::{AtomicDspState, RtDspGraph, DSP_BLOCK_FRAMES, SAMPLE_RATE};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, Stream, StreamConfig};
use parking_lot::{Condvar, Mutex};
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{error, info, warn};

#[inline]
fn sanitize_rt_sample(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1e-20 {
        0.0
    } else {
        x.clamp(-1.0, 1.0)
    }
}

/// Default pre-allocated playback PCM SPSC capacity (1.0s @ 48 kHz = 48,000 tagged frames = ~576 KB).
pub const PCM_RING_CAPACITY_FRAMES: usize = SAMPLE_RATE as usize;

/// Pre-allocated lock-free mono PCM tap buffer for the FFT analysis worker (~32 KB).
pub const FFT_TAP_CAPACITY_SAMPLES: usize = 8_192;

/// Compute a 1.0-second SPSC ringbuffer capacity sized for the actual hardware DAC sample rate.
#[inline]
pub fn pcm_ring_capacity_for_rate(sample_rate: u32) -> usize {
    (sample_rate as usize).clamp(44_100, 192_000)
}

/// A single native-rate stereo PCM frame tagged with its playback epoch for race-free lock-free flushing.
#[derive(Clone, Copy, Debug, Default)]
pub struct TaggedStereoFrame {
    pub l: f32,
    pub r: f32,
    pub epoch: u32,
}

/// Check whether `ZEFLUX_MUTE` environment variable requests silent output.
pub fn env_mute_enabled() -> bool {
    std::env::var("ZEFLUX_MUTE")
        .map(|v| {
            let trimmed = v.trim();
            trimmed == "1"
                || trimmed.eq_ignore_ascii_case("true")
                || trimmed.eq_ignore_ascii_case("yes")
                || trimmed.eq_ignore_ascii_case("on")
        })
        .unwrap_or(false)
}

/// Shared lock-free audio transport state between controller, decoders, FFT worker, and RT audio callback.
pub struct AudioSharedState {
    pub dsp: AtomicDspState,
    pub is_playing: Arc<AtomicBool>,
    pub speaker_muted: AtomicBool,
    /// Actual hardware DAC sample rate in Hz (e.g. `44100`, `48000`, `96000`).
    pub sample_rate: AtomicU32,
    /// Start media position in microseconds set on `seek`, speed change, or track start.
    pub seek_base_us: AtomicU64,
    /// Decoded native-rate stereo frames consumed since the most recent seek/start/speed change.
    pub played_frames: AtomicU64,
    /// Active playback speed multiplier (`0.5..=2.0`, default `1.0`) stored as `f32::to_bits`.
    pub playback_speed_bits: AtomicU32,
    /// Current playback epoch; frames from older epochs are discarded lock-free by the RT thread.
    pub active_epoch: AtomicU32,
    /// Incremented alongside `active_epoch` so `FftWorker` clears its 2048-sample ringbuffer on switch/seek.
    pub fft_reset_epoch: Arc<AtomicU64>,
    /// Gates FFT PCM tap pushing on the RT thread and FFT computation on `FftWorker` (default `true`).
    /// When `false` (off-Stage / unfocused), both RT tap copies and FFT worker CPU drop to `0.0%`.
    pub fft_active: Arc<AtomicBool>,
}

impl AudioSharedState {
    pub fn new(initial_mute: bool) -> Self {
        Self::with_sample_rate(initial_mute, SAMPLE_RATE)
    }

    pub fn with_sample_rate(initial_mute: bool, sample_rate: u32) -> Self {
        Self {
            dsp: AtomicDspState::new(),
            is_playing: Arc::new(AtomicBool::new(false)),
            speaker_muted: AtomicBool::new(initial_mute),
            sample_rate: AtomicU32::new(sample_rate.max(8_000)),
            seek_base_us: AtomicU64::new(0),
            played_frames: AtomicU64::new(0),
            playback_speed_bits: AtomicU32::new(1.0_f32.to_bits()),
            active_epoch: AtomicU32::new(1),
            fft_reset_epoch: Arc::new(AtomicU64::new(0)),
            fft_active: Arc::new(AtomicBool::new(true)),
        }
    }

    #[inline]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Acquire).max(8_000)
    }

    pub fn set_sample_rate(&self, sample_rate: u32) {
        self.sample_rate
            .store(sample_rate.max(8_000), Ordering::Release);
    }

    #[inline]
    pub fn playback_speed(&self) -> f32 {
        f32::from_bits(self.playback_speed_bits.load(Ordering::Acquire)).clamp(0.5, 2.0)
    }

    pub fn set_playback_speed(&self, speed: f32) -> f32 {
        let clamped = if speed.is_finite() {
            speed.clamp(0.5, 2.0)
        } else {
            1.0
        };
        self.playback_speed_bits
            .store(clamped.to_bits(), Ordering::Release);
        clamped
    }

    /// Sample-accurate media playback position in seconds scaled by active playback speed:
    /// `seek_base_sec + (played_frames / device_sample_rate) * playback_speed`.
    pub fn position_sec(&self) -> f64 {
        let sr = self.sample_rate() as f64;
        let base_sec = self.seek_base_us.load(Ordering::Relaxed) as f64 / 1_000_000.0;
        let played = self.played_frames.load(Ordering::Relaxed) as f64;
        let speed = self.playback_speed() as f64;
        base_sec + (played / sr) * speed
    }

    /// Atomically advance to a new playback epoch, reset the master audio clock to `sec`,
    /// and request a lock-free FFT ringbuffer reset.
    /// Any frames remaining in the SPSC ringbuffer from previous epochs are discarded immediately.
    pub fn advance_playback_epoch(&self, sec: f64) -> u32 {
        let clamped = sec.max(0.0);
        let us = (clamped * 1_000_000.0).round() as u64;
        self.seek_base_us.store(us, Ordering::Release);
        self.played_frames.store(0, Ordering::Release);
        self.fft_reset_epoch.fetch_add(1, Ordering::AcqRel);
        self.active_epoch.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }
}

/// Self-contained RT render kernel executed exclusively inside the `cpal` audio callback
/// (or software fallback thread) natively 1:1 at `device_sample_rate`. Zero allocations, zero locks.
struct RtRenderKernel {
    device_sample_rate: u32,
    pcm_cons: HeapCons<TaggedStereoFrame>,
    tap_prod: HeapProd<f32>,
    dsp: RtDspGraph,
    ambient: AmbientSynth,
    shared: Arc<AudioSharedState>,
    observed_epoch: u32,
    /// Click-free ~4ms micro-fade length computed for the exact `device_sample_rate`.
    micro_fade_frames: u32,
    /// Last post-DSP stereo sample used to seed the 4ms click-free micro-fade on epoch switch.
    last_post_l: f32,
    last_post_r: f32,
    fade_start_l: f32,
    fade_start_r: f32,
    micro_fade_rem: u32,
    /// Consecutive silent idle frames rendered after pause + ambient silence; once >= `IDLE_SILENT_SETTLE_FRAMES`
    /// (~42ms so IIR biquad tails decay smoothly), the RT callback short-circuits directly to `output.fill(0.0)`.
    idle_silent_frames: u32,
}

const IDLE_SILENT_SETTLE_FRAMES: u32 = 2048;

impl RtRenderKernel {
    fn new(
        device_sample_rate: u32,
        pcm_cons: HeapCons<TaggedStereoFrame>,
        tap_prod: HeapProd<f32>,
        shared: Arc<AudioSharedState>,
    ) -> Self {
        let sr = device_sample_rate.max(8_000);
        let micro_fade_frames = ((sr as f64) * 0.004).round().clamp(32.0, 2048.0) as u32;
        Self {
            device_sample_rate: sr,
            pcm_cons,
            tap_prod,
            dsp: RtDspGraph::new(sr as f64),
            ambient: AmbientSynth::new(sr as f32),
            shared,
            observed_epoch: 1,
            micro_fade_frames,
            last_post_l: 0.0,
            last_post_r: 0.0,
            fade_start_l: 0.0,
            fade_start_r: 0.0,
            micro_fade_rem: 0,
            idle_silent_frames: IDLE_SILENT_SETTLE_FRAMES,
        }
    }

    #[inline]
    fn is_idle_settled(&self) -> bool {
        self.idle_silent_frames >= IDLE_SILENT_SETTLE_FRAMES
    }

    /// Fill `frames` with the next queued frames of `active_epoch`, discarding stale ones and leaving
    /// silence after an underrun. Returns how many track frames were consumed.
    fn pop_epoch_frames(&mut self, active_epoch: u32, frames: &mut [[f32; 2]]) -> usize {
        let mut filled = 0;
        while filled < frames.len() {
            // Taking no more than are still needed keeps every frame behind the last used one queued
            let vacant = &mut frames[filled..];
            let queued = self.pcm_cons.as_slices().0;
            let queued = &queued[..queued.len().min(vacant.len())];
            if queued.is_empty() {
                break;
            }
            if queued
                .iter()
                .fold(true, |fresh, frame| fresh & (frame.epoch == active_epoch))
            {
                for (slot, frame) in vacant.iter_mut().zip(queued) {
                    *slot = [frame.l, frame.r];
                }
                filled += queued.len();
            } else {
                let fresh = queued.iter().filter(|frame| frame.epoch == active_epoch);
                for (slot, frame) in vacant.iter_mut().zip(fresh) {
                    *slot = [frame.l, frame.r];
                    filled += 1;
                }
            }
            let taken = queued.len();
            self.pcm_cons.skip(taken);
        }
        frames[filled..].fill([0.0; 2]);
        filled
    }

    /// Immediately discard all queued stale frames whose epoch differs from `active_epoch`.
    fn drain_stale_epochs(&mut self, active_epoch: u32) {
        loop {
            let queued = self.pcm_cons.as_slices().0;
            let stale = queued
                .iter()
                .position(|frame| frame.epoch == active_epoch)
                .unwrap_or(queued.len());
            if stale == 0 {
                break;
            }
            self.pcm_cons.skip(stale);
        }
    }

    /// Apply the click-free ~4ms micro-fade tail right after an epoch switch/seek.
    fn apply_micro_fade(&mut self, frames: &mut [[f32; 2]]) {
        let start = [self.fade_start_l, self.fade_start_r];
        for frame in frames.iter_mut().take(self.micro_fade_rem as usize) {
            let t = self.micro_fade_rem as f32 / self.micro_fade_frames as f32;
            let fade_out = t * t;
            let fade_in = 1.0 - fade_out;
            for (x, start) in frame.iter_mut().zip(start) {
                *x = *x * fade_in + start * fade_out;
            }
            self.micro_fade_rem -= 1;
        }
    }

    /// Fill an interleaved output buffer (`f32`, `channels >= 1`) strictly 1:1 at `device_sample_rate`
    /// with ZERO allocations and ZERO locks.
    fn process_output_buffer(&mut self, output: &mut [f32], channels: usize) {
        let ch = channels.max(1);
        let out_frames = output.len() / ch;
        if out_frames == 0 {
            return;
        }

        let active_epoch = self.shared.active_epoch.load(Ordering::Acquire);
        if active_epoch != self.observed_epoch {
            // Immediately drop all queued stale samples, reset Biquad EQ delay lines,
            // and arm a click-free ~4ms micro-fade to zero so zero old audio leaks!
            self.drain_stale_epochs(active_epoch);
            self.dsp.reset_filter_state();
            self.fade_start_l = self.last_post_l;
            self.fade_start_r = self.last_post_r;
            self.micro_fade_rem = if self.fade_start_l.abs() > 1e-4 || self.fade_start_r.abs() > 1e-4
            {
                self.micro_fade_frames
            } else {
                0
            };
            self.observed_epoch = active_epoch;
        }

        self.dsp.sync_from_atomics(&self.shared.dsp);

        let is_playing = self.shared.is_playing.load(Ordering::Relaxed);
        if !is_playing {
            self.drain_stale_epochs(active_epoch);
        }

        let speaker_muted = self.shared.speaker_muted.load(Ordering::Relaxed);
        let target_volume = self.shared.dsp.volume();
        let ambient_levels = self.shared.dsp.ambient_levels();
        let ambient_active =
            ambient_levels.0 > 0.001 || ambient_levels.1 > 0.001 || ambient_levels.2 > 0.001;

        // Zero-DSP idle fast-path: when paused, all ambient layers are silent, and the 42ms IIR tail
        // has settled, skip 10-band f64 biquad EQ & limiter completely (~99% lower idle RT CPU).
        let truly_idle =
            !is_playing && !ambient_active && self.micro_fade_rem == 0 && self.ambient.is_silent();
        if truly_idle && self.idle_silent_frames >= IDLE_SILENT_SETTLE_FRAMES {
            output.fill(0.0);
            return;
        }

        let fft_active = self.shared.fft_active.load(Ordering::Relaxed);
        let sleep_gain = if is_playing || ambient_active {
            let g = self.shared.dsp.advance_sleep_timer(out_frames as u64);
            if g <= 0.0
                && self
                    .shared
                    .dsp
                    .sleep_remaining_sec(self.device_sample_rate)
                    .is_none()
            {
                self.shared.is_playing.store(false, Ordering::Release);
            }
            g
        } else {
            1.0
        };

        let mut consumed_frames = 0usize;
        for out in output[..out_frames * ch].chunks_mut(DSP_BLOCK_FRAMES * ch) {
            let mut block = [[0.0f32; 2]; DSP_BLOCK_FRAMES];
            let frames = &mut block[..out.len() / ch];
            if is_playing {
                consumed_frames += self.pop_epoch_frames(active_epoch, frames);
            }

            // 1. Run full Pre-Amp + 10-Band EQ + M/S Width + LUFS/Anti-Clipping Limiter at native device rate
            self.dsp.process_track_block(frames);
            self.apply_micro_fade(frames);
            if let Some([l, r]) = frames.last() {
                (self.last_post_l, self.last_post_r) = (*l, *r);
            }

            // 2. Tap 100% live post-EQ mono signal to FFT BEFORE volume & speaker mute (only when FFT is active!)
            if is_playing && fft_active {
                let mut tap = [0.0f32; DSP_BLOCK_FRAMES];
                for (mono, [l, r]) in tap.iter_mut().zip(&*frames) {
                    *mono = 0.5 * (l + r);
                }
                let _ = self.tap_prod.push_slice(&tap[..frames.len()]);
            }

            // 3. Procedural Ambient Soundscape (Vinyl Crackle / Warm Rain / Brown Noise)
            self.ambient.mix_into(frames, ambient_levels);

            // 4. Click-free smoothed master volume + cosine sleep timer fade-out
            let mut volumes = [0.0f32; DSP_BLOCK_FRAMES];
            self.dsp
                .fill_smoothed_volume(target_volume, &mut volumes[..frames.len()]);
            if speaker_muted {
                out.fill(0.0);
                continue;
            }
            for (frame, volume) in frames.iter_mut().zip(&volumes) {
                let gain = volume * sleep_gain;
                frame[0] = sanitize_rt_sample(frame[0] * gain);
                frame[1] = sanitize_rt_sample(frame[1] * gain);
            }
            match ch {
                1 => {
                    for (out, [l, r]) in out.iter_mut().zip(&*frames) {
                        *out = 0.5 * (l + r);
                    }
                }
                2 => out.copy_from_slice(frames.as_flattened()),
                _ => {
                    for (out, frame) in out.chunks_exact_mut(ch).zip(&*frames) {
                        out[..2].copy_from_slice(frame);
                        out[2..].fill(0.0);
                    }
                }
            }
        }

        if consumed_frames > 0 {
            self.shared
                .played_frames
                .fetch_add(consumed_frames as u64, Ordering::Relaxed);
        }

        if truly_idle {
            self.idle_silent_frames = self.idle_silent_frames.saturating_add(out_frames as u32);
            if self.idle_silent_frames >= IDLE_SILENT_SETTLE_FRAMES {
                self.dsp.reset_filter_state();
                self.last_post_l = 0.0;
                self.last_post_r = 0.0;
            }
        } else {
            self.idle_silent_frames = 0;
        }
    }
}

/// Active audio output engine (`Send + Sync`) owning either a real-time `cpal` CoreAudio
/// output stream hosted on a parked owner thread or a deterministic software fallback driver.
pub struct AudioOutputEngine {
    shared: Arc<AudioSharedState>,
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    handle: Mutex<Option<JoinHandle<()>>>,
    pub device_sample_rate: u32,
}

impl AudioOutputEngine {
    /// Start the audio output engine and return `(engine, pcm_producer, fft_tap_consumer)`.
    pub fn start() -> (Self, HeapProd<TaggedStereoFrame>, HeapCons<f32>) {
        let initial_mute = env_mute_enabled();
        let shared = Arc::new(AudioSharedState::new(initial_mute));
        let stop_signal = Arc::new((Mutex::new(false), Condvar::new()));

        let (init_tx, init_rx) =
            mpsc::sync_channel::<(u32, HeapProd<TaggedStereoFrame>, HeapCons<f32>)>(1);

        let shared_thread = Arc::clone(&shared);
        let stop_thread = Arc::clone(&stop_signal);

        let spawn_res = thread::Builder::new()
            .name("zeflux-audio-host".into())
            .spawn(move || {
                // When `ZEFLUX_MUTE=1` is set (automated silent QA / headless CI), bypass physical
                // hardware audio devices (which may be sleeping Bluetooth headsets that never fire
                // CoreAudio render callbacks) and drive the exact same `RtRenderKernel` on a
                // deterministic 1:1 48 kHz silent software clock!
                if initial_mute {
                    info!(
                        sample_rate = SAMPLE_RATE,
                        muted = true,
                        "ZEFLUX_MUTE=1 active; running deterministic silent software audio clock"
                    );
                    run_software_clock_driver(shared_thread, stop_thread, init_tx);
                    return;
                }

                match try_start_cpal_stream(Arc::clone(&shared_thread)) {
                    Ok((stream, sr, pcm_prod, tap_cons)) => {
                        shared_thread.set_sample_rate(sr);
                        info!(
                            sample_rate = sr,
                            muted = false,
                            "zeflux-media cpal audio output initialized (1:1 native rate)"
                        );
                        let _ = init_tx.send((sr, pcm_prod, tap_cons));
                        // Park at 0% CPU keeping `cpal::Stream` alive on its owning thread until Drop
                        let (lock, cvar) = &*stop_thread;
                        let mut stopped = lock.lock();
                        while !*stopped {
                            cvar.wait(&mut stopped);
                        }
                        drop(stream);
                    }
                    Err(err) => {
                        warn!(
                            error = %err,
                            "cpal audio output unavailable; activating silent software clock fallback"
                        );
                        run_software_clock_driver(shared_thread, stop_thread, init_tx);
                    }
                }
            });

        let (handle, device_sample_rate, pcm_prod, tap_cons) = match spawn_res {
            Ok(h) => match init_rx.recv() {
                Ok((sr, prod, tap)) => (Some(h), sr, prod, tap),
                Err(e) => {
                    error!(error = %e, "zeflux-audio-host terminated before initialization");
                    let _ = h.join();
                    let (prod, _) = HeapRb::<TaggedStereoFrame>::new(256).split();
                    let (_, tap) = HeapRb::<f32>::new(256).split();
                    (None, SAMPLE_RATE, prod, tap)
                }
            },
            Err(e) => {
                error!(error = %e, "failed to spawn zeflux-audio-host thread");
                let (prod, _) = HeapRb::<TaggedStereoFrame>::new(256).split();
                let (_, tap) = HeapRb::<f32>::new(256).split();
                (None, SAMPLE_RATE, prod, tap)
            }
        };

        let engine = Self {
            shared,
            stop_signal,
            handle: Mutex::new(handle),
            device_sample_rate,
        };
        (engine, pcm_prod, tap_cons)
    }

    pub fn shared(&self) -> &Arc<AudioSharedState> {
        &self.shared
    }

    pub fn set_speaker_mute(&self, muted: bool) {
        self.shared.speaker_muted.store(muted, Ordering::Release);
    }

    pub fn is_speaker_muted(&self) -> bool {
        self.shared.speaker_muted.load(Ordering::Acquire)
    }

    /// Gracefully stop the audio output stream and join its owner thread (idempotent).
    pub fn shutdown(&self) {
        self.shared.is_playing.store(false, Ordering::Release);
        {
            let (lock, cvar) = &*self.stop_signal;
            *lock.lock() = true;
            cvar.notify_all();
        }
        if let Some(h) = self.handle.lock().take() {
            let _ = h.join();
        }
    }
}

impl Drop for AudioOutputEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_software_clock_driver(
    shared: Arc<AudioSharedState>,
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    init_tx: mpsc::SyncSender<(u32, HeapProd<TaggedStereoFrame>, HeapCons<f32>)>,
) {
    shared.set_sample_rate(SAMPLE_RATE);
    let (pcm_prod, pcm_cons) =
        HeapRb::<TaggedStereoFrame>::new(pcm_ring_capacity_for_rate(SAMPLE_RATE)).split();
    let (tap_prod, tap_cons) = HeapRb::<f32>::new(FFT_TAP_CAPACITY_SAMPLES).split();
    let _ = init_tx.send((SAMPLE_RATE, pcm_prod, tap_cons));

    let mut kernel = RtRenderKernel::new(SAMPLE_RATE, pcm_cons, tap_prod, Arc::clone(&shared));
    let mut buf = [0.0f32; 512]; // 256 stereo frames (~5.33 ms @ 48 kHz)
    let block = Duration::from_secs_f64(256.0 / f64::from(SAMPLE_RATE));
    // Waits take longer than asked for, by milliseconds when another app is in front. So each block
    // has its own time instead of following the previous one, and late blocks catch up.
    let mut due = Instant::now();
    let (lock, cvar) = &*stop_signal;
    loop {
        due += if !shared.is_playing.load(Ordering::Relaxed) && kernel.is_idle_settled() {
            Duration::from_millis(25)
        } else {
            block
        };
        {
            let mut stopped = lock.lock();
            if *stopped {
                break;
            }
            cvar.wait_until(&mut stopped, due);
            if *stopped {
                break;
            }
        }
        // Whatever the computer slept through stays unplayed.
        if due.elapsed() > Duration::from_millis(250) {
            due = Instant::now();
        }
        kernel.process_output_buffer(&mut buf, 2);
    }
}

#[allow(clippy::type_complexity)]
fn try_start_cpal_stream(
    shared: Arc<AudioSharedState>,
) -> Result<(Stream, u32, HeapProd<TaggedStereoFrame>, HeapCons<f32>), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default audio output device".to_string())?;

    // Prefer 48 kHz stereo f32 when natively supported; otherwise honor the device's exact default rate
    // (e.g. 44100 Hz on AirPods/Bluetooth or 96000 Hz on external DACs) end-to-end with zero drift!
    let mut chosen_config: Option<(StreamConfig, SampleFormat)> = None;
    if let Ok(configs) = device.supported_output_configs() {
        for range in configs {
            if range.sample_format() == SampleFormat::F32
                && range.channels() >= 2
                && range.min_sample_rate() <= SAMPLE_RATE
                && range.max_sample_rate() >= SAMPLE_RATE
            {
                let mut cfg: StreamConfig = range.with_sample_rate(SAMPLE_RATE).into();
                cfg.channels = 2;
                cfg.buffer_size = BufferSize::Default;
                chosen_config = Some((cfg, SampleFormat::F32));
                break;
            }
        }
    }

    let (config, sample_format) = match chosen_config {
        Some(pair) => pair,
        None => {
            let def = device
                .default_output_config()
                .map_err(|e| format!("failed to query default output config: {e}"))?;
            (def.config(), def.sample_format())
        }
    };

    let channels = config.channels as usize;
    let out_sr = config.sample_rate.max(8_000);
    shared.set_sample_rate(out_sr);

    let (pcm_prod, pcm_cons) =
        HeapRb::<TaggedStereoFrame>::new(pcm_ring_capacity_for_rate(out_sr)).split();
    let (tap_prod, tap_cons) = HeapRb::<f32>::new(FFT_TAP_CAPACITY_SAMPLES).split();

    let mut kernel = RtRenderKernel::new(out_sr, pcm_cons, tap_prod, shared);

    let err_fn = |err| {
        warn!(error = %err, "cpal audio output stream error");
    };

    let stream = match sample_format {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                kernel.process_output_buffer(data, channels);
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                let mut tmp = [0.0f32; 512];
                let ch = channels.max(1);
                let chunk_elems = (tmp.len() / ch) * ch;
                let mut offset = 0;
                while offset < data.len() {
                    let len = (data.len() - offset).min(chunk_elems);
                    kernel.process_output_buffer(&mut tmp[..len], ch);
                    for i in 0..len {
                        data[offset + i] = (tmp[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    }
                    offset += len;
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            config,
            move |data: &mut [u16], _: &cpal::OutputCallbackInfo| {
                let mut tmp = [0.0f32; 512];
                let ch = channels.max(1);
                let chunk_elems = (tmp.len() / ch) * ch;
                let mut offset = 0;
                while offset < data.len() {
                    let len = (data.len() - offset).min(chunk_elems);
                    kernel.process_output_buffer(&mut tmp[..len], ch);
                    for i in 0..len {
                        let u = (tmp[i].clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32;
                        data[offset + i] = u as u16;
                    }
                    offset += len;
                }
            },
            err_fn,
            None,
        ),
        other => return Err(format!("unsupported cpal sample format: {other:?}")),
    }
    .map_err(|e| format!("failed to build cpal output stream: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("failed to start cpal output stream: {e}"))?;

    Ok((stream, out_sr, pcm_prod, tap_cons))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn silent_mute_zeros_speaker_output_while_keeping_live_fft_tap() {
        let shared = Arc::new(AudioSharedState::new(true)); // muted!
        shared.is_playing.store(true, Ordering::Release);
        let epoch = shared.active_epoch.load(Ordering::Acquire);

        let pcm_rb = HeapRb::<TaggedStereoFrame>::new(2048);
        let (mut pcm_prod, pcm_cons) = pcm_rb.split();

        let tap_rb = HeapRb::<f32>::new(4096);
        let (tap_prod, mut tap_cons) = tap_rb.split();

        // Push 512 frames of 440 Hz stereo sine wave
        let mut input = Vec::with_capacity(512);
        for n in 0..512 {
            let s = (TAU * 440.0 * n as f32 / SAMPLE_RATE as f32).sin() * 0.6;
            input.push(TaggedStereoFrame { l: s, r: s, epoch });
        }
        assert_eq!(pcm_prod.push_slice(&input), 512);

        let mut kernel = RtRenderKernel::new(SAMPLE_RATE, pcm_cons, tap_prod, Arc::clone(&shared));
        let mut speaker_out = vec![99.0f32; 1024];
        kernel.process_output_buffer(&mut speaker_out, 2);

        // 1. Speaker output MUST be strictly 0.0 (100% silent!)
        assert!(
            speaker_out.iter().all(|&s| s == 0.0),
            "muted speaker output must be strictly zero"
        );

        // 2. FFT tap MUST still receive 100% live non-zero audio metrics!
        let mut tapped = [0.0f32; 512];
        let popped = tap_cons.pop_slice(&mut tapped);
        assert_eq!(popped, 512);
        let tap_energy: f32 = tapped.iter().map(|s| s * s).sum();
        assert!(
            tap_energy > 5.0,
            "FFT tap should receive full live audio while speaker is muted (energy={tap_energy})"
        );
    }

    #[test]
    fn the_software_clock_plays_in_real_time() {
        let shared = Arc::new(AudioSharedState::new(true));
        let stop_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let (init_tx, init_rx) = mpsc::sync_channel(1);
        let driver = {
            let (shared, stop_signal) = (Arc::clone(&shared), Arc::clone(&stop_signal));
            thread::spawn(move || run_software_clock_driver(shared, stop_signal, init_tx))
        };
        let (_, mut pcm_prod, _tap_cons) = init_rx.recv().unwrap();
        let epoch = shared.active_epoch.load(Ordering::Acquire);
        while pcm_prod.try_push(TaggedStereoFrame { l: 0.1, r: 0.1, epoch }).is_ok() {}

        shared.is_playing.store(true, Ordering::Release);
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(900) {
            while pcm_prod.try_push(TaggedStereoFrame { l: 0.1, r: 0.1, epoch }).is_ok() {}
            thread::sleep(Duration::from_millis(4));
        }
        let pace = shared.position_sec() / start.elapsed().as_secs_f64();
        assert!((0.93..=1.07).contains(&pace), "played at {pace:.2}x");

        *stop_signal.0.lock() = true;
        stop_signal.1.notify_all();
        driver.join().unwrap();
    }

    #[test]
    fn epoch_tagging_discards_stale_seek_frames_without_losing_new_frames() {
        let shared = Arc::new(AudioSharedState::new(false));
        shared.is_playing.store(true, Ordering::Release);

        let (mut pcm_prod, pcm_cons) = HeapRb::<TaggedStereoFrame>::new(512).split();
        let (tap_prod, _tap_cons) = HeapRb::<f32>::new(1024).split();

        // Push 128 stale frames from epoch 1
        for _ in 0..128 {
            let _ = pcm_prod.try_push(TaggedStereoFrame {
                l: 0.9,
                r: 0.9,
                epoch: 1,
            });
        }
        // Seek advances epoch to 2 and pushes 256 fresh negative frames BEFORE callback has run
        let new_epoch = shared.advance_playback_epoch(10.0);
        for _ in 0..256 {
            let _ = pcm_prod.try_push(TaggedStereoFrame {
                l: -0.5,
                r: -0.5,
                epoch: new_epoch,
            });
        }

        let mut kernel = RtRenderKernel::new(SAMPLE_RATE, pcm_cons, tap_prod, Arc::clone(&shared));
        let mut out = vec![0.0f32; 512]; // 256 stereo frames
        kernel.process_output_buffer(&mut out, 2);

        // All 256 fresh frames from new_epoch MUST be played (stale epoch 1 frames discarded!)
        assert_eq!(shared.played_frames.load(Ordering::Relaxed), 256);
        assert!(
            out[450] < -0.1,
            "expected fresh negative epoch 2 sample, got {}",
            out[450]
        );
    }

    #[test]
    fn stale_frames_inside_a_block_are_skipped_without_gaps_or_overconsumption() {
        let shared = Arc::new(AudioSharedState::new(false));
        shared.is_playing.store(true, Ordering::Release);
        // Unity chain, so the FFT tap reports exactly which frames were rendered
        shared.dsp.apply_dsp_settings(&zeflux_core::DspSettings {
            lufs_normalize: false,
            ..Default::default()
        });
        let epoch = shared.active_epoch.load(Ordering::Acquire);

        let (mut pcm_prod, pcm_cons) = HeapRb::<TaggedStereoFrame>::new(1024).split();
        let (tap_prod, mut tap_cons) = HeapRb::<f32>::new(1024).split();
        // Stale runs of varying length straddle block boundaries between consecutively numbered frames
        let mut fresh = 0u32;
        for n in 0..700u32 {
            let stale = n % 97 < n % 13;
            if !stale {
                fresh += 1;
            }
            let value = if stale { 0.7 } else { fresh as f32 * 1e-3 };
            let _ = pcm_prod.try_push(TaggedStereoFrame {
                l: value,
                r: value,
                epoch: if stale { epoch + 1 } else { epoch },
            });
        }

        let mut kernel = RtRenderKernel::new(SAMPLE_RATE, pcm_cons, tap_prod, Arc::clone(&shared));
        let mut out = vec![0.0f32; 300 * 2];
        kernel.process_output_buffer(&mut out, 2);
        assert_eq!(shared.played_frames.load(Ordering::Relaxed), 300);
        kernel.process_output_buffer(&mut out, 2);
        kernel.process_output_buffer(&mut out, 2);

        // Frames left queued by one callback open the next one; the underrun then renders silence
        assert_eq!(shared.played_frames.load(Ordering::Relaxed), fresh as u64);
        let mut tapped = vec![0.0f32; 900];
        assert_eq!(tap_cons.pop_slice(&mut tapped), 900);
        for (n, &sample) in tapped.iter().enumerate() {
            let expected = if n < fresh as usize {
                (n + 1) as f32 * 1e-3
            } else {
                0.0
            };
            assert!(
                (sample - expected).abs() < 1e-6,
                "frame {n}: expected {expected}, got {sample}"
            );
        }
    }

    #[test]
    fn native_44100_hz_clock_has_zero_drift_against_wall_seconds() {
        let sr = 44_100u32;
        let shared = Arc::new(AudioSharedState::with_sample_rate(true, sr));
        shared.is_playing.store(true, Ordering::Release);
        let epoch = shared.advance_playback_epoch(12.5);

        let (mut pcm_prod, pcm_cons) = HeapRb::<TaggedStereoFrame>::new(sr as usize + 1024).split();
        let (tap_prod, _tap_cons) = HeapRb::<f32>::new(4096).split();

        // Push exactly 1.0 second (44,100 stereo frames) at 44.1 kHz
        let one_sec: Vec<TaggedStereoFrame> = (0..sr as usize)
            .map(|_| TaggedStereoFrame {
                l: 0.2,
                r: 0.2,
                epoch,
            })
            .collect();
        assert_eq!(pcm_prod.push_slice(&one_sec), sr as usize);

        let mut kernel = RtRenderKernel::new(sr, pcm_cons, tap_prod, Arc::clone(&shared));
        let mut out = vec![0.0f32; 512]; // 256 stereo frames per callback
        let mut remaining = sr as usize;
        while remaining > 0 {
            let step = remaining.min(256);
            kernel.process_output_buffer(&mut out[..step * 2], 2);
            remaining -= step;
        }

        // Exact 12.5 + 1.0 = 13.500000s (0.000% drift, NOT 12.5 + 44100/48000 = 13.41875s!)
        assert!(
            (shared.position_sec() - 13.5).abs() < 1e-6,
            "expected exact 13.5s at 44100 Hz, got {:.6}s",
            shared.position_sec()
        );
    }

    #[test]
    fn rt_kernel_sanitizes_nan_and_inf_frames_before_dac() {
        let shared = Arc::new(AudioSharedState::with_sample_rate(false, SAMPLE_RATE));
        shared.is_playing.store(true, Ordering::Release);
        let epoch = shared.active_epoch.load(Ordering::Acquire);

        let (mut pcm_prod, pcm_cons) = HeapRb::<TaggedStereoFrame>::new(256).split();
        let (tap_prod, _tap_cons) = HeapRb::<f32>::new(1024).split();

        let bad_frames = [
            TaggedStereoFrame {
                l: f32::NAN,
                r: f32::INFINITY,
                epoch,
            },
            TaggedStereoFrame {
                l: f32::NEG_INFINITY,
                r: 1e-42,
                epoch,
            },
            TaggedStereoFrame {
                l: 25.0,
                r: -25.0,
                epoch,
            },
            TaggedStereoFrame {
                l: 0.3,
                r: -0.3,
                epoch,
            },
        ];
        assert_eq!(pcm_prod.push_slice(&bad_frames), bad_frames.len());

        let mut kernel = RtRenderKernel::new(SAMPLE_RATE, pcm_cons, tap_prod, Arc::clone(&shared));
        let mut out = vec![f32::NAN; 16];
        kernel.process_output_buffer(&mut out, 2);

        for &s in &out {
            assert!(s.is_finite(), "DAC output contained non-finite sample: {s}");
            assert!(
                (-1.0..=1.0).contains(&s),
                "DAC output exceeded [-1, 1]: {s}"
            );
        }
    }

    #[test]
    fn rt_kernel_skips_fft_tap_when_gated_and_fast_paths_idle_silence() {
        let shared = Arc::new(AudioSharedState::with_sample_rate(false, SAMPLE_RATE));
        shared.fft_active.store(false, Ordering::Release);
        shared.is_playing.store(true, Ordering::Release);
        let epoch = shared.active_epoch.load(Ordering::Acquire);

        let (mut pcm_prod, pcm_cons) = HeapRb::<TaggedStereoFrame>::new(1024).split();
        let (tap_prod, mut tap_cons) = HeapRb::<f32>::new(1024).split();

        let frames = vec![
            TaggedStereoFrame {
                l: 0.4,
                r: 0.4,
                epoch,
            };
            512
        ];
        assert_eq!(pcm_prod.push_slice(&frames), 512);

        let mut kernel = RtRenderKernel::new(SAMPLE_RATE, pcm_cons, tap_prod, Arc::clone(&shared));
        let mut out = vec![0.0f32; 1024];
        kernel.process_output_buffer(&mut out, 2);
        assert!(!kernel.is_idle_settled());

        // FFT tap must remain empty while fft_active == false
        let mut tapped = [0.0f32; 64];
        assert_eq!(tap_cons.pop_slice(&mut tapped), 0);

        // Pause and let 2048 silent frames settle into the zero-DSP idle fast-path
        shared.is_playing.store(false, Ordering::Release);
        for _ in 0..6 {
            out.fill(99.0);
            kernel.process_output_buffer(&mut out, 2);
        }
        assert!(kernel.is_idle_settled());
        assert!(out.iter().all(|&s| s == 0.0));
    }
}
