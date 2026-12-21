//! Stream & Local Audio Decoder + Master Playback State Orchestrator.
//!
//! - Local audio fast-path via pure-Rust `symphonia` (WAV/FLAC/MP3/OGG/AAC/ALAC) with
//!   continuous-phase resampling to the exact hardware `device_sample_rate` and accurate seeking.
//! - Remote YouTube Opus/AAC HTTP streams (and local video containers) via lightweight
//!   `/opt/homebrew/bin/ffmpeg -nostdin -loglevel error -ss <t> -i <url> -vn -f f32le -ac 2 -ar <device_sr> pipe:1`.
//! - Epoch-tagged lock-free SPSC framing (`TaggedStereoFrame`): zero-wait race-free seeks & track switches.
//! - Guaranteed zero zombie processes: child processes are strictly killed & reaped on
//!   seek, track change, stop, or `Drop`.

use crate::audio::{AudioSharedState, TaggedStereoFrame};
use crate::video::HTTP_USER_AGENT;
use crate::waveform::{
    configure_background_command, resolve_ffmpeg_bin, resolve_ffprobe_bin,
    run_command_with_timeout,
};
use parking_lot::{Condvar, Mutex, RwLock};
use ringbuf::traits::{Observer, Producer};
use ringbuf::HeapProd;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;
use tracing::{debug, error, info, warn};
use zeflux_core::{AmbientSettings, DspSettings, PlaybackMode};

/// High-level transport state of the media engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Buffering,
    Playing,
    Paused,
    Ended,
    Error,
}

impl PlaybackState {
    #[inline]
    const fn as_u8(self) -> u8 {
        match self {
            Self::Stopped => 0,
            Self::Buffering => 1,
            Self::Playing => 2,
            Self::Paused => 3,
            Self::Ended => 4,
            Self::Error => 5,
        }
    }

    #[inline]
    const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Buffering,
            2 => Self::Playing,
            3 => Self::Paused,
            4 => Self::Ended,
            5 => Self::Error,
            _ => Self::Stopped,
        }
    }
}

/// Immutable snapshot of current player state for UI / telemetry inspection.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSnapshot {
    pub state: PlaybackState,
    pub is_playing: bool,
    pub mode: PlaybackMode,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub playback_speed: f32,
    pub volume: f32,
    pub speaker_muted: bool,
    pub mic_active: bool,
    pub has_video: bool,
    pub video_active: bool,
    pub sleep_timer_remaining_sec: Option<f64>,
    pub dsp: DspSettings,
    pub ambient: AmbientSettings,
    pub error: Option<String>,
}

/// Audio source target fed to the background decoder thread.
#[derive(Clone, Debug)]
pub enum AudioSource {
    LocalFile(PathBuf),
    RemoteUrl(String),
}

#[derive(Clone, Debug)]
struct DecodeCommand {
    source: Option<AudioSource>,
    start_sec: f64,
    speed: f32,
    hint_duration_sec: Option<f64>,
    seq: u64,
}

/// Shared metadata updated by the decoder thread and read by `MediaEngine::snapshot()`.
pub struct DecoderStatus {
    pub state: PlaybackState,
    pub duration_sec: f64,
    pub error: Option<String>,
}

impl Default for DecoderStatus {
    fn default() -> Self {
        Self {
            state: PlaybackState::Stopped,
            duration_sec: 0.0,
            error: None,
        }
    }
}

/// Lock-free hot-path decoder status shared between `zeflux-audio-dec` and 120Hz `MediaEngine::snapshot()`.
///
/// State and duration are pure atomics; the `RwLock<Option<String>>` error slot is guarded by
/// `has_error` so normal playback snapshots take ZERO locks on decoder status.
struct AtomicDecoderStatus {
    state: AtomicU8,
    duration_bits: AtomicU64,
    has_error: AtomicBool,
    error: RwLock<Option<String>>,
}

impl AtomicDecoderStatus {
    fn new() -> Self {
        Self {
            state: AtomicU8::new(PlaybackState::Stopped.as_u8()),
            duration_bits: AtomicU64::new(0.0_f64.to_bits()),
            has_error: AtomicBool::new(false),
            error: RwLock::new(None),
        }
    }

    #[inline]
    fn state(&self) -> PlaybackState {
        PlaybackState::from_u8(self.state.load(Ordering::Acquire))
    }

    #[inline]
    fn duration_sec(&self) -> f64 {
        f64::from_bits(self.duration_bits.load(Ordering::Acquire))
    }

    #[inline]
    fn set_state(&self, state: PlaybackState) {
        self.state.store(state.as_u8(), Ordering::Release);
    }

    #[inline]
    fn set_duration_sec(&self, dur: f64) {
        let clamped = if dur.is_finite() { dur.max(0.0) } else { 0.0 };
        self.duration_bits
            .store(clamped.to_bits(), Ordering::Release);
    }

    fn clear_error(&self) {
        if self.has_error.load(Ordering::Acquire) {
            let mut guard = self.error.write();
            *guard = None;
            self.has_error.store(false, Ordering::Release);
        }
    }

    fn reset_status(&self, state: PlaybackState, duration_sec: f64) {
        self.clear_error();
        self.set_duration_sec(duration_sec);
        self.set_state(state);
    }

    fn set_error(&self, err: String) {
        {
            let mut guard = self.error.write();
            *guard = Some(err);
            self.has_error.store(true, Ordering::Release);
        }
        self.set_state(PlaybackState::Error);
    }

    /// Lock-free CAS update for play/pause toggle. Returns `true` iff playback was `Ended`
    /// and the caller requested `playing == true` (signaling a replay from `0.0`).
    fn apply_playing_toggle(&self, playing: bool) -> bool {
        let mut cur = self.state.load(Ordering::Acquire);
        loop {
            let next = match PlaybackState::from_u8(cur) {
                PlaybackState::Playing | PlaybackState::Paused | PlaybackState::Buffering => {
                    if playing {
                        PlaybackState::Playing
                    } else {
                        PlaybackState::Paused
                    }
                }
                PlaybackState::Ended if playing => return true,
                _ => return false,
            };
            match self.state.compare_exchange_weak(
                cur,
                next.as_u8(),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return false,
                Err(observed) => cur = observed,
            }
        }
    }

    #[inline]
    fn transition_from_ended(&self, next: PlaybackState) {
        let _ = self.state.compare_exchange(
            PlaybackState::Ended.as_u8(),
            next.as_u8(),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    #[inline]
    fn snapshot(&self) -> (PlaybackState, f64, Option<String>) {
        let state = self.state();
        let duration_sec = self.duration_sec();
        let error = if self.has_error.load(Ordering::Acquire) {
            self.error.read().clone()
        } else {
            None
        };
        (state, duration_sec, error)
    }
}

/// Check if a local file extension typically carries a video stream.
pub fn is_video_file_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("mp4" | "mkv" | "mov" | "webm" | "m4v" | "avi" | "ts")
    )
}

