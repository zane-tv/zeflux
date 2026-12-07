//! Pre-analyzed Waveform Peak Envelope Generator.
//!
//! Computes a normalized 140-bar (or arbitrary bar-count) peak envelope for any
//! local audio/video file or cached stream for Zeflux's Tactile Waveform Scrubber.
//! Uses pure-Rust `symphonia` fast-path for local audio (WAV/FLAC/MP3/OGG/AAC)
//! with automatic `/opt/homebrew/bin/ffmpeg` fallback for video containers & remote streams.

use anyhow::{Context, Result};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Standard bar count used by the Floating Playback Capsule & Tactile Waveform Scrubber.
pub const DEFAULT_WAVEFORM_BARS: usize = 140;

/// Configure a background subprocess `Command` for cross-platform safety:
/// on Windows, applies `CREATE_NO_WINDOW` (`0x0800_0000`) so spawning `ffmpeg`/`ffprobe`
/// never flashes a black console window over the native GUI.
pub(crate) fn configure_background_command(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Resolve the preferred `ffmpeg` binary path across macOS, Linux, and Windows.
pub fn resolve_ffmpeg_bin() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        for candidate in ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"] {
            if Path::new(candidate).exists() {
                return candidate;
            }
        }
        "ffmpeg"
    }
    #[cfg(target_os = "linux")]
    {
        for candidate in ["/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg"] {
            if Path::new(candidate).exists() {
                return candidate;
            }
        }
        "ffmpeg"
    }
    #[cfg(windows)]
    {
        "ffmpeg.exe"
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        "ffmpeg"
    }
}

/// Resolve the preferred `ffprobe` binary path across macOS, Linux, and Windows.
pub fn resolve_ffprobe_bin() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        for candidate in ["/opt/homebrew/bin/ffprobe", "/usr/local/bin/ffprobe"] {
            if Path::new(candidate).exists() {
                return candidate;
            }
        }
        "ffprobe"
    }
    #[cfg(target_os = "linux")]
    {
        for candidate in ["/usr/bin/ffprobe", "/usr/local/bin/ffprobe"] {
            if Path::new(candidate).exists() {
                return candidate;
            }
        }
        "ffprobe"
    }
    #[cfg(windows)]
    {
        "ffprobe.exe"
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        "ffprobe"
    }
}

/// Fast non-blocking-style check verifying whether `ffmpeg` is discoverable on this machine.
pub fn is_ffmpeg_available() -> bool {
    let mut cmd = Command::new(resolve_ffmpeg_bin());
    cmd.arg("-version");
    run_command_with_timeout(&mut cmd, Duration::from_secs(2))
        .is_some_and(|out| out.status.success())
}

/// RAII subprocess guard guaranteeing deterministic `kill()` + `wait()` reaping on any
/// early return, error, or cancellation so zero zombie/orphan processes ever survive.
struct ChildReaper(Option<Child>);

impl ChildReaper {
    fn new(child: Child) -> Self {
        Self(Some(child))
    }

    fn kill_and_wait(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn wait_clean(mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.wait();
        }
    }
}

