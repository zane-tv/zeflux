use crate::auth::{
    build_innertube_auth_headers, parse_netscape_cookies_txt, TempCookieFile, YOUTUBE_ORIGIN,
};
use crate::details::is_valid_image_bytes;
use crate::http::{
    configure_background_tokio_command, read_bounded_bytes, shared_http_client,
    validate_ytdlp_target, ProcessGroupGuard,
};
use crate::innertube::InnerTubeClient;
use crate::ytdlp::{
    ffmpeg_location_dir, find_ffmpeg_binary, find_ytdlp_binary, format_ytdlp_error,
    should_retry_ytdlp_error, YtDlpResolver,
};
use anyhow::{anyhow, bail, Context, Result};
use chrono::Utc;
use parking_lot::RwLock;
use reqwest::header::HeaderMap;
use reqwest::Client;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::{oneshot, watch, Semaphore};
use tracing::{debug, warn};
use url::Url;
use uuid::Uuid;
use zeflux_core::{DownloadKind, DownloadRecord, DownloadStatus, MediaItem, ZefluxStore};

const MAX_CONCURRENT_DOWNLOADS: usize = 3;
const MAX_IN_MEMORY_DOWNLOAD_JOBS: usize = 128;
const OUTPUT_PATH_MARKER: &str = "ZEFLUX_OUTPUT_PATH:";

/// Adaptive `2 MiB` HTTP `Range` chunk size for native Rust YouTube downloads
/// (bypasses single-stream throttling while keeping memory footprint minimal).
pub const NATIVE_DOWNLOAD_CHUNK_BYTES: u64 = 2 * 1024 * 1024;
const MAX_COVER_ART_BYTES: usize = 2 * 1024 * 1024;
const MAX_NATIVE_STREAM_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const CHUNK_MAX_ATTEMPTS: usize = 3;
const CHUNK_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Plan inclusive `(start, end)` byte ranges for ranged HTTP downloads (`chunk_size` clamped >= 64 KiB).
pub fn plan_range_chunks(total_bytes: u64, chunk_size: u64) -> Vec<(u64, u64)> {
    if total_bytes == 0 {
        return Vec::new();
    }
    let step = chunk_size.max(64 * 1024);
    let mut ranges = Vec::with_capacity(total_bytes.div_ceil(step) as usize);
    let mut offset = 0u64;
    while offset < total_bytes {
        let end = offset.saturating_add(step - 1).min(total_bytes - 1);
        ranges.push((offset, end));
        offset = end.saturating_add(1);
    }
    ranges
}

/// Extract the exact byte length (`clen=<bytes>`) embedded in YouTube `googlevideo.com` URLs.
pub fn extract_clen_from_url(url: &str) -> Option<u64> {
    if let Ok(parsed) = Url::parse(url) {
        if let Some(len) = parsed
            .query_pairs()
            .find_map(|(k, v)| (k == "clen").then(|| v.trim().parse::<u64>().ok()).flatten())
            .filter(|&n| n > 0)
        {
            return Some(len);
        }
    }
    let (_, query) = url.split_once('?')?;
    query
        .split('&')
        .find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k == "clen").then(|| v.trim().parse::<u64>().ok()).flatten()
        })
        .filter(|&n| n > 0)
}

fn sanitize_filename_component(raw: &str, max_chars: usize) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(max_chars));
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_control()
            || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        {
            if !prev_space {
                cleaned.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space {
                cleaned.push(' ');
                prev_space = true;
            }
        } else {
            cleaned.push(ch);
            prev_space = false;
        }
        if cleaned.chars().count() >= max_chars {
            break;
        }
    }
    cleaned.trim_matches([' ', '.']).to_string()
}

/// Build a cross-platform safe filename (`"<Title> - <Channel>.<ext>"`) free of path separators
/// or Windows-forbidden characters.
pub fn sanitize_download_filename(title: &str, channel: &str, ext: &str) -> String {
    let clean_title = sanitize_filename_component(title, 100);
    let clean_channel = sanitize_filename_component(channel, 48);
    let clean_ext = ext
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let final_ext = if clean_ext.is_empty() {
        "m4a".to_string()
    } else {
        clean_ext
    };
    let stem = match (clean_title.is_empty(), clean_channel.is_empty()) {
        (false, false) => format!("{clean_title} - {clean_channel}"),
        (false, true) => clean_title,
        (true, false) => clean_channel,
        (true, true) => "Zeflux Download".to_string(),
    };
    format!("{stem}.{final_ext}")
}

fn download_extension_for_kind(kind: DownloadKind) -> &'static str {
    match kind {
        DownloadKind::AudioM4a => "m4a",
        DownloadKind::AudioOpus => "opus",
        DownloadKind::AudioMp3 => "mp3",
        DownloadKind::Video720p | DownloadKind::Video1080p | DownloadKind::Video4k => "mp4",
    }
}

