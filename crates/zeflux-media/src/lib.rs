//! `zeflux-media` — Ultra-low-RAM Real-Time Native Rust Audio, Video, DSP & FFT Engine.
//!
//! Built for macOS arm64 (Apple Silicon):
//! - Lock-free `cpal` 48 kHz stereo `f32` audio output thread (`ringbuf` SPSC — zero heap
//!   allocations and zero mutexes in the audio callback)
//! - Silent-test safe via `ZEFLUX_MUTE=1` & `set_speaker_mute(bool)` while keeping live FFT metrics active
//! - Pro 10-Band Parametric Biquad EQ (`f64` Direct Form II Transposed), click-free Pre-Amp (`-12..+12 dB`),
//!   click-free 1-click Bypass, M/S Spatial Width, LUFS Normalizer & `-0.5 dBFS` Anti-Clipping Limiter
//! - Procedural Ambient Soundscape Synthesizer (*Vinyl Crackle*, *Warm Rain*, *Brown Noise*) + Sleep Timer cosine fade
//! - Real-time 2048-pt Hann `rustfft` + 64 Bark bands + Spectral-Flux Beat Onset detector (`<8ms` latency)
//! - Pure-Rust `symphonia` local audio fast-path + managed `ffmpeg` YouTube stream & VideoToolbox Cinema Video
//!   with strictly bounded triple-buffered `Arc<VideoFrame>`, 16x9 Ambient Cinema Aura EMA, and 5s grace-window hard teardown

pub mod ambient;
pub mod audio;
pub mod dsp;
pub mod fft;
pub mod mic;
pub mod player;
pub mod video;
pub mod waveform;

use crate::ambient::AmbientSynth;
use crate::audio::{AudioOutputEngine, FFT_TAP_CAPACITY_SAMPLES};
use crate::dsp::{AtomicDspState, RtDspGraph, SAMPLE_RATE};
use crate::fft::{FftAnalyzer, FftWorker};
use crate::mic::MicInputTap;
use crate::player::{is_video_file_extension, AudioDecoderController, AudioSource};
use crate::video::VideoController;
use crate::waveform::{compute_waveform_for_file_cancellable, DEFAULT_WAVEFORM_BARS};
use parking_lot::{Mutex, RwLock};
use ringbuf::traits::Split;
use ringbuf::HeapRb;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tracing::debug;

pub use crate::player::{PlaybackState, PlayerSnapshot};
pub use crate::video::{select_smooth_video_fps, VideoFrame};
pub use crate::waveform::{is_ffmpeg_available, resolve_ffmpeg_bin, resolve_ffprobe_bin};
pub use zeflux_core::{AmbientSettings, AudioMetrics, DspSettings, EqPreset, PlaybackMode};

/// Measured real-time performance telemetry for `zeflux-media` DSP, FFT & Ambient synthesis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DspFftBenchmark {
    /// Microseconds to process one 512-frame stereo block through Pre-Amp + 10-Band Biquad EQ + Limiter.
    pub eq_512_block_us: f64,
    /// Real-time deadline for 512 frames @ 48 kHz (`10,666.67 µs`).
    pub eq_512_block_budget_us: f64,
    /// Headroom multiplier (`budget / measured`).
    pub eq_realtime_headroom_x: f64,
    /// Microseconds to run one 2048-pt Hann `rustfft` + 64 Bark + Spectral-Flux analysis pass.
    pub fft_2048_pass_us: f64,
    /// Microseconds to synthesize one 512-frame stereo block of all 3 procedural ambient layers.
    pub ambient_512_block_us: f64,
    /// Number of timed iterations averaged.
    pub iterations: usize,
}

/// Repeat `pass` until the CPU has left its idle clock. A timed loop lasts only a few milliseconds
/// and would otherwise mostly measure how fast the clock ramps up.
fn warm_up(mut pass: impl FnMut()) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(60) {
        pass();
    }
}

/// Run a deterministic micro-benchmark of the real-time 10-band Biquad EQ block (`512` stereo frames),
/// 2048-pt Hann `rustfft` analysis pass, and 3-layer procedural ambient synthesizer.
///
/// Designed for `zeflux --bench` release reporting (`ZEFLUX_MUTE=1`, zero audio hardware touched).
pub fn benchmark_dsp_and_fft() -> DspFftBenchmark {
    const BLOCK_FRAMES: usize = 512;
    const ITERATIONS: usize = 2_000;
    const AMBIENT_ITERATIONS: usize = 1_000;

    // 1. Prepare realistic stereo audio test block (harmonics across sub-bass, vocal & treble)
    let mut stereo_in = [[0.0f32; 2]; BLOCK_FRAMES];
    for (n, slot) in stereo_in.iter_mut().enumerate() {
        let t = n as f32 / SAMPLE_RATE as f32;
        let l = 0.35 * (TAU * 62.0 * t).sin()
            + 0.25 * (TAU * 440.0 * t).sin()
            + 0.20 * (TAU * 2200.0 * t).sin()
            + 0.12 * (TAU * 9000.0 * t).sin();
        let r = 0.35 * (TAU * 62.0 * t + 0.2).sin()
            + 0.25 * (TAU * 660.0 * t).sin()
            + 0.20 * (TAU * 2200.0 * t + 0.5).sin()
            + 0.12 * (TAU * 9000.0 * t).sin();
        *slot = [l, r];
    }

    let state = AtomicDspState::new();
    let mut settings = DspSettings::default();
    settings.apply_preset(EqPreset::Cinema);
    settings.preamp_db = 2.0;
    settings.lufs_normalize = true;
    settings.spatial_width = 1.15;
    state.apply_dsp_settings(&settings);

    let mut graph = RtDspGraph::new(SAMPLE_RATE as f64);
    graph.sync_from_atomics(&state);

    // The same block path the audio callback runs
    let mut dsp_pass = || {
        let mut block = stereo_in;
        graph.process_track_block(black_box(&mut block));
        black_box(&block);
    };
    warm_up(&mut dsp_pass);
    let t0 = Instant::now();
    for _ in 0..ITERATIONS {
        dsp_pass();
    }
    let eq_512_block_us = t0.elapsed().as_secs_f64() * 1_000_000.0 / ITERATIONS as f64;
    let eq_512_block_budget_us = (BLOCK_FRAMES as f64 / SAMPLE_RATE as f64) * 1_000_000.0;
    let eq_realtime_headroom_x = eq_512_block_budget_us / eq_512_block_us.max(1e-6);

    // 2. Benchmark 2048-pt Hann rustfft + 64 Bark + Spectral-Flux analysis pass
    let mut analyzer = FftAnalyzer::new(SAMPLE_RATE as f32);
    let mono_window: Vec<f32> = (0..2048)
        .map(|n| {
            let t = n as f32 / SAMPLE_RATE as f32;
            0.4 * (TAU * 80.0 * t).sin()
                + 0.3 * (TAU * 1500.0 * t).sin()
                + 0.2 * (TAU * 7500.0 * t).sin()
        })
        .collect();
    analyzer.push_samples(&mono_window);

    let mut fft_pass = || {
        black_box(analyzer.analyze_window_now());
    };
    warm_up(&mut fft_pass);
    let t1 = Instant::now();
    for _ in 0..ITERATIONS {
        fft_pass();
    }
    let fft_2048_pass_us = t1.elapsed().as_secs_f64() * 1_000_000.0 / ITERATIONS as f64;

    // 3. Benchmark 512-sample stereo 3-layer procedural ambient synthesis
    let mut ambient = AmbientSynth::new(SAMPLE_RATE as f32);
    let mut ambient_pass = || {
        let mut block = [[0.0f32; 2]; BLOCK_FRAMES];
        ambient.mix_into(black_box(&mut block), (0.5, 0.5, 0.5));
        black_box(&block);
    };
    warm_up(&mut ambient_pass);
    let t2 = Instant::now();
    for _ in 0..AMBIENT_ITERATIONS {
        ambient_pass();
    }
    let ambient_512_block_us = t2.elapsed().as_secs_f64() * 1_000_000.0 / AMBIENT_ITERATIONS as f64;

    DspFftBenchmark {
        eq_512_block_us,
        eq_512_block_budget_us,
        eq_realtime_headroom_x,
        fft_2048_pass_us,
        ambient_512_block_us,
        iterations: ITERATIONS,
    }
}