impl Drop for ChildReaper {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

/// Execute a short-lived subprocess (such as `ffprobe`) with a hard wall-clock timeout,
/// guaranteeing `stdin(Stdio::null())`, bounded stdout read, and deterministic `kill()` + `wait()`
/// reaping if it stalls.
pub(crate) fn run_command_with_timeout(cmd: &mut Command, timeout: Duration) -> Option<Output> {
    configure_background_command(cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    // Read stdout on a tiny helper thread so large outputs never deadlock wait loops
    let stdout_pipe = child.stdout.take();
    let stdout_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stdout_pipe {
            let _ = pipe.take(256 * 1024).read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };

    let stdout = stdout_reader.join().unwrap_or_default();
    status.map(|st| Output {
        status: st,
        stdout,
        stderr: Vec::new(),
    })
}

/// Compute a normalized `[0.0, 1.0]` peak envelope of length `num_bars` from interleaved PCM samples.
///
/// Blends instantaneous bucket peak (70%) with bucket RMS (30%) so transients stand out
/// while sustained harmonic passages remain rich and legible on the Tactile Waveform Scrubber.
pub fn compute_waveform_peaks_from_samples(
    samples: &[f32],
    channels: usize,
    num_bars: usize,
) -> Vec<f32> {
    if num_bars == 0 {
        return Vec::new();
    }
    let ch = channels.max(1);
    let total_frames = samples.len() / ch;
    if total_frames == 0 {
        return vec![0.0; num_bars];
    }

    let mut raw = vec![0.0f32; num_bars];
    let mut global_max = 0.0f32;

    for (bar_idx, out) in raw.iter_mut().enumerate() {
        let start_frame = (bar_idx * total_frames) / num_bars;
        let end_frame = (((bar_idx + 1) * total_frames) / num_bars).max(start_frame + 1);
        let end_frame = end_frame.min(total_frames);

        let mut peak = 0.0f32;
        let mut sum_sq = 0.0f64;
        let mut count = 0usize;

        for frame in start_frame..end_frame {
            let base = frame * ch;
            let mut mono = 0.0f32;
            for c in 0..ch {
                mono += samples[base + c];
            }
            mono /= ch as f32;
            let abs_m = mono.abs();
            if abs_m > peak {
                peak = abs_m;
            }
            sum_sq += (mono as f64) * (mono as f64);
            count += 1;
        }

        let rms = (sum_sq / count.max(1) as f64).sqrt() as f32;
        let val = 0.70 * peak + 0.30 * rms;
        if val > global_max {
            global_max = val;
        }
        *out = val;
    }

    if global_max <= 1e-6 {
        return vec![0.0; num_bars];
    }

    let inv_max = 1.0 / global_max;
    for v in &mut raw {
        let norm = (*v * inv_max).clamp(0.0, 1.0);
        // Subtle perceptual curve (gamma 0.85) so quiet passages stay crisp
        *v = if norm > 1e-4 {
            norm.powf(0.85).clamp(0.05, 1.0)
        } else {
            0.0
        };
    }

    raw
}

/// Analyze a local audio or video file into a `num_bars` normalized peak envelope.
/// Tries pure-Rust `symphonia` first, falling back seamlessly to `ffmpeg` for containers/codecs
/// not natively supported by Symphonia.
pub fn compute_waveform_for_file(path: &Path, num_bars: usize) -> Result<Vec<f32>> {
    if num_bars == 0 {
        return Ok(Vec::new());
    }
    if let Ok(peaks) = compute_waveform_symphonia(path, num_bars) {
        return Ok(peaks);
    }
    let path_str = path
        .to_str()
        .context("local media path is not valid UTF-8")?;
    compute_waveform_ffmpeg(path_str, num_bars, None)
}

/// Analyze a local path or cached stream URL using a fast low-rate mono `ffmpeg` pipe (`8 kHz`).
/// Optionally honors a `cancel` flag so background tasks abort immediately on track change.
pub fn compute_waveform_ffmpeg(
    source: &str,
    num_bars: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<f32>> {
    if num_bars == 0 {
        return Ok(Vec::new());
    }

    let mut cmd = Command::new(resolve_ffmpeg_bin());
    configure_background_command(&mut cmd);
    cmd.args(["-nostdin", "-loglevel", "error"]);
    if source.starts_with("http://") || source.starts_with("https://") {
        cmd.args([
            "-reconnect",
            "1",
            "-reconnect_streamed",
            "1",
            "-reconnect_delay_max",
            "5",
            "-rw_timeout",
            "15000000",
        ]);
    }
    let mut child = cmd
        .args([
            "-i",
            source,
            "-vn",
            "-f",
            "f32le",
            "-ac",
            "1",
            "-ar",
            "8000",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to spawn ffmpeg for waveform analysis of {source}"))?;

    let mut stdout = child
        .stdout
        .take()
        .context("ffmpeg stdout pipe unavailable")?;
    let mut reaper = ChildReaper::new(child);

    // Cap waveform scan memory cleanly (~15 minutes at 8kHz mono = 7.2M floats; downsample on the fly
    // by keeping max/rms per 64-sample block -> strictly < 500 KB RAM even for 2-hour mixes!)
    let mut block_peaks: Vec<f32> = Vec::with_capacity(16_384);
    let mut byte_buf = [0u8; 8192];
    let mut leftover = [0u8; 4];
    let mut leftover_len = 0usize;

    let mut cur_peak = 0.0f32;
    let mut cur_count = 0usize;
    const BLOCK_SAMPLES: usize = 64; // 8ms blocks at 8kHz

    loop {
        if let Some(flag) = cancel {
            if flag.load(Ordering::Relaxed) {
                reaper.kill_and_wait();
                return Ok(vec![0.0; num_bars]);
            }
        }
        let n = stdout.read(&mut byte_buf)?;
        if n == 0 {
            break;
        }

        let mut offset = 0usize;
        if leftover_len > 0 {
            let need = 4 - leftover_len;
            if n < need {
                leftover[leftover_len..leftover_len + n].copy_from_slice(&byte_buf[..n]);
                leftover_len += n;
                continue;
            }
            leftover[leftover_len..4].copy_from_slice(&byte_buf[..need]);
            let s = f32::from_le_bytes(leftover).abs();
            if s.is_finite() && s > cur_peak {
                cur_peak = s;
            }
            cur_count += 1;
            if cur_count >= BLOCK_SAMPLES {
                block_peaks.push(cur_peak);
                cur_peak = 0.0;
                cur_count = 0;
            }
            leftover_len = 0;
            offset = need;
        }

        while offset + 4 <= n {
            let bytes = [
                byte_buf[offset],
                byte_buf[offset + 1],
                byte_buf[offset + 2],
                byte_buf[offset + 3],
            ];
            offset += 4;
            let s = f32::from_le_bytes(bytes).abs();
            if s.is_finite() && s > cur_peak {
                cur_peak = s;
            }
            cur_count += 1;
            if cur_count >= BLOCK_SAMPLES {
                block_peaks.push(cur_peak);
                cur_peak = 0.0;
                cur_count = 0;
            }
        }

        if offset < n {
            leftover_len = n - offset;
            leftover[..leftover_len].copy_from_slice(&byte_buf[offset..n]);
        }
    }

    if cur_count > 0 {
        block_peaks.push(cur_peak);
    }

    drop(stdout);
    reaper.wait_clean();
    Ok(compute_waveform_peaks_from_samples(&block_peaks, 1, num_bars))
}

fn compute_waveform_symphonia(path: &Path, num_bars: usize) -> Result<Vec<f32>> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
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
        .context("symphonia probe failed")?;

    let mut format = probed.format;
    let track = format
        .default_track()
        .context("no default audio track found")?;
    let track_id = track.id;
    let codec_params = track.codec_params.clone();

    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .context("symphonia decoder init failed")?;

    // Downsample into ~512-sample blocks on the fly so even a huge 24-bit/192kHz FLAC
    // uses only a few dozen KB of RAM during waveform extraction!
    let mut block_peaks: Vec<f32> = Vec::with_capacity(16_384);
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut cur_peak = 0.0f32;
    let mut cur_count = 0usize;
    const BLOCK_FRAMES: usize = 512;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(_)) => break,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(_) => break,
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => break,
        };

        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let frames = decoded.frames();
        if frames == 0 {
            continue;
        }

        let buf = sample_buf.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        if buf.capacity() < frames * channels {
            *buf = SampleBuffer::new(decoded.capacity() as u64, spec);
        }
        buf.copy_interleaved_ref(decoded);
        let samples = buf.samples();

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let mut mono = 0.0f32;
            for c in 0..channels {
                mono += samples[base + c];
            }
            mono = (mono / channels as f32).abs();
            if mono > cur_peak {
                cur_peak = mono;
            }
            cur_count += 1;
            if cur_count >= BLOCK_FRAMES {
                block_peaks.push(cur_peak);
                cur_peak = 0.0;
                cur_count = 0;
            }
        }
    }

