use crate::innertube::is_valid_video_id;
use crate::json::JsonDoc;
use anyhow::{anyhow, bail, Context, Result};
use reqwest::Client;
use serde::de::DeserializeOwned;
use std::process::{ExitStatus, Stdio};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use url::Url;

/// Maximum response payload read from any HTTP endpoint (`10 MiB`), preventing OOM on
/// malformed or hostile responses even without a `Content-Length` header.
pub const MAX_RESPONSE_BYTES: usize = 10 * 1024 * 1024;

/// Maximum stdout captured from short-lived `yt-dlp` / `ffprobe` metadata subprocesses (`32 MiB`).
/// Raised from `10 MiB` because multi-language / 190+ format `yt-dlp -J` payloads can exceed `11 MiB`.
pub const MAX_SUBPROCESS_STDOUT_BYTES: usize = 32 * 1024 * 1024;

/// Maximum stderr captured from short-lived subprocesses (`512 KiB`).
pub const MAX_SUBPROCESS_STDERR_BYTES: usize = 512 * 1024;

/// Strict TCP/TLS connect timeout for all outbound HTTP requests.
pub const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// Global per-request read/transfer timeout for all outbound HTTP requests.
pub const HTTP_REQUEST_TIMEOUT: Duration = Duration::from_secs(18);

/// Keep-alive idle timeout for pooled HTTP/2 & TLS 1.3 connections.
/// Tightened to `45s` so idle `googlevideo.com` CDN TLS sockets are reclaimed promptly while
/// active `www.youtube.com` / `music.youtube.com` HTTP/2 streams stay warm.
pub const HTTP_POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

/// Maximum idle connections retained per host (HTTP/2 multiplexes concurrent streams on 1–2 sockets).
pub const HTTP_POOL_MAX_IDLE_PER_HOST: usize = 4;

pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Apply platform-specific background subprocess settings to a `tokio::process::Command`:
/// - Windows: `CREATE_NO_WINDOW` (`0x0800_0000`) so subprocesses never flash console windows.
/// - Unix: `process_group(0)` so multi-process tools (e.g. standalone PyInstaller `yt-dlp`
///   bootloader + Python worker child) can be terminated as one atomic process group.
pub fn configure_background_tokio_command(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = cmd;
    }
}

/// Terminate an entire Unix process group (`-pgid`) with `SIGKILL` so PyInstaller bootloader
/// parent + unpacked worker children are killed atomically with zero lingering orphans.
pub fn kill_process_group(pid: u32) {
    #[cfg(unix)]
    {
        if pid == 0 || pid > i32::MAX as u32 {
            return;
        }
        let kill_bin = if std::path::Path::new("/bin/kill").is_file() {
            "/bin/kill"
        } else if std::path::Path::new("/usr/bin/kill").is_file() {
            "/usr/bin/kill"
        } else {
            "kill"
        };
        let _ = std::process::Command::new(kill_bin)
            .args(["-s", "KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

/// RAII guard that kills a spawned child's Unix process group if dropped before `disarm()`
/// (e.g. when a Tokio task is cancelled mid-resolve or on app quit).
pub struct ProcessGroupGuard {
    pgid: Option<u32>,
}

impl ProcessGroupGuard {
    pub fn new(pid: Option<u32>) -> Self {
        Self { pgid: pid }
    }

    pub fn kill_now(&mut self) {
        if let Some(pid) = self.pgid.take() {
            kill_process_group(pid);
        }
    }

    pub fn disarm(&mut self) {
        self.pgid = None;
    }
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        self.kill_now();
    }
}

/// Apply platform-specific hidden-window creation flags (`CREATE_NO_WINDOW` on Windows)
/// to a `std::process::Command` so background subprocesses never flash console windows.
pub fn configure_background_std_command(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Build Zeflux's hardened production `reqwest::Client`:
/// - Explicit `8s` connect timeout and `18s` request timeout
/// - Strict HTTPS-only transport (`https_only(true)`) with TLS 1.2+ via `rustls`
/// - Low-latency `tcp_nodelay(true)`, automatic `gzip` decompression, and bounded HTTP/2 keep-alive pool
pub fn build_http_client() -> Client {
    Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .timeout(HTTP_REQUEST_TIMEOUT)
        .https_only(true)
        .min_tls_version(reqwest::tls::Version::TLS_1_2)
        .tcp_nodelay(true)
        .gzip(true)
        .pool_max_idle_per_host(HTTP_POOL_MAX_IDLE_PER_HOST)
        .pool_idle_timeout(HTTP_POOL_IDLE_TIMEOUT)
        .build()
        .unwrap_or_else(|_| Client::new())
}

static SHARED_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

/// Return the process-wide shared HTTP/2 connection pool so `InnerTubeClient`, `AuthManager`,
/// `LyricsClient`, `SponsorBlockClient`, `VideoDetailsClient`, `AccountSyncClient`, and
/// `UpdaterClient` reuse TLS 1.3 session tickets and HTTP/2 streams across every request.
pub fn shared_http_client() -> Client {
    SHARED_HTTP_CLIENT.get_or_init(build_http_client).clone()
}

/// First allocation for bodies of unknown length; compressed responses never announce theirs.
const UNKNOWN_BODY_CAPACITY: usize = 64 * 1024;

/// Stream an HTTP response body into memory while enforcing a hard `max_bytes` ceiling.
/// Checks `Content-Length` upfront AND enforces the cap on every incoming chunk.
pub async fn read_bounded_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes as u64 {
            bail!(
                "HTTP response Content-Length ({cl} bytes) exceeds limit ({max_bytes} bytes)"
            );
        }
    }

    let initial_cap = resp
        .content_length()
        .map_or(UNKNOWN_BODY_CAPACITY, |n| n as usize)
        .min(max_bytes);
    let mut buf = Vec::with_capacity(initial_cap);

    while let Some(chunk) = resp
        .chunk()
        .await
        .context("failed reading HTTP response chunk")?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            bail!("HTTP response body exceeded maximum allowed size ({max_bytes} bytes)");
        }
        buf.extend_from_slice(&chunk);
    }

    Ok(buf)
}