#[inline]
const fn mode_to_u8(mode: PlaybackMode) -> u8 {
    match mode {
        PlaybackMode::AudioStudio => 0,
        PlaybackMode::CinemaVideo => 1,
    }
}

#[inline]
const fn mode_from_u8(v: u8) -> PlaybackMode {
    match v {
        1 => PlaybackMode::CinemaVideo,
        _ => PlaybackMode::AudioStudio,
    }
}

/// UI-configured DSP & Ambient settings (never mutated by audio/video/FFT background threads).
struct DspAmbientMeta {
    dsp: DspSettings,
    ambient: AmbientSettings,
}

/// Thread-safe unified facade for Zeflux's Audio, Video, DSP, Ambient, Mic & FFT subsystems.
pub struct MediaEngine {
    audio: AudioOutputEngine,
    decoder: AudioDecoderController,
    video: VideoController,
    fft: FftWorker,
    mic: MicInputTap,
    mode: AtomicU8,
    has_video: AtomicBool,
    /// Optional pending source video FPS hint (`0` bits = `None`), set via `set_video_fps_hint`
    /// and atomically consumed by the next `play_media*` call to eliminate 24->30fps pulldown judder.
    pending_video_fps_hint_bits: AtomicU32,
    meta: RwLock<DspAmbientMeta>,
    waveform_peaks: Arc<RwLock<Vec<f32>>>,
    waveform_non_empty: Arc<AtomicBool>,
    waveform_cancel: RwLock<Arc<AtomicBool>>,
    waveform_scan_gate: Arc<Mutex<()>>,
}

/// Compile-time guarantee that `MediaEngine` is genuinely `Send + Sync` (safe across Tokio & GPUI threads).
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<MediaEngine>();
};

impl MediaEngine {
    /// Initialize the complete native Rust audio/video/DSP/FFT engine.
    ///
    /// Respects `ZEFLUX_MUTE=1` automatically at startup for 100% silent automated verification.
    pub fn new() -> Arc<Self> {
        let (audio, pcm_prod, playback_tap_cons) = AudioOutputEngine::start();
        let device_sr = audio.device_sample_rate;
        let shared_audio = Arc::clone(audio.shared());

        let mic_rb = HeapRb::<f32>::new(FFT_TAP_CAPACITY_SAMPLES);
        let (mic_prod, mic_cons) = mic_rb.split();
        let mic_active = Arc::new(AtomicBool::new(false));

        let fft = FftWorker::spawn(
            device_sr as f32,
            playback_tap_cons,
            mic_cons,
            Arc::clone(&shared_audio.is_playing),
            Arc::clone(&mic_active),
            Arc::clone(&shared_audio.fft_reset_epoch),
            Arc::clone(&shared_audio.fft_active),
        );

        let decoder = AudioDecoderController::spawn(pcm_prod, Arc::clone(&shared_audio));
        let video = VideoController::spawn(Arc::clone(&shared_audio));
        let mic = MicInputTap::new(mic_prod, mic_active, device_sr);

        Arc::new(Self {
            audio,
            decoder,
            video,
            fft,
            mic,
            mode: AtomicU8::new(mode_to_u8(PlaybackMode::AudioStudio)),
            has_video: AtomicBool::new(false),
            pending_video_fps_hint_bits: AtomicU32::new(0),
            meta: RwLock::new(DspAmbientMeta {
                dsp: DspSettings::default(),
                ambient: AmbientSettings::default(),
            }),
            waveform_peaks: Arc::new(RwLock::new(Vec::new())),
            waveform_non_empty: Arc::new(AtomicBool::new(false)),
            waveform_cancel: RwLock::new(Arc::new(AtomicBool::new(false))),
            waveform_scan_gate: Arc::new(Mutex::new(())),
        })
    }

    /// Immediately tear down active audio & video streams, flush ringbuffers, reset FFT history,
    /// and drop all buffered video frames & waveform peaks so ZERO stale audio or video frames
    /// ever linger while switching tracks or resolving a new YouTube URL.
    pub fn prepare_switch(&self) {
        self.cancel_waveform_task();
        self.clear_waveform_peaks();
        self.decoder.prepare_switch();
        self.video.prepare_switch();
        self.has_video.store(false, Ordering::Release);
    }

    /// Provide the native source video frame rate (e.g. `video_stream.fps`) immediately before
    /// `play_media*` so remote streams preserve exact native cadence (`24`/`25`/`30` fps, `60->30`, `50->25`)
    /// without 3:2 pulldown judder. Automatically consumed on the next `play_media*` call.
    pub fn set_video_fps_hint(&self, fps: Option<f32>) {
        let bits = fps
            .filter(|f| f.is_finite() && *f > 0.0)
            .map(f32::to_bits)
            .unwrap_or(0);
        self.pending_video_fps_hint_bits
            .store(bits, Ordering::Release);
    }

    fn take_pending_video_fps_hint(&self) -> Option<f32> {
        let bits = self.pending_video_fps_hint_bits.swap(0, Ordering::AcqRel);
        if bits == 0 {
            None
        } else {
            Some(f32::from_bits(bits)).filter(|f| f.is_finite() && *f > 0.0)
        }
    }

    /// Play a remote YouTube/HTTP audio stream with an optional adaptive video URL.
    pub fn play_media(
        &self,
        audio_url: impl Into<String>,
        video_url: Option<String>,
        mode: PlaybackMode,
    ) {
        self.play_media_with_duration(audio_url, video_url, None, mode);
    }