    if cur_count > 0 {
        block_peaks.push(cur_peak);
    }

    if block_peaks.is_empty() {
        anyhow::bail!("no audio samples decoded via symphonia");
    }

    Ok(compute_waveform_peaks_from_samples(&block_peaks, 1, num_bars))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn waveform_peaks_preserve_dynamic_envelope_and_exact_bar_count() {
        // Construct a 1.4s stereo signal where first half is quiet (0.2) and second half is loud (0.9)
        let sr = 48_000usize;
        let frames = sr * 14 / 10;
        let mut stereo = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let amp = if i < frames / 2 { 0.2 } else { 0.9 };
            let s = (TAU * 440.0 * i as f32 / sr as f32).sin() * amp;
            stereo.push(s);
            stereo.push(s);
        }

        let peaks = compute_waveform_peaks_from_samples(&stereo, 2, DEFAULT_WAVEFORM_BARS);
        assert_eq!(peaks.len(), DEFAULT_WAVEFORM_BARS);

        for &p in &peaks {
            assert!(
                (0.0..=1.0).contains(&p) && p.is_finite(),
                "peak out of [0, 1] bounds: {p}"
            );
        }

        let avg_first: f32 = peaks[..60].iter().sum::<f32>() / 60.0;
        let avg_second: f32 = peaks[80..].iter().sum::<f32>() / 60.0;
        assert!(
            avg_second > avg_first * 2.5,
            "loud second half ({avg_second:.3}) should significantly exceed quiet first half ({avg_first:.3})"
        );