/// Background audio decoder thread feeding the lock-free `HeapProd<TaggedStereoFrame>` SPSC PCM ringbuffer.
pub struct AudioDecoderController {
    audio_state: Arc<AudioSharedState>,
    status: Arc<AtomicDecoderStatus>,
    command: Arc<(Mutex<DecodeCommand>, Condvar)>,
    command_seq: Arc<AtomicU64>,
    active_child: Arc<Mutex<Option<Child>>>,
    stop_flag: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl AudioDecoderController {
    pub fn spawn(pcm_prod: HeapProd<TaggedStereoFrame>, audio_state: Arc<AudioSharedState>) -> Self {
        let status = Arc::new(AtomicDecoderStatus::new());
        let command = Arc::new((
            Mutex::new(DecodeCommand {
                source: None,
                start_sec: 0.0,
                speed: 1.0,
                hint_duration_sec: None,
                seq: 0,
            }),
            Condvar::new(),
        ));
        let command_seq = Arc::new(AtomicU64::new(0));
        let active_child = Arc::new(Mutex::new(None));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let audio_ref = Arc::clone(&audio_state);
        let status_ref = Arc::clone(&status);
        let cmd_ref = Arc::clone(&command);
        let seq_ref = Arc::clone(&command_seq);
        let child_ref = Arc::clone(&active_child);
        let stop_ref = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("zeflux-audio-dec".into())
            .spawn(move || {
                run_decoder_loop(
                    pcm_prod, audio_ref, status_ref, cmd_ref, seq_ref, child_ref, stop_ref,
                );
            })
            .map_err(|e| {
                error!(error = %e, "failed to spawn zeflux-audio-dec thread");
                e
            })
            .ok();

        Self {
            audio_state,
            status,
            command,
            command_seq,
            active_child,
            stop_flag,
            handle: Mutex::new(handle),
        }
    }

    fn kill_active_child_now(&self) {
        if let Some(child) = self.active_child.lock().as_mut() {
            let _ = child.kill();
        }
    }

    /// Gracefully stop the decoder thread and kill/reap any active `ffmpeg` child (idempotent).
    pub fn shutdown(&self) {
        self.stop_flag.store(true, Ordering::Release);
        self.audio_state.is_playing.store(false, Ordering::Release);
        {
            let (lock, cvar) = &*self.command;
            let mut cmd = lock.lock();
            cmd.seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cvar.notify_all();
        }
        self.kill_active_child_now();
        if let Some(h) = self.handle.lock().take() {
            let _ = h.join();
        }
        if let Some(mut c) = self.active_child.lock().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    /// Immediately halt & kill any previous audio decoder, bump epoch, and flush ringbuffer
    /// so ZERO stale audio samples ever leak across track switches or stream resolution.
    pub fn prepare_switch(&self) {
        self.audio_state.is_playing.store(false, Ordering::Release);
        {
            let (lock, cvar) = &*self.command;
            let mut cmd = lock.lock();
            let next_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cmd.source = None;
            cmd.start_sec = 0.0;
            cmd.hint_duration_sec = None;
            cmd.seq = next_seq;
            // Reset status synchronously under `command` lock so a finishing decoder for the
            // previous track can NEVER race and overwrite `Buffering` with stale `Ended`/`Error`.
            self.status.reset_status(PlaybackState::Buffering, 0.0);
            cvar.notify_all();
        }
        self.kill_active_child_now();
        let _ = self.audio_state.advance_playback_epoch(0.0);
    }

    /// Start decoding a new source from `start_sec`.
    pub fn load_and_play(
        &self,
        source: AudioSource,
        start_sec: f64,
        hint_duration_sec: Option<f64>,
    ) {
        let speed = self.audio_state.playback_speed();
        {
            let (lock, cvar) = &*self.command;
            let mut cmd = lock.lock();
            let next_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cmd.source = Some(source);
            cmd.start_sec = start_sec.max(0.0);
            cmd.speed = speed;
            cmd.hint_duration_sec = hint_duration_sec;
            cmd.seq = next_seq;
            self.status.reset_status(
                PlaybackState::Buffering,
                hint_duration_sec.unwrap_or(0.0).max(0.0),
            );
            cvar.notify_all();
        }
        self.kill_active_child_now();
        // Advance epoch immediately on caller thread so old samples stop instantly
        let _ = self.audio_state.advance_playback_epoch(start_sec);
        self.audio_state.is_playing.store(true, Ordering::Release);
    }

    /// Update pitch-preserving playback speed (`0.5..=2.0`) and seamlessly re-anchor
    /// the active stream at `current_pos_sec` while preserving `is_playing` and active track URLs.
    pub fn set_speed_and_reanchor(&self, speed: f32, current_pos_sec: f64) {
        let clamped = self.audio_state.set_playback_speed(speed);
        let should_restart = {
            let (lock, cvar) = &*self.command;
            let mut cmd = lock.lock();
            cmd.speed = clamped;
            if cmd.source.is_none() {
                false
            } else {
                let dur = self.status.duration_sec();
                let anchor = if dur > 0.0 {
                    current_pos_sec.clamp(0.0, dur)
                } else {
                    current_pos_sec.max(0.0)
                };
                let next_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
                cmd.start_sec = anchor;
                cmd.seq = next_seq;
                cvar.notify_all();
                true
            }
        };

        if should_restart {
            self.kill_active_child_now();
            let _ = self.audio_state.advance_playback_epoch(current_pos_sec);
        }
    }

    #[inline]
    pub fn is_finished(&self) -> bool {
        self.status.state() == PlaybackState::Ended
    }

    /// Seek current source to `sec` seconds (sample-accurate clock reset + immediate epoch flush).
    pub fn seek(&self, sec: f64) {
        let clamped = {
            let (lock, cvar) = &*self.command;
            let mut cmd = lock.lock();
            if cmd.source.is_none() {
                return;
            }
            let dur = self.status.duration_sec();
            let clamped = if dur > 0.0 {
                sec.clamp(0.0, dur)
            } else {
                sec.max(0.0)
            };
            let next_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cmd.start_sec = clamped;
            cmd.seq = next_seq;
            cvar.notify_all();
            clamped
        };
        self.kill_active_child_now();
        // Flush stale audio & reset clock synchronously on caller thread
        let _ = self.audio_state.advance_playback_epoch(clamped);
        let target_state = if self.audio_state.is_playing.load(Ordering::Relaxed) {
            PlaybackState::Playing
        } else {
            PlaybackState::Paused
        };
        self.status.transition_from_ended(target_state);
    }

    /// Stop decoding immediately and advance epoch so buffered PCM is discarded.
    pub fn stop(&self) {
        self.audio_state.is_playing.store(false, Ordering::Release);
        {
            let (lock, cvar) = &*self.command;
            let mut cmd = lock.lock();
            let next_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cmd.source = None;
            cmd.start_sec = 0.0;
            cmd.hint_duration_sec = None;
            cmd.seq = next_seq;
            self.status.reset_status(PlaybackState::Stopped, 0.0);
            cvar.notify_all();
        }
        self.kill_active_child_now();
        let _ = self.audio_state.advance_playback_epoch(0.0);
    }

    pub fn set_playing(&self, playing: bool) {
        self.audio_state
            .is_playing
            .store(playing, Ordering::Release);
        {
            let (lock, cvar) = &*self.command;
            let _guard = lock.lock();
            cvar.notify_all();
        }
        if self.status.apply_playing_toggle(playing) {
            self.seek(0.0);
        }
    }

    #[inline]
    pub fn status(&self) -> (PlaybackState, f64, Option<String>) {
        self.status.snapshot()
    }
}

impl Drop for AudioDecoderController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_decoder_loop(
    mut pcm_prod: HeapProd<TaggedStereoFrame>,
    audio_state: Arc<AudioSharedState>,
    status: Arc<AtomicDecoderStatus>,
    command: Arc<(Mutex<DecodeCommand>, Condvar)>,
    command_seq: Arc<AtomicU64>,
    active_child: Arc<Mutex<Option<Child>>>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut handled_seq = 0u64;

    while !stop_flag.load(Ordering::Acquire) {
        let cmd = {
            let (lock, cvar) = &*command;
            let mut guard = lock.lock();
            while !stop_flag.load(Ordering::Acquire) && guard.seq == handled_seq {
                cvar.wait(&mut guard);
            }
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            guard.clone()
        };
        handled_seq = cmd.seq;

        // Atomically switch to a fresh epoch & reset clock: 0ms latency, 100% race-free!
        let epoch = audio_state.advance_playback_epoch(cmd.start_sec);

        let Some(source) = cmd.source else {
            continue;
        };

        let use_atempo = (cmd.speed - 1.0).abs() > 0.005;
        let result = match &source {
            AudioSource::LocalFile(path) if !use_atempo => {
                let symphonia_res = decode_local_symphonia(
                    path,
                    cmd.start_sec,
                    epoch,
                    &mut pcm_prod,
                    &audio_state,
                    &status,
                    &command,
                    &command_seq,
                    handled_seq,
                    &stop_flag,
                );
                match symphonia_res {
                    Ok(completed) => Ok(completed),
                    Err(err) => {
                        debug!(
                            path = %path.display(),
                            error = %err,
                            "symphonia unavailable for local file, falling back to ffmpeg pipe"
                        );
                        if let Some(p) = path.to_str() {
                            decode_via_ffmpeg(
                                p,
                                cmd.start_sec,
                                epoch,
                                cmd.speed,
                                cmd.hint_duration_sec,
                                &mut pcm_prod,
                                &audio_state,
                                &status,
                                &command,
                                &command_seq,
                                handled_seq,
                                &active_child,
                                &stop_flag,
                            )
                        } else {
                            Err(err)
                        }
                    }
                }
            }
            AudioSource::LocalFile(path) => {
                // Route non-1.0x local playback through ffmpeg WSOLA `atempo` for pitch-preserving speed!
                if let Some(p) = path.to_str() {
                    decode_via_ffmpeg(
                        p,
                        cmd.start_sec,
                        epoch,
                        cmd.speed,
                        cmd.hint_duration_sec,
                        &mut pcm_prod,
                        &audio_state,
                        &status,
                        &command,
                        &command_seq,
                        handled_seq,
                        &active_child,
                        &stop_flag,
                    )
                } else {
                    Err("local path is not valid UTF-8".to_string())
                }
            }
            AudioSource::RemoteUrl(url) => decode_via_ffmpeg(
                url,
                cmd.start_sec,
                epoch,
                cmd.speed,
                cmd.hint_duration_sec,
                &mut pcm_prod,
                &audio_state,
                &status,
                &command,
                &command_seq,
                handled_seq,
                &active_child,
                &stop_flag,
            ),
        };

        // Ignore outcomes if a newer seek/track/stop interrupted us
        if stop_flag.load(Ordering::Acquire) || command_seq.load(Ordering::Acquire) != handled_seq {
            continue;
        }

        match result {
            Ok(true) => {
                // Drain remaining buffered PCM smoothly before marking Ended (Condvar-backed for instant interrupt)
                while pcm_prod.occupied_len() > 0 {
                    if stop_flag.load(Ordering::Acquire)
                        || command_seq.load(Ordering::Acquire) != handled_seq
                    {
                        break;
                    }
                    let wait_ms = if audio_state.is_playing.load(Ordering::Relaxed) {
                        16
                    } else {
                        250
                    };
                    let (lock, cvar) = &*command;
                    let mut guard = lock.lock();
                    if !stop_flag.load(Ordering::Acquire) && guard.seq == handled_seq {
                        cvar.wait_for(&mut guard, Duration::from_millis(wait_ms));
                    }
                }
                let guard = command.0.lock();
                if !stop_flag.load(Ordering::Acquire) && guard.seq == handled_seq {
                    audio_state.is_playing.store(false, Ordering::Release);
                    status.set_state(PlaybackState::Ended);
                }
            }
            Ok(false) => {
                // Interrupted cleanly by seek or track change
            }
            Err(err) => {
                let guard = command.0.lock();
                if !stop_flag.load(Ordering::Acquire) && guard.seq == handled_seq {
                    warn!(error = %err, "audio decode failed");
                    audio_state.is_playing.store(false, Ordering::Release);
                    status.set_error(err);
                }
            }
        }
    }
}

/// Push epoch-tagged native-rate stereo frames into the lock-free SPSC ringbuffer with low-CPU Condvar backpressure.
///
/// - When actively playing and full: sleeps 12 ms (~45 wakeups/s vs 333/s) with instant Condvar interrupt on seek/stop.
/// - When paused and full: sleeps 250 ms (~0.0% CPU vs 333 wakeups/s) with <0.05 ms wakeup on `set_playing(true)`.
fn push_frames_with_backpressure(
    pcm_prod: &mut HeapProd<TaggedStereoFrame>,
    mut slice: &[TaggedStereoFrame],
    audio_state: &AudioSharedState,
    command: &(Mutex<DecodeCommand>, Condvar),
    command_seq: &AtomicU64,
    expected_seq: u64,
    stop_flag: &AtomicBool,
) -> bool {
    while !slice.is_empty() {
        if stop_flag.load(Ordering::Acquire) || command_seq.load(Ordering::Acquire) != expected_seq
        {
            return false;
        }
        let pushed = pcm_prod.push_slice(slice);
        slice = &slice[pushed..];
        if !slice.is_empty() {
            let wait_ms = if audio_state.is_playing.load(Ordering::Relaxed) {
                12
            } else {
                250
            };
            let (lock, cvar) = command;
            let mut guard = lock.lock();
            if stop_flag.load(Ordering::Acquire) || guard.seq != expected_seq {
                return false;
            }
            cvar.wait_for(&mut guard, Duration::from_millis(wait_ms));
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn decode_local_symphonia(
    path: &Path,
    start_sec: f64,
    epoch: u32,
    pcm_prod: &mut HeapProd<TaggedStereoFrame>,
    audio_state: &AudioSharedState,
    status: &AtomicDecoderStatus,
    command: &(Mutex<DecodeCommand>, Condvar),
    command_seq: &AtomicU64,
    expected_seq: u64,
    stop_flag: &AtomicBool,
) -> Result<bool, String> {
    let file = File::open(path).map_err(|e| format!("open failed: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("probe failed: {e}"))?;

    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| "no default audio track".to_string())?;
    let track_id = track.id;
    let codec_params = track.codec_params.clone();

    let target_sr = audio_state.sample_rate();
    let source_sr = codec_params.sample_rate.unwrap_or(target_sr).max(8000);
    if let Some(n_frames) = codec_params.n_frames {
        let dur = n_frames as f64 / source_sr as f64;
        if dur > 0.0 {
            status.set_duration_sec(dur);
        }
    }

    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .map_err(|e| format!("codec init failed: {e}"))?;

    if start_sec > 0.05 {
        let secs = start_sec.floor() as u64;
        let frac = start_sec - secs as f64;
        format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::new(secs, frac),
                    track_id: Some(track_id),
                },
            )
            .map_err(|e| format!("symphonia seek failed: {e}"))?;
        decoder.reset();
    }

    info!(
        path = %path.display(),
        source_sample_rate = source_sr,
        target_sample_rate = target_sr,
        start_sec,
        "decoding local audio via pure-Rust symphonia"
    );

    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut frame_out: Vec<TaggedStereoFrame> = Vec::with_capacity(2048);
    let resample_step = source_sr as f64 / target_sr as f64;
    let mut frac_pos = 0.0f64;
    let mut prev_l = 0.0f32;
    let mut prev_r = 0.0f32;
    let mut has_prev = false;
    let mut marked_playing = false;
    let mut total_decoded_frames = 0u64;

    loop {
        if stop_flag.load(Ordering::Acquire) || command_seq.load(Ordering::Acquire) != expected_seq
        {
            return Ok(false);
        }

        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(_)) => {
                return if total_decoded_frames > 0 {
                    Ok(true)
                } else {
                    Err("symphonia reached EOF with 0 decoded audio frames".to_string())
                };
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(format!("packet read error: {e}")),
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(format!("decode error: {e}")),
        };

        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let frames = decoded.frames();
        if frames == 0 {
            continue;
        }

        let buf =
            sample_buf.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        if buf.capacity() < frames * channels {
            *buf = SampleBuffer::new(decoded.capacity() as u64, spec);
        }
        buf.copy_interleaved_ref(decoded);
        let src = buf.samples();

        let sanitize_pcm = |s: f32| -> f32 {
            if s.is_finite() {
                s.clamp(-4.0, 4.0)
            } else {
                0.0
            }
        };

        frame_out.clear();
        if source_sr == target_sr {
            for f in 0..frames {
                let base = f * channels;
                let l = sanitize_pcm(src[base]);
                let r = if channels >= 2 {
                    sanitize_pcm(src[base + 1])
                } else {
                    l
                };
                frame_out.push(TaggedStereoFrame { l, r, epoch });
            }
        } else {
            let sample_lr = |idx: usize| -> (f32, f32) {
                let base = idx * channels;
                let l = sanitize_pcm(src[base]);
                let r = if channels >= 2 {
                    sanitize_pcm(src[base + 1])
                } else {
                    l
                };
                (l, r)
            };

            if !has_prev {
                let (l0, r0) = sample_lr(0);
                prev_l = l0;
                prev_r = r0;
                has_prev = true;
            }

            while frac_pos < frames as f64 {
                let (l, r) = if frac_pos < 0.0 {
                    let t = (frac_pos + 1.0) as f32;
                    let (n_l, n_r) = sample_lr(0);
                    (prev_l + (n_l - prev_l) * t, prev_r + (n_r - prev_r) * t)
                } else {
                    let i0 = frac_pos as usize;
                    let i1 = (i0 + 1).min(frames - 1);
                    let t = (frac_pos - i0 as f64) as f32;
                    let (l0, r0) = sample_lr(i0);
                    let (l1, r1) = sample_lr(i1);
                    (l0 + (l1 - l0) * t, r0 + (r1 - r0) * t)
                };
                frame_out.push(TaggedStereoFrame { l, r, epoch });
                frac_pos += resample_step;
            }
            let (last_l, last_r) = sample_lr(frames - 1);
            prev_l = last_l;
            prev_r = last_r;
            frac_pos -= frames as f64;
        }

        if !frame_out.is_empty() {
            total_decoded_frames = total_decoded_frames.saturating_add(frame_out.len() as u64);
            if !marked_playing {
                marked_playing = true;
                let guard = command.0.lock();
                if !stop_flag.load(Ordering::Acquire) && guard.seq == expected_seq {
                    status.set_state(if audio_state.is_playing.load(Ordering::Relaxed) {
                        PlaybackState::Playing
                    } else {
                        PlaybackState::Paused
                    });
                }
            }
            if !push_frames_with_backpressure(
                pcm_prod,
                &frame_out,
                audio_state,
                command,
                command_seq,
                expected_seq,
                stop_flag,
            ) {
                return Ok(false);
            }
        }
    }
}

#[inline]
pub(crate) fn is_remote_http_source(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

/// Never run blocking `ffprobe` on remote HTTP/HTTPS audio streams — only probe local files
/// when duration metadata was not already supplied.
#[inline]
pub(crate) fn should_probe_audio_duration(
    source: &str,
    hint_duration_sec: Option<f64>,
    existing_duration_sec: f64,
) -> bool {
    !is_remote_http_source(source)
        && hint_duration_sec.unwrap_or(0.0) <= 0.0
        && existing_duration_sec <= 0.0
}

fn probe_audio_duration(source: &str) -> Option<f64> {
    if is_remote_http_source(source) {
        return None;
    }
    let mut cmd = Command::new(resolve_ffprobe_bin());
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "default=noprint_wrappers=1:nokey=1",
        source,
    ]);
    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(5))?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|&d| d.is_finite() && d > 0.0)
}

