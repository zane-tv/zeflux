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
use std::time::Duration;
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
            cvar.notify_all();
        }
        self.kill_active_child_now();
        let _ = self.audio_state.advance_playback_epoch(0.0);
        self.status.reset_status(PlaybackState::Buffering, 0.0);
    }

    /// Start decoding a new source from `start_sec`.
    pub fn load_and_play(
        &self,
        source: AudioSource,
        start_sec: f64,
        hint_duration_sec: Option<f64>,
    ) {
        let speed = self.audio_state.playback_speed();
        self.status.reset_status(
            PlaybackState::Buffering,
            hint_duration_sec.unwrap_or(0.0).max(0.0),
        );
        {
            let (lock, cvar) = &*self.command;
            let mut cmd = lock.lock();
            let next_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cmd.source = Some(source);
            cmd.start_sec = start_sec.max(0.0);
            cmd.speed = speed;
            cmd.hint_duration_sec = hint_duration_sec;
            cmd.seq = next_seq;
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
            cvar.notify_all();
        }
        self.kill_active_child_now();
        let _ = self.audio_state.advance_playback_epoch(0.0);
        self.status.reset_status(PlaybackState::Stopped, 0.0);
    }

    pub fn set_playing(&self, playing: bool) {
        self.audio_state
            .is_playing
            .store(playing, Ordering::Release);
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
                // Drain remaining buffered PCM smoothly before marking Ended
                while pcm_prod.occupied_len() > 0 {
                    if stop_flag.load(Ordering::Acquire)
                        || command_seq.load(Ordering::Acquire) != handled_seq
                    {
                        break;
                    }
                    thread::sleep(Duration::from_millis(12));
                }
                if !stop_flag.load(Ordering::Acquire)
                    && command_seq.load(Ordering::Acquire) == handled_seq
                {
                    audio_state.is_playing.store(false, Ordering::Release);
                    status.set_state(PlaybackState::Ended);
                }
            }
            Ok(false) => {
                // Interrupted cleanly by seek or track change
            }
            Err(err) => {
                warn!(error = %err, "audio decode failed");
                audio_state.is_playing.store(false, Ordering::Release);
                status.set_error(err);
            }
        }
    }
}

/// Push epoch-tagged 48 kHz stereo frames into the lock-free SPSC ringbuffer with responsive backpressure.
/// Returns `false` if interrupted by a newer command or shutdown.
fn push_frames_with_backpressure(
    pcm_prod: &mut HeapProd<TaggedStereoFrame>,
    mut slice: &[TaggedStereoFrame],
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
            thread::sleep(Duration::from_millis(3));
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

    status.set_state(if audio_state.is_playing.load(Ordering::Relaxed) {
        PlaybackState::Playing
    } else {
        PlaybackState::Paused
    });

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

    loop {
        if stop_flag.load(Ordering::Acquire) || command_seq.load(Ordering::Acquire) != expected_seq
        {
            return Ok(false);
        }

        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(_)) => return Ok(true),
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

        if !push_frames_with_backpressure(
            pcm_prod,
            &frame_out,
            command_seq,
            expected_seq,
            stop_flag,
        ) {
            return Ok(false);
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

pub(crate) fn build_audio_ffmpeg_args(
    source: &str,
    start_sec: f64,
    target_sample_rate: u32,
    speed: f32,
) -> Vec<String> {
    let mut args = vec![
        "-nostdin".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
    ];

    if is_remote_http_source(source) {
        args.extend([
            "-reconnect".to_string(),
            "1".to_string(),
            "-reconnect_streamed".to_string(),
            "1".to_string(),
            "-reconnect_delay_max".to_string(),
            "5".to_string(),
            "-rw_timeout".to_string(),
            "15000000".to_string(),
            "-user_agent".to_string(),
            HTTP_USER_AGENT.to_string(),
            // Low-latency audio startup: emit first PCM samples within ~80-150ms instead of multi-MB probing
            "-probesize".to_string(),
            "32768".to_string(),
            "-analyzeduration".to_string(),
            "0".to_string(),
            "-fflags".to_string(),
            "+nobuffer+discardcorrupt".to_string(),
        ]);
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

fn spawn_audio_ffmpeg(
    source: &str,
    start_sec: f64,
    target_sample_rate: u32,
    speed: f32,
) -> std::io::Result<Child> {
    let args = build_audio_ffmpeg_args(source, start_sec, target_sample_rate, speed);
    let mut cmd = Command::new(resolve_ffmpeg_bin());
    configure_background_command(&mut cmd);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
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

    let target_sr = audio_state.sample_rate();
    let mut child = spawn_audio_ffmpeg(source, start_sec, target_sr, speed)
        .map_err(|e| format!("failed to spawn ffmpeg audio decoder: {e}"))?;

    let mut stdout = match child.stdout.take() {
        Some(pipe) => pipe,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("ffmpeg audio stdout pipe unavailable".to_string());
        }
    };
    if let Some(mut stale) = active_child.lock().replace(child) {
        let _ = stale.kill();
        let _ = stale.wait();
    }

    // RAII guard ensures active_child is deterministically killed & reaped on ANY exit path
    struct SharedChildReaper<'a> {
        slot: &'a Mutex<Option<Child>>,
        clean_eof: bool,
    }
    impl Drop for SharedChildReaper<'_> {
        fn drop(&mut self) {
            if let Some(mut c) = self.slot.lock().take() {
                if !self.clean_eof {
                    let _ = c.kill();
                }
                let _ = c.wait();
            }
        }
    }
    let mut child_guard = SharedChildReaper {
        slot: active_child,
        clean_eof: false,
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
                return Err(format!("ffmpeg pipe read error: {e}"));
            }
        };

        if !marked_playing {
            marked_playing = true;
            status.set_state(if audio_state.is_playing.load(Ordering::Relaxed) {
                PlaybackState::Playing
            } else {
                PlaybackState::Paused
            });
        }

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

        if !frames_chunk.is_empty()
            && !push_frames_with_backpressure(
                pcm_prod,
                &frames_chunk,
                command_seq,
                expected_seq,
                stop_flag,
            )
        {
            break false;
        }
    };

    child_guard.clean_eof = completed;
    drop(stdout);
    drop(child_guard);
    Ok(completed)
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
}