/// Stream an HTTP response body as UTF-8 text within `max_bytes`.
pub async fn read_bounded_text(resp: reqwest::Response, max_bytes: usize) -> Result<String> {
    let bytes = read_bounded_bytes(resp, max_bytes).await?;
    String::from_utf8(bytes).context("HTTP response body was not valid UTF-8")
}

/// Stream and deserialize an HTTP JSON response within `max_bytes`.
pub async fn read_bounded_json<T: DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<T> {
    let bytes = read_bounded_bytes(resp, max_bytes).await?;
    serde_json::from_slice(&bytes).context("HTTP response JSON decode failed")
}

/// Stream and index an HTTP JSON response within `max_bytes` for the InnerTube parsers.
pub(crate) async fn read_bounded_doc(resp: reqwest::Response, max_bytes: usize) -> Result<JsonDoc> {
    let bytes = read_bounded_bytes(resp, max_bytes).await?;
    JsonDoc::parse(bytes).context("HTTP response JSON decode failed")
}

/// Captured output from a bounded, timeout-enforced subprocess invocation.
#[derive(Debug)]
pub struct BoundedCommandOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Execute `cmd` with `stdin(Stdio::null())`, `kill_on_drop(true)`, bounded stdout/stderr
/// buffers, and a hard timeout. On timeout, explicitly kills AND reaps (`wait()`) the child
/// process so zero zombie or orphan processes can survive.
pub async fn run_command_with_timeout(
    mut cmd: Command,
    timeout: Duration,
    max_stdout: usize,
    max_stderr: usize,
) -> Result<BoundedCommandOutput> {
    configure_background_tokio_command(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().context("failed to spawn subprocess")?;
    let mut pg_guard = ProcessGroupGuard::new(child.id());
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_task = tokio::spawn(async move {
        match stdout_pipe {
            Some(pipe) => drain_bounded(pipe, max_stdout).await,
            None => Ok(Vec::new()),
        }
    });
    let stderr_task = tokio::spawn(async move {
        match stderr_pipe {
            Some(pipe) => drain_bounded(pipe, max_stderr).await,
            None => Ok(Vec::new()),
        }
    });

    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => {
            pg_guard.disarm();
            let stdout = stdout_task.await.unwrap_or_else(|_| Ok(Vec::new()))?;
            let stderr = stderr_task.await.unwrap_or_else(|_| Ok(Vec::new()))?;
            Ok(BoundedCommandOutput {
                status,
                stdout,
                stderr,
            })
        }
        Ok(Err(err)) => {
            pg_guard.kill_now();
            let _ = child.kill().await;
            let _ = child.wait().await;
            stdout_task.abort();
            stderr_task.abort();
            Err(anyhow!("subprocess wait failed: {err}"))
        }
        Err(_) => {
            pg_guard.kill_now();
            let _ = child.kill().await;
            let _ = child.wait().await;
            stdout_task.abort();
            stderr_task.abort();
            bail!("subprocess timed out after {}s", timeout.as_secs())
        }
    }
}