#[cfg(test)]
pub(crate) fn build_audio_ffmpeg_args(
    source: &str,
    start_sec: f64,
    target_sample_rate: u32,
    speed: f32,
) -> Vec<String> {
    build_audio_ffmpeg_args_with_options(source, start_sec, target_sample_rate, speed, true)
}

pub(crate) fn build_audio_ffmpeg_args_with_options(
    source: &str,
    start_sec: f64,
    target_sample_rate: u32,
    speed: f32,
    low_latency_probe: bool,
) -> Vec<String> {
    let mut args = vec![
        "-nostdin".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        // Stereo audio decode needs only 1 thread (avoids spawning N_cores decoder pools inside ffmpeg)
        "-threads".to_string(),
        "1".to_string(),
    ];

    if is_remote_http_source(source) {
        args.extend([
            "-reconnect".to_string(),
            "1".to_string(),
            "-reconnect_streamed".to_string(),
            "1".to_string(),
            "-reconnect_on_network_error".to_string(),
            "1".to_string(),
            "-reconnect_delay_max".to_string(),
            "5".to_string(),
            "-rw_timeout".to_string(),
            "15000000".to_string(),
            "-user_agent".to_string(),
            HTTP_USER_AGENT.to_string(),
        ]);
        if low_latency_probe {
            // Low-latency audio startup: emit first PCM samples within ~80-150ms instead of multi-MB probing.
            // If an unusual stream fails at 0 decoded frames, `decode_via_ffmpeg` retries once without these flags.
            args.extend([
                "-probesize".to_string(),
                "32768".to_string(),
                "-analyzeduration".to_string(),
                "0".to_string(),
                "-fflags".to_string(),
                "+nobuffer+discardcorrupt".to_string(),
            ]);
        }
    }

    if start_sec > 0.05 {
        args.push("-ss".to_string());
        args.push(format!("{start_sec:.3}"));
    }

    args.extend(["-i".to_string(), source.to_string(), "-vn".to_string()]);

    let clamped_speed = if speed.is_finite() {
        speed.clamp(0.5, 2.0)
    } else {
        1.0
    };
    if (clamped_speed - 1.0).abs() > 0.005 {
        args.push("-af".to_string());
        args.push(format!("atempo={clamped_speed:.4}"));
    }

    let sr = target_sample_rate.max(8_000).to_string();
    args.extend([
        "-f".to_string(),
        "f32le".to_string(),
        "-ac".to_string(),
        "2".to_string(),
        "-ar".to_string(),
        sr,
        "pipe:1".to_string(),
    ]);
    args
}

