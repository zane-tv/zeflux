use crate::auth::TempCookieFile;
use crate::http::{
    configure_background_tokio_command, validate_ytdlp_target, ProcessGroupGuard,
};
use crate::ytdlp::{
    ffmpeg_location_dir, find_ffmpeg_binary, find_ytdlp_binary, format_ytdlp_error,
    should_retry_ytdlp_error,
};
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::{oneshot, Semaphore};
use tracing::{debug, warn};
use uuid::Uuid;
use zeflux_core::{DownloadKind, DownloadRecord, DownloadStatus, MediaItem, ZefluxStore};

const MAX_CONCURRENT_DOWNLOADS: usize = 3;
const OUTPUT_PATH_MARKER: &str = "ZEFLUX_OUTPUT_PATH:";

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

        Self {
            inner: Arc::new(DownloadManagerInner {
                jobs: Arc::new(RwLock::new(restored)),
                cancellers: Arc::new(RwLock::new(HashMap::new())),
                semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS)),
                store,
                runtime,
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
        }
        {
            let mut cancellers = self.inner.cancellers.write();
            cancellers.insert(record.id.clone(), cancel_tx);
        }
        self.persist_record(&record);

        let manager = self.clone();
        let job_id = record.id.clone();
        let fut = async move {
            manager
                .run_download_job(
                    job_id,
                    target_url,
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

    async fn run_download_job(
        &self,
        job_id: String,
        target_url: String,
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

        for (attempt_idx, (use_cookies, player_client)) in attempts.iter().enumerate() {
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
                "Download attempt {}/{} for kind={} (cookies={}, client={:?})",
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
                _ = &mut cancel_rx => {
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
}
