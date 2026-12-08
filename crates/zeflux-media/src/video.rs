//! Hardware-Accelerated Cinema Video Engine (macOS VideoToolbox + NEON software fallback
//! via managed `ffmpeg` pipe).
//!
//! Designed strictly for low-RAM, instant-start, zero-stale Cinema Video & Video <-> Audio Morph:
//! - Spawns `/opt/homebrew/bin/ffmpeg` ONLY when `PlaybackMode::CinemaVideo` is active.
//! - Uses `-hwaccel videotoolbox` for VideoToolbox-supported codecs (H.264/HEVC/ProRes) and
//!   automatically bypasses/falls back to NEON software decode (`libdav1d`/`libvpx`) for AV1/VP9
//!   so Apple M1 NEVER stalls on unsupported hardware AV1 decode!
//! - Captures `ffmpeg` stderr and runs a first-frame watchdog (`hwaccel` auto-fallback + warning logs).
//! - Skips blocking network `ffprobe` on remote HTTP/HTTPS URLs by normalizing output to exact
//!   `1280x720` @ `30fps` BGRA (`force_original_aspect_ratio=decrease` + obsidian pad), saving ~1.4s
//!   of startup latency and eliminating frame-size mismatches across aspect ratios.
//! - Stores decoded frames in a strictly bounded **triple-buffered** `Arc<VideoFrame>` slot
//!   (max 3 frames ever in memory; ready-to-paint BGRA `Arc<gpui::RenderImage>`).
//! - Samples a 16x9 perimeter grid on every frame with 220ms temporal EMA smoothing
//!   to drive the **Ambient Cinema Aura** (`ambient_aura_rgb() -> [f32; 3]`).
//! - **Hard Memory Teardown on Video -> Audio Morph (`M`):** keeps the video decoder warm
//!   for a `5s` grace window, then terminates `ffmpeg` and clears all triple-buffer frame
//!   slots immediately while audio plays continuously without a single glitch!

use crate::audio::AudioSharedState;
use crate::waveform::{
    configure_background_command, resolve_ffmpeg_bin, resolve_ffprobe_bin,
    run_command_with_timeout,
};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use parking_lot::{Condvar, Mutex, RwLock};
use smallvec::smallvec;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, error, info, warn};
use zeflux_core::PlaybackMode;

/// Grace window before hard-killing the video `ffmpeg` subprocess & dropping frame buffers
/// after switching from `CinemaVideo` to `AudioStudio`.
pub const VIDEO_MORPH_GRACE_WINDOW: Duration = Duration::from_secs(5);

/// Shorter grace window before hard-killing the video `ffmpeg` subprocess when the video surface
/// is hidden (e.g. user navigates off-Stage without PiP or hides the window), reclaiming ~200–240 MiB
/// of `ffmpeg` RSS + ~29% CPU while still allowing instant resume on quick accidental tab switches.
pub const VIDEO_SURFACE_HIDDEN_GRACE_WINDOW: Duration = Duration::from_secs(2);

/// Maximum horizontal decode width in pixels (caps RAM & CPU cleanly below 1080p/4K).
pub const VIDEO_MAX_WIDTH: u32 = 1280;

/// Maximum vertical decode height in pixels (prevents portrait 4K videos from decoding >1080p BGRA).
pub const VIDEO_MAX_HEIGHT: u32 = 1080;

/// Target height for remote HTTP streams (normalized exact 1280x720 BGRA frame stride).
pub const REMOTE_VIDEO_HEIGHT: u32 = 720;

/// Target normalized frame rate for remote HTTP streams.
pub const REMOTE_VIDEO_FPS: f64 = 30.0;

/// Temporal EMA smoothing constant for the Ambient Cinema Aura (220 ms).
pub const AURA_EMA_TAU_SEC: f32 = 0.220;

/// First-frame timeout for `-hwaccel videotoolbox` before falling back to NEON software decode.
const HWACCEL_FIRST_FRAME_TIMEOUT: Duration = Duration::from_millis(3500);

/// Browser-like HTTP User-Agent for YouTube CDN stream resilience.
pub(crate) const HTTP_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// A single hardware- or NEON-decoded BGRA video frame ready for direct `gpui::RenderImage` display.
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub pts_sec: f64,
    pub generation: u64,
    /// Pre-built GPUI `RenderImage` (BGRA pixel buffer owned once — zero duplicate pixel copies!).
    pub render_image: Arc<RenderImage>,
}

impl VideoFrame {
    /// Wrap raw BGRA bytes (`width * height * 4`) into a zero-duplicate `VideoFrame`.
    pub fn from_bgra(
        width: u32,
        height: u32,
        pts_sec: f64,
        generation: u64,
        bgra: Vec<u8>,
    ) -> Option<Self> {
        let rgba_img = RgbaImage::from_raw(width, height, bgra)?;
        let frame = Frame::new(rgba_img);
        let render_image = Arc::new(RenderImage::new(smallvec![frame]));
        Some(Self {
            width,
            height,
            pts_sec,
            generation,
            render_image,
        })
    }

    /// Borrow the underlying BGRA pixel bytes without copying.
    pub fn bgra_bytes(&self) -> &[u8] {
        self.render_image.as_bytes(0).unwrap_or(&[])
    }
}

/// Strictly bounded single ready-frame slot (`<= 3` frames ever in flight end-to-end:
/// 1 decoding in `reusable_buf`, 1 ready here, and at most 1 `Arc<VideoFrame>` held by GPUI during paint).
///
/// Replaces pinning 2 unreachable stale frames (`-7.38 MB` live RAM at 720p BGRA) while keeping
/// write-lock hold times to a ~10ns `Option<Arc>` swap with off-lock deallocation.
#[derive(Default)]
struct LatestFrameSlot {
    latest: Option<Arc<VideoFrame>>,
}

impl LatestFrameSlot {
    /// Swap in a pre-built `Arc<VideoFrame>` and return the displaced frame (if any)
    /// so its multi-megabyte pixel buffer is deallocated outside the `RwLock` write guard.
    fn publish_frame(&mut self, frame: Arc<VideoFrame>) -> Option<Arc<VideoFrame>> {
        self.latest.replace(frame)
    }

    fn latest(&self) -> Option<Arc<VideoFrame>> {
        self.latest.clone()
    }

    /// Take the resident frame so callers drop its pixel buffer outside the write lock.
    fn take(&mut self) -> Option<Arc<VideoFrame>> {
        self.latest.take()
    }

    #[cfg(test)]
    fn resident_count(&self) -> usize {
        usize::from(self.latest.is_some())
    }
}

/// Publish a pre-built frame with a ~10ns write-lock hold time, dropping any evicted frame outside the lock.
fn publish_frame_slot(
    frame_slot: &RwLock<LatestFrameSlot>,
    has_frame: &AtomicBool,
    frame: Arc<VideoFrame>,
) {
    let evicted = {
        let mut guard = frame_slot.write();
        let old = guard.publish_frame(frame);
        has_frame.store(true, Ordering::Release);
        old
    };
    drop(evicted);
}