/// Maximum stderr bytes retained from audio `ffmpeg` to prevent unbounded growth while
/// still draining the entire pipe so `ffmpeg` can never deadlock on a full stderr pipe.
const MAX_AUDIO_STDERR_BYTES: usize = 4096;

/// Drain `ffmpeg` stderr completely until EOF, retaining at most `max_bytes` of the trailing error text.
fn read_bounded_stderr<R: Read>(reader: &mut R, max_bytes: usize) -> String {
    let mut kept = Vec::new();
    let mut chunk = [0u8; 512];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let slice = &chunk[..n];
                if max_bytes == 0 {
                    continue;
                }
                if kept.len() + slice.len() <= max_bytes {
                    kept.extend_from_slice(slice);
                } else if slice.len() >= max_bytes {
                    kept.clear();
                    kept.extend_from_slice(&slice[slice.len() - max_bytes..]);
                } else {
                    let drop_len = (kept.len() + slice.len()) - max_bytes;
                    kept.drain(..drop_len);
                    kept.extend_from_slice(slice);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// Redact signed `http://` / `https://` URLs (which can be 500+ bytes and contain the user's
/// public `ip=` parameter!) from `ffmpeg` stderr lines BEFORE truncation, preserving the actual
/// error reason that follows `: ` (e.g. `Server returned 403 Forbidden (access denied)`).
pub(crate) fn redact_urls_in_stderr_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len().min(256));
    let mut rest = line;
    while let Some(pos) = rest.find("https://").or_else(|| rest.find("http://")) {
        out.push_str(&rest[..pos]);
        let after_scheme = &rest[pos..];
        let scheme_len = if after_scheme.starts_with("https://") {
            8
        } else {
            7
        };
        let bytes = after_scheme.as_bytes();
        let mut end = scheme_len;
        while end < bytes.len() {
            let b = bytes[end];
            if b.is_ascii_whitespace() || matches!(b, b'\'' | b'"' | b')' | b']' | b'>') {
                break;
            }
            // `ffmpeg` prints `<url>: Server returned 403 Forbidden` — stop right before `: `
            if b == b':' && (end + 1 == bytes.len() || bytes[end + 1].is_ascii_whitespace()) {
                break;
            }
            end += 1;
        }
        out.push_str("[stream]");
        rest = &after_scheme[end..];
    }
    out.push_str(rest);
    let trimmed = out.trim();
    if let Some(reason) = trimmed.strip_prefix("[stream]:") {
        let r = reason.trim();
        if !r.is_empty() {
            return r.to_string();
        }
    }
    trimmed.to_string()
}

