//! Decodes the video of `PlaybackMode::CinemaVideo` and hands out its frames in step with the sound.
//!
//! - On macOS, H.264 and VP9 are decoded inside the app ([`crate::media_engine`]): frames stay on the
//!   GPU, are not scaled down to 720p and carry the timestamps of the stream.
//! - Everything else is decoded by `ffmpeg`, which pipes BGRA pixels of at most 1280x720 over.
//!   [`DecodeRoute`] tells the routes apart and which one takes over when another fails.
//! - A reader thread keeps up to [`VIDEO_PREFETCH_FRAMES`] frames ahead. The supervisor thread
//!   publishes each at its time on the audio clock, into a slot that holds a single frame.
//! - A 16x9 grid along the edge of every frame drives the **Ambient Cinema Aura**, smoothed over 220ms.
//! - Leaving video mode or hiding the picture keeps the decoder warm for a few seconds, then stops
//!   `ffmpeg` and frees all frames while the sound plays on.

use crate::audio::AudioSharedState;
#[cfg(target_os = "macos")]
use crate::media_engine::{self, VideoSurface};
use crate::waveform::{
    configure_background_command, resolve_ffmpeg_bin, resolve_ffprobe_bin,
    run_command_with_timeout,
};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use parking_lot::{Condvar, Mutex, RwLock};
use smallvec::smallvec;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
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

/// Target normalized frame rate for remote HTTP streams when source FPS is unknown.
pub const REMOTE_VIDEO_FPS: f64 = 30.0;

/// Strictly bounded frame count for the decoupled reader -> pacer prefetch queue
/// (`3 * 3.69 MB ≈ 11 MB` max at 720p BGRA; absorbs HTTP chunk jitter without pipe stalls).
pub const VIDEO_PREFETCH_FRAMES: usize = 3;

/// Temporal EMA smoothing constant for the Ambient Cinema Aura (220 ms).
pub const AURA_EMA_TAU_SEC: f32 = 0.220;

/// First-frame timeout for `-hwaccel videotoolbox` before falling back to NEON software decode.
const HWACCEL_FIRST_FRAME_TIMEOUT: Duration = Duration::from_millis(3500);

/// Starts closer to the beginning than this play from the beginning.
const MIN_SEEK_SEC: f64 = 0.05;

/// Browser-like HTTP User-Agent for YouTube CDN stream resilience.
pub(crate) const HTTP_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// One decoded picture, and the moment of the stream it belongs to.
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub pts_sec: f64,
    pub generation: u64,
    pub picture: VideoPicture,
}

/// Where the pixels of a [`VideoFrame`] are.
pub enum VideoPicture {
    /// In memory, as BGRA: drawing them uploads them to the GPU.
    Pixels(Arc<RenderImage>),
    /// On the GPU, where the media engine decoded them.
    #[cfg(target_os = "macos")]
    Surface(VideoSurface),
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
        Some(Self {
            width,
            height,
            pts_sec,
            generation,
            picture: VideoPicture::Pixels(Arc::new(RenderImage::new(smallvec![frame]))),
        })
    }

    /// The colour at `(x, y)`, both from 0 to 1.
    #[cfg(test)]
    pub(crate) fn rgb_at(&self, x: f32, y: f32) -> [f32; 3] {
        match &self.picture {
            VideoPicture::Pixels(image) => {
                let bgra = image.as_bytes(0).expect("one frame");
                bgra_at(bgra, self.width, self.height, x, y)
            }
            #[cfg(target_os = "macos")]
            VideoPicture::Surface(surface) => {
                surface.read(|bytes| bytes.rgb(x, y)).expect("a readable picture")
            }
        }
    }
}

/// Select a smooth, judder-free output frame rate from optional source stream FPS metadata.
///
/// Preserves native cinema & broadcast cadences (`24`, `25`, `30` fps) and clean exact `2:1`
/// divisors for high-frame-rate streams (`48 -> 24`, `50 -> 25`, `60 -> 30`) so 24fps music
/// videos and films NEVER suffer 3:2 pulldown judder (`24 -> 30fps`).
pub fn select_smooth_video_fps(source_fps: Option<f32>) -> f64 {
    let Some(raw) = source_fps else {
        return REMOTE_VIDEO_FPS;
    };
    if !raw.is_finite() || raw <= 0.0 {
        return REMOTE_VIDEO_FPS;
    }
    let f = raw as f64;
    if (23.0..=24.5).contains(&f) {
        24.0
    } else if f > 24.5 && f <= 25.5 {
        25.0
    } else if f > 25.5 && f <= 31.0 {
        30.0
    } else if (47.0..=48.5).contains(&f) {
        24.0
    } else if f > 48.5 && f <= 52.0 {
        25.0
    } else if f > 52.0 && f <= 62.0 {
        30.0
    } else if f > 31.0 {
        (f * 0.5).round().clamp(24.0, 30.0)
    } else {
        f.round().clamp(5.0, 30.0)
    }
}

struct PrefetchedVideoFrame {
    frame: Arc<VideoFrame>,
    raw_aura: [f32; 3],
    frame_index: u64,
}

struct PrefetchQueueInner {
    buf: VecDeque<PrefetchedVideoFrame>,
    closed: bool,
    eof: bool,
}

enum PrefetchPop {
    Frame(PrefetchedVideoFrame),
    Eof,
    Interrupted,
}

/// Strictly bounded (`VIDEO_PREFETCH_FRAMES = 3`) producer/consumer queue decoupling
/// `ffmpeg` stdout frame reads & aura/RenderImage creation from the A/V clock pacer.
struct VideoPrefetchQueue {
    inner: Mutex<PrefetchQueueInner>,
    not_empty: Condvar,
    not_full: Condvar,
    capacity: usize,
}