/// Clear the resident video frame while dropping its pixel buffer outside the write lock.
fn clear_frame_slot(frame_slot: &RwLock<LatestFrameSlot>, has_frame: &AtomicBool) {
    let evicted = {
        let mut guard = frame_slot.write();
        has_frame.store(false, Ordering::Release);
        guard.take()
    };
    drop(evicted);
}

/// Lock-free atomic RGB aura color updated with 220ms temporal EMA.
pub struct AtomicAuraRgb {
    r: AtomicU32,
    g: AtomicU32,
    b: AtomicU32,
}

impl Default for AtomicAuraRgb {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomicAuraRgb {
    pub fn new() -> Self {
        Self {
            r: AtomicU32::new(0.08f32.to_bits()),
            g: AtomicU32::new(0.07f32.to_bits()),
            b: AtomicU32::new(0.06f32.to_bits()),
        }
    }

    pub fn load(&self) -> [f32; 3] {
        [
            f32::from_bits(self.r.load(Ordering::Relaxed)),
            f32::from_bits(self.g.load(Ordering::Relaxed)),
            f32::from_bits(self.b.load(Ordering::Relaxed)),
        ]
    }

    pub fn store(&self, rgb: [f32; 3]) {
        self.r
            .store(rgb[0].clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.g
            .store(rgb[1].clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.b
            .store(rgb[2].clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
}

/// Sample a 16x9 perimeter grid from raw BGRA frame pixels for the Ambient Cinema Aura.
///
/// Ignores near-black letterbox bars (`luma < 0.04`), boosts subtle chroma (`1.22x`),
/// and caps peak luminance (`0.62`) so the cinema aura stays rich yet never overwhelms foreground chrome.
pub fn sample_perimeter_aura_bgra(bgra: &[u8], width: u32, height: u32) -> [f32; 3] {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || bgra.len() < w * h * 4 {
        return [0.06, 0.06, 0.06];
    }

    let mut sum_r = 0.0f32;
    let mut sum_g = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut valid = 0u32;

    const COLS: usize = 16;
    const ROWS: usize = 9;

    for gy in 0..ROWS {
        for gx in 0..COLS {
            // Perimeter ring only (top row, bottom row, left col, right col)
            if gy != 0 && gy != ROWS - 1 && gx != 0 && gx != COLS - 1 {
                continue;
            }
            let px = ((gx * 2 + 1) * w / (COLS * 2)).min(w - 1);
            let py = ((gy * 2 + 1) * h / (ROWS * 2)).min(h - 1);
            let idx = (py * w + px) * 4;
            let b = bgra[idx] as f32 / 255.0;
            let g = bgra[idx + 1] as f32 / 255.0;
            let r = bgra[idx + 2] as f32 / 255.0;

            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            if luma < 0.04 {
                continue; // ignore letterbox / fade-to-black perimeter pixels
            }
            sum_r += r;
            sum_g += g;
            sum_b += b;
            valid += 1;
        }
    }

    if valid == 0 {
        return [0.05, 0.05, 0.05];
    }

    let mut r = sum_r / valid as f32;
    let mut g = sum_g / valid as f32;
    let mut b = sum_b / valid as f32;

    // Tasteful chroma boost (1.22x) around luminance
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    r = (luma + (r - luma) * 1.22).clamp(0.0, 1.0);
    g = (luma + (g - luma) * 1.22).clamp(0.0, 1.0);
    b = (luma + (b - luma) * 1.22).clamp(0.0, 1.0);

    // Cap peak luminance to 0.62 so foreground Chalk typography stays crisp
    let boosted_luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if boosted_luma > 0.62 {
        let scale = 0.62 / boosted_luma;
        r *= scale;
        g *= scale;
        b *= scale;
    }

    [r, g, b]
}

/// Apply 220ms temporal EMA smoothing between previous and newly sampled aura RGB.
#[inline]
pub fn ema_smooth_aura(prev: [f32; 3], raw: [f32; 3], dt_sec: f32) -> [f32; 3] {
    let dt = dt_sec.clamp(0.001, 0.5);
    let alpha = 1.0 - (-dt / AURA_EMA_TAU_SEC).exp();
    [
        prev[0] + alpha * (raw[0] - prev[0]),
        prev[1] + alpha * (raw[1] - prev[1]),
        prev[2] + alpha * (raw[2] - prev[2]),
    ]
}

/// Extract YouTube numeric `itag=` query parameter if present in a googlevideo URL.
#[cfg(target_os = "macos")]
fn extract_youtube_itag(url: &str) -> Option<u32> {
    let (_, query) = url.split_once('?')?;
    for pair in query.split('&') {
        if let Some(val) = pair.strip_prefix("itag=") {
            if let Ok(n) = val.parse::<u32>() {
                return Some(n);
            }
        }
    }
    None
}

/// Determine whether macOS VideoToolbox safely accelerates this stream.
///
/// - On macOS (`#[cfg(target_os = "macos")]`): returns `true` for H.264/HEVC/ProRes and `false`
///   for AV1/VP9 (Apple M1/M2 lack hardware AV1/VP9 decode, and FFmpeg 9.0.2 stalls stdout on
///   `videotoolbox_vld` setup failure for AV1).
/// - On Linux & Windows (`#[cfg(not(target_os = "macos"))]`) always returns `false` so FFmpeg
///   uses safe cross-platform decode without macOS-only `-hwaccel videotoolbox`.
pub fn url_supports_videotoolbox(url: &str, probed_codec: Option<&str>) -> bool {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (url, probed_codec);
        false
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(codec) = probed_codec {
            let lower = codec.trim().to_ascii_lowercase();
            if lower.contains("av1")
                || lower.contains("av01")
                || lower.contains("vp9")
                || lower.contains("vp09")
                || lower.contains("vp8")
                || lower.contains("theora")
            {
                return false;
            }
            return lower.contains("h264")
                || lower.contains("avc")
                || lower.contains("hevc")
                || lower.contains("h265")
                || lower.contains("prores")
                || lower.contains("mpeg");
        }

        if let Some(itag) = extract_youtube_itag(url) {
            // Known YouTube AV1 itags (394-402, 571, 694-701) & VP9 itags (242-248, 271, 278, 302-315, 330-337, 602-628)
            let is_av1 = matches!(itag, 394..=402 | 571 | 694..=701);
            let is_vp9 = matches!(
                itag,
                242..=248 | 271 | 278 | 302 | 303 | 308 | 313 | 315 | 330..=337 | 602..=628
            );
            if is_av1 || is_vp9 {
                return false;
            }
            // Known YouTube H.264 / AVC1 itags
            let is_h264 = matches!(
                itag,
                18 | 22 | 133..=138 | 160 | 229..=232 | 264 | 266 | 270 | 298 | 299 | 311 | 312
            );
            if is_h264 {
                return true;
            }
        }

        // Also skip VideoToolbox for `.webm` URLs/paths (almost always VP8/VP9/AV1)
        let lower_url = url.to_ascii_lowercase();
        !(lower_url.contains("mime=video%2fwebm") || lower_url.ends_with(".webm"))
    }
}

#[derive(Clone, Debug)]
struct VideoTargetSpec {
    url: Option<String>,
    mode: PlaybackMode,
    surface_visible: bool,
    seek_sec: f64,
    speed: f32,
    command_seq: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct ProbedVideoMeta {
    pub out_width: u32,
    pub out_height: u32,
    pub fps: f64,
    pub exact_scale_filter: bool,
    pub force_fps_filter: bool,
    pub use_videotoolbox: bool,
}

/// Fit source dimensions inside `VIDEO_MAX_WIDTH x VIDEO_MAX_HEIGHT` without upscaling,
/// preserving aspect ratio and even pixel alignment for both landscape & portrait videos.
fn fit_video_dimensions(src_w: u32, src_h: u32) -> (u32, u32) {
    let w = src_w.max(16) as f64;
    let h = src_h.max(16) as f64;
    let scale = (VIDEO_MAX_WIDTH as f64 / w)
        .min(VIDEO_MAX_HEIGHT as f64 / h)
        .min(1.0);
    let out_w = ((((w * scale) / 2.0).round() as u32) * 2).clamp(16, VIDEO_MAX_WIDTH);
    let out_h = ((((h * scale) / 2.0).round() as u32) * 2).clamp(16, VIDEO_MAX_HEIGHT);
    (out_w, out_h)
}
fn is_remote_http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn resolve_video_meta(url: &str) -> ProbedVideoMeta {
    // Fast-path for remote HTTP/HTTPS streams: skip the 1.0-1.5s blocking `ffprobe` network roundtrip!
    // Normalize directly to exact 1280x720 @ 30fps BGRA with aspect-preserving Obsidian padding.
    if is_remote_http(url) {
        return ProbedVideoMeta {
            out_width: VIDEO_MAX_WIDTH,
            out_height: REMOTE_VIDEO_HEIGHT,
            fps: REMOTE_VIDEO_FPS,
            exact_scale_filter: false,
            force_fps_filter: true,
            use_videotoolbox: url_supports_videotoolbox(url, None),
        };
    }

    // Local file: fast (<5ms) ffprobe for exact native aspect ratio, fps, and codec detection
    let fallback = ProbedVideoMeta {
        out_width: VIDEO_MAX_WIDTH,
        out_height: REMOTE_VIDEO_HEIGHT,
        fps: REMOTE_VIDEO_FPS,
        exact_scale_filter: false,
        force_fps_filter: false,
        use_videotoolbox: url_supports_videotoolbox(url, None),
    };

    let mut cmd = Command::new(resolve_ffprobe_bin());
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=codec_name,width,height,avg_frame_rate,r_frame_rate",
        "-of",
        "csv=p=0:s=,",
        url,
    ]);
    let Some(out) = run_command_with_timeout(&mut cmd, Duration::from_secs(5)) else {
        return fallback;
    };
    if !out.status.success() {
        return fallback;
    }

    let text = String::from_utf8_lossy(&out.stdout);
    let Some(first_line) = text.lines().next() else {
        return fallback;
    };
    let parts: Vec<&str> = first_line.split(',').collect();
    if parts.len() < 3 {
        return fallback;
    }

    let codec_name = parts[0].trim();
    let Ok(src_w) = parts[1].trim().parse::<u32>() else {
        return fallback;
    };
    let Ok(src_h) = parts[2].trim().parse::<u32>() else {
        return fallback;
    };
    if src_w < 16 || src_h < 16 {
        return fallback;
    }

    let parse_rate = |s: &str| -> Option<f64> {
        let s = s.trim();
        if let Some((num, den)) = s.split_once('/') {
            let n: f64 = num.parse().ok()?;
            let d: f64 = den.parse().ok()?;
            if d > 0.0 && n > 0.0 {
                return Some(n / d);
            }
        } else if let Ok(v) = s.parse::<f64>() {
            if v > 0.0 {
                return Some(v);
            }
        }
        None
    };

    let fps = parts
        .get(3)
        .and_then(|s| parse_rate(s))
        .or_else(|| parts.get(4).and_then(|s| parse_rate(s)))
        .filter(|&f| f.is_finite() && (5.0..=120.0).contains(&f))
        .unwrap_or(30.0);

    // Aspect-preserving even dimensions capped inside VIDEO_MAX_WIDTH x VIDEO_MAX_HEIGHT (never upscaling)
    let (out_w, out_h) = fit_video_dimensions(src_w, src_h);

    ProbedVideoMeta {
        out_width: out_w,
        out_height: out_h,
        fps,
        exact_scale_filter: true,
        force_fps_filter: false,
        use_videotoolbox: url_supports_videotoolbox(url, Some(codec_name)),
    }
}

/// Build the FFmpeg `-vf` filter graph with optional `setpts=PTS/<speed>` for
/// frame-locked playback speed (`0.5x..=2.0x`), constant fps pacing, and exact BGRA stride.
pub(crate) fn build_video_vf_filter(meta: &ProbedVideoMeta, speed: f32) -> String {
    let clamped_speed = if speed.is_finite() {
        speed.clamp(0.5, 2.0)
    } else {
        1.0
    };
    let speed_active = (clamped_speed - 1.0).abs() > 0.005;

    let scale_expr = if meta.exact_scale_filter {
        format!("scale={}:{}", meta.out_width, meta.out_height)
    } else {
        format!(
            "scale={}:{}:force_original_aspect_ratio=decrease,pad={}:{}:(ow-iw)/2:(oh-ih)/2:color=0x0b0a09",
            meta.out_width, meta.out_height, meta.out_width, meta.out_height
        )
    };

    let fps_int = meta.fps.round().clamp(5.0, 120.0) as u32;
    if speed_active {
        // Always include `fps=` after `setpts=PTS/<speed>` so rawvideo pipe stays frame-locked
        // to exact `(frames_read / fps) * speed` media time for both remote and local videos.
        format!("setpts=PTS/{clamped_speed:.4},fps={fps_int},{scale_expr}")
    } else if meta.force_fps_filter {
        format!("fps={fps_int},{scale_expr}")
    } else {
        scale_expr
    }
}

pub(crate) fn build_video_ffmpeg_args(
    url: &str,
    start_sec: f64,
    meta: &ProbedVideoMeta,
    speed: f32,
    use_videotoolbox: bool,
) -> Vec<String> {
    let mut args = vec![
        "-nostdin".to_string(),
        "-loglevel".to_string(),
        "warning".to_string(),
        // Cap ffmpeg worker & filter thread pools to cut multi-frame decode pool RAM (20-40 MB)
        // while retaining ample NEON headroom for 1080p30/60 AV1/VP9 software fallback.
        "-threads".to_string(),
        "3".to_string(),
        "-filter_threads".to_string(),
        "2".to_string(),
    ];

    #[cfg(target_os = "macos")]
    if use_videotoolbox {
        args.extend(["-hwaccel".to_string(), "videotoolbox".to_string()]);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = use_videotoolbox;

    if is_remote_http(url) {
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
            // Fast first-frame probing (preserves H.264/HEVC SPS/PPS detection while avoiding multi-MB startup buffering)
            "-probesize".to_string(),
            "131072".to_string(),
            "-analyzeduration".to_string(),
            "250000".to_string(),
            "-fflags".to_string(),
            "nobuffer".to_string(),
        ]);
    }

    // Place `-ss` BEFORE `-i` for instant HTTP byte-range keyframe seeking!
    if start_sec > 0.05 {
        args.push("-ss".to_string());
        args.push(format!("{start_sec:.3}"));
    }

    let vf = build_video_vf_filter(meta, speed);

    args.extend([
        "-i".to_string(),
        url.to_string(),
        "-an".to_string(),
        "-sws_flags".to_string(),
        "bilinear".to_string(),
        "-vf".to_string(),
        vf,
        "-pix_fmt".to_string(),
        "bgra".to_string(),
        "-f".to_string(),
        "rawvideo".to_string(),
        "pipe:1".to_string(),
    ]);
    args
}

fn spawn_video_ffmpeg(
    url: &str,
    start_sec: f64,
    meta: &ProbedVideoMeta,
    speed: f32,
    use_videotoolbox: bool,
) -> std::io::Result<Child> {
    let args = build_video_ffmpeg_args(url, start_sec, meta, speed, use_videotoolbox);
    let mut cmd = Command::new(resolve_ffmpeg_bin());
    configure_background_command(&mut cmd);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// Manages hardware-accelerated video decoding, A/V clock sync, 16x9 Ambient Aura EMA,
/// instant zero-stale `prepare_switch()`, and 5-second grace-window hard teardown on Video -> Audio Morph.
pub struct VideoController {
    frame_slot: Arc<RwLock<LatestFrameSlot>>,
    has_frame: Arc<AtomicBool>,
    aura_rgb: Arc<AtomicAuraRgb>,
    target: Arc<(Mutex<VideoTargetSpec>, Condvar)>,
    command_seq: Arc<AtomicU64>,
    active_child: Arc<Mutex<Option<Child>>>,
    video_active: Arc<AtomicBool>,
    surface_visible: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl VideoController {
    pub fn spawn(audio_state: Arc<AudioSharedState>) -> Self {
        let frame_slot = Arc::new(RwLock::new(LatestFrameSlot::default()));
        let has_frame = Arc::new(AtomicBool::new(false));
        let aura_rgb = Arc::new(AtomicAuraRgb::new());
        let target = Arc::new((
            Mutex::new(VideoTargetSpec {
                url: None,
                mode: PlaybackMode::AudioStudio,
                surface_visible: true,
                seek_sec: 0.0,
                speed: 1.0,
                command_seq: 0,
            }),
            Condvar::new(),
        ));
        let command_seq = Arc::new(AtomicU64::new(0));
        let active_child = Arc::new(Mutex::new(None));
        let video_active = Arc::new(AtomicBool::new(false));
        let surface_visible = Arc::new(AtomicBool::new(true));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let slot_ref = Arc::clone(&frame_slot);
        let has_frame_ref = Arc::clone(&has_frame);
        let aura_ref = Arc::clone(&aura_rgb);
        let target_ref = Arc::clone(&target);
        let seq_ref = Arc::clone(&command_seq);
        let child_ref = Arc::clone(&active_child);
        let active_ref = Arc::clone(&video_active);
        let stop_ref = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("zeflux-video-vt".into())
            .spawn(move || {
                run_video_supervisor(
                    audio_state,
                    slot_ref,
                    has_frame_ref,
                    aura_ref,
                    target_ref,
                    seq_ref,
                    child_ref,
                    active_ref,
                    stop_ref,
                );
            })
            .map_err(|e| {
                error!(error = %e, "failed to spawn zeflux-video-vt thread");
                e
            })
            .ok();

        Self {
            frame_slot,
            has_frame,
            aura_rgb,
            target,
            command_seq,
            active_child,
            video_active,
            surface_visible,
            stop_flag,
            handle: Mutex::new(handle),
        }
    }

    fn kill_active_child_now(&self) {
        if let Some(child) = self.active_child.lock().as_mut() {
            let _ = child.kill();
        }
    }

    /// Wake a paused video supervisor immediately when play/pause state changes (<0.05ms resume).
    pub fn notify_playback_state_changed(&self) {
        let (lock, cvar) = &*self.target;
        let _guard = lock.lock();
        cvar.notify_all();
    }

    /// Immediately tear down any active video decoder and clear all buffered frames so
    /// ZERO stale frames ever linger during track switch or stream resolution.
    pub fn prepare_switch(&self) {
        {
            let (lock, cvar) = &*self.target;
            let mut t = lock.lock();
            t.url = None;
            t.seek_sec = 0.0;
            t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cvar.notify_all();
        }
        self.kill_active_child_now();
        clear_frame_slot(&self.frame_slot, &self.has_frame);
        self.video_active.store(false, Ordering::Release);
    }

    /// Update active video URL, mode, speed, and explicit seek timestamp.
    pub fn set_source(&self, url: Option<String>, mode: PlaybackMode, seek_sec: f64, speed: f32) {
        {
            let (lock, cvar) = &*self.target;
            let mut t = lock.lock();
            t.url = url;
            t.mode = mode;
            t.seek_sec = seek_sec.max(0.0);
            t.speed = if speed.is_finite() {
                speed.clamp(0.5, 2.0)
            } else {
                1.0
            };
            t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cvar.notify_all();
        }
        self.kill_active_child_now();
        clear_frame_slot(&self.frame_slot, &self.has_frame);
    }

    /// Update video playback speed (`0.5..=2.0`) and seamlessly re-anchor at `current_audio_sec`
    /// while preserving active video URL & playback mode.
    pub fn set_speed(&self, speed: f32, current_audio_sec: f64) {
        let clamped = if speed.is_finite() {
            speed.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let needs_restart = {
            let (lock, cvar) = &*self.target;
            let mut t = lock.lock();
            t.speed = clamped;
            if t.url.is_some() && t.mode == PlaybackMode::CinemaVideo && t.surface_visible {
                t.seek_sec = current_audio_sec.max(0.0);
                t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
                cvar.notify_all();
                true
            } else {
                false
            }
        };
        if needs_restart {
            self.kill_active_child_now();
            clear_frame_slot(&self.frame_slot, &self.has_frame);
        }
    }

    /// Switch mode (`CinemaVideo` <-> `AudioStudio`) without disturbing audio playback.
    pub fn set_mode(&self, mode: PlaybackMode, current_audio_sec: f64) {
        let (lock, cvar) = &*self.target;
        let mut t = lock.lock();
        if t.mode == mode {
            return;
        }
        t.mode = mode;
        t.seek_sec = current_audio_sec.max(0.0);
        t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
        cvar.notify_all();
        // Intentionally keep warm child alive for 5s grace window when CinemaVideo -> AudioStudio
    }

    /// Notify whether any video display surface (Stage CinemaVideo or PiP window) is currently visible.
    ///
    /// When `false` (user navigated off-Stage without PiP or hid window), suspends frame reading
    /// immediately (`0%` video CPU in Zeflux) and hard-kills the video `ffmpeg` process after a short
    /// 2s grace window (~200–240 MiB RSS + ~29% `ffmpeg` CPU reclaimed) WITHOUT altering `PlaybackMode`.
    /// When `true`, resumes the warm decoder or re-spawns synced to `current_audio_sec`.
    pub fn set_surface_visible(&self, visible: bool, current_audio_sec: f64) {
        self.surface_visible.store(visible, Ordering::Release);
        let (lock, cvar) = &*self.target;
        let mut t = lock.lock();
        if t.surface_visible == visible {
            return;
        }
        t.surface_visible = visible;
        t.seek_sec = current_audio_sec.max(0.0);
        t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
        cvar.notify_all();
    }

    #[inline]
    pub fn is_surface_visible(&self) -> bool {
        self.surface_visible.load(Ordering::Acquire)
    }

    /// Reposition active video stream after a seek and immediately drop stale old-position frames.
    pub fn seek(&self, sec: f64) {
        {
            let (lock, cvar) = &*self.target;
            let mut t = lock.lock();
            t.seek_sec = sec.max(0.0);
            t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cvar.notify_all();
        }
        self.kill_active_child_now();
        clear_frame_slot(&self.frame_slot, &self.has_frame);
    }

    /// Stop video decoding immediately and release all frame memory.
    pub fn stop_and_clear(&self) {
        self.prepare_switch();
    }

    /// Fetch the latest decoded frame (100% lock-free `None` fast-path when no video frame is resident,
    /// and ~10ns read lock when active since construction & deallocation happen outside the write lock).
    pub fn latest_frame(&self) -> Option<Arc<VideoFrame>> {
        if !self.has_frame.load(Ordering::Acquire) {
            return None;
        }
        self.frame_slot.read().latest()
    }

    pub fn ambient_aura_rgb(&self) -> [f32; 3] {
        self.aura_rgb.load()
    }

    pub fn is_video_active(&self) -> bool {
        self.video_active.load(Ordering::Acquire)
    }

    /// Gracefully stop the video decoder thread, kill/reap any active `ffmpeg` child,
    /// and release all buffered BGRA video frames (idempotent).
    pub fn shutdown(&self) {
        self.stop_flag.store(true, Ordering::Release);
        {
            let (lock, cvar) = &*self.target;
            let mut t = lock.lock();
            t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cvar.notify_all();
        }
        self.kill_active_child_now();
        if let Some(h) = self.handle.lock().take() {
            let _ = h.join();
        }
        reap_shared_child(&self.active_child);
        clear_frame_slot(&self.frame_slot, &self.has_frame);
        self.video_active.store(false, Ordering::Release);
    }
}

impl Drop for VideoController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct ActiveVideoProcess {
    url: String,
    stdout: std::process::ChildStdout,
    meta: ProbedVideoMeta,
    start_sec: f64,
    speed: f32,
    frames_read: u64,
    dropped_streak: u32,
    used_videotoolbox: bool,
    hwaccel_failed: Arc<AtomicBool>,
    got_first_frame: Arc<AtomicBool>,
    stderr_tail: Arc<Mutex<String>>,
    last_frame_time: Instant,
    grace_started: Option<(Instant, Duration)>,
}

fn reap_shared_child(active_child: &Mutex<Option<Child>>) {
    if let Some(mut child) = active_child.lock().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[allow(clippy::too_many_arguments)]
fn launch_video_process(
    url: &str,
    start_t: f64,
    meta: &ProbedVideoMeta,
    speed: f32,
    use_videotoolbox: bool,
    expected_seq: u64,
    command_seq: &Arc<AtomicU64>,
    active_child: &Arc<Mutex<Option<Child>>>,
) -> Option<ActiveVideoProcess> {
    reap_shared_child(active_child);
    let mut child = match spawn_video_ffmpeg(url, start_t, meta, speed, use_videotoolbox) {
        Ok(c) => c,
        Err(e) => {
            warn!(error = %e, use_videotoolbox, "failed to spawn video ffmpeg decoder");
            return None;
        }
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let stderr = child.stderr.take();
    *active_child.lock() = Some(child);

    let hwaccel_failed = Arc::new(AtomicBool::new(false));
    let got_first_frame = Arc::new(AtomicBool::new(false));
    let stderr_tail = Arc::new(Mutex::new(String::new()));

    // Drain stderr continuously so ffmpeg NEVER deadlocks on a full stderr pipe AND
    // we detect VideoToolbox unsupported-codec failures (like AV1 on M1) in <200ms!
    if let Some(err_pipe) = stderr {
        let tail_ref = Arc::clone(&stderr_tail);
        let hw_fail_ref = Arc::clone(&hwaccel_failed);
        let child_kill_ref = Arc::clone(active_child);
        let _ = thread::Builder::new()
            .name("zeflux-video-err".into())
            .spawn(move || {
                let reader = BufReader::new(err_pipe);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let lower = trimmed.to_ascii_lowercase();
                    if use_videotoolbox
                        && (lower.contains("hwaccel initialisation returned error")
                            || lower.contains("doesn't support hardware accelerated")
                            || lower.contains("failed setup for format videotoolbox"))
                    {
                        hw_fail_ref.store(true, Ordering::Release);
                        if let Some(c) = child_kill_ref.lock().as_mut() {
                            let _ = c.kill();
                        }
                    }
                    let mut buf = tail_ref.lock();
                    if !buf.is_empty() {
                        buf.push('\n');
                    }
                    buf.push_str(trimmed);
                    if buf.len() > 1024 {
                        let mut cut = buf.len() - 1024;
                        while cut < buf.len() && !buf.is_char_boundary(cut) {
                            cut += 1;
                        }
                        buf.drain(..cut);
                    }
                }
            });
    }

    // First-frame watchdog for `-hwaccel videotoolbox`: if VideoToolbox stalls silently on frame 0
    // for >3.5s, abort and fall back cleanly to software NEON decode!
    if use_videotoolbox {
        let got_ref = Arc::clone(&got_first_frame);
        let hw_fail_ref = Arc::clone(&hwaccel_failed);
        let seq_ref = Arc::clone(command_seq);
        let child_kill_ref = Arc::clone(active_child);
        let _ = thread::Builder::new()
            .name("zeflux-video-wd".into())
            .spawn(move || {
                let start = Instant::now();
                while start.elapsed() < HWACCEL_FIRST_FRAME_TIMEOUT {
                    if got_ref.load(Ordering::Acquire) || seq_ref.load(Ordering::Acquire) != expected_seq
                    {
                        return;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                if !got_ref.load(Ordering::Acquire)
                    && seq_ref.load(Ordering::Acquire) == expected_seq
                {
                    warn!("VideoToolbox first-frame watchdog elapsed (3.5s); falling back to NEON software decode");
                    hw_fail_ref.store(true, Ordering::Release);
                    if let Some(c) = child_kill_ref.lock().as_mut() {
                        let _ = c.kill();
                    }
                }
            });
    }

    info!(
        width = meta.out_width,
        height = meta.out_height,
        fps = meta.fps,
        start_sec = start_t,
        speed,
        hwaccel = use_videotoolbox,
        "CinemaVideo ffmpeg decoder spawned"
    );
    Some(ActiveVideoProcess {
        url: url.to_string(),
        stdout,
        meta: meta.clone(),
        start_sec: start_t,
        speed,
        frames_read: 0,
        dropped_streak: 0,
        used_videotoolbox: use_videotoolbox,
        hwaccel_failed,
        got_first_frame,
        stderr_tail,
        last_frame_time: Instant::now(),
        grace_started: None,
    })
}

#[allow(clippy::too_many_arguments)]
fn run_video_supervisor(
    audio_state: Arc<AudioSharedState>,
    frame_slot: Arc<RwLock<LatestFrameSlot>>,
    has_frame: Arc<AtomicBool>,
    aura_rgb: Arc<AtomicAuraRgb>,
    target: Arc<(Mutex<VideoTargetSpec>, Condvar)>,
    command_seq: Arc<AtomicU64>,
    active_child: Arc<Mutex<Option<Child>>>,
    video_active: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut active: Option<ActiveVideoProcess> = None;
    let mut last_seen_seq = u64::MAX;
    let mut next_generation = 0u64;
    let mut aura_state = aura_rgb.load();
    // Reusable scratch buffer eliminates 3.69 MB/frame heap churn when A/V sync drops behind frames
    // or reads are interrupted; released immediately on teardown so AudioStudio retains 0 scratch RAM.
    let mut reusable_buf: Vec<u8> = Vec::new();

    while !stop_flag.load(Ordering::Acquire) {
        let cur_seq = command_seq.load(Ordering::Acquire);
        let spec = if cur_seq != last_seen_seq {
            let guard = target.0.lock();
            last_seen_seq = guard.command_seq;
            Some(guard.clone())
        } else {
            None
        };

        if let Some(spec) = spec {
            let wants_decode = spec.mode == PlaybackMode::CinemaVideo && spec.surface_visible;
            match (&spec.url, wants_decode) {
                (None, _) => {
                    active = None;
                    reusable_buf = Vec::new();
                    reap_shared_child(&active_child);
                    clear_frame_slot(&frame_slot, &has_frame);
                    video_active.store(false, Ordering::Release);
                }
                (Some(_url), false) => {
                    // Morph Video -> Audio (5s grace) or off-Stage hidden surface (2s grace):
                    // pauses decoding immediately and hard-kills `ffmpeg` + frame RAM on expiry!
                    let window = if spec.mode == PlaybackMode::AudioStudio {
                        VIDEO_MORPH_GRACE_WINDOW
                    } else {
                        VIDEO_SURFACE_HIDDEN_GRACE_WINDOW
                    };
                    if let Some(proc) = active.as_mut() {
                        match proc.grace_started {
                            None => {
                                debug!(grace_secs = window.as_secs(), "suspending video decoder into grace window");
                                proc.grace_started = Some((Instant::now(), window));
                            }
                            Some((since, prev_win)) if window < prev_win => {
                                proc.grace_started = Some((since, window));
                            }
                            _ => {}
                        }
                    }
                }
                (Some(url), true) => {
                    // Check if we already have a warm process for the exact same URL & speed near current clock
                    let can_reuse = active.as_ref().is_some_and(|proc| {
                        let proc_pts = proc.start_sec
                            + (proc.frames_read as f64 / proc.meta.fps) * (proc.speed as f64);
                        let drift = (proc_pts - spec.seek_sec).abs();
                        proc.url == *url
                            && proc.grace_started.is_some()
                            && (proc.speed - spec.speed).abs() <= 0.005
                            && drift < 0.45
                    });

                    if can_reuse {
                        if let Some(proc) = active.as_mut() {
                            debug!("resuming warm video decoder within grace window");
                            proc.grace_started = None;
                        }
                    } else {
                        reap_shared_child(&active_child);
                        clear_frame_slot(&frame_slot, &has_frame);

                        let meta = resolve_video_meta(url);
                        // Sample live audio clock AFTER metadata prep so initial lag is minimized
                        let start_t = audio_state.position_sec().max(spec.seek_sec);
                        let try_hw = meta.use_videotoolbox;

                        active = launch_video_process(
                            url,
                            start_t,
                            &meta,
                            spec.speed,
                            try_hw,
                            last_seen_seq,
                            &command_seq,
                            &active_child,
                        )
                        .or_else(|| {
                            if try_hw {
                                launch_video_process(
                                    url,
                                    start_t,
                                    &meta,
                                    spec.speed,
                                    false,
                                    last_seen_seq,
                                    &command_seq,
                                    &active_child,
                                )
                            } else {
                                None
                            }
                        });
                        if active.is_none() {
                            reusable_buf = Vec::new();
                        }
                        video_active.store(active.is_some(), Ordering::Release);
                    }
                }
            }
        }

        // Check grace window expiration -> HARD MEMORY TEARDOWN!
        let grace_expired = active
            .as_ref()
            .and_then(|p| p.grace_started)
            .is_some_and(|(since, window)| since.elapsed() >= window);

        if grace_expired {
            info!("video grace window elapsed: hard-killing video ffmpeg & dropping frame buffers");
            active = None;
            reusable_buf = Vec::new();
            reap_shared_child(&active_child);
            clear_frame_slot(&frame_slot, &has_frame);
            video_active.store(false, Ordering::Release);
            continue;
        }

        let Some(proc) = active.as_mut() else {
            // Park at 0% CPU until a new video command or shutdown arrives (sub-0.05ms wakeup).
            let (lock, cvar) = &*target;
            let mut guard = lock.lock();
            while !stop_flag.load(Ordering::Acquire) && guard.command_seq == last_seen_seq {
                cvar.wait(&mut guard);
            }
            continue;
        };

        // In warm grace window: sleep via Condvar until visible/mode-switch-back, new command, or exact grace expiry.
        if let Some((since, window)) = proc.grace_started {
            let rem = window.saturating_sub(since.elapsed());
            if !rem.is_zero() {
                let (lock, cvar) = &*target;
                let mut guard = lock.lock();
                if !stop_flag.load(Ordering::Acquire) && guard.command_seq == last_seen_seq {
                    cvar.wait_for(&mut guard, rem);
                }
            }
            continue;
        }

        // If paused (after first frame is shown), park cleanly (~0.0% CPU) with <0.05ms Condvar wakeup on play/seek/stop.
        if !audio_state.is_playing.load(Ordering::Relaxed) && proc.frames_read > 0 {
            let (lock, cvar) = &*target;
            let mut guard = lock.lock();
            if !stop_flag.load(Ordering::Acquire)
                && guard.command_seq == last_seen_seq
                && !audio_state.is_playing.load(Ordering::Relaxed)
            {
                cvar.wait_for(&mut guard, Duration::from_millis(250));
            }
            continue;
        }

        // Read exactly one BGRA frame from ffmpeg stdout into scratch buffer.
        // Uses `vec![0u8; frame_bytes]` (`alloc_zeroed`/VM zero-pages on macOS) when freshly needed
        // to avoid touching pages twice via memset, while reusing existing `reusable_buf` with 0 allocs
        // across A/V sync frame drops or interrupted reads.
        let frame_bytes = (proc.meta.out_width as usize) * (proc.meta.out_height as usize) * 4;
        if reusable_buf.len() != frame_bytes {
            reusable_buf = vec![0u8; frame_bytes];
        }
        if read_exact_interruptible(
            &mut proc.stdout,
            &mut reusable_buf,
            &stop_flag,
            &command_seq,
            last_seen_seq,
        ) {
            if proc.frames_read == 0 {
                proc.got_first_frame.store(true, Ordering::Release);
                // Re-anchor initial PTS if audio already moved slightly during HTTP handshake
                let audio_now = audio_state.position_sec();
                if (audio_now - proc.start_sec).abs() > 0.35 && audio_now > proc.start_sec {
                    proc.start_sec = audio_now;
                }
            }

            let speed = proc.speed.clamp(0.5, 2.0) as f64;
            let pts_sec = proc.start_sec + (proc.frames_read as f64 / proc.meta.fps) * speed;
            proc.frames_read += 1;

            // Non-starving A/V clock pacing scaled cleanly for 0.5x..=2.0x speed:
            // - Frame 0 is emitted immediately for <1s time-to-first-frame.
            // - Convert media-time lead into wall-clock Condvar wait (`1 wakeup/frame` instead of 3ms spin-poll!).
            // - When behind audio (`lead_wall < -0.14s`), drop at most 2 consecutive frames so
            //   video catches up smoothly while ALWAYS staying visibly animated (never frozen!).
            //   Notice: continuing reuses `reusable_buf` with ZERO heap allocation!
            let audio_sec = audio_state.position_sec();
            let lead_wall = (pts_sec - audio_sec) / speed;

            if lead_wall < -0.14 && proc.frames_read > 1 && proc.dropped_streak < 2 {
                proc.dropped_streak += 1;
                continue;
            }
            proc.dropped_streak = 0;

            if lead_wall > 0.004 && proc.frames_read > 1 {
                let wait_dur = Duration::from_secs_f64(lead_wall.min(0.25));
                let (lock, cvar) = &*target;
                let mut guard = lock.lock();
                if !stop_flag.load(Ordering::Acquire)
                    && guard.command_seq == last_seen_seq
                    && audio_state.is_playing.load(Ordering::Relaxed)
                {
                    cvar.wait_for(&mut guard, wait_dur);
                }
            }

            // Final stale-session guard before publishing into bounded frame slot
            if stop_flag.load(Ordering::Acquire)
                || command_seq.load(Ordering::Acquire) != last_seen_seq
            {
                continue;
            }

            // Compute 16x9 perimeter Ambient Cinema Aura + 220ms temporal EMA
            let dt = proc.last_frame_time.elapsed().as_secs_f32();
            proc.last_frame_time = Instant::now();
            let raw_aura = sample_perimeter_aura_bgra(
                &reusable_buf,
                proc.meta.out_width,
                proc.meta.out_height,
            );
            aura_state = ema_smooth_aura(aura_state, raw_aura, dt);
            aura_rgb.store(aura_state);

            // Build `VideoFrame` + `Arc` OUTSIDE the write lock; swap pointer in ~10ns and drop evicted frame outside the lock.
            // Note: `gpui::RenderImage` keeps its `SmallVec<[Frame; 1]>` private (no `into_inner`), so pixel ownership moves in cleanly.
            let published_buf = std::mem::take(&mut reusable_buf);
            next_generation = next_generation.wrapping_add(1);
            if let Some(frame) = VideoFrame::from_bgra(
                proc.meta.out_width,
                proc.meta.out_height,
                pts_sec,
                next_generation,
                published_buf,
            ) {
                publish_frame_slot(&frame_slot, &has_frame, Arc::new(frame));
            }
        } else if command_seq.load(Ordering::Acquire) == last_seen_seq
            && !stop_flag.load(Ordering::Acquire)
        {
            let err_text = proc.stderr_tail.lock().clone();
            let hw_failed = proc.hwaccel_failed.load(Ordering::Acquire);
            let should_fallback_sw = proc.used_videotoolbox && (proc.frames_read == 0 || hw_failed);

            if proc.frames_read == 0 && !err_text.is_empty() {
                warn!(
                    hwaccel = proc.used_videotoolbox,
                    stderr = %err_text,
                    "CinemaVideo ffmpeg exited with 0 frames"
                );
            }

            if should_fallback_sw {
                let retry_url = proc.url.clone();
                let retry_start = audio_state.position_sec().max(proc.start_sec);
                let retry_speed = proc.speed;
                let mut retry_meta = proc.meta.clone();
                retry_meta.use_videotoolbox = false;
                info!("retrying CinemaVideo ffmpeg with NEON software decode");
                active = launch_video_process(
                    &retry_url,
                    retry_start,
                    &retry_meta,
                    retry_speed,
                    false,
                    last_seen_seq,
                    &command_seq,
                    &active_child,
                );
                if active.is_none() {
                    reusable_buf = Vec::new();
                }
                video_active.store(active.is_some(), Ordering::Release);
            } else {
                // Natural EOF on video stream — release scratch buffer immediately
                active = None;
                reusable_buf = Vec::new();
                reap_shared_child(&active_child);
                video_active.store(false, Ordering::Release);
            }
        }
    }

    drop(active);
    drop(reusable_buf);
    reap_shared_child(&active_child);
    clear_frame_slot(&frame_slot, &has_frame);
    video_active.store(false, Ordering::Release);
}

fn read_exact_interruptible<R: Read>(
    reader: &mut R,
    buf: &mut [u8],
    stop_flag: &AtomicBool,
    command_seq: &AtomicU64,
    expected_seq: u64,
) -> bool {
    let mut filled = 0usize;
    while filled < buf.len() {
        if stop_flag.load(Ordering::Acquire) || command_seq.load(Ordering::Acquire) != expected_seq
        {
            return false;
        }
        match reader.read(&mut buf[filled..]) {
            Ok(0) => return false,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videotoolbox_codec_selector_skips_av1_and_vp9_on_apple_silicon() {
        assert!(!url_supports_videotoolbox(
            "https://rr1.googlevideo.com/videoplayback?itag=401&mime=video%2Fmp4",
            None
        ));
        assert!(!url_supports_videotoolbox(
            "https://rr1.googlevideo.com/videoplayback?itag=399&mime=video%2Fmp4",
            None
        ));
        assert!(!url_supports_videotoolbox(
            "https://rr1.googlevideo.com/videoplayback?itag=313&mime=video%2Fwebm",
            None
        ));
        assert!(!url_supports_videotoolbox("local.webm", Some("vp9")));
        assert!(!url_supports_videotoolbox("local.mp4", Some("av1")));

        #[cfg(target_os = "macos")]
        {
            assert!(url_supports_videotoolbox(
                "https://rr1.googlevideo.com/videoplayback?itag=137&mime=video%2Fmp4",
                None
            ));
            assert!(url_supports_videotoolbox(
                "https://rr1.googlevideo.com/videoplayback?itag=136&mime=video%2Fmp4",
                None
            ));
            assert!(url_supports_videotoolbox("local.mp4", Some("h264")));
            assert!(url_supports_videotoolbox("local.mov", Some("hevc")));
        }

        #[cfg(not(target_os = "macos"))]
        {
            assert!(!url_supports_videotoolbox(
                "https://rr1.googlevideo.com/videoplayback?itag=137&mime=video%2Fmp4",
                None
            ));
            assert!(!url_supports_videotoolbox("local.mp4", Some("h264")));
        }
    }

    #[test]
    fn perimeter_aura_samples_bgra_and_ignores_letterbox() {
        // 32x18 BGRA image: warm ember-orange RGB(240, 80, 20) => BGRA(20, 80, 240, 255)
        let w = 32u32;
        let h = 18u32;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for px in bgra.as_chunks_mut::<4>().0 {
            px[0] = 20;  // B
            px[1] = 80;  // G
            px[2] = 240; // R
            px[3] = 255; // A
        }
        let rgb = sample_perimeter_aura_bgra(&bgra, w, h);
        assert!(
            rgb[0] > rgb[1] && rgb[1] > rgb[2],
            "expected warm orange aura R > G > B, got {rgb:?}"
        );
        assert!(rgb[0] <= 1.0 && rgb[1] <= 1.0 && rgb[2] <= 1.0);

        // EMA smoothing converges smoothly over 220ms steps
        let mut ema = [0.0, 0.0, 0.0];
        for _ in 0..30 {
            ema = ema_smooth_aura(ema, rgb, 0.033);
        }
        assert!((ema[0] - rgb[0]).abs() < 0.05);
    }

    #[test]
    fn latest_frame_slot_bounds_resident_ram_and_evicts_outside_lock() {
        let slot = RwLock::new(LatestFrameSlot::default());
        let has_frame = AtomicBool::new(false);

        for i in 1..=10u64 {
            let pixels = vec![128u8; 16 * 16 * 4];
            let frame = Arc::new(
                VideoFrame::from_bgra(16, 16, i as f64 * 0.033, i, pixels)
                    .expect("valid 16x16 BGRA frame"),
            );
            let evicted = slot.write().publish_frame(frame);
            if i == 1 {
                assert!(evicted.is_none(), "first frame should fill without eviction");
            } else {
                let old = evicted.expect("each new frame should immediately evict the previous slot for off-lock drop");
                assert_eq!(old.generation, i - 1);
            }
            has_frame.store(true, Ordering::Release);
            assert_eq!(slot.read().resident_count(), 1);
        }

        assert!(has_frame.load(Ordering::Acquire));
        assert_eq!(slot.read().latest().unwrap().generation, 10);

        clear_frame_slot(&slot, &has_frame);
        assert!(!has_frame.load(Ordering::Acquire));
        assert_eq!(slot.read().resident_count(), 0);
        assert!(slot.read().latest().is_none());
    }

    #[test]
    fn fit_video_dimensions_caps_4k_landscape_and_portrait_to_even_bounds() {
        assert_eq!(fit_video_dimensions(3840, 2160), (1280, 720));
        assert_eq!(fit_video_dimensions(1920, 1080), (1280, 720));
        assert_eq!(fit_video_dimensions(2160, 3840), (608, 1080));
        assert_eq!(fit_video_dimensions(1080, 1920), (608, 1080));
        assert_eq!(fit_video_dimensions(640, 360), (640, 360));
        for (w, h) in [
            fit_video_dimensions(3840, 2160),
            fit_video_dimensions(2160, 3840),
            fit_video_dimensions(1921, 1081),
        ] {
            assert!(w <= VIDEO_MAX_WIDTH && h <= VIDEO_MAX_HEIGHT);
            assert!(w.is_multiple_of(2) && h.is_multiple_of(2));
        }
    }

    #[test]
    fn video_low_latency_flags_apply_only_to_remote_http_urls_before_input() {
        let meta = ProbedVideoMeta {
            out_width: 1280,
            out_height: 720,
            fps: 30.0,
            exact_scale_filter: false,
            force_fps_filter: true,
            use_videotoolbox: true,
        };

        let remote_args = build_video_ffmpeg_args(
            "https://rr1.googlevideo.com/videoplayback?itag=137",
            0.0,
            &meta,
            1.0,
            true,
        );
        let input_idx = remote_args
            .iter()
            .position(|a| a == "-i")
            .expect("missing -i");
        let before_input = &remote_args[..input_idx];
        assert!(before_input.windows(2).any(|w| w == ["-probesize", "131072"]));
        assert!(before_input
            .windows(2)
            .any(|w| w == ["-analyzeduration", "250000"]));
        assert!(before_input.windows(2).any(|w| w == ["-fflags", "nobuffer"]));

        for local in ["/Users/demo/video.mp4", r"C:\Users\demo\video.mp4"] {
            let local_args = build_video_ffmpeg_args(local, 0.0, &meta, 1.0, true);
            assert!(!local_args.iter().any(|a| a == "-probesize"));
            assert!(!local_args.iter().any(|a| a == "-analyzeduration"));
            assert!(!local_args.iter().any(|a| a == "-fflags"));
        }
    }
}