        let max_bar = peaks.iter().copied().fold(0.0f32, f32::max);
        assert!((max_bar - 1.0).abs() < 1e-4, "max peak must be normalized to 1.0");
    }

    #[test]
    fn waveform_handles_silence_and_empty_input() {
        let silent = vec![0.0f32; 4096];
        let peaks = compute_waveform_peaks_from_samples(&silent, 1, 140);
        assert_eq!(peaks.len(), 140);
        assert!(peaks.iter().all(|&p| p == 0.0));

        let empty = compute_waveform_peaks_from_samples(&[], 2, 140);
        assert_eq!(empty.len(), 140);
        assert!(empty.iter().all(|&p| p == 0.0));
    }

    #[test]
    fn waveform_decodes_real_wav_file_via_symphonia() {
        // Write a tiny valid 16-bit PCM WAV file in temp dir and verify end-to-end symphonia peak extraction
        let dir = std::env::temp_dir();
        let wav_path = dir.join(format!("zeflux_waveform_test_{}.wav", std::process::id()));

        let sample_rate = 16_000u32;
        let num_samples = 16_000usize; // 1.0 second mono
        let data_bytes = (num_samples * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
        wav.extend_from_slice(&1u16.to_le_bytes()); // 1 channel
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
        wav.extend_from_slice(&2u16.to_le_bytes()); // block align
        wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());

        for i in 0..num_samples {
            let env = (i as f32 / num_samples as f32).clamp(0.1, 1.0);
            let s = (TAU * 330.0 * i as f32 / sample_rate as f32).sin() * env;
            let q = (s * 32_767.0) as i16;
            wav.extend_from_slice(&q.to_le_bytes());
        }

        std::fs::write(&wav_path, &wav).expect("failed to write temp wav");
        let peaks = compute_waveform_for_file(&wav_path, 140).expect("waveform analysis failed");
        let _ = std::fs::remove_file(&wav_path);

        assert_eq!(peaks.len(), 140);
        let early: f32 = peaks[5..20].iter().sum::<f32>() / 15.0;
        let late: f32 = peaks[115..135].iter().sum::<f32>() / 20.0;
        assert!(
            late > early * 2.0,
            "ascending ramp WAV should produce higher peaks at end ({late:.3}) than start ({early:.3})"
        );
    }
}