    /// Play a remote stream with an optional pre-known duration (seconds) from YouTube metadata.
    pub fn play_media_with_duration(
        &self,
        audio_url: impl Into<String>,
        video_url: Option<String>,
        duration_sec: Option<f64>,
        mode: PlaybackMode,
    ) {
        self.play_media_from(audio_url, video_url, duration_sec, 0.0, mode);
    }

    /// Play a remote stream with pre-known duration and explicit native video FPS hint.
    pub fn play_media_with_duration_and_fps(
        &self,
        audio_url: impl Into<String>,
        video_url: Option<String>,
        duration_sec: Option<f64>,
        mode: PlaybackMode,
        video_fps_hint: Option<f32>,
    ) {
        self.play_media_from_with_fps(audio_url, video_url, duration_sec, 0.0, mode, video_fps_hint);
    }

    /// Play a remote stream starting directly at `start_sec` (ideal for seamless live quality switches).
    pub fn play_media_from(
        &self,
        audio_url: impl Into<String>,
        video_url: Option<String>,
        duration_sec: Option<f64>,
        start_sec: f64,
        mode: PlaybackMode,
    ) {
        let fps_hint = self.take_pending_video_fps_hint();
        self.play_media_from_with_fps(audio_url, video_url, duration_sec, start_sec, mode, fps_hint);
    }

    /// Play a remote stream starting directly at `start_sec` with an explicit native video FPS hint.
    pub fn play_media_from_with_fps(
        &self,
        audio_url: impl Into<String>,
        video_url: Option<String>,
        duration_sec: Option<f64>,
        start_sec: f64,
        mode: PlaybackMode,
        video_fps_hint: Option<f32>,
    ) {
        let pending_fps = self.take_pending_video_fps_hint();
        let fps_hint = video_fps_hint.or(pending_fps);
        self.prepare_switch();

        let audio_url = audio_url.into();
        let has_video = video_url.is_some();
        let effective_mode = if has_video {
            mode
        } else {
            PlaybackMode::AudioStudio
        };
        let speed = self.audio.shared().playback_speed();
        let start = start_sec.max(0.0);

        self.mode
            .store(mode_to_u8(effective_mode), Ordering::Release);
        self.has_video.store(has_video, Ordering::Release);

        self.decoder
            .load_and_play(AudioSource::RemoteUrl(audio_url), start, duration_sec);
        self.video
            .set_source(video_url, effective_mode, start, speed, fps_hint);
    }

    /// Play a local audio or video file (`.flac`, `.wav`, `.mp3`, `.ogg`, `.m4a`, `.mp4`, `.mkv`, `.mov`).
    ///
    /// Audio-only files open in `PlaybackMode::AudioStudio`; local video files open in `PlaybackMode::CinemaVideo`.
    /// Also kicks off an asynchronous 140-bar waveform peak scan for the Tactile Waveform Scrubber.
    pub fn play_local_file(&self, path: impl AsRef<Path>) {
        let path_ref = path.as_ref();
        let mode = if is_video_file_extension(path_ref) {
            PlaybackMode::CinemaVideo
        } else {
            PlaybackMode::AudioStudio
        };
        self.play_local_file_with_mode(path_ref, mode);
    }

    /// Play a local media file with an explicit initial `PlaybackMode`.
    pub fn play_local_file_with_mode(&self, path: impl AsRef<Path>, mode: PlaybackMode) {
        self.prepare_switch();

        let path_buf = path.as_ref().to_path_buf();
        let has_video = is_video_file_extension(&path_buf);
        let effective_mode = if has_video {
            mode
        } else {
            PlaybackMode::AudioStudio
        };

        self.mode
            .store(mode_to_u8(effective_mode), Ordering::Release);
        self.has_video.store(has_video, Ordering::Release);

        self.decoder
            .load_and_play(AudioSource::LocalFile(path_buf.clone()), 0.0, None);

        let speed = self.audio.shared().playback_speed();
        let video_src = if has_video {
            path_buf.to_str().map(|s| s.to_string())
        } else {
            None
        };
        self.pending_video_fps_hint_bits.store(0, Ordering::Release);
        self.video.set_source(video_src, effective_mode, 0.0, speed, None);
        self.spawn_local_waveform_scan(path_buf);
    }

    /// Resume playback.
    pub fn play(&self) {
        self.decoder.set_playing(true);
        self.video.notify_playback_state_changed();
    }

    /// Pause playback (video stays parked cleanly on current frame; FFT transitions to gentle idle breathing).
    pub fn pause(&self) {
        self.decoder.set_playing(false);
        self.video.notify_playback_state_changed();
    }

    /// Toggle play/pause and return the resulting `is_playing` state.
    pub fn toggle_play(&self) -> bool {
        let currently_playing = self.audio.shared().is_playing.load(Ordering::Acquire);
        let next = !currently_playing;
        self.decoder.set_playing(next);
        self.video.notify_playback_state_changed();
        next
    }

    /// Stop playback completely and release all video frame buffers immediately.
    pub fn stop(&self) {
        self.cancel_waveform_task();
        self.decoder.stop();
        self.video.stop_and_clear();
        self.has_video.store(false, Ordering::Release);
    }

    /// Gracefully shut down the entire media engine on application quit (idempotent).
    ///
    /// Synchronously stops live microphone capture, cancels any background waveform scan,
    /// kills & reaps all active audio/video `ffmpeg` subprocesses, joins background worker
    /// threads, clears triple-buffered video frame RAM, and closes the `cpal` audio stream
    /// — guaranteeing zero orphan `ffmpeg` processes even if an `Arc<MediaEngine>` is still held.
    pub fn shutdown(&self) {
        self.mic.stop();
        self.cancel_waveform_task();
        self.clear_waveform_peaks();
        self.decoder.shutdown();
        self.video.shutdown();
        self.fft.shutdown();
        self.audio.shutdown();
        self.has_video.store(false, Ordering::Release);
    }

    /// Seek sample-accurately to `sec` seconds (both audio & active Cinema Video stay locked).
    pub fn seek(&self, sec: f64) {
        let target = sec.max(0.0);
        self.decoder.seek(target);
        self.video.seek(target);
    }

    /// Seamless Video <-> Audio Morph (`M`).
    ///
    /// - Switching `CinemaVideo -> AudioStudio`: audio plays continuously with ZERO glitch while
    ///   the video decoder enters a 5s warm grace window and then hard-kills `ffmpeg` & drops frame buffers.
    /// - Switching `AudioStudio -> CinemaVideo`: spawns/resumes VideoToolbox synced to exact audio clock.
    pub fn set_mode(&self, mode: PlaybackMode) {
        let current_sec = self.audio.shared().position_sec();
        let has_video = self.has_video.load(Ordering::Acquire);
        let effective_mode = if has_video {
            mode
        } else {
            PlaybackMode::AudioStudio
        };
        self.mode
            .store(mode_to_u8(effective_mode), Ordering::Release);
        if has_video {
            self.video.set_mode(effective_mode, current_sec);
        }
    }