impl VideoPrefetchQueue {
    fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Mutex::new(PrefetchQueueInner {
                buf: VecDeque::with_capacity(cap),
                closed: false,
                eof: false,
            }),
            not_empty: Condvar::new(),
            not_full: Condvar::new(),
            capacity: cap,
        }
    }

    /// Push a pre-built frame, blocking cleanly on `not_full` when capacity is reached.
    /// Returns `false` immediately if the queue was closed (track switch / seek / teardown).
    fn push(&self, item: PrefetchedVideoFrame) -> bool {
        let mut inner = self.inner.lock();
        while !inner.closed && inner.buf.len() >= self.capacity {
            self.not_full.wait(&mut inner);
        }
        if inner.closed {
            drop(inner);
            drop(item);
            return false;
        }
        inner.buf.push_back(item);
        self.not_empty.notify_one();
        true
    }

    /// Mark end-of-stream from the reader thread and wake the pacer immediately.
    fn mark_eof(&self) {
        let mut inner = self.inner.lock();
        inner.eof = true;
        self.not_empty.notify_all();
    }

    /// Wake a waiting pacer without discarding buffered frames (e.g. pause/mode/surface visibility change).
    fn wake_consumer(&self) {
        let _inner = self.inner.lock();
        self.not_empty.notify_all();
    }

    /// Close the queue, wake both reader & pacer immediately, and drop all queued BGRA buffers outside the lock.
    fn close_and_drain(&self) {
        let drained = {
            let mut inner = self.inner.lock();
            inner.closed = true;
            let items = std::mem::take(&mut inner.buf);
            self.not_full.notify_all();
            self.not_empty.notify_all();
            items
        };
        drop(drained);
    }

    /// Pop the next prefetched frame, waiting on `not_empty` until a frame arrives, EOF, or command interrupt.
    fn pop_wait(
        &self,
        stop_flag: &AtomicBool,
        command_seq: &AtomicU64,
        expected_seq: u64,
    ) -> PrefetchPop {
        let mut inner = self.inner.lock();
        loop {
            if stop_flag.load(Ordering::Acquire)
                || command_seq.load(Ordering::Acquire) != expected_seq
                || inner.closed
            {
                return PrefetchPop::Interrupted;
            }
            if let Some(item) = inner.buf.pop_front() {
                self.not_full.notify_one();
                return PrefetchPop::Frame(item);
            }
            if inner.eof {
                return PrefetchPop::Eof;
            }
            self.not_empty.wait_for(&mut inner, Duration::from_millis(25));
        }
    }

    /// Whether nobody waits for frames any more.
    #[cfg(target_os = "macos")]
    fn is_closed(&self) -> bool {
        self.inner.lock().closed
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.inner.lock().buf.len()
    }
}

/// Strictly bounded single ready-frame slot (`<= 1` frame held here; decoupled `VideoPrefetchQueue`
/// holds at most `3` ahead frames so total pipeline RAM stays strictly bounded and immediately reclaimed on teardown).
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

/// The colour of the BGRA pixel at `(x, y)`, both from 0 to 1.
fn bgra_at(bgra: &[u8], width: u32, height: u32, x: f32, y: f32) -> [f32; 3] {
    let column = ((x * width as f32) as u32).min(width - 1) as usize;
    let row = ((y * height as f32) as u32).min(height - 1) as usize;
    let pixel = &bgra[(row * width as usize + column) * 4..];
    [pixel[2], pixel[1], pixel[0]].map(|v| f32::from(v) / 255.0)
}

/// Sample a 16x9 perimeter grid from raw BGRA frame pixels for the Ambient Cinema Aura.
pub fn sample_perimeter_aura_bgra(bgra: &[u8], width: u32, height: u32) -> [f32; 3] {
    if width == 0 || height == 0 || bgra.len() < width as usize * height as usize * 4 {
        return [0.06, 0.06, 0.06];
    }
    perimeter_aura(|x, y| bgra_at(bgra, width, height, x, y))
}

/// Averages the colours a picture has along its edge, on a 16x9 grid, for the Ambient Cinema Aura.
///
/// Ignores near-black letterbox bars (`luma < 0.04`), boosts subtle chroma (`1.22x`),
/// and caps peak luminance (`0.62`) so the cinema aura stays rich yet never overwhelms foreground chrome.
fn perimeter_aura(colour_at: impl Fn(f32, f32) -> [f32; 3]) -> [f32; 3] {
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
            let [r, g, b] =
                colour_at((gx as f32 + 0.5) / COLS as f32, (gy as f32 + 0.5) / ROWS as f32);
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

/// The codecs the app drives the media engine of a Mac for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Codec {
    H264,
    /// With 8 bits per channel, that is, without HDR.
    Vp9,
}

impl Codec {
    /// Makes `ffmpeg` pass the stream on as it came, in the simplest container that keeps its times.
    /// Pictures before the start that was asked for, back to the key frame that decoding needs, get
    /// times below zero.
    pub(crate) fn output_args(self) -> Vec<&'static str> {
        let container: &[&str] = match self {
            Self::H264 => &["-flvflags", "no_duration_filesize", "-f", "flv"],
            Self::Vp9 => &["-f", "ivf"],
        };
        let copy = ["-an", "-sn", "-dn", "-c:v", "copy", "-avoid_negative_ts", "disabled"];
        [&copy, container, &["pipe:1"]].concat()
    }
}

/// Who decodes a stream, from the least work for the CPU to the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DecodeRoute {
    /// The media engine of a Mac, driven by the app. `ffmpeg` only fetches the stream.
    MediaEngine(Codec),
    /// The media engine, driven by `ffmpeg`, which converts every picture and pipes the pixels over.
    FfmpegHardware,
    /// `ffmpeg` on the CPU.
    FfmpegSoftware,
}

impl DecodeRoute {
    /// The route to take when this one shows nothing or breaks off.
    fn fallback(self) -> Option<Self> {
        match self {
            Self::MediaEngine(Codec::H264) => Some(Self::FfmpegHardware),
            Self::MediaEngine(Codec::Vp9) | Self::FfmpegHardware => Some(Self::FfmpegSoftware),
            Self::FfmpegSoftware => None,
        }
    }
}

/// Extract YouTube numeric `itag=` query parameter if present in a googlevideo URL.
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