/// Build bundled `ffmpeg` muxing, transcoding, cover-art embedding, and metadata tagging arguments
/// for the 100% Native Rust downloader.
#[allow(clippy::too_many_arguments)]
pub fn build_native_ffmpeg_mux_args(
    kind: DownloadKind,
    audio_path: &Path,
    audio_codec: &str,
    video_path: Option<&Path>,
    cover_path: Option<&Path>,
    title: &str,
    artist: &str,
    output_path: &Path,
) -> Vec<String> {
    let acodec_lower = audio_codec.to_ascii_lowercase();
    let is_aac = acodec_lower.contains("mp4a") || acodec_lower.contains("aac");
    let is_opus = acodec_lower.contains("opus");

    let mut args = vec![
        "-y".to_string(),
        "-nostdin".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
    ];

    match kind {
        DownloadKind::AudioM4a => {
            args.push("-i".to_string());
            args.push(audio_path.to_string_lossy().to_string());
            if let Some(cover) = cover_path {
                args.push("-i".to_string());
                args.push(cover.to_string_lossy().to_string());
                args.extend([
                    "-map".to_string(),
                    "0:a:0".to_string(),
                    "-map".to_string(),
                    "1:v:0".to_string(),
                    "-c:v".to_string(),
                    "mjpeg".to_string(),
                    "-disposition:v:0".to_string(),
                    "attached_pic".to_string(),
                ]);
            } else {
                args.extend(["-vn".to_string(), "-map".to_string(), "0:a:0".to_string()]);
            }
            if is_aac {
                args.extend(["-c:a".to_string(), "copy".to_string()]);
            } else {
                args.extend([
                    "-c:a".to_string(),
                    "aac".to_string(),
                    "-b:a".to_string(),
                    "256k".to_string(),
                ]);
            }
            args.extend(["-movflags".to_string(), "+faststart".to_string()]);
        }
        DownloadKind::AudioOpus => {
            args.push("-i".to_string());
            args.push(audio_path.to_string_lossy().to_string());
            args.extend(["-vn".to_string(), "-map".to_string(), "0:a:0".to_string()]);
            if is_opus {
                args.extend(["-c:a".to_string(), "copy".to_string()]);
            } else {
                args.extend([
                    "-c:a".to_string(),
                    "libopus".to_string(),
                    "-b:a".to_string(),
                    "160k".to_string(),
                ]);
            }
        }
        DownloadKind::AudioMp3 => {
            args.push("-i".to_string());
            args.push(audio_path.to_string_lossy().to_string());
            if let Some(cover) = cover_path {
                args.push("-i".to_string());
                args.push(cover.to_string_lossy().to_string());
                args.extend([
                    "-map".to_string(),
                    "0:a:0".to_string(),
                    "-map".to_string(),
                    "1:v:0".to_string(),
                    "-c:v".to_string(),
                    "mjpeg".to_string(),
                    "-id3v2_version".to_string(),
                    "3".to_string(),
                    "-disposition:v:0".to_string(),
                    "attached_pic".to_string(),
                ]);
            } else {
                args.extend(["-vn".to_string(), "-map".to_string(), "0:a:0".to_string()]);
            }
            args.extend([
                "-c:a".to_string(),
                "libmp3lame".to_string(),
                "-b:a".to_string(),
                "320k".to_string(),
            ]);
        }
        DownloadKind::Video720p | DownloadKind::Video1080p | DownloadKind::Video4k => {
            if let Some(vpath) = video_path {
                args.push("-i".to_string());
                args.push(vpath.to_string_lossy().to_string());
                args.push("-i".to_string());
                args.push(audio_path.to_string_lossy().to_string());
                if let Some(cover) = cover_path {
                    args.push("-i".to_string());
                    args.push(cover.to_string_lossy().to_string());
                    args.extend([
                        "-map".to_string(),
                        "0:v:0".to_string(),
                        "-map".to_string(),
                        "1:a:0".to_string(),
                        "-map".to_string(),
                        "2:v:0".to_string(),
                        "-c:v:0".to_string(),
                        "copy".to_string(),
                        "-c:v:1".to_string(),
                        "mjpeg".to_string(),
                        "-disposition:v:1".to_string(),
                        "attached_pic".to_string(),
                    ]);
                } else {
                    args.extend([
                        "-map".to_string(),
                        "0:v:0".to_string(),
                        "-map".to_string(),
                        "1:a:0".to_string(),
                        "-c:v".to_string(),
                        "copy".to_string(),
                    ]);
                }
            } else {
                // Single muxed stream fallback
                args.push("-i".to_string());
                args.push(audio_path.to_string_lossy().to_string());
                args.extend(["-c:v".to_string(), "copy".to_string()]);
            }
            if is_aac {
                args.extend(["-c:a".to_string(), "copy".to_string()]);
            } else {
                args.extend([
                    "-c:a".to_string(),
                    "aac".to_string(),
                    "-b:a".to_string(),
                    "192k".to_string(),
                ]);
            }
            args.extend(["-movflags".to_string(), "+faststart".to_string()]);
        }
    }

    if !title.trim().is_empty() {
        args.push("-metadata".to_string());
        args.push(format!("title={}", title.trim()));
    }
    if !artist.trim().is_empty() {
        args.push("-metadata".to_string());
        args.push(format!("artist={}", artist.trim()));
    }
    args.push(output_path.to_string_lossy().to_string());
    args
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create(parent: &Path, job_id: &str) -> Result<Self> {
        let short = job_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(12)
            .collect::<String>();
        let dir = parent.join(format!(".zeflux-dl-{short}"));
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("failed to create temp download dir {}", dir.display()))?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn format_speed_mib_s(bytes_per_sec: f64) -> String {
    let mib = bytes_per_sec / (1024.0 * 1024.0);
    if mib >= 1.0 {
        format!("{mib:.1} MiB/s")
    } else {
        let kib = bytes_per_sec / 1024.0;
        format!("{kib:.0} KiB/s")
    }
}

fn format_eta_secs(secs: u64) -> String {
    let mins = secs / 60;
    let rem = secs % 60;
    if mins >= 60 {
        let hrs = mins / 60;
        let rem_m = mins % 60;
        format!("{hrs}:{rem_m:02}:{rem:02}")
    } else {
        format!("{mins:02}:{rem:02}")
    }
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let (_, total_str) = header_val.trim().rsplit_once('/')?;
    total_str.trim().parse::<u64>().ok().filter(|&n| n > 0)
}

async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    let _ = rx.wait_for(|&c| c).await;
}

/// Parsed status/progress signal from a single `yt-dlp --newline --progress` output line.
#[derive(Clone, Debug, PartialEq)]
pub enum DownloadProgressUpdate {
    Progress {
        progress_pct: f32,
        speed_text: Option<String>,
        eta_text: Option<String>,
    },
    PostProcessing,
    OutputPath(PathBuf),
}

/// Build the complete `yt-dlp` CLI arguments for a given media URL, download format,
/// output directory, and `ffmpeg` binary path.
pub fn build_ytdlp_download_args(
    target_url: &str,
    kind: DownloadKind,
    output_dir: &Path,
    ffmpeg_path: &Path,
) -> Vec<String> {
    let output_template = output_dir
        .join("%(title)s - %(uploader)s.%(ext)s")
        .to_string_lossy()
        .to_string();

    let mut args = vec![
        "--newline".to_string(),
        "--progress".to_string(),
        "--no-playlist".to_string(),
        "--no-warnings".to_string(),
        "--windows-filenames".to_string(),
    ];
    if let Some(ff_dir) = ffmpeg_location_dir(ffmpeg_path) {
        args.push("--ffmpeg-location".to_string());
        args.push(ff_dir.to_string_lossy().to_string());
    }
    args.extend([
        "--embed-thumbnail".to_string(),
        "--embed-metadata".to_string(),
        "--embed-chapters".to_string(),
        "--print".to_string(),
        format!("after_move:{OUTPUT_PATH_MARKER}%(filepath)s"),
        "-o".to_string(),
        output_template,
    ]);

    if kind.is_audio_only() {
        let fmt = kind.audio_format_arg().unwrap_or("m4a");
        args.extend([
            "-f".to_string(),
            "bestaudio/best".to_string(),
            "--extract-audio".to_string(),
            "--audio-format".to_string(),
            fmt.to_string(),
            "--audio-quality".to_string(),
            "320K".to_string(),
        ]);
    } else {
        let max_h = kind.max_video_height().unwrap_or(1080);
        let fmt_selector = format!(
            "bestvideo[height<={max_h}]+bestaudio/best[height<={max_h}]/best"
        );
        args.extend([
            "-f".to_string(),
            fmt_selector,
            "--merge-output-format".to_string(),
            "mp4".to_string(),
        ]);
    }

    args.push("--".to_string());
    args.push(target_url.to_string());
    args
}

/// Parse one stdout/stderr line emitted by `yt-dlp --newline --progress`.
pub fn parse_ytdlp_progress_line(raw_line: &str) -> Option<DownloadProgressUpdate> {
    let line = raw_line.trim();
    if line.is_empty() {
        return None;
    }

    // 1. Explicit final filepath printed via `--print after_move:ZEFLUX_OUTPUT_PATH:%(filepath)s`.
    if let Some(path_str) = line.strip_prefix(OUTPUT_PATH_MARKER) {
        let trimmed = path_str.trim();
        if !trimmed.is_empty() && trimmed != "NA" {
            return Some(DownloadProgressUpdate::OutputPath(PathBuf::from(trimmed)));
        }
    }

    // 2. Fallback output path lines from yt-dlp stages.
    if let Some(rest) = line.strip_prefix("[Merger] Merging formats into \"") {
        if let Some(path_str) = rest.strip_suffix('"') {
            if !path_str.is_empty() {
                return Some(DownloadProgressUpdate::OutputPath(PathBuf::from(path_str)));
            }
        }
    }
    if let Some(rest) = line.strip_prefix("[ExtractAudio] Destination: ") {
        let path_str = rest.trim();
        if !path_str.is_empty() {
            return Some(DownloadProgressUpdate::OutputPath(PathBuf::from(path_str)));
        }
    }
    if let Some(rest) = line.strip_prefix("[download] Destination: ") {
        let path_str = rest.trim();
        if !path_str.is_empty() {
            return Some(DownloadProgressUpdate::OutputPath(PathBuf::from(path_str)));
        }
    }
    if let Some(rest) = line.strip_prefix("[download] ") {
        if let Some(path_str) = rest.strip_suffix(" has already been downloaded") {
            let trimmed = path_str.trim();
            if !trimmed.is_empty() {
                return Some(DownloadProgressUpdate::OutputPath(PathBuf::from(trimmed)));
            }
        }
    }

    // 3. Post-processing stages.
    if line.starts_with("[ExtractAudio]")
        || line.starts_with("[Merger]")
        || line.starts_with("[EmbedThumbnail]")
        || line.starts_with("[Metadata]")
        || line.starts_with("[ModifyChapters]")
        || line.starts_with("[Fixup")
    {
        return Some(DownloadProgressUpdate::PostProcessing);
    }

    // 4. Download percentage, speed, and ETA lines.
    // Example: `[download]  42.7% of   15.23MiB at    3.42MiB/s ETA 00:03`
    // Example: `[download] 100% of   15.23MiB in 00:00:04 at 3.80MiB/s`
    if let Some(rest) = line.strip_prefix("[download]") {
        let pct_idx = rest.find('%')?;
        let pct_token = rest[..pct_idx].split_whitespace().last()?;
        let pct: f32 = pct_token.parse().ok()?;
        if !pct.is_finite() {
            return None;
        }

        let after_pct = &rest[pct_idx + 1..];
        let speed_text = extract_after_keyword(after_pct, " at ")
            .map(|s| s.split_whitespace().next().unwrap_or(s).to_string())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("unknown"));

        let eta_text = extract_after_keyword(after_pct, " ETA ")
            .map(|s| s.split_whitespace().next().unwrap_or(s).to_string())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("unknown"));

        return Some(DownloadProgressUpdate::Progress {
            progress_pct: pct.clamp(0.0, 100.0),
            speed_text,
            eta_text,
        });
    }

    None
}