    /// Set pitch-preserving playback speed (`0.5..=2.0`, default `1.0`).
    ///
    /// When a track/video is active, seamlessly re-anchors audio (`ffmpeg -af atempo=<speed>`)
    /// and video (`setpts=PTS/<speed>,fps=...,scale=...`) from the exact current `position_sec`,
    /// preserving `is_playing`, `mode`, active URLs, and wall-clock sync for Lyrics & CC Subtitles.
    pub fn set_playback_speed(&self, speed: f32) {
        let clamped = if speed.is_finite() {
            speed.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let shared = self.audio.shared();
        if (shared.playback_speed() - clamped).abs() < 0.001 {
            return;
        }
        // Snapshot exact media clock BEFORE changing the multiplier!
        let cur_pos = shared.position_sec();
        self.decoder.set_speed_and_reanchor(clamped, cur_pos);
        self.video.set_speed(clamped, cur_pos);
    }

    /// Current playback speed multiplier (`0.5..=2.0`).
    pub fn playback_speed(&self) -> f32 {
        self.audio.shared().playback_speed()
    }

    /// Returns `true` when the active track has reached natural end-of-stream (useful for Loop mode).
    pub fn is_finished(&self) -> bool {
        self.decoder.is_finished()
    }

    /// Set master output volume (`0.0..=1.5`, smoothly ramped per sample with zero zipper noise).
    pub fn set_volume(&self, volume: f32) {
        self.audio.shared().dsp.set_volume(volume);
    }

    /// Apply full Pro 10-Band EQ + Pre-Amp + Bypass + LUFS + Spatial Width settings lock-free.
    pub fn set_dsp(&self, settings: DspSettings) {
        self.audio.shared().dsp.apply_dsp_settings(&settings);
        self.meta.write().dsp = settings;
    }

    /// Native hardware DAC sample rate in Hz (e.g. `44100` or `48000`).
    pub fn sample_rate(&self) -> u32 {
        self.audio.device_sample_rate
    }

    /// Apply procedural Ambient Soundscape levels (Vinyl Crackle / Warm Rain / Brown Noise)
    /// and optional sleep timer minutes lock-free.
    pub fn set_ambient(&self, settings: AmbientSettings) {
        let shared = self.audio.shared();
        shared.dsp.apply_ambient_settings(&settings);
        let sleep_changed = {
            let mut m = self.meta.write();
            let changed = settings.sleep_timer_mins != m.ambient.sleep_timer_mins;
            m.ambient = settings;
            changed
        };
        if sleep_changed {
            shared
                .dsp
                .set_sleep_timer_mins(settings.sleep_timer_mins, shared.sample_rate());
        }
    }

    /// Configure or clear the cosine fade-out sleep timer in minutes (`None` or `Some(0)` cancels).
    pub fn set_sleep_timer(&self, mins: Option<u32>) {
        let normalized = mins.filter(|&m| m > 0);
        let shared = self.audio.shared();
        shared
            .dsp
            .set_sleep_timer_mins(normalized, shared.sample_rate());
        self.meta.write().ambient.sleep_timer_mins = normalized;
    }

    /// Toggle live microphone FFT input tap (never routed to speakers). Returns new active state.
    pub fn toggle_mic(&self) -> bool {
        self.mic.toggle()
    }

    /// Gate real-time FFT computation and RT PCM tap copies (`false` parks `zeflux-fft-worker`
    /// on a `Condvar` at true `0.0%` CPU — ideal when off-Stage or window unfocused/occluded).
    /// Defaults to `true` on startup so standalone/test callers receive live metrics immediately.
    pub fn set_fft_active(&self, active: bool) {
        self.fft.set_active(active);
    }

    /// Returns whether real-time FFT analysis is currently active.
    pub fn is_fft_active(&self) -> bool {
        self.fft.is_active()
    }

    /// Notify whether a video surface (Stage CinemaVideo or PiP window) is currently visible.
    ///
    /// When `false` (user navigated off-Stage to Watch/Listen/Library without PiP or hid window),
    /// pauses video frame reads immediately (`0%` video CPU) and tears down the video `ffmpeg`
    /// subprocess after a 2s grace window (~200–240 MiB RSS + ~29% CPU reclaimed) while audio
    /// continues uninterrupted and `snapshot().mode` remains `CinemaVideo`. When `true`, resumes
    /// seamlessly synced to the live audio clock.
    pub fn set_video_surface_visible(&self, visible: bool) {
        let current_sec = self.audio.shared().position_sec();
        self.video.set_surface_visible(visible, current_sec);
    }

    /// Returns whether the video display surface is currently marked visible.
    pub fn is_video_surface_visible(&self) -> bool {
        self.video.is_surface_visible()
    }

    /// Mute/unmute final speaker output while keeping DSP + live FFT analysis 100% active.
    pub fn set_speaker_mute(&self, muted: bool) {
        self.audio.set_speaker_mute(muted);
    }

    pub fn is_speaker_muted(&self) -> bool {
        self.audio.is_speaker_muted()
    }

    /// Capture an immutable, consistent snapshot of transport, timing, DSP, ambient & video state.
    ///
    /// Optimized for 120Hz UI polling: decoder state/duration, playback mode, video flags, transport clock,
    /// volume, mute, mic, and sleep timer are all read via lock-free atomics (zero contention with
    /// audio/video/FFT worker threads). Only UI-owned `DspSettings` & `AmbientSettings` use a read lock.
    pub fn snapshot(&self) -> PlayerSnapshot {
        let shared = self.audio.shared();
        // If sleep timer expired on RT thread, mirror Pause into decoder status cleanly
        if shared.dsp.take_sleep_expired() {
            self.decoder.set_playing(false);
            self.video.notify_playback_state_changed();
            self.meta.write().ambient.sleep_timer_mins = None;
        }

        let (state, duration_sec, error) = self.decoder.status();
        let (dsp, ambient) = {
            let meta = self.meta.read();
            (meta.dsp.clone(), meta.ambient)
        };
        PlayerSnapshot {
            state,
            is_playing: shared.is_playing.load(Ordering::Relaxed),
            mode: mode_from_u8(self.mode.load(Ordering::Acquire)),
            position_sec: shared.position_sec(),
            duration_sec,
            playback_speed: shared.playback_speed(),
            volume: shared.dsp.volume(),
            speaker_muted: self.audio.is_speaker_muted(),
            mic_active: self.mic.is_active(),
            has_video: self.has_video.load(Ordering::Acquire),
            video_active: self.video.is_video_active(),
            sleep_timer_remaining_sec: shared.dsp.sleep_remaining_sec(shared.sample_rate()),
            dsp,
            ambient,
            error,
        }
    }

    /// Latest real-time `AudioMetrics` (`64` Bark bands, 6 macro envelopes, `beat_pulse`, `rms`, `centroid`).
    pub fn latest_metrics(&self) -> AudioMetrics {
        self.fft.latest_metrics()
    }

    /// Latest triple-buffered hardware-decoded BGRA `VideoFrame` (if in `CinemaVideo` mode).
    pub fn latest_video_frame(&self) -> Option<Arc<VideoFrame>> {
        self.video.latest_frame()
    }

    /// Latest 16x9 perimeter EMA-smoothed `[r, g, b]` (`0.0..=1.0`) for the Ambient Cinema Aura.
    pub fn ambient_aura_rgb(&self) -> [f32; 3] {
        self.video.ambient_aura_rgb()
    }

    /// Latest computed 140-bar normalized waveform peak envelope (empty while analyzing or for remote streams).
    /// Lock-free fast-path returns an empty `Vec` without touching the `RwLock` when no peaks are loaded.
    pub fn waveform_peaks(&self) -> Vec<f32> {
        if !self.waveform_non_empty.load(Ordering::Acquire) {
            return Vec::new();
        }
        self.waveform_peaks.read().clone()
    }

    /// Supply pre-cached waveform peaks (e.g. loaded from `ZefluxStore::get_waveform_peaks`).
    pub fn set_waveform_peaks(&self, peaks: Vec<f32>) {
        let non_empty = !peaks.is_empty();
        let mut guard = self.waveform_peaks.write();
        *guard = peaks;
        self.waveform_non_empty.store(non_empty, Ordering::Release);
    }

    fn clear_waveform_peaks(&self) {
        if self.waveform_non_empty.load(Ordering::Acquire) {
            let mut guard = self.waveform_peaks.write();
            guard.clear();
            self.waveform_non_empty.store(false, Ordering::Release);
        }
    }

    fn cancel_waveform_task(&self) {
        self.waveform_cancel.read().store(true, Ordering::Release);
    }

    fn spawn_local_waveform_scan(&self, path: PathBuf) {
        self.cancel_waveform_task();
        let cancel = Arc::new(AtomicBool::new(false));
        *self.waveform_cancel.write() = Arc::clone(&cancel);
        self.clear_waveform_peaks();

        let dest = Arc::clone(&self.waveform_peaks);
        let non_empty_flag = Arc::clone(&self.waveform_non_empty);
        let gate = Arc::clone(&self.waveform_scan_gate);
        let _ = thread::Builder::new()
            .name("zeflux-waveform-scan".into())
            .spawn(move || {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                // Serialize background scans so rapid track skips never stack concurrent ffmpeg/symphonia scans
                let _guard = gate.lock();
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                match compute_waveform_for_file_cancellable(&path, DEFAULT_WAVEFORM_BARS, &cancel) {
                    Ok(peaks) if !cancel.load(Ordering::Acquire) && !peaks.is_empty() => {
                        let mut guard = dest.write();
                        *guard = peaks;
                        non_empty_flag.store(true, Ordering::Release);
                    }
                    Ok(_) => {}
                    Err(err) => {
                        debug!(path = %path.display(), error = %err, "background waveform scan skipped");
                    }
                }
            });
    }
}

impl Drop for MediaEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::waveform::resolve_ffmpeg_bin;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    #[test]
    fn sample_rate_alignment_at_44100_matches_eq_fft_and_ffmpeg_args() {
        // 1. FFmpeg audio decoder args must use exact device sample rate (no hardcoded 48000!)
        for sr in [44_100u32, 48_000, 96_000] {
            let args =
                crate::player::build_audio_ffmpeg_args("https://example.com/a.webm", 12.5, sr, 1.0);
            let ar_idx = args.iter().position(|a| a == "-ar").expect("missing -ar flag");
            assert_eq!(args[ar_idx + 1], sr.to_string());
            assert!(
                !args.iter().any(|a| a == "-af"),
                "1.0x speed should omit atempo filter"
            );
        }

        // 2. TenBandEq at 44100 Hz preserves exact center frequency gain
        let mut eq = crate::dsp::TenBandEq::new(44_100.0);
        let mut gains = [0.0f32; 10];
        gains[5] = 6.0; // 1 kHz
        eq.set_gains(gains);
        assert!((eq.magnitude_db_at(1000.0) - 6.0).abs() < 0.15);

        // 3. FftAnalyzer at 44100 Hz detects exact 1000 Hz sine peak
        let mut fft = FftAnalyzer::new(44_100.0);
        let sine: Vec<f32> = (0..4096)
            .map(|n| (TAU * 1000.0 * n as f32 / 44_100.0).sin() * 0.8)
            .collect();
        assert!(fft.push_samples(&sine));
        assert!(
            (fft.peak_frequency_hz() - 1000.0).abs() < 25.0,
            "expected ~1000 Hz at 44100 Hz, got {} Hz",
            fft.peak_frequency_hz()
        );
    }