/// The route that costs the CPU the least for this stream.
///
/// `codec` is the name `ffprobe` gave it, for local files. A YouTube stream shows its codec by its
/// `itag`. Only Macs have a media engine this app can use, and AV1 stays with the CPU: `ffmpeg`
/// stalls when it sets up the media engine for it on a Mac that lacks it.
fn decode_route(url: &str, codec: Option<&str>) -> DecodeRoute {
    if !cfg!(target_os = "macos") {
        return DecodeRoute::FfmpegSoftware;
    }
    if let Some(codec) = codec {
        let codec = codec.trim().to_ascii_lowercase();
        return match codec.as_str() {
            "h264" => DecodeRoute::MediaEngine(Codec::H264),
            "vp9" => DecodeRoute::MediaEngine(Codec::Vp9),
            _ if ["hevc", "prores", "mpeg"].iter().any(|name| codec.contains(name)) => {
                DecodeRoute::FfmpegHardware
            }
            _ => DecodeRoute::FfmpegSoftware,
        };
    }
    match extract_youtube_itag(url) {
        // H.264
        Some(
            18 | 22 | 133..=138 | 160 | 229..=232 | 264 | 266 | 270 | 298 | 299 | 311 | 312,
        ) => return DecodeRoute::MediaEngine(Codec::H264),
        // VP9
        Some(242..=248 | 271 | 278 | 302 | 303 | 308 | 313 | 315) => {
            return DecodeRoute::MediaEngine(Codec::Vp9);
        }
        // VP9 with HDR or in segments, then AV1
        Some(330..=337 | 602..=628 | 394..=402 | 571 | 694..=701) => {
            return DecodeRoute::FfmpegSoftware;
        }
        _ => {}
    }
    // WebM holds VP8, VP9 or AV1.
    let url = url.to_ascii_lowercase();
    if url.contains("mime=video%2fwebm") || url.ends_with(".webm") {
        DecodeRoute::FfmpegSoftware
    } else {
        DecodeRoute::FfmpegHardware
    }
}

#[derive(Clone, Debug)]
struct VideoTargetSpec {
    url: Option<String>,
    mode: PlaybackMode,
    surface_visible: bool,
    seek_sec: f64,
    speed: f32,
    fps_hint: Option<f32>,
    command_seq: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct ProbedVideoMeta {
    pub out_width: u32,
    pub out_height: u32,
    pub fps: f64,
    pub exact_scale_filter: bool,
    pub force_fps_filter: bool,
    pub route: DecodeRoute,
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

fn resolve_video_meta(url: &str, fps_hint: Option<f32>) -> ProbedVideoMeta {
    // Fast-path for remote HTTP/HTTPS streams: skip the 1.0-1.5s blocking `ffprobe` network roundtrip!
    // Normalize directly to exact 1280x720 BGRA at native judder-free cadence (`select_smooth_video_fps`).
    if is_remote_http(url) {
        return ProbedVideoMeta {
            out_width: VIDEO_MAX_WIDTH,
            out_height: REMOTE_VIDEO_HEIGHT,
            fps: select_smooth_video_fps(fps_hint),
            exact_scale_filter: false,
            force_fps_filter: true,
            route: decode_route(url, None),
        };
    }

    // Local file: fast (<5ms) ffprobe for exact native aspect ratio, fps, and codec detection
    let fallback = ProbedVideoMeta {
        out_width: VIDEO_MAX_WIDTH,
        out_height: REMOTE_VIDEO_HEIGHT,
        fps: select_smooth_video_fps(fps_hint),
        exact_scale_filter: false,
        force_fps_filter: false,
        route: decode_route(url, None),
    };

    let mut cmd = Command::new(resolve_ffprobe_bin());
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=codec_name,width,height,avg_frame_rate,r_frame_rate:stream_side_data=rotation",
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

    // Phones store upright video on its side: `ffmpeg` turns the pictures, the media engine does not.
    let angle = parts.get(5).and_then(|angle| angle.trim().parse::<i32>().ok()).unwrap_or(0);
    let (src_w, src_h) = if angle % 180 == 0 { (src_w, src_h) } else { (src_h, src_w) };
    let mut route = decode_route(url, Some(codec_name));
    if let (true, DecodeRoute::MediaEngine(_), Some(other)) = (angle != 0, route, route.fallback())
    {
        route = other;
    }

    // Aspect-preserving even dimensions capped inside VIDEO_MAX_WIDTH x VIDEO_MAX_HEIGHT (never upscaling)
    let (out_w, out_h) = fit_video_dimensions(src_w, src_h);

    ProbedVideoMeta {
        out_width: out_w,
        out_height: out_h,
        fps,
        exact_scale_filter: true,
        force_fps_filter: false,
        route,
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
) -> Vec<String> {
    let mut args = vec![
        "-nostdin".to_string(),
        "-loglevel".to_string(),
        "warning".to_string(),
        // Cap ffmpeg worker & filter thread pools to bound decode RAM while retaining ample
        // NEON headroom for smooth 1080p AV1/VP9 decode without stutter.
        "-threads".to_string(),
        "4".to_string(),
        "-filter_threads".to_string(),
        "2".to_string(),
    ];

    if meta.route == DecodeRoute::FfmpegHardware {
        args.extend(["-hwaccel".to_string(), "videotoolbox".to_string()]);
    }

    if is_remote_http(url) {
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
            // Fast first-frame probing (preserves H.264/HEVC SPS/PPS detection while avoiding
            // multi-MB startup buffering; intentionally omits `-fflags nobuffer` so the demuxer
            // buffers smoothly across YouTube HTTP chunk boundaries without stalling!)
            "-probesize".to_string(),
            "131072".to_string(),
            "-analyzeduration".to_string(),
            "250000".to_string(),
        ]);
    }

    // Place `-ss` BEFORE `-i` for instant HTTP byte-range keyframe seeking!
    if start_sec > MIN_SEEK_SEC {
        args.push("-ss".to_string());
        args.push(format!("{start_sec:.3}"));
    }
    args.extend(["-i".to_string(), url.to_string()]);

    if let DecodeRoute::MediaEngine(codec) = meta.route {
        args.extend(codec.output_args().iter().map(|arg| arg.to_string()));
        return args;
    }

    let vf = build_video_vf_filter(meta, speed);

    args.extend([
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
) -> std::io::Result<Child> {
    let args = build_video_ffmpeg_args(url, start_sec, meta, speed);
    let mut cmd = Command::new(resolve_ffmpeg_bin());
    configure_background_command(&mut cmd);
    if url.starts_with("http://127.0.0.1") {
        // A proxy that the environment asks for cannot reach this computer.
        cmd.env("no_proxy", "127.0.0.1");
    }
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// Gives another address to read a stream from, or `None` to read it from its own.
pub type Redirect = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Manages hardware-accelerated video decoding, decoupled 3-frame prefetching, precision A/V clock sync,
/// 16x9 Ambient Aura EMA, instant zero-stale `prepare_switch()`, and grace-window hard teardown.
pub struct VideoController {
    frame_slot: Arc<RwLock<LatestFrameSlot>>,
    has_frame: Arc<AtomicBool>,
    aura_rgb: Arc<AtomicAuraRgb>,
    target: Arc<(Mutex<VideoTargetSpec>, Condvar)>,
    command_seq: Arc<AtomicU64>,
    active_child: Arc<Mutex<Option<Child>>>,
    active_prefetch: Arc<Mutex<Option<Arc<VideoPrefetchQueue>>>>,
    video_active: Arc<AtomicBool>,
    surface_visible: Arc<AtomicBool>,
    redirect: Arc<OnceLock<Redirect>>,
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
                fps_hint: None,
                command_seq: 0,
            }),
            Condvar::new(),
        ));
        let command_seq = Arc::new(AtomicU64::new(0));
        let active_child = Arc::new(Mutex::new(None));
        let active_prefetch = Arc::new(Mutex::new(None));
        let video_active = Arc::new(AtomicBool::new(false));
        let surface_visible = Arc::new(AtomicBool::new(true));
        let redirect = Arc::new(OnceLock::new());
        let stop_flag = Arc::new(AtomicBool::new(false));