fn extract_after_keyword<'a>(haystack: &'a str, needle: &str) -> Option<&'a str> {
    let idx = haystack.find(needle)?;
    let tail = haystack[idx + needle.len()..].trim();
    if tail.is_empty() {
        None
    } else {
        Some(tail)
    }
}

/// Reveal a downloaded file in the OS file manager:
/// - macOS: `open -R -- <path>`
/// - Windows: `explorer /select,<path>`
/// - Linux/other: `xdg-open <parent_dir>`
pub fn reveal_in_finder(path: impl AsRef<Path>) -> Result<()> {
    let path = path.as_ref();
    if !path.exists() {
        return Err(anyhow!("file does not exist: {}", path.display()));
    }

    #[cfg(target_os = "macos")]
    {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        std::process::Command::new("open")
            .args(["-R", "--"])
            .arg(&canonical)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to reveal {} in Finder", path.display()))?;
    }

    #[cfg(target_os = "windows")]
    {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let raw = canonical.to_string_lossy();
        let display_path = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        std::process::Command::new("explorer")
            .arg(format!("/select,{display_path}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to reveal {} in Explorer", path.display()))?;
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let parent = path.parent().unwrap_or(path);
        let canonical = parent.canonicalize().unwrap_or_else(|_| parent.to_path_buf());
        std::process::Command::new("xdg-open")
            .arg(&canonical)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to open parent folder for {}", path.display()))?;
    }

    Ok(())
}

/// Bounded parallel Dual-Mode Smart Download manager (`max 3` concurrent `yt-dlp` jobs),
/// backed by `ZefluxStore` SQLite persistence.
#[derive(Clone)]
pub struct DownloadManager {
    inner: Arc<DownloadManagerInner>,
}

struct DownloadManagerInner {
    jobs: Arc<RwLock<Vec<DownloadRecord>>>,
    cancellers: Arc<RwLock<HashMap<String, oneshot::Sender<()>>>>,
    semaphore: Arc<Semaphore>,
    store: Option<Arc<ZefluxStore>>,
    runtime: Option<TokioHandle>,
    http: Client,
    innertube: InnerTubeClient,
}

impl std::fmt::Debug for DownloadManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadManager")
            .field("jobs_count", &self.inner.jobs.read().len())
            .finish()
    }
}

impl DownloadManager {
    /// Create a `DownloadManager` backed by `ZefluxStore`, restoring persisted download records.
    pub fn new(store: Arc<ZefluxStore>) -> Self {
        Self::create(Some(store), TokioHandle::try_current().ok())
    }

    /// Create a `DownloadManager` bound to an explicit Tokio runtime handle (recommended when
    /// calling `enqueue` from a non-Tokio UI thread such as GPUI).
    pub fn with_runtime(store: Arc<ZefluxStore>, runtime: TokioHandle) -> Self {
        Self::create(Some(store), Some(runtime))
    }

    /// Create a lightweight in-memory `DownloadManager` (no SQLite store attached).
    pub fn new_detached() -> Self {
        Self::create(None, TokioHandle::try_current().ok())
    }