    #[test]
    fn playback_speed_clamping_clock_scaling_and_ffmpeg_filters() {
        // 1. AudioSharedState speed clamping & exact media-clock scaling
        let shared = crate::audio::AudioSharedState::with_sample_rate(true, 48_000);
        assert_eq!(shared.playback_speed(), 1.0);
        assert_eq!(shared.set_playback_speed(0.1), 0.5);
        assert_eq!(shared.set_playback_speed(5.0), 2.0);
        assert_eq!(shared.set_playback_speed(1.5), 1.5);

        let _ = shared.advance_playback_epoch(10.0);
        shared.played_frames.store(48_000, Ordering::Relaxed); // 1.0s wall audio @ 1.5x = 1.5s media
        assert!(
            (shared.position_sec() - 11.5).abs() < 1e-6,
            "expected 11.5s at 1.5x, got {:.6}s",
            shared.position_sec()
        );

        shared.set_playback_speed(0.5);
        let _ = shared.advance_playback_epoch(20.0);
        shared.played_frames.store(48_000, Ordering::Relaxed); // 1.0s wall audio @ 0.5x = 0.5s media
        assert!(
            (shared.position_sec() - 20.5).abs() < 1e-6,
            "expected 20.5s at 0.5x, got {:.6}s",
            shared.position_sec()
        );

        // 2. Audio ffmpeg `-af atempo=<speed>` args
        for speed in [0.5_f32, 0.75, 1.25, 1.5, 2.0] {
            let args = crate::player::build_audio_ffmpeg_args(
                "https://example.com/audio.webm",
                5.0,
                48_000,
                speed,
            );
            let af_idx = args.iter().position(|a| a == "-af").expect("missing -af flag");
            assert_eq!(args[af_idx + 1], format!("atempo={speed:.4}"));
        }

        // 3. Video ffmpeg `setpts=PTS/<speed>,fps=...,scale=...` filter graph
        let remote_meta = crate::video::ProbedVideoMeta {
            out_width: 1280,
            out_height: 720,
            fps: 30.0,
            exact_scale_filter: false,
            force_fps_filter: true,
            use_videotoolbox: true,
        };
        let vf_1x = crate::video::build_video_vf_filter(&remote_meta, 1.0);
        assert!(!vf_1x.contains("setpts="));
        assert!(vf_1x.starts_with("fps=30,scale=1280:720"));

        let vf_15x = crate::video::build_video_vf_filter(&remote_meta, 1.5);
        assert!(
            vf_15x.starts_with("setpts=PTS/1.5000,fps=30,scale=1280:720"),
            "unexpected 1.5x remote video filter: {vf_15x}"
        );

        let local_meta = crate::video::ProbedVideoMeta {
            out_width: 640,
            out_height: 360,
            fps: 24.0,
            exact_scale_filter: true,
            force_fps_filter: false,
            use_videotoolbox: true,
        };
        let vf_local_2x = crate::video::build_video_vf_filter(&local_meta, 2.0);
        assert_eq!(vf_local_2x, "setpts=PTS/2.0000,fps=24,scale=640:360");
    }