fn summarize_ffmpeg_stderr(raw: &str) -> String {
    let mut cleaned: Vec<String> = Vec::new();
    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line = redact_urls_in_stderr_line(trimmed);
        if line.is_empty() {
            continue;
        }
        if !cleaned.iter().any(|existing| existing == &line) {
            cleaned.push(line);
        }
    }
    // Drop redundant `Error opening input file [stream]` wrapper when another line has the reason.
    if cleaned.len() > 1 {
        cleaned.retain(|l| !l.eq_ignore_ascii_case("Error opening input file [stream]"));
    }
    if cleaned.is_empty() {
        return "no error details".to_string();
    }
    let joined = cleaned.join(" | ");
    if joined.len() <= 240 {
        joined
    } else {
        let mut end = 240;
        while end > 0 && !joined.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &joined[..end])
    }
}

/// Returns `true` when `stderr` clearly indicates a hard HTTP/access/missing-file rejection
/// where retrying the exact same URL with a larger demuxer probe cannot succeed.
fn is_hard_http_rejection_stderr(stderr_raw: &str) -> bool {
    let lower = stderr_raw.to_ascii_lowercase();
    lower.contains("403 forbidden")
        || lower.contains("http error 403")
        || lower.contains("404 not found")
        || lower.contains("http error 404")
        || lower.contains("410 gone")
        || lower.contains("http error 410")
        || lower.contains("401 unauthorized")
        || lower.contains("http error 401")
        || lower.contains("451 ")
        || lower.contains("no such file or directory")
}

fn should_retry_audio_without_low_latency_probe(
    source: &str,
    total_decoded_frames: u64,
    stderr_raw: &str,
) -> bool {
    is_remote_http_source(source)
        && total_decoded_frames == 0
        && !is_hard_http_rejection_stderr(stderr_raw)
}

/// Validate an uninterrupted `ffmpeg` audio decode completion.
///
/// Guarantees that a non-zero exit code (e.g. HTTP 403 Forbidden, network drop, corrupt container)
/// or a zero-frame stream NEVER reports `Ok(true)` (`PlaybackState::Ended`).
fn evaluate_ffmpeg_decode_outcome(
    exit_status: Option<std::process::ExitStatus>,
    total_decoded_frames: u64,
    marked_playing: bool,
    hint_duration_sec: Option<f64>,
    stderr_raw: &str,
) -> Result<bool, String> {
    let summary = summarize_ffmpeg_stderr(stderr_raw);
    match exit_status {
        Some(status) if !status.success() => {
            let exit_desc = status
                .code()
                .map(|c| format!("exit {c}"))
                .unwrap_or_else(|| "terminated by signal".to_string());
            if hint_duration_sec.is_some_and(|d| d > 8.0) && total_decoded_frames > 0 {
                return Err(format!(
                    "Audio stream interrupted mid-playback ({exit_desc}): {summary}"
                ));
            }
            Err(format!(
                "Audio stream decode failed ({exit_desc}): {summary}"
            ))
        }
        None => Err(format!(
            "Audio stream decode failed (missing exit status): {summary}"
        )),
        Some(_) if !marked_playing || total_decoded_frames == 0 => Err(format!(
            "Audio stream decode failed (exit 0, 0 decoded frames): {summary}"
        )),
        Some(_) => Ok(true),
    }
}