    fn create(store: Option<Arc<ZefluxStore>>, runtime: Option<TokioHandle>) -> Self {
        let mut restored = store
            .as_ref()
            .and_then(|s| s.list_downloads().ok())
            .unwrap_or_default();
        if let Some(s) = &store {
            for rec in &mut restored {
                if rec.status.is_active() {
                    rec.status = DownloadStatus::Failed("Interrupted before completion".to_string());
                    rec.speed_text = None;
                    rec.eta_text = None;
                    let _ = s.upsert_download(rec);
                }
            }
        }

        let http = shared_http_client();
        let innertube = InnerTubeClient::with_components(http.clone(), YtDlpResolver::new());
        Self {
            inner: Arc::new(DownloadManagerInner {
                jobs: Arc::new(RwLock::new(restored)),
                cancellers: Arc::new(RwLock::new(HashMap::new())),
                semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS)),
                store,
                runtime,
                http,
                innertube,
            }),
        }
    }

    /// Shared handle to the live download job list (`Arc<RwLock<Vec<DownloadRecord>>>`).
    pub fn jobs_handle(&self) -> Arc<RwLock<Vec<DownloadRecord>>> {
        self.inner.jobs.clone()
    }

    /// Snapshot all known downloads (newest first).
    pub fn list_jobs(&self) -> Vec<DownloadRecord> {
        self.inner.jobs.read().clone()
    }

    /// Number of currently queued, downloading, or post-processing jobs.
    pub fn active_count(&self) -> usize {
        self.inner
            .jobs
            .read()
            .iter()
            .filter(|j| j.status.is_active())
            .count()
    }

    /// Look up a completed download for `media_id` whose output file still exists on disk.
    pub fn find_completed_for_media(&self, media_id: &str) -> Option<DownloadRecord> {
        if let Some(store) = &self.inner.store {
            if let Ok(Some(rec)) = store.find_completed_download(media_id) {
                return Some(rec);
            }
        }
        self.inner
            .jobs
            .read()
            .iter()
            .find(|r| {
                r.media_id == media_id
                    && r.status == DownloadStatus::Completed
                    && r.output_path.as_ref().is_some_and(|p| p.is_file())
            })
            .cloned()
    }

    /// Enqueue a YouTube `MediaItem` for Dual-Mode Smart Download (audio or video).
    /// Honors custom download directories saved in `AppSettings` if configured.
    pub fn enqueue(&self, item: &MediaItem, kind: DownloadKind) -> Result<DownloadRecord> {
        let custom_dir = self
            .inner
            .store
            .as_ref()
            .and_then(|s| s.load_app_settings().ok())
            .map(|settings| settings.effective_download_dir(kind));
        self.enqueue_with_options(item, kind, custom_dir, None)
    }

    /// Enqueue a download with explicit optional output directory and optional Netscape cookies
    /// (for Premium bitrate / age-gated downloads; written to a `0600` temp file wiped on drop).
    pub fn enqueue_with_options(
        &self,
        item: &MediaItem,
        kind: DownloadKind,
        custom_dir: Option<PathBuf>,
        netscape_cookies_txt: Option<String>,
    ) -> Result<DownloadRecord> {
        let video_id = item
            .source
            .youtube_id()
            .ok_or_else(|| anyhow!("only YouTube media items can be downloaded"))?;

        let target_url = validate_ytdlp_target(video_id)?;
        let output_dir = custom_dir.unwrap_or_else(|| kind.default_dir());
        std::fs::create_dir_all(&output_dir).with_context(|| {
            format!(
                "failed to create download directory {}",
                output_dir.display()
            )
        })?;

        let record = DownloadRecord {
            id: Uuid::new_v4().to_string(),
            media_id: item.id.clone(),
            title: item.title.clone(),
            channel: item.channel.clone(),
            thumbnail_url: item.thumbnail_url.clone(),
            kind,
            status: DownloadStatus::Queued,
            progress_pct: 0.0,
            speed_text: None,
            eta_text: None,
            output_path: None,
            file_size_bytes: None,
            created_at: Utc::now().timestamp(),
        };

        let (cancel_tx, cancel_rx) = oneshot::channel();
        {
            let mut jobs = self.inner.jobs.write();
            jobs.insert(0, record.clone());
            // Keep in-memory history bounded while preserving every active job.
            if jobs.len() > MAX_IN_MEMORY_DOWNLOAD_JOBS {
                let mut kept_inactive = 0usize;
                jobs.retain(|j| {
                    if j.status.is_active() {
                        true
                    } else {
                        kept_inactive += 1;
                        kept_inactive <= MAX_IN_MEMORY_DOWNLOAD_JOBS
                    }
                });
                jobs.shrink_to_fit();
            }
        }
        {
            let mut cancellers = self.inner.cancellers.write();
            cancellers.insert(record.id.clone(), cancel_tx);
        }
        self.persist_record(&record);

        let manager = self.clone();
        let job_id = record.id.clone();
        let item_video_id = video_id.to_string();
        let item_title = item.title.clone();
        let item_channel = item.channel.clone();
        let item_thumb = item.thumbnail_url.clone();
        let fut = async move {
            manager
                .run_download_job(
                    job_id,
                    item_video_id,
                    target_url,
                    item_title,
                    item_channel,
                    item_thumb,
                    kind,
                    output_dir,
                    netscape_cookies_txt,
                    cancel_rx,
                )
                .await;
        };

        if let Some(handle) = self
            .inner
            .runtime
            .clone()
            .or_else(|| TokioHandle::try_current().ok())
        {
            handle.spawn(fut);
        } else {
            std::thread::Builder::new()
                .name("zeflux-download-worker".to_string())
                .spawn(move || {
                    if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        rt.block_on(fut);
                    }
                })
                .context("failed to spawn fallback download worker thread")?;
        }

        Ok(record)
    }

    /// Cancel an active or queued download job (cleanly terminates the `yt-dlp` child process).
    pub fn cancel(&self, job_id: &str) -> bool {
        let tx = self.inner.cancellers.write().remove(job_id);
        let signaled = if let Some(sender) = tx {
            let _ = sender.send(());
            true
        } else {
            false
        };

        let mut updated_record = None;
        {
            let mut jobs = self.inner.jobs.write();
            if let Some(job) = jobs.iter_mut().find(|j| j.id == job_id) {
                if job.status.is_active() {
                    job.status = DownloadStatus::Cancelled;
                    job.speed_text = None;
                    job.eta_text = None;
                    updated_record = Some(job.clone());
                }
            }
        }

        if let Some(rec) = updated_record {
            self.persist_record(&rec);
            return true;
        }
        signaled
    }

    /// Delete a download record from memory and SQLite (and optionally remove the file on disk).
    pub fn delete_job(&self, job_id: &str, delete_file: bool) -> Result<bool> {
        self.cancel(job_id);

        let removed = {
            let mut jobs = self.inner.jobs.write();
            jobs.iter()
                .position(|j| j.id == job_id)
                .map(|pos| jobs.remove(pos))
        };

        if let Some(rec) = &removed {
            if delete_file {
                if let Some(path) = &rec.output_path {
                    if path.is_file() {
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
        }

        let db_deleted = if let Some(store) = &self.inner.store {
            store.delete_download(job_id)?
        } else {
            false
        };

        Ok(removed.is_some() || db_deleted)
    }

    fn persist_record(&self, record: &DownloadRecord) {
        if let Some(store) = &self.inner.store {
            if let Err(err) = store.upsert_download(record) {
                warn!("Failed to persist download record {}: {err}", record.id);
            }
        }
    }

    fn update_job<F>(&self, job_id: &str, persist: bool, mutate: F)
    where
        F: FnOnce(&mut DownloadRecord),
    {
        let snapshot = {
            let mut jobs = self.inner.jobs.write();
            if let Some(job) = jobs.iter_mut().find(|j| j.id == job_id) {
                mutate(job);
                Some(job.clone())
            } else {
                None
            }
        };
        if persist {
            if let Some(rec) = snapshot {
                self.persist_record(&rec);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_download_job(
        &self,
        job_id: String,
        video_id: String,
        target_url: String,
        item_title: String,
        item_channel: String,
        item_thumbnail_url: Option<String>,
        kind: DownloadKind,
        output_dir: PathBuf,
        netscape_cookies_txt: Option<String>,
        mut cancel_rx: oneshot::Receiver<()>,
    ) {
        // Wait for one of the 3 download slots, listening for cancellation while queued.
        let permit = tokio::select! {
            biased;
            _ = &mut cancel_rx => {
                self.mark_cancelled(&job_id);
                return;
            }
            acquired = self.inner.semaphore.clone().acquire_owned() => {
                match acquired {
                    Ok(p) => p,
                    Err(_) => {
                        self.mark_failed(&job_id, "Download queue closed");
                        return;
                    }
                }
            }
        };
        let _permit = permit;

        self.update_job(&job_id, true, |j| {
            j.status = DownloadStatus::Downloading;
        });

        let (cancel_flag_tx, cancel_flag_rx) = watch::channel(false);
        let cancel_bridge = tokio::spawn(async move {
            let _ = cancel_rx.await;
            let _ = cancel_flag_tx.send(true);
        });

        // 1. Primary path: 100% Native Rust Ranged HTTP Downloader + Bundled ffmpeg Muxer/Tagger.
        let native_outcome = self
            .run_native_rust_download(
                &job_id,
                &video_id,
                &item_title,
                &item_channel,
                item_thumbnail_url.as_deref(),
                kind,
                &output_dir,
                netscape_cookies_txt.as_deref(),
                cancel_flag_rx.clone(),
            )
            .await;

        if *cancel_flag_rx.borrow() {
            cancel_bridge.abort();
            self.mark_cancelled(&job_id);
            return;
        }

        match native_outcome {
            Ok(final_path) => {
                cancel_bridge.abort();
                self.inner.cancellers.write().remove(&job_id);
                let file_size = std::fs::metadata(&final_path).ok().map(|m| m.len());
                self.update_job(&job_id, true, |j| {
                    j.status = DownloadStatus::Completed;
                    j.progress_pct = 100.0;
                    j.speed_text = None;
                    j.eta_text = None;
                    j.output_path = Some(final_path);
                    j.file_size_bytes = file_size;
                });
                return;
            }
            Err(native_err) => {
                if !zeflux_core::is_managed_tool_available("yt-dlp") {
                    cancel_bridge.abort();
                    self.mark_failed(
                        &job_id,
                        format!(
                            "Native download failed: {native_err}. You can install optional yt-dlp fallback in Settings."
                        ),
                    );
                    return;
                }
                debug!(
                    "Native Rust download fell back to optional yt-dlp for {video_id}: {native_err}"
                );
            }
        }

        // 2. Secondary fallback: optional yt-dlp (ONLY executed if user has yt-dlp installed!).
        let temp_cookie_guard = netscape_cookies_txt
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .and_then(|txt| TempCookieFile::from_contents(txt).ok());

        let attempts: Vec<(bool, Option<&str>)> = if temp_cookie_guard.is_some() {
            vec![
                (true, Some("web_safari,default,-tv_samsung,-tv")),
                (false, Some("default,-tv_samsung,-tv")),
                (false, Some("web_safari,default,-tv_samsung,-tv")),
                (true, Some("tv,web_safari,default")),
            ]
        } else {
            vec![
                (false, Some("default,-tv_samsung,-tv")),
                (false, Some("web_safari,default,-tv_samsung,-tv")),
            ]
        };

        let mut last_failure_msg = String::new();
        let mut succeeded = false;
        let mut cancelled = false;
        let captured_path: Arc<RwLock<Option<PathBuf>>> = Arc::new(RwLock::new(None));

        let ytdlp_bin = find_ytdlp_binary();
        let ffmpeg_bin = find_ffmpeg_binary();
        let mut ytdlp_cancel_rx = cancel_flag_rx.clone();

        for (attempt_idx, (use_cookies, player_client)) in attempts.iter().enumerate() {
            if *ytdlp_cancel_rx.borrow() {
                cancelled = true;
                break;
            }
            let mut args = build_ytdlp_download_args(
                &target_url,
                kind,
                &output_dir,
                &ffmpeg_bin,
            );
            if let Some(client) = player_client {
                args.insert(0, format!("youtube:player_client={client}"));
                args.insert(0, "--extractor-args".to_string());
            }
            if *use_cookies {
                if let Some(ck) = &temp_cookie_guard {
                    args.insert(0, ck.path().to_string_lossy().to_string());
                    args.insert(0, "--cookies".to_string());
                }
            }
            debug!(
                "Download fallback attempt {}/{} for kind={} (cookies={}, client={:?})",
                attempt_idx + 1,
                attempts.len(),
                kind.label(),
                *use_cookies && temp_cookie_guard.is_some(),
                player_client
            );

            let mut cmd = Command::new(&ytdlp_bin);
            configure_background_tokio_command(&mut cmd);
            let mut child = match cmd
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
            {
                Ok(c) => c,
                Err(err) => {
                    last_failure_msg = format!("Failed to start yt-dlp: {err}");
                    break;
                }
            };

            let mut pg_guard = ProcessGroupGuard::new(child.id());
            let stdout = child.stdout.take();
            let stderr = child.stderr.take();
            let last_err: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));

            let stdout_task = stdout.map(|out| {
                let mgr = self.clone();
                let jid = job_id.clone();
                let path_slot = captured_path.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(out).lines();
                    while let Ok(Some(line)) = reader.next_line().await {
                        mgr.handle_output_line(&jid, &line, &path_slot);
                    }
                })
            });

            let stderr_task = stderr.map(|err_stream| {
                let mgr = self.clone();
                let jid = job_id.clone();
                let path_slot = captured_path.clone();
                let err_slot = last_err.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(err_stream).lines();
                    while let Ok(Some(line)) = reader.next_line().await {
                        if !mgr.handle_output_line(&jid, &line, &path_slot) {
                            let trimmed = line.trim();
                            if !trimmed.is_empty() {
                                *err_slot.write() = Some(trimmed.to_string());
                            }
                        }
                    }
                })
            });

            let outcome = tokio::select! {
                biased;
                _ = wait_cancelled(&mut ytdlp_cancel_rx) => {
                    pg_guard.kill_now();
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    None
                }
                status = child.wait() => {
                    pg_guard.disarm();
                    Some(status)
                }
            };

            if let Some(t) = stdout_task {
                let _ = t.await;
            }
            if let Some(t) = stderr_task {
                let _ = t.await;
            }

            match outcome {
                None => {
                    cancelled = true;
                    break;
                }
                Some(Ok(status)) if status.success() => {
                    succeeded = true;
                    break;
                }
                Some(Ok(status)) => {
                    let raw = last_err
                        .read()
                        .clone()
                        .unwrap_or_else(|| format!("yt-dlp exited with {status}"));
                    last_failure_msg = format_ytdlp_error(&raw);
                    if !should_retry_ytdlp_error(&raw) {
                        break;
                    }
                }
                Some(Err(err)) => {
                    last_failure_msg = format!("Download process error: {err}");
                    break;
                }
            }
        }

        cancel_bridge.abort();
        drop(temp_cookie_guard);
        self.inner.cancellers.write().remove(&job_id);

        if cancelled {
            self.mark_cancelled(&job_id);
        } else if succeeded {
            let final_path = captured_path.read().clone();
            let file_size = final_path
                .as_ref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len());
            self.update_job(&job_id, true, |j| {
                j.status = DownloadStatus::Completed;
                j.progress_pct = 100.0;
                j.speed_text = None;
                j.eta_text = None;
                if let Some(p) = final_path {
                    j.output_path = Some(p);
                }
                j.file_size_bytes = file_size;
            });
        } else {
            self.mark_failed(&job_id, last_failure_msg);
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_native_rust_download(
        &self,
        job_id: &str,
        video_id: &str,
        fallback_title: &str,
        fallback_channel: &str,
        fallback_thumb: Option<&str>,
        kind: DownloadKind,
        output_dir: &Path,
        netscape_cookies_txt: Option<&str>,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> Result<PathBuf> {
        let auth_headers: HeaderMap = netscape_cookies_txt
            .and_then(|raw| parse_netscape_cookies_txt(raw).ok())
            .map(|parsed| {
                let secrets = zeflux_core::AuthSecrets {
                    cookie_header: Some(parsed.cookie_header),
                    sapisid: parsed.sapisid,
                    ..Default::default()
                };
                build_innertube_auth_headers(&secrets, YOUTUBE_ORIGIN, false)
            })
            .unwrap_or_default();

        let resolved = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => bail!("Cancelled"),
            res = self.inner.innertube.resolve_stream_innertube_cascade(
                video_id,
                kind.max_video_height(),
                &auth_headers,
            ) => res?,
        };

        let audio = resolved
            .audio_stream
            .as_ref()
            .filter(|s| !s.url.is_empty() && s.container != "m3u8")
            .ok_or_else(|| anyhow!("No direct audio stream available for native download"))?;

        let video = if kind.is_audio_only() {
            None
        } else {
            let v = resolved
                .video_stream
                .as_ref()
                .filter(|s| !s.url.is_empty() && s.container != "m3u8")
                .ok_or_else(|| anyhow!("No direct video stream available for native download"))?;
            // If video and audio share the exact same muxed URL, avoid downloading twice.
            if v.url == audio.url {
                None
            } else {
                Some(v)
            }
        };

        let temp_dir = TempDirGuard::create(output_dir, job_id)?;
        let audio_part = temp_dir.path().join("audio.part");
        let video_part = temp_dir.path().join("video.part");
        let cover_part = temp_dir.path().join("cover.img");

        // Probe byte lengths up front (0 RTT when `clen=` is present in YouTube URLs).
        let audio_len = self.probe_stream_length(&audio.url).await;
        let video_len = match video {
            Some(v) => self.probe_stream_length(&v.url).await,
            None => None,
        };
        let total_known = audio_len.unwrap_or(0).saturating_add(video_len.unwrap_or(0));
        let downloaded_atomic = Arc::new(AtomicU64::new(0));
        let total_atomic = Arc::new(AtomicU64::new(total_known));
        let started_at = Instant::now();
        let last_emit = Arc::new(parking_lot::Mutex::new(
            Instant::now()
                .checked_sub(Duration::from_millis(250))
                .unwrap_or(started_at),
        ));

        let thumb_url = resolved
            .item
            .thumbnail_url
            .as_deref()
            .or(fallback_thumb)
            .map(ToString::to_string);

        // Download audio (and video concurrently for Video downloads) + optional cover art in parallel!
        let cover_fut = self.download_cover_art(thumb_url.as_deref(), &cover_part, cancel_rx.clone());

        let has_cover = if let Some(v) = video {
            let (a_res, v_res, cover_ok) = tokio::join!(
                self.download_ranged_to_file(
                    job_id,
                    &audio.url,
                    audio_len,
                    &audio_part,
                    &downloaded_atomic,
                    &total_atomic,
                    started_at,
                    &last_emit,
                    cancel_rx.clone(),
                ),
                self.download_ranged_to_file(
                    job_id,
                    &v.url,
                    video_len,
                    &video_part,
                    &downloaded_atomic,
                    &total_atomic,
                    started_at,
                    &last_emit,
                    cancel_rx.clone(),
                ),
                cover_fut,
            );
            a_res?;
            v_res?;
            cover_ok
        } else {
            let (a_res, cover_ok) = tokio::join!(
                self.download_ranged_to_file(
                    job_id,
                    &audio.url,
                    audio_len,
                    &audio_part,
                    &downloaded_atomic,
                    &total_atomic,
                    started_at,
                    &last_emit,
                    cancel_rx.clone(),
                ),
                cover_fut,
            );
            a_res?;
            cover_ok
        };

        if *cancel_rx.borrow() {
            bail!("Cancelled");
        }

        // Transition to PostProcessing and mux/tag via bundled ffmpeg!
        self.update_job(job_id, true, |j| {
            if j.status != DownloadStatus::Cancelled {
                j.status = DownloadStatus::PostProcessing;
                j.progress_pct = 92.0;
                j.speed_text = None;
                j.eta_text = None;
            }
        });

        let title = if !resolved.item.title.trim().is_empty() {
            resolved.item.title.as_str()
        } else {
            fallback_title
        };
        let channel = if !resolved.item.channel.trim().is_empty() {
            resolved.item.channel.as_str()
        } else {
            fallback_channel
        };
        let ext = download_extension_for_kind(kind);
        let safe_filename = sanitize_download_filename(title, channel, ext);
        let staged_out = temp_dir.path().join(format!("muxed.{ext}"));
        let final_out = output_dir.join(&safe_filename);

        let ffmpeg_bin = find_ffmpeg_binary();
        let cover_opt = has_cover.then_some(cover_part.as_path());
        let video_opt = video.map(|_| video_part.as_path());

        let args = build_native_ffmpeg_mux_args(
            kind,
            &audio_part,
            &audio.codec,
            video_opt,
            cover_opt,
            title,
            channel,
            &staged_out,
        );
        let mux_res = self
            .run_ffmpeg_mux(&ffmpeg_bin, &args, cancel_rx.clone())
            .await;

        // If cover-art embedding failed (e.g. non-JPEG thumbnail), retry cleanly without cover art!
        if mux_res.is_err() && cover_opt.is_some() && !*cancel_rx.borrow() {
            let _ = tokio::fs::remove_file(&staged_out).await;
            let retry_args = build_native_ffmpeg_mux_args(
                kind,
                &audio_part,
                &audio.codec,
                video_opt,
                None,
                title,
                channel,
                &staged_out,
            );
            self.run_ffmpeg_mux(&ffmpeg_bin, &retry_args, cancel_rx.clone())
                .await?;
        } else {
            mux_res?;
        }

        if *cancel_rx.borrow() {
            bail!("Cancelled");
        }

        if final_out.exists() {
            let _ = tokio::fs::remove_file(&final_out).await;
        }
        tokio::fs::rename(&staged_out, &final_out)
            .await
            .with_context(|| format!("Failed moving final download to {}", final_out.display()))?;
        drop(temp_dir);
        Ok(final_out)
    }

    async fn probe_stream_length(&self, url: &str) -> Option<u64> {
        if let Some(clen) = extract_clen_from_url(url) {
            return Some(clen);
        }
        let resp = self
            .inner
            .http
            .get(url)
            .header(reqwest::header::RANGE, "bytes=0-0")
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .ok()?;
        if let Some(cr) = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total)
        {
            return Some(cr);
        }
        resp.content_length().filter(|&n| n > 1)
    }

    async fn download_cover_art(
        &self,
        thumb_url: Option<&str>,
        dest: &Path,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> bool {
        let Some(url) = thumb_url.filter(|u| u.starts_with("https://")) else {
            return false;
        };
        let resp = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => return false,
            r = self.inner.http.get(url).timeout(Duration::from_secs(8)).send() => match r {
                Ok(resp) if resp.status().is_success() => resp,
                _ => return false,
            }
        };
        let Ok(bytes) = read_bounded_bytes(resp, MAX_COVER_ART_BYTES).await else {
            return false;
        };
        // Only embed real JPEG or PNG images so ffmpeg `-c:v mjpeg` stays fast & compatible.
        let is_jpeg = bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF;
        let is_png = bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n";
        if !is_valid_image_bytes(&bytes) || (!is_jpeg && !is_png) {
            return false;
        }
        tokio::fs::write(dest, &bytes).await.is_ok()
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_ranged_to_file(
        &self,
        job_id: &str,
        url: &str,
        known_total: Option<u64>,
        dest: &Path,
        downloaded_atomic: &Arc<AtomicU64>,
        total_atomic: &Arc<AtomicU64>,
        started_at: Instant,
        last_emit: &Arc<parking_lot::Mutex<Instant>>,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> Result<()> {
        let mut file = tokio::fs::File::create(dest)
            .await
            .with_context(|| format!("Failed creating {}", dest.display()))?;

        if let Some(total) = known_total.filter(|&n| n > 0 && n <= MAX_NATIVE_STREAM_BYTES) {
            let chunks = plan_range_chunks(total, NATIVE_DOWNLOAD_CHUNK_BYTES);
            // Reuse a single chunk buffer across all 2 MiB ranges to avoid multi-hundred-MB alloc churn.
            let initial_buf_cap = total.min(NATIVE_DOWNLOAD_CHUNK_BYTES) as usize;
            let mut buf = Vec::with_capacity(initial_buf_cap);
            for (start, end) in chunks {
                if *cancel_rx.borrow() {
                    bail!("Cancelled");
                }
                let expected_len = (end - start) + 1;
                let range_header = format!("bytes={start}-{end}");
                let mut chunk_ok = false;
                let mut last_err = String::new();

                for attempt in 0..CHUNK_MAX_ATTEMPTS {
                    if *cancel_rx.borrow() {
                        bail!("Cancelled");
                    }
                    let req = self
                        .inner
                        .http
                        .get(url)
                        .header(reqwest::header::RANGE, &range_header)
                        .timeout(CHUNK_REQUEST_TIMEOUT)
                        .send();

                    let resp = tokio::select! {
                        biased;
                        _ = wait_cancelled(&mut cancel_rx) => bail!("Cancelled"),
                        res = req => match res {
                            Ok(r) if r.status().is_success() => r,
                            Ok(r) => {
                                last_err = format!("HTTP {}", r.status());
                                tokio::time::sleep(Duration::from_millis(200 * (attempt as u64 + 1))).await;
                                continue;
                            }
                            Err(e) => {
                                last_err = e.to_string();
                                tokio::time::sleep(Duration::from_millis(200 * (attempt as u64 + 1))).await;
                                continue;
                            }
                        }
                    };

                    let mut resp = resp;
                    buf.clear();
                    let mut stream_err: Option<String> = None;

                    loop {
                        let next_piece = tokio::select! {
                            biased;
                            _ = wait_cancelled(&mut cancel_rx) => bail!("Cancelled"),
                            piece = resp.chunk() => piece,
                        };
                        match next_piece {
                            Ok(Some(piece)) => {
                                if (buf.len() as u64).saturating_add(piece.len() as u64)
                                    > expected_len.saturating_add(64 * 1024)
                                {
                                    stream_err = Some("oversized range chunk".to_string());
                                    break;
                                }
                                buf.extend_from_slice(&piece);
                            }
                            Ok(None) => break,
                            Err(e) => {
                                stream_err = Some(e.to_string());
                                break;
                            }
                        }
                    }

                    if stream_err.is_none() && !buf.is_empty() {
                        file.write_all(&buf)
                            .await
                            .context("Failed writing ranged download chunk")?;
                        let done = downloaded_atomic
                            .fetch_add(buf.len() as u64, Ordering::Relaxed)
                            .saturating_add(buf.len() as u64);
                        self.maybe_emit_native_progress(
                            job_id,
                            done,
                            total_atomic.load(Ordering::Relaxed),
                            started_at,
                            last_emit,
                        );
                        chunk_ok = true;
                        break;
                    }

                    last_err = stream_err.unwrap_or_else(|| "empty chunk".to_string());
                    tokio::time::sleep(Duration::from_millis(250 * (attempt as u64 + 1))).await;
                }

                if !chunk_ok {
                    bail!("Failed downloading chunk {start}-{end}: {last_err}");
                }
            }
        } else {
            // Single-stream fallback when byte length is unknown.
            let mut resp = tokio::select! {
                biased;
                _ = wait_cancelled(&mut cancel_rx) => bail!("Cancelled"),
                r = self.inner.http.get(url).timeout(Duration::from_secs(120)).send() => r?,
            };
            if !resp.status().is_success() {
                bail!("Download stream returned HTTP {}", resp.status());
            }
            if let Some(cl) = resp.content_length() {
                total_atomic.fetch_add(cl, Ordering::Relaxed);
            }
            let mut written: u64 = 0;
            loop {
                let piece = tokio::select! {
                    biased;
                    _ = wait_cancelled(&mut cancel_rx) => bail!("Cancelled"),
                    c = resp.chunk() => c?,
                };
                let Some(bytes) = piece else {
                    break;
                };
                written = written.saturating_add(bytes.len() as u64);
                if written > MAX_NATIVE_STREAM_BYTES {
                    bail!("Download stream exceeded maximum size cap");
                }
                file.write_all(&bytes)
                    .await
                    .context("Failed writing download stream")?;
                let done = downloaded_atomic
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed)
                    .saturating_add(bytes.len() as u64);
                self.maybe_emit_native_progress(
                    job_id,
                    done,
                    total_atomic.load(Ordering::Relaxed),
                    started_at,
                    last_emit,
                );
            }
        }

        file.flush().await.context("Failed flushing downloaded stream")?;
        Ok(())
    }

    fn maybe_emit_native_progress(
        &self,
        job_id: &str,
        downloaded: u64,
        total: u64,
        started_at: Instant,
        last_emit: &Arc<parking_lot::Mutex<Instant>>,
    ) {
        let should_emit = {
            let mut guard = last_emit.lock();
            if guard.elapsed() >= Duration::from_millis(150) {
                *guard = Instant::now();
                true
            } else {
                false
            }
        };
        if !should_emit {
            return;
        }
        let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
        let speed_bps = downloaded as f64 / elapsed;
        let pct = if total > 0 {
            ((downloaded as f64 / total as f64) * 90.0).clamp(0.0, 90.0) as f32
        } else {
            0.0
        };
        let eta = if total > downloaded && speed_bps > 1.0 {
            let rem_secs = ((total - downloaded) as f64 / speed_bps).ceil() as u64;
            Some(format_eta_secs(rem_secs))
        } else {
            None
        };
        let speed_text = Some(format_speed_mib_s(speed_bps));

        self.update_job(job_id, false, |j| {
            if j.status != DownloadStatus::Cancelled {
                j.status = DownloadStatus::Downloading;
                j.progress_pct = pct;
                j.speed_text = speed_text;
                j.eta_text = eta;
            }
        });
    }

    async fn run_ffmpeg_mux(
        &self,
        ffmpeg_bin: &Path,
        args: &[String],
        mut cancel_rx: watch::Receiver<bool>,
    ) -> Result<()> {
        let mut cmd = Command::new(ffmpeg_bin);
        configure_background_tokio_command(&mut cmd);
        let mut child = cmd
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("Failed to launch bundled ffmpeg ({})", ffmpeg_bin.display()))?;

        let mut pg_guard = ProcessGroupGuard::new(child.id());
        let stderr = child.stderr.take();
        let stderr_task = tokio::spawn(async move {
            let mut lines = Vec::new();
            if let Some(err_stream) = stderr {
                let mut reader = BufReader::new(err_stream).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() && lines.len() < 8 {
                        lines.push(trimmed.to_string());
                    }
                }
            }
            lines.join(" | ")
        });

        let status = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => {
                pg_guard.kill_now();
                let _ = child.kill().await;
                let _ = child.wait().await;
                bail!("Cancelled");
            }
            st = child.wait() => {
                pg_guard.disarm();
                st.context("ffmpeg mux wait failed")?
            }
        };

        let stderr_summary = stderr_task.await.unwrap_or_default();
        if !status.success() {
            bail!(
                "ffmpeg mux failed ({status}){}",
                if stderr_summary.is_empty() {
                    String::new()
                } else {
                    format!(": {stderr_summary}")
                }
            );
        }
        Ok(())
    }

    fn handle_output_line(
        &self,
        job_id: &str,
        line: &str,
        captured_path: &Arc<RwLock<Option<PathBuf>>>,
    ) -> bool {
        let Some(update) = parse_ytdlp_progress_line(line) else {
            return false;
        };

        match update {
            DownloadProgressUpdate::Progress {
                progress_pct,
                speed_text,
                eta_text,
            } => {
                self.update_job(job_id, false, |j| {
                    if j.status != DownloadStatus::Cancelled {
                        j.status = DownloadStatus::Downloading;
                        j.progress_pct = progress_pct;
                        if speed_text.is_some() {
                            j.speed_text = speed_text;
                        }
                        if eta_text.is_some() {
                            j.eta_text = eta_text;
                        }
                    }
                });
            }
            DownloadProgressUpdate::PostProcessing => {
                self.update_job(job_id, true, |j| {
                    if j.status != DownloadStatus::Cancelled {
                        j.status = DownloadStatus::PostProcessing;
                        j.progress_pct = 100.0;
                        j.speed_text = None;
                        j.eta_text = None;
                    }
                });
            }
            DownloadProgressUpdate::OutputPath(path) => {
                *captured_path.write() = Some(path.clone());
                self.update_job(job_id, false, |j| {
                    j.output_path = Some(path);
                });
            }
        }

        true
    }

    fn mark_cancelled(&self, job_id: &str) {
        self.inner.cancellers.write().remove(job_id);
        self.update_job(job_id, true, |j| {
            j.status = DownloadStatus::Cancelled;
            j.speed_text = None;
            j.eta_text = None;
        });
    }

    fn mark_failed(&self, job_id: &str, reason: impl Into<String>) {
        let msg = reason.into();
        self.inner.cancellers.write().remove(job_id);
        self.update_job(job_id, true, |j| {
            if j.status != DownloadStatus::Cancelled {
                j.status = DownloadStatus::Failed(msg);
                j.speed_text = None;
                j.eta_text = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_audio_and_video_ytdlp_args_correctly() {
        let ffmpeg = Path::new("/opt/homebrew/bin/ffmpeg");
        let audio_dir = Path::new("/Users/test/Music/Zeflux");

        let m4a_args = build_ytdlp_download_args(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadKind::AudioM4a,
            audio_dir,
            ffmpeg,
        );
        assert!(m4a_args.contains(&"--extract-audio".to_string()));
        assert!(m4a_args.contains(&"--audio-format".to_string()));
        assert!(m4a_args.contains(&"m4a".to_string()));
        assert!(m4a_args.contains(&"--embed-thumbnail".to_string()));
        assert!(m4a_args.contains(&"--embed-metadata".to_string()));
        assert!(m4a_args.contains(&"--embed-chapters".to_string()));
        assert!(m4a_args.contains(&"--newline".to_string()));
        assert!(m4a_args.contains(&"--progress".to_string()));
        let expected_template = audio_dir
            .join("%(title)s - %(uploader)s.%(ext)s")
            .to_string_lossy()
            .to_string();
        assert!(m4a_args.contains(&expected_template));
        assert_eq!(
            &m4a_args[m4a_args.len() - 2..],
            &["--", "https://www.youtube.com/watch?v=dQw4w9WgXcQ"]
        );

        let opus_args = build_ytdlp_download_args(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadKind::AudioOpus,
            audio_dir,
            ffmpeg,
        );
        assert!(opus_args.contains(&"opus".to_string()));

        let mp3_args = build_ytdlp_download_args(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadKind::AudioMp3,
            audio_dir,
            ffmpeg,
        );
        assert!(mp3_args.contains(&"mp3".to_string()));
        assert!(mp3_args.contains(&"320K".to_string()));

        let video_dir = Path::new("/Users/test/Movies/Zeflux");
        let v1080 = build_ytdlp_download_args(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadKind::Video1080p,
            video_dir,
            ffmpeg,
        );
        assert!(v1080.contains(&"--merge-output-format".to_string()));
        assert!(v1080.contains(&"mp4".to_string()));
        assert!(v1080.iter().any(|a| a.contains("height<=1080")));
        assert!(!v1080.contains(&"--extract-audio".to_string()));

        let v720 = build_ytdlp_download_args(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadKind::Video720p,
            video_dir,
            ffmpeg,
        );
        assert!(v720.iter().any(|a| a.contains("height<=720")));

        // Verify --ffmpeg-location passes the parent directory when ffmpeg exists on disk,
        // and is omitted for bare fallback names.
        let tmp_bin =
            std::env::temp_dir().join(format!("zeflux-dl-ffloc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_bin).unwrap();
        let bundled_ff = tmp_bin.join("ffmpeg");
        std::fs::write(&bundled_ff, b"stub").unwrap();
        let with_bundled = build_ytdlp_download_args(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadKind::AudioM4a,
            audio_dir,
            &bundled_ff,
        );
        let idx = with_bundled
            .iter()
            .position(|a| a == "--ffmpeg-location")
            .expect("expected --ffmpeg-location for real ffmpeg file");
        assert_eq!(with_bundled[idx + 1], tmp_bin.to_string_lossy());

        let bare_ff = build_ytdlp_download_args(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadKind::AudioM4a,
            audio_dir,
            Path::new("ffmpeg"),
        );
        assert!(!bare_ff.contains(&"--ffmpeg-location".to_string()));
        let _ = std::fs::remove_dir_all(&tmp_bin);

        let v4k = build_ytdlp_download_args(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            DownloadKind::Video4k,
            video_dir,
            ffmpeg,
        );
        assert!(v4k.iter().any(|a| a.contains("height<=2160")));
    }

    #[test]
    fn parses_ytdlp_progress_postprocess_and_output_paths() {
        let p1 = parse_ytdlp_progress_line(
            "[download]  42.7% of   15.23MiB at    3.42MiB/s ETA 00:03",
        )
        .unwrap();
        assert_eq!(
            p1,
            DownloadProgressUpdate::Progress {
                progress_pct: 42.7,
                speed_text: Some("3.42MiB/s".to_string()),
                eta_text: Some("00:03".to_string()),
            }
        );

        let p2 = parse_ytdlp_progress_line(
            "[download] 100% of   15.23MiB in 00:00:04 at 3.80MiB/s",
        )
        .unwrap();
        assert_eq!(
            p2,
            DownloadProgressUpdate::Progress {
                progress_pct: 100.0,
                speed_text: Some("3.80MiB/s".to_string()),
                eta_text: None,
            }
        );

        assert_eq!(
            parse_ytdlp_progress_line("[ExtractAudio] Converting audio..."),
            Some(DownloadProgressUpdate::PostProcessing)
        );
        assert_eq!(
            parse_ytdlp_progress_line("[EmbedThumbnail] ffmpeg: Adding thumbnail"),
            Some(DownloadProgressUpdate::PostProcessing)
        );

        assert_eq!(
            parse_ytdlp_progress_line("ZEFLUX_OUTPUT_PATH:/Users/demo/Music/Zeflux/Says - Nils Frahm.m4a"),
            Some(DownloadProgressUpdate::OutputPath(PathBuf::from(
                "/Users/demo/Music/Zeflux/Says - Nils Frahm.m4a"
            )))
        );

        assert_eq!(
            parse_ytdlp_progress_line(
                "[Merger] Merging formats into \"/Users/demo/Movies/Zeflux/Film - Studio.mp4\""
            ),
            Some(DownloadProgressUpdate::OutputPath(PathBuf::from(
                "/Users/demo/Movies/Zeflux/Film - Studio.mp4"
            )))
        );

        assert_eq!(
            parse_ytdlp_progress_line(
                "[ExtractAudio] Destination: /Users/demo/Music/Zeflux/Track - Artist.opus"
            ),
            Some(DownloadProgressUpdate::OutputPath(PathBuf::from(
                "/Users/demo/Music/Zeflux/Track - Artist.opus"
            )))
        );
    }

    #[test]
    fn restores_and_marks_interrupted_jobs_from_store() {
        let store = Arc::new(ZefluxStore::open_in_memory().unwrap());
        let stale = DownloadRecord {
            id: "stale-1".to_string(),
            media_id: "dQw4w9WgXcQ".to_string(),
            title: "Interrupted Track".to_string(),
            channel: "Artist".to_string(),
            thumbnail_url: None,
            kind: DownloadKind::AudioM4a,
            status: DownloadStatus::Downloading,
            progress_pct: 33.0,
            speed_text: Some("1.2MiB/s".to_string()),
            eta_text: Some("00:12".to_string()),
            output_path: None,
            file_size_bytes: None,
            created_at: 1000,
        };
        store.upsert_download(&stale).unwrap();

        let mgr = DownloadManager::new(store.clone());
        let jobs = mgr.list_jobs();
        assert_eq!(jobs.len(), 1);
        assert!(matches!(jobs[0].status, DownloadStatus::Failed(_)));
        assert_eq!(mgr.active_count(), 0);
    }

    #[test]
    fn plans_ranged_chunks_sanitizes_filenames_and_builds_native_ffmpeg_mux_args() {
        // 5 MiB total with 2 MiB chunk size -> 3 exact inclusive ranges
        let total = 5 * 1024 * 1024;
        let chunks = plan_range_chunks(total, NATIVE_DOWNLOAD_CHUNK_BYTES);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0], (0, 2 * 1024 * 1024 - 1));
        assert_eq!(chunks[1], (2 * 1024 * 1024, 4 * 1024 * 1024 - 1));
        assert_eq!(chunks[2], (4 * 1024 * 1024, 5 * 1024 * 1024 - 1));
        assert!(plan_range_chunks(0, NATIVE_DOWNLOAD_CHUNK_BYTES).is_empty());

        assert_eq!(
            extract_clen_from_url("https://rr1.googlevideo.com/videoplayback?clen=3456789&itag=251"),
            Some(3_456_789)
        );
        assert_eq!(
            parse_content_range_total("bytes 0-0/12345678"),
            Some(12_345_678)
        );

        let safe = sanitize_download_filename("Nuvole: Bianche / Live?*", "Ludovico | Einaudi", "m4a");
        assert_eq!(safe, "Nuvole Bianche Live - Ludovico Einaudi.m4a");

        // Audio M4A stream-copy when source is AAC + cover art + metadata
        let a_path = Path::new("/tmp/audio.part");
        let v_path = Path::new("/tmp/video.part");
        let c_path = Path::new("/tmp/cover.img");
        let out_m4a = Path::new("/tmp/out.m4a");
        let m4a_aac = build_native_ffmpeg_mux_args(
            DownloadKind::AudioM4a,
            a_path,
            "mp4a.40.2",
            None,
            Some(c_path),
            "Says",
            "Nils Frahm",
            out_m4a,
        );
        assert!(m4a_aac.contains(&"-c:a".to_string()));
        assert!(m4a_aac.contains(&"copy".to_string()));
        assert!(m4a_aac.contains(&"attached_pic".to_string()));
        assert!(m4a_aac.contains(&"title=Says".to_string()));
        assert!(m4a_aac.contains(&"artist=Nils Frahm".to_string()));

        // Audio Opus stream-copy when source is Opus
        let out_opus = Path::new("/tmp/out.opus");
        let opus_args = build_native_ffmpeg_mux_args(
            DownloadKind::AudioOpus,
            a_path,
            "opus",
            None,
            None,
            "Says",
            "Nils Frahm",
            out_opus,
        );
        assert!(opus_args.contains(&"copy".to_string()));
        assert!(opus_args.contains(&"-vn".to_string()));

        // Video 1080p MP4: `-c:v:0 copy`, `-c:v:1 mjpeg`, `-c:a aac` (when audio is opus), `+faststart`
        let out_mp4 = Path::new("/tmp/out.mp4");
        let mp4_args = build_native_ffmpeg_mux_args(
            DownloadKind::Video1080p,
            a_path,
            "opus",
            Some(v_path),
            Some(c_path),
            "Concert",
            "Studio",
            out_mp4,
        );
        assert!(mp4_args.contains(&"-c:v:0".to_string()));
        assert!(mp4_args.contains(&"aac".to_string()));
        assert!(mp4_args.contains(&"+faststart".to_string()));
        assert!(mp4_args.contains(&"attached_pic".to_string()));
    }
}