    #[test]
    fn media_engine_set_playback_speed_reanchors_cleanly_on_active_video() {
        let ffmpeg = resolve_ffmpeg_bin();
        if Command::new(&ffmpeg)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_err()
        {
            return;
        }

        let mp4_path = std::env::temp_dir().join(format!(
            "zeflux_speed_test_{}.mp4",
            std::process::id()
        ));
        let gen_status = Command::new(&ffmpeg)
            .args([
                "-y",
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=0x20a0ff:s=160x90:d=2.0:r=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=2.0",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                mp4_path.to_str().unwrap(),
            ])
            .status()
            .expect("failed to generate synthetic speed mp4");
        assert!(gen_status.success());

        let engine = MediaEngine::new();
        engine.set_speaker_mute(true);
        assert_eq!(engine.snapshot().playback_speed, 1.0);
        assert!(!engine.is_finished());

        engine.play_local_file(&mp4_path);

        // Wait for first frame at 1.0x
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && engine.latest_video_frame().is_none() {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(engine.latest_video_frame().is_some());

        // Switch to 1.75x mid-playback (and verify clamping on out-of-range input too)
        engine.set_playback_speed(3.5);
        assert_eq!(engine.playback_speed(), 2.0);
        assert_eq!(engine.snapshot().playback_speed, 2.0);
        assert!(engine.snapshot().is_playing);
        assert_eq!(engine.snapshot().mode, PlaybackMode::CinemaVideo);

        // Video frames must resume cleanly at 2.0x after re-anchor
        let deadline2 = Instant::now() + Duration::from_secs(4);
        let mut resumed_frames = false;
        while Instant::now() < deadline2 {
            if engine.latest_video_frame().is_some() {
                resumed_frames = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            resumed_frames,
            "CinemaVideo should resume emitting frames cleanly after set_playback_speed(2.0)"
        );

        engine.stop();
        let _ = std::fs::remove_file(&mp4_path);
    }

    #[test]
    fn http_ffmpeg_args_include_resilience_and_rw_timeout_only_for_remote_urls() {
        let http_audio = crate::player::build_audio_ffmpeg_args(
            "https://rr1.googlevideo.com/videoplayback?itag=251",
            0.0,
            48_000,
            1.0,
        );
        assert!(http_audio.windows(2).any(|w| w == ["-reconnect", "1"]));
        assert!(http_audio.windows(2).any(|w| w == ["-reconnect_streamed", "1"]));
        assert!(http_audio.windows(2).any(|w| w == ["-reconnect_delay_max", "5"]));
        assert!(http_audio.windows(2).any(|w| w == ["-rw_timeout", "15000000"]));

        let local_audio = crate::player::build_audio_ffmpeg_args(
            "/Users/demo/track.flac",
            0.0,
            48_000,
            1.0,
        );
        assert!(!local_audio.iter().any(|a| a == "-reconnect"));
        assert!(!local_audio.iter().any(|a| a == "-rw_timeout"));

        let local_audio_win = crate::player::build_audio_ffmpeg_args(
            r"C:\Users\demo\track.flac",
            0.0,
            48_000,
            1.0,
        );
        assert!(!local_audio_win.iter().any(|a| a == "-reconnect"));
        assert!(!local_audio_win.iter().any(|a| a == "-rw_timeout"));

        let remote_meta = crate::video::ProbedVideoMeta {
            out_width: 1280,
            out_height: 720,
            fps: 30.0,
            exact_scale_filter: false,
            force_fps_filter: true,
            use_videotoolbox: true,
        };
        let http_video = crate::video::build_video_ffmpeg_args(
            "https://rr1.googlevideo.com/videoplayback?itag=137",
            0.0,
            &remote_meta,
            1.0,
            true,
        );
        assert!(http_video.windows(2).any(|w| w == ["-reconnect", "1"]));
        assert!(http_video.windows(2).any(|w| w == ["-reconnect_streamed", "1"]));
        assert!(http_video.windows(2).any(|w| w == ["-reconnect_delay_max", "5"]));
        assert!(http_video.windows(2).any(|w| w == ["-rw_timeout", "15000000"]));
        assert_eq!(
            http_video.windows(2).any(|w| w == ["-hwaccel", "videotoolbox"]),
            cfg!(target_os = "macos"),
            "VideoToolbox hwaccel flag must ONLY be emitted on macOS"
        );

        let local_video = crate::video::build_video_ffmpeg_args(
            "/Users/demo/movie.mp4",
            0.0,
            &remote_meta,
            1.0,
            true,
        );
        assert!(!local_video.iter().any(|a| a == "-reconnect"));
        assert!(!local_video.iter().any(|a| a == "-rw_timeout"));
    }

    #[test]
    fn media_engine_shutdown_is_idempotent_and_releases_resources() {
        let engine = MediaEngine::new();
        engine.set_speaker_mute(true);
        engine.set_waveform_peaks(vec![0.4; 140]);

        engine.shutdown();
        // Calling shutdown a second time (and then dropping) must be a clean no-op
        engine.shutdown();

        assert!(engine.latest_video_frame().is_none());
        assert!(engine.waveform_peaks().is_empty());
        assert!(!engine.snapshot().is_playing);
        assert!(!engine.snapshot().video_active);
    }

    #[test]
    fn dsp_and_fft_benchmark_executes_cleanly_within_realtime_budget() {
        let bench = benchmark_dsp_and_fft();
        assert!(bench.eq_512_block_us > 0.0);
        assert!(bench.fft_2048_pass_us > 0.0);
        assert!(bench.ambient_512_block_us > 0.0);
        // Even in unoptimized debug builds, 512 frames @ 48kHz (10.67 ms budget) should run well inside realtime!
        assert!(
            bench.eq_realtime_headroom_x > 1.0,
            "DSP 512-block took {:.1} us vs {:.1} us budget",
            bench.eq_512_block_us,
            bench.eq_512_block_budget_us
        );
    }

    #[test]
    fn media_engine_silent_local_playback_produces_live_fft_and_waveform() {
        let wav_path = std::env::temp_dir().join(format!(
            "zeflux_engine_e2e_{}.wav",
            std::process::id()
        ));

        // Generate 1.5s 48kHz mono 440Hz WAV file
        let sr = 48_000u32;
        let frames = 72_000usize;
        let data_bytes = (frames * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&(sr * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let s = (TAU * 440.0 * i as f32 / sr as f32).sin() * 0.75;
            wav.extend_from_slice(&((s * 32_767.0) as i16).to_le_bytes());
        }
        std::fs::write(&wav_path, &wav).expect("failed to write test wav");

        let engine = MediaEngine::new();
        engine.set_speaker_mute(true); // 100% silent QA safety
        assert!(engine.is_speaker_muted());

        engine.play_local_file(&wav_path);

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_live_fft = false;
        let mut saw_waveform = false;
        while Instant::now() < deadline {
            let m = engine.latest_metrics();
            let snap = engine.snapshot();
            if snap.position_sec > 0.04 && m.rms > 0.15 && m.low_mid > 0.3 {
                saw_live_fft = true;
            }
            if engine.waveform_peaks().len() == DEFAULT_WAVEFORM_BARS {
                saw_waveform = true;
            }
            if saw_live_fft && saw_waveform {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }

        assert!(
            saw_live_fft,
            "expected live FFT metrics while speaker is muted (snap={:?}, metrics={:?})",
            engine.snapshot(),
            engine.latest_metrics()
        );
        assert!(saw_waveform, "expected 140-bar background waveform scan");

        // Exercise DSP, Ambient, Pause, Seek, Stop cleanly
        let mut dsp = DspSettings::default();
        dsp.apply_preset(EqPreset::Studio);
        dsp.preamp_db = 3.0;
        engine.set_dsp(dsp);
        engine.set_ambient(AmbientSettings {
            vinyl_level: 0.2,
            rain_level: 0.1,
            brown_noise_level: 0.0,
            sleep_timer_mins: Some(15),
        });
        assert!(engine.snapshot().sleep_timer_remaining_sec.is_some());

        engine.pause();
        assert!(!engine.snapshot().is_playing);
        engine.seek(0.5);
        engine.stop();
        assert_eq!(engine.snapshot().state, PlaybackState::Stopped);

        let _ = std::fs::remove_file(&wav_path);
    }

    #[test]
    fn videotoolbox_local_mp4_decodes_bgra_frame_and_computes_aura() {
        let ffmpeg = resolve_ffmpeg_bin();
        if Command::new(&ffmpeg)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_err()
        {
            return;
        }

        let mp4_path = std::env::temp_dir().join(format!(
            "zeflux_vt_test_{}.mp4",
            std::process::id()
        ));

        // Synthesize a tiny 1.0s 320x180 H.264 orange video + 440Hz tone MP4
        let gen_status = Command::new(&ffmpeg)
            .args([
                "-y",
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=0xff5010:s=320x180:d=1.0:r=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=1.0",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                mp4_path.to_str().unwrap(),
            ])
            .status()
            .expect("failed to generate synthetic mp4");
        assert!(gen_status.success(), "ffmpeg synthetic mp4 generation failed");

        let engine = MediaEngine::new();
        engine.set_speaker_mute(true);
        engine.play_local_file(&mp4_path);

        let deadline = Instant::now() + Duration::from_secs(4);
        let mut frame = None;
        while Instant::now() < deadline {
            if let Some(f) = engine.latest_video_frame() {
                frame = Some(f);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }

        let frame = frame.expect("expected hardware-decoded BGRA VideoFrame from ffmpeg");
        assert_eq!(frame.width, 320);
        assert_eq!(frame.height, 180);
        let bgra = frame.bgra_bytes();
        assert_eq!(bgra.len(), 320 * 180 * 4);
        // Verify non-black pixels & full opacity alpha == 255
        let center_idx = ((90 * 320) + 160) * 4;
        assert_eq!(bgra[center_idx + 3], 255, "video frame alpha must be 255");
        assert!(
            bgra[center_idx + 2] > 180,
            "expected bright orange R channel (>180), got {}",
            bgra[center_idx + 2]
        );

        // Verify generation advances across multiple rendered frames (not frozen on frame 0!)
        let first_gen = frame.generation;
        let advance_deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_advancing = false;
        while Instant::now() < advance_deadline {
            if let Some(next_f) = engine.latest_video_frame() {
                if next_f.generation >= first_gen + 3 {
                    saw_advancing = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            saw_advancing,
            "expected advancing VideoFrame generation beyond {first_gen}"
        );

        let aura = engine.ambient_aura_rgb();
        assert!(
            aura[0] > aura[2],
            "expected warm orange perimeter aura (R > B), got {aura:?}"
        );

        // Verify `prepare_switch()` immediately clears video frame, waveform & drains stale audio!
        engine.set_waveform_peaks(vec![0.5; 140]);
        engine.prepare_switch();
        assert!(
            engine.latest_video_frame().is_none(),
            "prepare_switch() must synchronously drop stale VideoFrame"
        );
        assert!(
            engine.waveform_peaks().is_empty(),
            "prepare_switch() must clear stale waveform peaks"
        );
        let snap = engine.snapshot();
        assert!(!snap.is_playing);
        assert_eq!(snap.position_sec, 0.0);

        engine.stop();
        let _ = std::fs::remove_file(&mp4_path);
    }

    #[test]
    fn vp9_webm_video_decodes_cleanly_without_videotoolbox_stall() {
        let ffmpeg = resolve_ffmpeg_bin();
        if Command::new(&ffmpeg)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_err()
        {
            return;
        }

        let webm_path = std::env::temp_dir().join(format!(
            "zeflux_vp9_test_{}.webm",
            std::process::id()
        ));

        // Synthesize a 1.0s 320x180 VP9 electric-blue video + Opus audio WebM (mirrors YouTube VP9/Opus)
        let gen_status = Command::new(&ffmpeg)
            .args([
                "-y",
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=0x1050ff:s=320x180:d=1.0:r=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=520:sample_rate=48000:duration=1.0",
                "-c:v",
                "libvpx-vp9",
                "-deadline",
                "realtime",
                "-cpu-used",
                "8",
                "-c:a",
                "libopus",
                webm_path.to_str().unwrap(),
            ])
            .status()
            .expect("failed to generate synthetic vp9 webm");
        assert!(gen_status.success(), "ffmpeg synthetic vp9 webm generation failed");

        let engine = MediaEngine::new();
        engine.set_speaker_mute(true);
        engine.play_local_file(&webm_path);

        let deadline = Instant::now() + Duration::from_secs(4);
        let mut got_gen = 0u64;
        let mut saw_blue_opaque = false;
        while Instant::now() < deadline {
            if let Some(f) = engine.latest_video_frame() {
                let bytes = f.bgra_bytes();
                let center = ((f.height as usize / 2) * f.width as usize + f.width as usize / 2) * 4;
                if bytes.len() > center + 3 && bytes[center] > 180 && bytes[center + 3] == 255 {
                    saw_blue_opaque = true;
                }
                got_gen = f.generation;
                if got_gen >= 3 && saw_blue_opaque {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(20));
        }

        assert!(
            saw_blue_opaque && got_gen >= 3,
            "VP9 WebM stream must emit opaque non-black BGRA frames with advancing generation (got_gen={got_gen}, blue={saw_blue_opaque})"
        );

        engine.prepare_switch();
        assert!(engine.latest_video_frame().is_none());
        engine.stop();
        let _ = std::fs::remove_file(&webm_path);
    }

    #[test]
    #[ignore = "live YouTube network smoke test (run with ZEFLUX_MUTE=1 cargo test -p zeflux-media -- --ignored --nocapture)"]
    fn live_youtube_cinema_video_streams_non_black_frames_and_clears_on_prepare_switch() {
        let ytdlp = zeflux_core::resolve_managed_tool("yt-dlp");
        let out = Command::new(&ytdlp)
            .args([
                "-g",
                "--no-playlist",
                "--no-warnings",
                "-f",
                "137+251/136+251/bestvideo[ext=mp4]+bestaudio/best",
                "https://www.youtube.com/watch?v=pJxeyK7it0o",
            ])
            .output()
            .expect("yt-dlp failed");
        assert!(out.status.success(), "yt-dlp exited non-zero");
        let urls: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        assert!(!urls.is_empty(), "yt-dlp returned no stream URLs");
        let video_url = urls[0].clone();
        let audio_url = urls.get(1).cloned().unwrap_or_else(|| video_url.clone());

        let engine = MediaEngine::new();
        engine.set_speaker_mute(true);
        let t0 = Instant::now();
        engine.play_media(audio_url, Some(video_url), PlaybackMode::CinemaVideo);

        let deadline = Instant::now() + Duration::from_secs(8);
        let mut first_ms = None;
        let mut max_gen = 0u64;
        let mut saw_non_black = false;
        while Instant::now() < deadline {
            if let Some(f) = engine.latest_video_frame() {
                if first_ms.is_none() {
                    first_ms = Some(t0.elapsed().as_millis());
                }
                max_gen = max_gen.max(f.generation);
                let bytes = f.bgra_bytes();
                if bytes.len() == (f.width * f.height * 4) as usize {
                    // Check sampled pixels for alpha == 255 and non-black content
                    let mut bright = 0usize;
                    for px in bytes.as_chunks::<4>().0.iter().step_by(2048) {
                        assert_eq!(px[3], 255, "video pixel alpha must be 255");
                        if px[0] > 10 || px[1] > 10 || px[2] > 10 {
                            bright += 1;
                        }
                    }
                    if bright > 20 {
                        saw_non_black = true;
                    }
                }
                if max_gen >= 10 && saw_non_black {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        eprintln!(
            "LIVE YT VIDEO: first_frame_ms={first_ms:?}, max_gen={max_gen}, saw_non_black={saw_non_black}, aura={:?}",
            engine.ambient_aura_rgb()
        );
        assert!(
            max_gen >= 10 && saw_non_black,
            "expected >=10 advancing non-black YouTube BGRA frames (max_gen={max_gen}, non_black={saw_non_black})"
        );

        engine.prepare_switch();
        assert!(engine.latest_video_frame().is_none());
        assert_eq!(engine.snapshot().position_sec, 0.0);
        engine.stop();
    }

    #[test]
    fn high_frequency_snapshot_and_fast_paths_stay_consistent_under_mutation() {
        let engine = MediaEngine::new();
        engine.set_speaker_mute(true);

        // Lock-free empty fast-paths
        assert!(engine.latest_video_frame().is_none());
        assert!(engine.waveform_peaks().is_empty());

        engine.set_waveform_peaks(vec![0.25, 0.75, 1.0]);
        assert_eq!(engine.waveform_peaks(), vec![0.25, 0.75, 1.0]);

        let mut dsp = DspSettings::default();
        dsp.apply_preset(EqPreset::Studio);
        engine.set_dsp(dsp.clone());

        let ambient = AmbientSettings {
            vinyl_level: 0.3,
            rain_level: 0.2,
            brown_noise_level: 0.1,
            sleep_timer_mins: Some(15),
        };
        engine.set_ambient(ambient);

        // Simulate 120Hz UI polling burst while toggling controls concurrently
        for i in 0..240 {
            engine.set_volume((i as f32 / 240.0).clamp(0.0, 1.0));
            let snap = engine.snapshot();
            let _metrics = engine.latest_metrics();
            let _aura = engine.ambient_aura_rgb();
            assert_eq!(snap.mode, PlaybackMode::AudioStudio);
            assert!(!snap.has_video);
            assert_eq!(snap.dsp.preset, EqPreset::Studio);
            assert_eq!(snap.ambient.sleep_timer_mins, Some(15));
            assert!(snap.sleep_timer_remaining_sec.is_some());
        }

        engine.prepare_switch();
        assert!(engine.waveform_peaks().is_empty());
        assert!(engine.latest_video_frame().is_none());
        assert_eq!(engine.snapshot().state, PlaybackState::Buffering);

        engine.stop();
        assert_eq!(engine.snapshot().state, PlaybackState::Stopped);

        // Verify FFT & video surface visibility gating park & wake cleanly without blocking shutdown
        assert!(engine.is_fft_active());
        engine.set_fft_active(false);
        assert!(!engine.is_fft_active());
        thread::sleep(Duration::from_millis(25));
        assert_eq!(engine.latest_metrics().rms, 0.0);
        engine.set_fft_active(true);
        assert!(engine.is_fft_active());

        assert!(engine.is_video_surface_visible());
        engine.set_video_surface_visible(false);
        assert!(!engine.is_video_surface_visible());
        engine.set_video_surface_visible(true);
        assert!(engine.is_video_surface_visible());

        // Verify pending FPS hint survives prepare_switch() and is consumed once
        engine.set_video_fps_hint(Some(23.976));
        engine.prepare_switch();
        assert_eq!(engine.take_pending_video_fps_hint(), Some(23.976));
        assert_eq!(engine.take_pending_video_fps_hint(), None);

        engine.shutdown();
    }
}