async fn drain_bounded<R: AsyncRead + Unpin>(mut reader: R, max_bytes: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(8 * 1024);
    (&mut reader)
        .take(max_bytes as u64)
        .read_to_end(&mut out)
        .await?;
    // Keep reading past the limit so the child never blocks on a full pipe.
    tokio::io::copy(&mut reader, &mut tokio::io::sink()).await?;
    Ok(out)
}

/// Validate a YouTube channel ID (`UC...`), rejecting flag injection (`-...`), whitespace,
/// and control characters.
pub fn is_valid_channel_id(id: &str) -> bool {
    let s = id.trim();
    s.starts_with("UC")
        && (3..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Validate a YouTube playlist ID, rejecting leading `-`, whitespace, and control characters.
pub fn is_valid_playlist_id(id: &str) -> bool {
    let s = id.trim();
    !s.is_empty()
        && !s.starts_with('-')
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_youtube_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "youtube.com" || h.ends_with(".youtube.com") || h == "youtu.be"
}

/// Strictly validate and canonicalize a video ID or YouTube URL before passing it to `yt-dlp`.
/// Rejects flag injection (leading `-`), control characters, whitespace, and non-YouTube URLs.
pub fn validate_ytdlp_target(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Empty YouTube video ID or URL");
    }
    if trimmed.starts_with('-') {
        bail!("Rejected invalid YouTube target starting with '-'");
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("Rejected YouTube target containing whitespace or control characters");
    }

    if is_valid_video_id(trimmed) {
        return Ok(format!("https://www.youtube.com/watch?v={trimmed}"));
    }

    let candidate = if trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("https://{rest}")
    } else if trimmed.starts_with("youtube.com/")
        || trimmed.starts_with("www.youtube.com/")
        || trimmed.starts_with("m.youtube.com/")
        || trimmed.starts_with("music.youtube.com/")
        || trimmed.starts_with("youtu.be/")
    {
        format!("https://{trimmed}")
    } else {
        bail!("Unsupported YouTube target: expected a valid video ID or youtube.com/youtu.be URL");
    };

    let parsed = Url::parse(&candidate).context("Invalid YouTube URL")?;
    if parsed.scheme() != "https" {
        bail!("Only HTTPS YouTube URLs are permitted");
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow!("YouTube URL is missing host"))?;
    if !is_youtube_host(host) {
        bail!("URL host '{host}' is not a permitted YouTube domain");
    }

    Ok(parsed.into())
}

/// Strictly validate a YouTube playlist URL or bare playlist ID before passing it to `yt-dlp`.
pub fn validate_ytdlp_playlist_url(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Empty YouTube playlist URL");
    }
    if trimmed.starts_with('-') {
        bail!("Rejected invalid playlist target starting with '-'");
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("Rejected playlist target containing whitespace or control characters");
    }

    if !trimmed.contains("://") && !trimmed.contains('/') && is_valid_playlist_id(trimmed) {
        return Ok(format!("https://www.youtube.com/playlist?list={trimmed}"));
    }

    validate_ytdlp_target(trimmed)
}