fn spawn_audio_ffmpeg(
    source: &str,
    start_sec: f64,
    target_sample_rate: u32,
    speed: f32,
    low_latency_probe: bool,
) -> std::io::Result<Child> {
    let args = build_audio_ffmpeg_args_with_options(
        source,
        start_sec,
        target_sample_rate,
        speed,
        low_latency_probe,
    );
    let mut cmd = Command::new(resolve_ffmpeg_bin());
    configure_background_command(&mut cmd);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

#[allow(clippy::too_many_arguments)]
fn decode_via_ffmpeg(
    source: &str,
    start_sec: f64,
    epoch: u32,
    speed: f32,
    hint_duration_sec: Option<f64>,
    pcm_prod: &mut HeapProd<TaggedStereoFrame>,
    audio_state: &AudioSharedState,
    status: &AtomicDecoderStatus,
    command: &(Mutex<DecodeCommand>, Condvar),
    command_seq: &AtomicU64,
    expected_seq: u64,
    active_child: &Mutex<Option<Child>>,
    stop_flag: &AtomicBool,
) -> Result<bool, String> {
    let existing_dur = status.duration_sec();
    if should_probe_audio_duration(source, hint_duration_sec, existing_dur) {
        if let Some(dur) = probe_audio_duration(source) {
            status.set_duration_sec(dur);
        }
    }

    let first_attempt = decode_via_ffmpeg_once(
        source,
        start_sec,
        epoch,
        speed,
        hint_duration_sec,
        true,
        pcm_prod,
        audio_state,
        status,
        command,
        command_seq,
        expected_seq,
        active_child,
        stop_flag,
    );

    match first_attempt {
        Ok(done) => Ok(done),
        Err((err_msg, total_frames, raw_stderr)) => {
            if !stop_flag.load(Ordering::Acquire)
                && command_seq.load(Ordering::Acquire) == expected_seq
                && should_retry_audio_without_low_latency_probe(source, total_frames, &raw_stderr)
            {
                debug!(
                    error = %err_msg,
                    "retrying remote audio ffmpeg decode with full demuxer probe"
                );
                return decode_via_ffmpeg_once(
                    source,
                    start_sec,
                    epoch,
                    speed,
                    hint_duration_sec,
                    false,
                    pcm_prod,
                    audio_state,
                    status,
                    command,
                    command_seq,
                    expected_seq,
                    active_child,
                    stop_flag,
                )
                .map_err(|(e, _, _)| e);
            }
            Err(err_msg)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_via_ffmpeg_once(
    source: &str,
    start_sec: f64,
    epoch: u32,
    speed: f32,
    hint_duration_sec: Option<f64>,
    low_latency_probe: bool,
    pcm_prod: &mut HeapProd<TaggedStereoFrame>,
    audio_state: &AudioSharedState,
    status: &AtomicDecoderStatus,
    command: &(Mutex<DecodeCommand>, Condvar),
    command_seq: &AtomicU64,
    expected_seq: u64,
    active_child: &Mutex<Option<Child>>,
    stop_flag: &AtomicBool,
) -> Result<bool, (String, u64, String)> {
    let target_sr = audio_state.sample_rate();
    let mut child = spawn_audio_ffmpeg(source, start_sec, target_sr, speed, low_latency_probe)
        .map_err(|e| (format!("failed to spawn ffmpeg audio decoder: {e}"), 0, String::new()))?;

    let mut stdout = match child.stdout.take() {
        Some(pipe) => pipe,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(("ffmpeg audio stdout pipe unavailable".to_string(), 0, String::new()));
        }
    };
    let stderr_pipe = child.stderr.take();
    if let Some(mut stale) = active_child.lock().replace(child) {
        let _ = stale.kill();
        let _ = stale.wait();
    }

    let stderr_handle = stderr_pipe.and_then(|mut pipe| {
        thread::Builder::new()
            .name("zeflux-audio-err".into())
            .spawn(move || read_bounded_stderr(&mut pipe, MAX_AUDIO_STDERR_BYTES))
            .ok()
    });

    // RAII guard ensures active_child is deterministically killed & reaped AND the bounded
    // stderr reader thread is joined on ANY exit path (normal EOF, interruption, or error).
    struct SharedChildReaper<'a> {
        slot: &'a Mutex<Option<Child>>,
        stderr_handle: Option<JoinHandle<String>>,
    }
    impl SharedChildReaper<'_> {
        fn wait_for_exit(
            mut self,
            kill_first: bool,
            stop_flag: &AtomicBool,
            command_seq: &AtomicU64,
            expected_seq: u64,
        ) -> (Option<std::process::ExitStatus>, bool, String) {
            let mut interrupted_during_wait = false;
            let exit_status = if let Some(mut c) = self.slot.lock().take() {
                if kill_first {
                    let _ = c.kill();
                    c.wait().ok()
                } else {
                    let deadline = Instant::now() + Duration::from_secs(5);
                    loop {
                        match c.try_wait() {
                            Ok(Some(st)) => break Some(st),
                            Ok(None) => {
                                if stop_flag.load(Ordering::Acquire)
                                    || command_seq.load(Ordering::Acquire) != expected_seq
                                {
                                    interrupted_during_wait = true;
                                    let _ = c.kill();
                                    break c.wait().ok();
                                }
                                if Instant::now() >= deadline {
                                    let _ = c.kill();
                                    break c.wait().ok();
                                }
                                thread::sleep(Duration::from_millis(2));
                            }
                            Err(_) => {
                                let _ = c.kill();
                                break c.wait().ok();
                            }
                        }
                    }
                }
            } else {
                None
            };
            let stderr_text = self
                .stderr_handle
                .take()
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            (exit_status, interrupted_during_wait, stderr_text)
        }
    }
    impl Drop for SharedChildReaper<'_> {
        fn drop(&mut self) {
            if let Some(mut c) = self.slot.lock().take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            if let Some(h) = self.stderr_handle.take() {
                let _ = h.join();
            }
        }
    }
    let child_guard = SharedChildReaper {
        slot: active_child,
        stderr_handle,
    };

    info!(
        start_sec,
        sample_rate = target_sr,
        speed,
        "decoding audio stream via ffmpeg f32le pipe"
    );

    let mut byte_buf = [0u8; 8192]; // 1024 stereo frames (~21.3 ms)
    let mut leftover = [0u8; 8];    // up to 1 stereo frame (8 bytes) across read boundaries
    let mut leftover_len = 0usize;
    let mut frames_chunk = Vec::with_capacity(1025);
    let mut marked_playing = false;
    let mut total_decoded_frames = 0u64;

    let completed = loop {
        if stop_flag.load(Ordering::Acquire) || command_seq.load(Ordering::Acquire) != expected_seq
        {
            break false;
        }

        let n = match stdout.read(&mut byte_buf) {
            Ok(0) => break true,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err((
                    format!("ffmpeg pipe read error: {e}"),
                    total_decoded_frames,
                    String::new(),
                ));
            }
        };

        frames_chunk.clear();
        let mut offset = 0usize;

        if leftover_len > 0 {
            let need = 8 - leftover_len;
            if n < need {
                leftover[leftover_len..leftover_len + n].copy_from_slice(&byte_buf[..n]);
                leftover_len += n;
                continue;
            }
            leftover[leftover_len..8].copy_from_slice(&byte_buf[..need]);
            let l = f32::from_le_bytes([leftover[0], leftover[1], leftover[2], leftover[3]]);
            let r = f32::from_le_bytes([leftover[4], leftover[5], leftover[6], leftover[7]]);
            frames_chunk.push(TaggedStereoFrame {
                l: if l.is_finite() { l } else { 0.0 },
                r: if r.is_finite() { r } else { 0.0 },
                epoch,
            });
            leftover_len = 0;
            offset = need;
        }

        while offset + 8 <= n {
            let l = f32::from_le_bytes([
                byte_buf[offset],
                byte_buf[offset + 1],
                byte_buf[offset + 2],
                byte_buf[offset + 3],
            ]);
            let r = f32::from_le_bytes([
                byte_buf[offset + 4],
                byte_buf[offset + 5],
                byte_buf[offset + 6],
                byte_buf[offset + 7],
            ]);
            offset += 8;
            frames_chunk.push(TaggedStereoFrame {
                l: if l.is_finite() { l } else { 0.0 },
                r: if r.is_finite() { r } else { 0.0 },
                epoch,
            });
        }

        if offset < n {
            leftover_len = n - offset;
            leftover[..leftover_len].copy_from_slice(&byte_buf[offset..n]);
        }

        if !frames_chunk.is_empty() {
            total_decoded_frames = total_decoded_frames.saturating_add(frames_chunk.len() as u64);
            if !marked_playing {
                marked_playing = true;
                let guard = command.0.lock();
                if !stop_flag.load(Ordering::Acquire) && guard.seq == expected_seq {
                    status.set_state(if audio_state.is_playing.load(Ordering::Relaxed) {
                        PlaybackState::Playing
                    } else {
                        PlaybackState::Paused
                    });
                }
            }
            if !push_frames_with_backpressure(
                pcm_prod,
                &frames_chunk,
                audio_state,
                command,
                command_seq,
                expected_seq,
                stop_flag,
            ) {
                break false;
            }
        }
    };

    drop(stdout);

    let interrupted = !completed
        || stop_flag.load(Ordering::Acquire)
        || command_seq.load(Ordering::Acquire) != expected_seq;
    if interrupted {
        let _ = child_guard.wait_for_exit(true, stop_flag, command_seq, expected_seq);
        return Ok(false);
    }

    let (exit_status, interrupted_during_wait, stderr_text) =
        child_guard.wait_for_exit(false, stop_flag, command_seq, expected_seq);
    if interrupted_during_wait
        || stop_flag.load(Ordering::Acquire)
        || command_seq.load(Ordering::Acquire) != expected_seq
    {
        return Ok(false);
    }

    evaluate_ffmpeg_decode_outcome(
        exit_status,
        total_decoded_frames,
        marked_playing,
        hint_duration_sec,
        &stderr_text,
    )
    .map_err(|msg| (msg, total_decoded_frames, stderr_text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_low_latency_flags_apply_only_to_remote_http_urls_before_input() {
        let remote_args = build_audio_ffmpeg_args(
            "https://rr1.googlevideo.com/videoplayback?itag=251",
            0.0,
            48_000,
            1.0,
        );
        let input_idx = remote_args
            .iter()
            .position(|a| a == "-i")
            .expect("missing -i");
        let before_input = &remote_args[..input_idx];
        assert!(before_input.windows(2).any(|w| w == ["-probesize", "32768"]));
        assert!(before_input.windows(2).any(|w| w == ["-analyzeduration", "0"]));
        assert!(before_input
            .windows(2)
            .any(|w| w == ["-fflags", "+nobuffer+discardcorrupt"]));

        for local in ["/Users/demo/track.flac", r"C:\Users\demo\track.mp3"] {
            let local_args = build_audio_ffmpeg_args(local, 0.0, 48_000, 1.0);
            assert!(!local_args.iter().any(|a| a == "-probesize"));
            assert!(!local_args.iter().any(|a| a == "-analyzeduration"));
            assert!(!local_args.iter().any(|a| a == "-fflags"));
        }
    }

    #[test]
    fn remote_audio_skips_blocking_ffprobe_while_local_unknown_duration_probes() {
        assert!(!should_probe_audio_duration(
            "https://rr1.googlevideo.com/videoplayback?itag=251",
            None,
            0.0
        ));
        assert!(!should_probe_audio_duration(
            "http://stream.example.com/audio.opus",
            Some(0.0),
            0.0
        ));
        assert!(should_probe_audio_duration(
            "/Users/demo/track.mp4",
            None,
            0.0
        ));
        assert!(!should_probe_audio_duration(
            "/Users/demo/track.mp4",
            Some(180.0),
            0.0
        ));
        assert!(!should_probe_audio_duration(
            "/Users/demo/track.mp4",
            None,
            180.0
        ));
    }

    #[test]
    fn atomic_decoder_status_handles_lock_free_transitions_and_errors() {
        for state in [
            PlaybackState::Stopped,
            PlaybackState::Buffering,
            PlaybackState::Playing,
            PlaybackState::Paused,
            PlaybackState::Ended,
            PlaybackState::Error,
        ] {
            assert_eq!(PlaybackState::from_u8(state.as_u8()), state);
        }

        let st = AtomicDecoderStatus::new();
        assert_eq!(st.snapshot(), (PlaybackState::Stopped, 0.0, None));

        st.reset_status(PlaybackState::Buffering, 215.5);
        assert_eq!(st.snapshot(), (PlaybackState::Buffering, 215.5, None));

        assert!(!st.apply_playing_toggle(true));
        assert_eq!(st.state(), PlaybackState::Playing);
        assert!(!st.apply_playing_toggle(false));
        assert_eq!(st.state(), PlaybackState::Paused);

        st.set_state(PlaybackState::Ended);
        assert!(st.apply_playing_toggle(true)); // signals replay from 0.0
        st.transition_from_ended(PlaybackState::Playing);
        assert_eq!(st.state(), PlaybackState::Playing);

        st.set_error("stream disconnected".to_string());
        assert_eq!(
            st.snapshot(),
            (
                PlaybackState::Error,
                215.5,
                Some("stream disconnected".to_string())
            )
        );

        st.reset_status(PlaybackState::Stopped, 0.0);
        assert_eq!(st.snapshot(), (PlaybackState::Stopped, 0.0, None));
    }

    #[cfg(unix)]
    fn exit_status_with_code(code: i32) -> std::process::ExitStatus {
        use std::os::unix::process::ExitStatusExt;
        std::process::ExitStatus::from_raw((code & 0xff) << 8)
    }

    #[cfg(windows)]
    fn exit_status_with_code(code: i32) -> std::process::ExitStatus {
        use std::os::windows::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(code as u32)
    }

    #[test]
    fn bounded_stderr_and_ffmpeg_exit_evaluation_never_mask_errors_as_ended() {
        // Bounded stderr drains oversized streams completely while capping retained bytes
        let oversized = format!("{}HTTP error 403 Forbidden\n", "x".repeat(12_000));
        let mut cursor = std::io::Cursor::new(oversized.as_bytes());
        let captured = read_bounded_stderr(&mut cursor, MAX_AUDIO_STDERR_BYTES);
        assert_eq!(captured.len(), MAX_AUDIO_STDERR_BYTES);
        assert!(captured.ends_with("HTTP error 403 Forbidden\n"));

        // 1. Non-zero exit with 0 decoded frames (e.g. HTTP 403 Forbidden) -> Err (NEVER Ok(true)!)
        let err_403 = evaluate_ffmpeg_decode_outcome(
            Some(exit_status_with_code(1)),
            0,
            false,
            Some(210.0),
            "[https @ 0x1] HTTP error 403 Forbidden\n",
        )
        .expect_err("non-zero ffmpeg exit with 0 frames must error");
        assert!(err_403.contains("exit 1"), "unexpected error: {err_403}");
        assert!(
            err_403.contains("403 Forbidden"),
            "stderr summary missing: {err_403}"
        );

        // 2. Non-zero exit mid-stream after init segment -> Err (NEVER Ended!)
        let err_mid = evaluate_ffmpeg_decode_outcome(
            Some(exit_status_with_code(1)),
            48_000,
            true,
            Some(180.0),
            "Server returned 403 Forbidden",
        )
        .expect_err("non-zero mid-stream ffmpeg drop must error");
        assert!(
            err_mid.contains("interrupted mid-playback"),
            "unexpected mid-stream error: {err_mid}"
        );

        // 3. Exit 0 with 0 decoded frames -> Err (NEVER Ended!)
        let err_empty = evaluate_ffmpeg_decode_outcome(
            Some(exit_status_with_code(0)),
            0,
            false,
            Some(120.0),
            "",
        )
        .expect_err("0 decoded frames must error");
        assert!(
            err_empty.contains("0 decoded frames"),
            "unexpected zero-frame error: {err_empty}"
        );

        // 4. Missing exit status -> Err
        assert!(evaluate_ffmpeg_decode_outcome(None, 48_000, true, Some(30.0), "").is_err());

        // 5. Clean exit 0 with decoded frames -> Ok(true)
        assert_eq!(
            evaluate_ffmpeg_decode_outcome(
                Some(exit_status_with_code(0)),
                96_000,
                true,
                Some(2.0),
                "",
            ),
            Ok(true)
        );

        // 6. Long signed googlevideo.com URL in ffmpeg 6.0 stderr MUST be redacted BEFORE
        //    truncation so the actual error reason survives and user IP / URL NEVER leak!
        let real_ffmpeg6_stderr = "https://rr1---sn-8qj-nbo6r.googlevideo.com/videoplayback?expire=1797860702&ei=_tgoa_aGDI3u2roP5YrlIQ&ip=14.169.41.5&id=o-ANXSvKalkqi5-5tXjBU9VJQEHwOZHa9v6iVdhYkzmMXD&itag=251&source=youtube&requiressl=yes&xpc=EgVo2aDSNQ%3D%3D&cps=210&met=1797839102%2C&lsig=APaTxxMwRAIg1234567890%3D%3D: Server returned 403 Forbidden (access denied)\n";
        let err_redacted = evaluate_ffmpeg_decode_outcome(
            Some(exit_status_with_code(1)),
            0,
            false,
            Some(300.0),
            real_ffmpeg6_stderr,
        )
        .expect_err("ffmpeg 403 must return Err");
        assert!(
            !err_redacted.contains("googlevideo.com"),
            "signed stream URL leaked into error: {err_redacted}"
        );
        assert!(
            !err_redacted.contains("14.169.41.5"),
            "user IP leaked into error: {err_redacted}"
        );
        assert!(
            err_redacted.contains("Server returned 403 Forbidden"),
            "real error reason lost after URL redaction: {err_redacted}"
        );

        // 7. Low-latency probe retry decision: retry on non-403 0-frame failures, NOT on 403/404
        assert!(!should_retry_audio_without_low_latency_probe(
            "https://rr1.googlevideo.com/videoplayback?itag=251",
            0,
            real_ffmpeg6_stderr,
        ));
        assert!(should_retry_audio_without_low_latency_probe(
            "https://rr1.googlevideo.com/videoplayback?itag=251",
            0,
            "https://rr1.googlevideo.com/videoplayback?itag=251: Invalid data found when processing input",
        ));
        assert!(!should_retry_audio_without_low_latency_probe(
            "https://rr1.googlevideo.com/videoplayback?itag=251",
            1024,
            "Connection reset by peer",
        ));
        assert!(!should_retry_audio_without_low_latency_probe(
            "/Users/demo/track.mp3",
            0,
            "Invalid data found",
        ));

        // 8. Full-probe fallback omits aggressive probesize/analyzeduration/fflags while preserving reconnect
        let full_probe_args = build_audio_ffmpeg_args_with_options(
            "https://rr1.googlevideo.com/videoplayback?itag=251",
            0.0,
            48_000,
            1.0,
            false,
        );
        assert!(full_probe_args
            .windows(2)
            .any(|w| w == ["-reconnect_on_network_error", "1"]));
        assert!(!full_probe_args.iter().any(|a| a == "-probesize"));
        assert!(!full_probe_args.iter().any(|a| a == "-analyzeduration"));
        assert!(!full_probe_args.iter().any(|a| a == "-fflags"));
    }

    #[test]
    fn failing_ffmpeg_sets_error_never_ended_and_prepare_switch_clears_state() {
        use ringbuf::traits::Split;
        use ringbuf::HeapRb;

        let ffmpeg = resolve_ffmpeg_bin();
        let has_ffmpeg = Command::new(&ffmpeg)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok();

        let audio_state = Arc::new(AudioSharedState::new(true));
        let (pcm_prod, _pcm_cons) = HeapRb::<TaggedStereoFrame>::new(4096).split();
        let controller = AudioDecoderController::spawn(pcm_prod, Arc::clone(&audio_state));

        if has_ffmpeg {
            let missing_path = std::env::temp_dir().join(format!(
                "zeflux_missing_audio_{}.opus",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&missing_path);

            // RemoteUrl routes directly through `decode_via_ffmpeg` so ffmpeg exits non-zero with 0 stdout bytes
            controller.load_and_play(
                AudioSource::RemoteUrl(missing_path.to_string_lossy().into_owned()),
                0.0,
                Some(180.0),
            );

            let deadline = Instant::now() + Duration::from_secs(4);
            let mut final_status = controller.status();
            while Instant::now() < deadline && final_status.0 == PlaybackState::Buffering {
                thread::sleep(Duration::from_millis(15));
                final_status = controller.status();
            }

            assert_eq!(
                final_status.0,
                PlaybackState::Error,
                "failing ffmpeg must transition to PlaybackState::Error, NEVER Ended (got {final_status:?})"
            );
            assert!(
                !controller.is_finished(),
                "failing ffmpeg must never report is_finished() == true"
            );
            assert!(
                final_status
                    .2
                    .as_deref()
                    .is_some_and(|msg| !msg.is_empty()),
                "error message should capture ffmpeg failure details: {final_status:?}"
            );

            // `prepare_switch()` synchronously clears Error -> Buffering and wipes error text
            controller.prepare_switch();
            let cleared = controller.status();
            assert_eq!(cleared.0, PlaybackState::Buffering);
            assert_eq!(cleared.1, 0.0);
            assert!(cleared.2.is_none());
            assert!(!controller.is_finished());
        }

        // `prepare_switch()` also synchronously clears stale Ended so next track never auto-skips
        controller.status.set_state(PlaybackState::Ended);
        assert!(controller.is_finished());
        controller.prepare_switch();
        let after_ended = controller.status();
        assert_eq!(after_ended.0, PlaybackState::Buffering);
        assert!(after_ended.2.is_none());
        assert!(!controller.is_finished());

        controller.shutdown();
    }
}