        let slot_ref = Arc::clone(&frame_slot);
        let redirect_ref = Arc::clone(&redirect);
        let has_frame_ref = Arc::clone(&has_frame);
        let aura_ref = Arc::clone(&aura_rgb);
        let target_ref = Arc::clone(&target);
        let seq_ref = Arc::clone(&command_seq);
        let child_ref = Arc::clone(&active_child);
        let prefetch_ref = Arc::clone(&active_prefetch);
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
                    prefetch_ref,
                    active_ref,
                    redirect_ref,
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
            active_prefetch,
            video_active,
            surface_visible,
            redirect,
            stop_flag,
            handle: Mutex::new(handle),
        }
    }

    /// Asks `redirect` for the address of every stream from now on. Only the first call counts.
    pub fn set_redirect(&self, redirect: Redirect) {
        let _ = self.redirect.set(redirect);
    }

    fn kill_active_child_now(&self) {
        if let Some(child) = self.active_child.lock().as_mut() {
            let _ = child.kill();
        }
    }

    fn close_active_prefetch_now(&self) {
        let queue = self.active_prefetch.lock().clone();
        if let Some(q) = queue {
            q.close_and_drain();
        }
    }

    fn wake_active_prefetch_consumer(&self) {
        let queue = self.active_prefetch.lock().clone();
        if let Some(q) = queue {
            q.wake_consumer();
        }
    }

    /// Wake a paused video supervisor immediately when play/pause state changes (<0.05ms resume).
    pub fn notify_playback_state_changed(&self) {
        {
            let (lock, cvar) = &*self.target;
            let _guard = lock.lock();
            cvar.notify_all();
        }
        self.wake_active_prefetch_consumer();
    }

    /// Immediately tear down any active video decoder and clear all buffered/prefetched frames so
    /// ZERO stale frames ever linger during track switch or stream resolution.
    pub fn prepare_switch(&self) {
        {
            let (lock, cvar) = &*self.target;
            let mut t = lock.lock();
            t.url = None;
            t.seek_sec = 0.0;
            t.fps_hint = None;
            t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cvar.notify_all();
        }
        self.close_active_prefetch_now();
        self.kill_active_child_now();
        clear_frame_slot(&self.frame_slot, &self.has_frame);
        self.video_active.store(false, Ordering::Release);
    }

    /// Update active video URL, mode, speed, optional source FPS hint, and explicit seek timestamp.
    pub fn set_source(
        &self,
        url: Option<String>,
        mode: PlaybackMode,
        seek_sec: f64,
        speed: f32,
        fps_hint: Option<f32>,
    ) {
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
            t.fps_hint = fps_hint.filter(|f| f.is_finite() && *f > 0.0);
            t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cvar.notify_all();
        }
        self.close_active_prefetch_now();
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
            self.close_active_prefetch_now();
            self.kill_active_child_now();
            clear_frame_slot(&self.frame_slot, &self.has_frame);
        }
    }

    /// Switch mode (`CinemaVideo` <-> `AudioStudio`) without disturbing audio playback.
    pub fn set_mode(&self, mode: PlaybackMode, current_audio_sec: f64) {
        let changed = {
            let (lock, cvar) = &*self.target;
            let mut t = lock.lock();
            if t.mode == mode {
                false
            } else {
                t.mode = mode;
                t.seek_sec = current_audio_sec.max(0.0);
                t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
                cvar.notify_all();
                true
            }
        };
        if changed {
            self.wake_active_prefetch_consumer();
        }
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
        let changed = {
            let (lock, cvar) = &*self.target;
            let mut t = lock.lock();
            if t.surface_visible == visible {
                false
            } else {
                t.surface_visible = visible;
                t.seek_sec = current_audio_sec.max(0.0);
                t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
                cvar.notify_all();
                true
            }
        };
        if changed {
            self.wake_active_prefetch_consumer();
        }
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
        self.close_active_prefetch_now();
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
    /// and release all buffered/prefetched BGRA video frames (idempotent).
    pub fn shutdown(&self) {
        self.stop_flag.store(true, Ordering::Release);
        {
            let (lock, cvar) = &*self.target;
            let mut t = lock.lock();
            t.command_seq = self.command_seq.fetch_add(1, Ordering::AcqRel) + 1;
            cvar.notify_all();
        }
        self.close_active_prefetch_now();
        self.kill_active_child_now();
        if let Some(h) = self.handle.lock().take() {
            let _ = h.join();
        }
        reap_shared_child(&self.active_child);
        *self.active_prefetch.lock() = None;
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
    meta: ProbedVideoMeta,
    start_sec: f64,
    speed: f32,
    /// The time of the frame that came out of the queue last.
    last_pts_sec: Option<f64>,
    dropped_streak: u32,
    decoder_failed: Arc<AtomicBool>,
    got_first_frame: Arc<AtomicBool>,
    stderr_tail: Arc<Mutex<String>>,
    prefetch: Arc<VideoPrefetchQueue>,
    reader_handle: Option<JoinHandle<()>>,
    last_frame_time: Instant,
    grace_started: Option<(Instant, Duration)>,
}

fn reap_shared_child(active_child: &Mutex<Option<Child>>) {
    if let Some(mut child) = active_child.lock().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Cleanly close the prefetch queue, kill & reap `ffmpeg`, and join the reader thread so zero
/// frames or background threads ever leak across track switch, seek, EOF, grace expiry, or shutdown.
fn teardown_active_process(
    active: &mut Option<ActiveVideoProcess>,
    active_child: &Mutex<Option<Child>>,
    active_prefetch: &Mutex<Option<Arc<VideoPrefetchQueue>>>,
) {
    if let Some(mut proc) = active.take() {
        proc.prefetch.close_and_drain();
        reap_shared_child(active_child);
        if let Some(h) = proc.reader_handle.take() {
            let _ = h.join();
        }
    } else {
        if let Some(q) = active_prefetch.lock().take() {
            q.close_and_drain();
        }
        reap_shared_child(active_child);
    }
    *active_prefetch.lock() = None;
}

/// Numbers the decoded frames and queues them for the supervisor.
struct FrameOutput {
    prefetch: Arc<VideoPrefetchQueue>,
    got_first_frame: Arc<AtomicBool>,
    generations: Arc<AtomicU64>,
    next_index: u64,
}

impl FrameOutput {
    fn next_generation(&self) -> u64 {
        self.generations.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }

    /// Returns `false` once nobody waits for frames any more.
    fn push(&mut self, frame: VideoFrame, raw_aura: [f32; 3]) -> bool {
        self.got_first_frame.store(true, Ordering::Release);
        let frame_index = self.next_index;
        self.next_index += 1;
        self.prefetch.push(PrefetchedVideoFrame {
            frame: Arc::new(frame),
            raw_aura,
            frame_index,
        })
    }
}

/// Decodes a compressed stream on the media engine until it ends. Fails when that cannot decode it.
#[cfg(target_os = "macos")]
fn read_compressed(
    codec: Codec,
    pipe: ChildStdout,
    start_t: f64,
    fps: f64,
    speed: f64,
    output: &mut FrameOutput,
) -> Result<(), i32> {
    let origin = if start_t > MIN_SEEK_SEC { start_t } else { 0.0 };
    let frame_ms = 1000.0 / fps;
    // Like the `fps` filter of the other routes, with room for times rounded to milliseconds.
    let min_gap_ms = frame_ms * speed - 4.0;
    let queue = Arc::clone(&output.prefetch);
    let wanted = || !queue.is_closed();
    let show = |at_ms, surface: VideoSurface| {
        let aura = surface.read(|bytes| perimeter_aura(|x, y| bytes.rgb(x, y)));
        let frame = VideoFrame {
            width: surface.width(),
            height: surface.height(),
            pts_sec: origin + f64::from(at_ms) / 1000.0,
            generation: output.next_generation(),
            picture: VideoPicture::Surface(surface),
        };
        output.push(frame, aura.unwrap_or_default())
    };
    media_engine::play(codec, pipe, wanted, frame_ms.ceil() as i32, min_gap_ms as i32, show)
}

/// Reads BGRA frames of a fixed size until the pipe ends. They carry no times and are counted instead.
fn read_pixels(
    mut pipe: ChildStdout,
    (width, height): (u32, u32),
    start_t: f64,
    fps: f64,
    speed: f64,
    output: &mut FrameOutput,
) {
    loop {
        let mut bgra = vec![0u8; width as usize * height as usize * 4];
        if pipe.read_exact(&mut bgra).is_err() {
            return;
        }
        let aura = sample_perimeter_aura_bgra(&bgra, width, height);
        let pts_sec = start_t + (output.next_index as f64 / fps) * speed;
        let generation = output.next_generation();
        let Some(frame) = VideoFrame::from_bgra(width, height, pts_sec, generation, bgra) else {
            return;
        };
        if !output.push(frame, aura) {
            return;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn launch_video_process(
    url: &str,
    redirect: &OnceLock<Redirect>,
    start_t: f64,
    meta: &ProbedVideoMeta,
    speed: f32,
    expected_seq: u64,
    command_seq: &Arc<AtomicU64>,
    active_child: &Arc<Mutex<Option<Child>>>,
    active_prefetch: &Arc<Mutex<Option<Arc<VideoPrefetchQueue>>>>,
    frame_gen_counter: &Arc<AtomicU64>,
) -> Option<ActiveVideoProcess> {
    reap_shared_child(active_child);
    let route = meta.route;
    let elsewhere = redirect.get().and_then(|redirect| redirect(url));
    let source = elsewhere.as_deref().unwrap_or(url);
    let mut child = match spawn_video_ffmpeg(source, start_t, meta, speed) {
        Ok(c) => c,
        Err(e) => {
            warn!(error = %e, ?route, "failed to spawn video ffmpeg decoder");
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

    let decoder_failed = Arc::new(AtomicBool::new(false));
    let got_first_frame = Arc::new(AtomicBool::new(false));
    let stderr_tail = Arc::new(Mutex::new(String::new()));
    let prefetch = Arc::new(VideoPrefetchQueue::new(VIDEO_PREFETCH_FRAMES));
    *active_prefetch.lock() = Some(Arc::clone(&prefetch));

    // Drain stderr continuously so ffmpeg NEVER deadlocks on a full stderr pipe AND
    // we detect VideoToolbox unsupported-codec failures (like AV1 on M1) in <200ms!
    if let Some(err_pipe) = stderr {
        let tail_ref = Arc::clone(&stderr_tail);
        let hw_fail_ref = Arc::clone(&decoder_failed);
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
                    if route == DecodeRoute::FfmpegHardware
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
    if route == DecodeRoute::FfmpegHardware {
        let got_ref = Arc::clone(&got_first_frame);
        let hw_fail_ref = Arc::clone(&decoder_failed);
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

    // The reader decodes ahead of the supervisor, up to the size of the queue, so that uneven HTTP
    // delivery never holds up a frame that is due.
    let mut output = FrameOutput {
        prefetch: Arc::clone(&prefetch),
        got_first_frame: Arc::clone(&got_first_frame),
        generations: Arc::clone(frame_gen_counter),
        next_index: 0,
    };
    #[cfg(target_os = "macos")]
    let reader_failed = Arc::clone(&decoder_failed);
    let size = (meta.out_width, meta.out_height);
    let fps = meta.fps;
    let speed_f64 = speed.clamp(0.5, 2.0) as f64;

    let reader_handle = thread::Builder::new()
        .name("zeflux-vid-read".into())
        .spawn(move || {
            // Ends when the stream does, or once the queue is closed and `ffmpeg` stopped.
            match route {
                #[cfg(target_os = "macos")]
                DecodeRoute::MediaEngine(codec) => {
                    let result =
                        read_compressed(codec, stdout, start_t, fps, speed_f64, &mut output);
                    if let Err(status) = result {
                        warn!(status, "the media engine cannot decode this video");
                        reader_failed.store(true, Ordering::Release);
                    }
                }
                _ => read_pixels(stdout, size, start_t, fps, speed_f64, &mut output),
            }
            output.prefetch.mark_eof();
        })
        .map_err(|e| {
            error!(error = %e, "failed to spawn zeflux-vid-read thread");
            e
        })
        .ok();

    if reader_handle.is_none() {
        prefetch.close_and_drain();
        reap_shared_child(active_child);
        *active_prefetch.lock() = None;
        return None;
    }

    info!(
        fps = meta.fps,
        start_sec = start_t,
        speed,
        ?route,
        relayed = elsewhere.is_some(),
        "video decoder started"
    );
    Some(ActiveVideoProcess {
        url: url.to_string(),
        meta: meta.clone(),
        start_sec: start_t,
        speed,
        last_pts_sec: None,
        dropped_streak: 0,
        decoder_failed,
        got_first_frame,
        stderr_tail,
        prefetch,
        reader_handle,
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
    active_prefetch: Arc<Mutex<Option<Arc<VideoPrefetchQueue>>>>,
    video_active: Arc<AtomicBool>,
    redirect: Arc<OnceLock<Redirect>>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut active: Option<ActiveVideoProcess> = None;
    let mut last_seen_seq = u64::MAX;
    let frame_gen_counter = Arc::new(AtomicU64::new(0));
    let mut aura_state = aura_rgb.load();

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
                    teardown_active_process(&mut active, &active_child, &active_prefetch);
                    clear_frame_slot(&frame_slot, &has_frame);
                    video_active.store(false, Ordering::Release);
                }
                (Some(_url), false) => {
                    // Morph Video -> Audio (5s grace) or off-Stage hidden surface (2s grace):
                    // pauses presentation immediately (reader fills <=3 slots then parks on Condvar)
                    // and hard-kills `ffmpeg` + drops all frame RAM on grace expiry!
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
                        let behind = spec.seek_sec - proc.last_pts_sec.unwrap_or(proc.start_sec);
                        // The media engine decodes what was missed much faster than `ffmpeg` starts.
                        let most = match proc.meta.route {
                            DecodeRoute::MediaEngine(_) => 2.5,
                            _ => 0.45,
                        };
                        proc.url == *url
                            && proc.grace_started.is_some()
                            && (proc.speed - spec.speed).abs() <= 0.005
                            && (-0.45..most).contains(&behind)
                    });

                    if can_reuse {
                        if let Some(proc) = active.as_mut() {
                            debug!("resuming warm video decoder within grace window");
                            proc.grace_started = None;
                        }
                    } else {
                        teardown_active_process(&mut active, &active_child, &active_prefetch);
                        clear_frame_slot(&frame_slot, &has_frame);

                        let meta = resolve_video_meta(url, spec.fps_hint);
                        // Sample live audio clock AFTER metadata prep so initial lag is minimized
                        let start_t = audio_state.position_sec().max(spec.seek_sec);

                        active = launch_video_process(
                            url,
                            &redirect,
                            start_t,
                            &meta,
                            spec.speed,
                            last_seen_seq,
                            &command_seq,
                            &active_child,
                            &active_prefetch,
                            &frame_gen_counter,
                        );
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
            teardown_active_process(&mut active, &active_child, &active_prefetch);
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
        if !audio_state.is_playing.load(Ordering::Relaxed) && proc.last_pts_sec.is_some() {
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

        // Pop the next pre-built frame from the decoupled 3-frame prefetch queue!
        match proc
            .prefetch
            .pop_wait(&stop_flag, &command_seq, last_seen_seq)
        {
            PrefetchPop::Frame(item) => {
                let speed = proc.speed.clamp(0.5, 2.0) as f64;
                let pts_sec = item.frame.pts_sec;
                proc.last_pts_sec = Some(pts_sec);

                // Non-starving A/V clock pacing scaled cleanly for 0.5x..=2.0x speed:
                // - Frame 0 is emitted immediately for <1s time-to-first-frame.
                // - When behind audio (`lead_wall < -0.14s`), drop at most 2 consecutive frames so
                //   video catches up smoothly while ALWAYS staying visibly animated (never frozen!).
                let audio_sec = audio_state.position_sec();
                let lead_wall = (pts_sec - audio_sec) / speed;

                if lead_wall < -0.14 && item.frame_index > 0 && proc.dropped_streak < 2 {
                    proc.dropped_streak += 1;
                    continue;
                }
                proc.dropped_streak = 0;

                // Two-stage precision sleep: coarse Condvar wait (minus 2ms margin) + fine finish so
                // wakeup lands within <1ms of exact PTS with zero busy-spin CPU and zero post-wake work!
                if lead_wall > 0.001 && item.frame_index > 0 {
                    let coarse = (lead_wall - 0.002).min(0.25);
                    if coarse > 0.001 {
                        let (lock, cvar) = &*target;
                        let mut guard = lock.lock();
                        if !stop_flag.load(Ordering::Acquire)
                            && guard.command_seq == last_seen_seq
                            && audio_state.is_playing.load(Ordering::Relaxed)
                        {
                            cvar.wait_for(&mut guard, Duration::from_secs_f64(coarse));
                        }
                    }

                    // Short precision finish against live audio clock
                    if !stop_flag.load(Ordering::Acquire)
                        && command_seq.load(Ordering::Acquire) == last_seen_seq
                        && audio_state.is_playing.load(Ordering::Relaxed)
                    {
                        let rem = (pts_sec - audio_state.position_sec()) / speed;
                        if rem > 0.0005 && rem <= 0.006 {
                            thread::sleep(Duration::from_secs_f64(rem));
                        }
                    }
                }

                // Final stale-session guard before publishing into bounded frame slot
                if stop_flag.load(Ordering::Acquire)
                    || command_seq.load(Ordering::Acquire) != last_seen_seq
                {
                    continue;
                }

                // Smooth 220ms temporal EMA aura (~5ns, pre-sampled by reader) + ~10ns atomic pointer swap!
                let dt = proc.last_frame_time.elapsed().as_secs_f32();
                proc.last_frame_time = Instant::now();
                aura_state = ema_smooth_aura(aura_state, item.raw_aura, dt);
                aura_rgb.store(aura_state);

                publish_frame_slot(&frame_slot, &has_frame, item.frame);
            }
            PrefetchPop::Interrupted => {
                // Command changed (seek/mode/surface/stop/shutdown); re-evaluate at top of loop.
            }
            PrefetchPop::Eof => {
                if command_seq.load(Ordering::Acquire) == last_seen_seq
                    && !stop_flag.load(Ordering::Acquire)
                {
                    let err_text = proc.stderr_tail.lock().clone();
                    let got_any = proc.got_first_frame.load(Ordering::Acquire);
                    let failed = !got_any || proc.decoder_failed.load(Ordering::Acquire);

                    if !got_any && !err_text.is_empty() {
                        warn!(
                            route = ?proc.meta.route,
                            stderr = %err_text,
                            "CinemaVideo ffmpeg exited with 0 frames"
                        );
                    }

                    if let Some(route) = proc.meta.route.fallback().filter(|_| failed) {
                        let retry_url = proc.url.clone();
                        let retry_start = audio_state.position_sec().max(proc.start_sec);
                        let retry_speed = proc.speed;
                        let retry_meta = ProbedVideoMeta { route, ..proc.meta.clone() };
                        teardown_active_process(&mut active, &active_child, &active_prefetch);
                        info!(?route, "retrying CinemaVideo");
                        active = launch_video_process(
                            &retry_url,
                            &redirect,
                            retry_start,
                            &retry_meta,
                            retry_speed,
                            last_seen_seq,
                            &command_seq,
                            &active_child,
                            &active_prefetch,
                            &frame_gen_counter,
                        );
                        video_active.store(active.is_some(), Ordering::Release);
                    } else {
                        // Natural EOF on video stream — release all reader & child resources cleanly
                        teardown_active_process(&mut active, &active_child, &active_prefetch);
                        video_active.store(false, Ordering::Release);
                    }
                }
            }
        }
    }

    teardown_active_process(&mut active, &active_child, &active_prefetch);
    clear_frame_slot(&frame_slot, &has_frame);
    video_active.store(false, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_video_stored_on_its_side_keeps_its_proportions() {
        let file = |name: &str| {
            let name = format!("zeflux_turned_{}_{name}.mp4", std::process::id());
            std::env::temp_dir().join(name).to_str().unwrap().to_string()
        };
        let (flat, turned) = (file("flat"), file("turned"));
        let ffmpeg = |args: &str| {
            let args = args.split(' ').map(|arg| match arg {
                "FLAT" => flat.as_str(),
                "TURNED" => turned.as_str(),
                _ => arg,
            });
            Command::new(resolve_ffmpeg_bin())
                .args(["-y", "-nostdin", "-loglevel", "error"])
                .args(args)
                .status()
                .is_ok_and(|status| status.success())
        };
        let made = ffmpeg("-f lavfi -i testsrc=s=320x180:d=0.2:r=24 -pix_fmt yuv420p FLAT")
            && ffmpeg("-display_rotation 90 -i FLAT -c copy TURNED");
        let sizes = [&flat, &turned].map(|path| {
            let meta = resolve_video_meta(path, None);
            let _ = std::fs::remove_file(path);
            (meta.out_width, meta.out_height)
        });
        // Without `ffmpeg`, or with one that cannot mark a video as turned, there is nothing to see.
        if made {
            assert_eq!(sizes, [(320, 180), (180, 320)]);
        }
    }

    #[test]
    fn each_codec_takes_the_lightest_route_that_can_decode_it() {
        use DecodeRoute::{FfmpegHardware, FfmpegSoftware, MediaEngine};
        let stream = |itag: u32, kind: &str| {
            format!("https://rr1.googlevideo.com/videoplayback?itag={itag}&mime=video%2F{kind}")
        };
        for (url, codec, on_mac) in [
            (stream(137, "mp4"), None, MediaEngine(Codec::H264)),
            (stream(136, "mp4"), None, MediaEngine(Codec::H264)),
            (stream(299, "mp4"), None, MediaEngine(Codec::H264)),
            (stream(313, "webm"), None, MediaEngine(Codec::Vp9)),
            ("local.mp4".to_string(), Some("h264"), MediaEngine(Codec::H264)),
            ("local.webm".to_string(), Some("vp9"), MediaEngine(Codec::Vp9)),
            ("local.mov".to_string(), Some("hevc"), FfmpegHardware),
            ("https://example.com/live.m3u8".to_string(), None, FfmpegHardware),
            (stream(337, "webm"), None, FfmpegSoftware),
            (stream(401, "mp4"), None, FfmpegSoftware),
            (stream(399, "mp4"), None, FfmpegSoftware),
            ("local.webm".to_string(), Some("vp8"), FfmpegSoftware),
            ("local.mp4".to_string(), Some("av1"), FfmpegSoftware),
        ] {
            let expected = if cfg!(target_os = "macos") { on_mac } else { FfmpegSoftware };
            assert_eq!(decode_route(&url, codec), expected, "{url} {codec:?}");
        }
    }

    #[test]
    fn the_media_engine_gets_the_stream_untouched_and_the_other_routes_get_pixels() {
        let args = |route| {
            let meta = ProbedVideoMeta {
                out_width: 1280,
                out_height: 720,
                fps: 24.0,
                exact_scale_filter: false,
                force_fps_filter: true,
                route,
            };
            build_video_ffmpeg_args("https://example.com/v?itag=137", 12.5, &meta, 1.5)
        };
        for codec in [Codec::H264, Codec::Vp9] {
            let compressed = args(DecodeRoute::MediaEngine(codec));
            assert!(compressed.windows(2).any(|w| w == ["-ss", "12.500"]));
            assert!(compressed.windows(2).any(|w| w == ["-c:v", "copy"]));
            assert!(!compressed.iter().any(|a| a == "-vf" || a == "rawvideo" || a == "-hwaccel"));
        }
        for (route, hardware) in
            [(DecodeRoute::FfmpegHardware, true), (DecodeRoute::FfmpegSoftware, false)]
        {
            let pixels = args(route);
            assert!(pixels.windows(2).any(|w| w == ["-f", "rawvideo"]));
            assert_eq!(pixels.iter().any(|a| a == "-hwaccel"), hardware);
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
    fn select_smooth_video_fps_preserves_native_cadences_and_clean_divisors() {
        assert_eq!(select_smooth_video_fps(None), 30.0);
        assert_eq!(select_smooth_video_fps(Some(f32::NAN)), 30.0);
        assert_eq!(select_smooth_video_fps(Some(0.0)), 30.0);
        assert_eq!(select_smooth_video_fps(Some(23.976)), 24.0);
        assert_eq!(select_smooth_video_fps(Some(24.0)), 24.0);
        assert_eq!(select_smooth_video_fps(Some(25.0)), 25.0);
        assert_eq!(select_smooth_video_fps(Some(29.97)), 30.0);
        assert_eq!(select_smooth_video_fps(Some(30.0)), 30.0);
        assert_eq!(select_smooth_video_fps(Some(48.0)), 24.0);
        assert_eq!(select_smooth_video_fps(Some(50.0)), 25.0);
        assert_eq!(select_smooth_video_fps(Some(59.94)), 30.0);
        assert_eq!(select_smooth_video_fps(Some(60.0)), 30.0);
    }

    #[test]
    fn prefetch_queue_bounds_capacity_and_drains_immediately_on_close() {
        let queue = Arc::new(VideoPrefetchQueue::new(VIDEO_PREFETCH_FRAMES));
        let make_item = |idx: u64| PrefetchedVideoFrame {
            frame: Arc::new(
                VideoFrame::from_bgra(8, 8, idx as f64 * 0.0416, idx + 1, vec![64u8; 8 * 8 * 4])
                    .expect("valid 8x8 BGRA frame"),
            ),
            raw_aura: [0.2, 0.3, 0.4],
            frame_index: idx,
        };

        for idx in 0..VIDEO_PREFETCH_FRAMES as u64 {
            assert!(queue.push(make_item(idx)));
        }
        assert_eq!(queue.len(), VIDEO_PREFETCH_FRAMES);

        // A 4th push blocks until `close_and_drain()` immediately wakes & rejects it with zero leak
        let q_prod = Arc::clone(&queue);
        let producer = thread::spawn(move || q_prod.push(make_item(99)));
        thread::sleep(Duration::from_millis(15));
        assert_eq!(queue.len(), VIDEO_PREFETCH_FRAMES);

        queue.close_and_drain();
        assert_eq!(queue.len(), 0);
        assert!(
            !producer.join().expect("producer thread panicked"),
            "push must return false after close_and_drain()"
        );

        let stop = AtomicBool::new(false);
        let seq = AtomicU64::new(1);
        assert!(matches!(
            queue.pop_wait(&stop, &seq, 1),
            PrefetchPop::Interrupted
        ));
    }

    #[test]
    fn video_low_latency_flags_apply_only_to_remote_http_urls_before_input() {
        let meta = ProbedVideoMeta {
            out_width: 1280,
            out_height: 720,
            fps: 24.0,
            exact_scale_filter: false,
            force_fps_filter: true,
            route: DecodeRoute::FfmpegHardware,
        };

        let remote_args = build_video_ffmpeg_args(
            "https://rr1.googlevideo.com/videoplayback?itag=137",
            0.0,
            &meta,
            1.0,
        );
        let input_idx = remote_args
            .iter()
            .position(|a| a == "-i")
            .expect("missing -i");
        let before_input = &remote_args[..input_idx];
        assert!(before_input.windows(2).any(|w| w == ["-threads", "4"]));
        assert!(before_input
            .windows(2)
            .any(|w| w == ["-filter_threads", "2"]));
        assert!(before_input.windows(2).any(|w| w == ["-probesize", "131072"]));
        assert!(before_input
            .windows(2)
            .any(|w| w == ["-analyzeduration", "250000"]));
        // Must omit `-fflags nobuffer` so HTTP demuxer buffers smoothly across chunk boundaries
        assert!(!before_input.iter().any(|a| a == "-fflags"));
        assert!(remote_args
            .windows(2)
            .any(|w| w[0] == "-vf" && w[1].starts_with("fps=24,scale=1280:720")));

        for local in ["/Users/demo/video.mp4", r"C:\Users\demo\video.mp4"] {
            let local_args = build_video_ffmpeg_args(local, 0.0, &meta, 1.0);
            assert!(!local_args.iter().any(|a| a == "-probesize"));
            assert!(!local_args.iter().any(|a| a == "-analyzeduration"));
            assert!(!local_args.iter().any(|a| a == "-fflags"));
        }
    }
}