/// Sanitize a user search query before building a `ytsearchN:<query>` argument for `yt-dlp`.
pub fn sanitize_ytdlp_search_query(query: &str) -> Result<String> {
    let clean: String = query
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if clean.is_empty() {
        bail!("Search query cannot be empty");
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_video_targets_and_rejects_flag_injection() {
        assert_eq!(
            validate_ytdlp_target("dQw4w9WgXcQ").unwrap(),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        );
        assert_eq!(
            validate_ytdlp_target("http://youtu.be/dQw4w9WgXcQ").unwrap(),
            "https://youtu.be/dQw4w9WgXcQ"
        );
        assert_eq!(
            validate_ytdlp_target("https://music.youtube.com/watch?v=dQw4w9WgXcQ").unwrap(),
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ"
        );

        assert!(validate_ytdlp_target("--exec=touch /tmp/pwn").is_err());
        assert!(validate_ytdlp_target("-o").is_err());
        assert!(validate_ytdlp_target("file:///etc/passwd").is_err());
        assert!(validate_ytdlp_target("https://evil.example.com/watch?v=dQw4w9WgXcQ").is_err());
        assert!(validate_ytdlp_target("dQw4w9WgXcQ\n--exec").is_err());
        assert!(validate_ytdlp_target("dQw4w9WgXcQ --version").is_err());
    }

    #[test]
    fn validates_channel_and_playlist_ids_strictly() {
        assert!(is_valid_channel_id("UCuAXFkgsw1L7xaCfnd5JJOw"));
        assert!(is_valid_channel_id("UC123"));
        assert!(!is_valid_channel_id("-UC123"));
        assert!(!is_valid_channel_id("UC123 --flag"));
        assert!(!is_valid_channel_id("UC\n123"));
        assert!(!is_valid_channel_id("not_a_channel"));

        assert!(is_valid_playlist_id("PL12345_abc-99"));
        assert!(!is_valid_playlist_id("-PL123"));
        assert!(!is_valid_playlist_id("PL 123"));

        assert_eq!(
            validate_ytdlp_playlist_url("PL12345_abc").unwrap(),
            "https://www.youtube.com/playlist?list=PL12345_abc"
        );
        assert!(validate_ytdlp_playlist_url("--config-location /tmp/bad").is_err());
    }

    #[tokio::test]
    async fn run_command_with_timeout_kills_and_reaps_hung_subprocess() {
        #[cfg(unix)]
        let cmd = {
            let mut c = Command::new("/bin/sleep");
            c.arg("30");
            c
        };
        #[cfg(windows)]
        let cmd = {
            let mut c = Command::new("cmd");
            c.args(["/C", "ping -n 30 127.0.0.1 >nul"]);
            c
        };

        let start = std::time::Instant::now();
        let err = run_command_with_timeout(cmd, Duration::from_millis(150), 4096, 4096)
            .await
            .expect_err("hung subprocess must time out");
        assert!(err.to_string().contains("timed out"));
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "timeout must kill and reap promptly"
        );
    }

    #[tokio::test]
    async fn run_command_with_timeout_caps_stdout_without_blocking() {
        #[cfg(unix)]
        let cmd = {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", "printf '0123456789abcdef'"]);
            c
        };
        #[cfg(windows)]
        let cmd = {
            let mut c = Command::new("cmd");
            c.args(["/C", "echo 0123456789abcdef"]);
            c
        };

        let out = run_command_with_timeout(cmd, Duration::from_secs(3), 8, 1024)
            .await
            .expect("command should succeed");
        assert!(out.status.success());
        assert_eq!(out.stdout, b"01234567");
        const _: () = assert!(MAX_SUBPROCESS_STDOUT_BYTES >= 32 * 1024 * 1024);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_command_with_timeout_kills_nested_process_group_children() {
        let pid_file =
            std::env::temp_dir().join(format!("zeflux-pg-test-{}.pid", uuid::Uuid::new_v4()));
        let script = format!("sleep 30 & echo $! > '{}' ; wait", pid_file.display());
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", &script]);

        let err = run_command_with_timeout(cmd, Duration::from_millis(250), 4096, 4096)
            .await
            .expect_err("nested child process group must time out");
        assert!(err.to_string().contains("timed out"));

        // Poll briefly so init/kernel finishes reaping the SIGKILLed nested sleep child on loaded CI runners.
        if let Ok(raw_pid) = std::fs::read_to_string(&pid_file) {
            if let Ok(child_pid) = raw_pid.trim().parse::<u32>() {
                let mut alive = true;
                for _ in 0..15 {
                    alive = std::process::Command::new("/bin/kill")
                        .args(["-0", &child_pid.to_string()])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if !alive {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                assert!(
                    !alive,
                    "nested process-group child PID {child_pid} must be terminated on timeout"
                );
            }
        }
        let _ = std::fs::remove_file(&pid_file);
    }
}
