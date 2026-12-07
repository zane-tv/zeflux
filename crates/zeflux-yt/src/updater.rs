use crate::http::{read_bounded_json, read_bounded_text, MAX_RESPONSE_BYTES};
use crate::text::sanitize_multiline_text;
use anyhow::{anyhow, bail, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use url::Url;
use zeflux_core::{
    default_app_data_dir, detect_current_install_mode, ensure_private_dir,
    expected_linux_deb_asset_name, expected_release_asset_name, is_newer_version,
    managed_override_bin_dir, normalized_tool_filename, parse_sha256sums, SemVer, Sha256Hasher,
    UpdateInstallMode, UpdateProgress, UpdateRelease,
};

pub const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/zane-tv/zeflux/releases/latest";
pub const YTDLP_LATEST_DOWNLOAD_BASE: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
pub const YTDLP_SHA256SUMS_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";

/// Hard transfer cap (`256 MiB`) for All-in-One bundled release downloads (~75–115 MiB).
pub const MAX_UPDATE_ASSET_BYTES: u64 = 256 * 1024 * 1024;

/// Generous transfer timeout (`300s`) for large release downloads on slower networks.
pub const UPDATE_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// Maximum size for `SHA256SUMS.txt` (`512 KiB`).
const MAX_SHA256SUMS_BYTES: usize = 512 * 1024;

const SHA256SUMS_ASSET_NAME: &str = "SHA256SUMS.txt";

/// Injection-free POSIX helper script for macOS `.app` replacement.
/// Reads all dynamic paths strictly from environment variables (`ZEFLUX_PID`, `ZEFLUX_DMG`,
/// `ZEFLUX_APP_DEST`) — never interpolates paths into shell source.
pub const MACOS_APPLY_SCRIPT: &str = r#"#!/bin/sh
set -eu

if [ -z "${ZEFLUX_PID:-}" ] || [ -z "${ZEFLUX_DMG:-}" ] || [ -z "${ZEFLUX_APP_DEST:-}" ]; then
    exit 2
fi

i=0
while [ "$i" -lt 150 ]; do
    if ! kill -0 "$ZEFLUX_PID" 2>/dev/null; then
        break
    fi
    sleep 0.2
    i=$((i + 1))
done

MOUNT_DIR=$(mktemp -d "${TMPDIR:-/tmp}/zeflux-upd-mount.XXXXXX")
MOUNT_POINT=""
cleanup() {
    if [ -n "$MOUNT_POINT" ]; then
        hdiutil detach -force "$MOUNT_POINT" >/dev/null 2>&1 || true
    fi
    rm -rf "$MOUNT_DIR" >/dev/null 2>&1 || true
}
trap cleanup EXIT

hdiutil attach -nobrowse -readonly -mountrandom "$MOUNT_DIR" "$ZEFLUX_DMG" >/dev/null

SRC_APP=$(find "$MOUNT_DIR" -maxdepth 3 -name "Zeflux.app" -type d | head -n 1)
if [ -z "$SRC_APP" ] || [ ! -d "$SRC_APP" ]; then
    exit 3
fi
MOUNT_POINT=$(dirname "$SRC_APP")

NEW_APP="${ZEFLUX_APP_DEST}.new"
BAK_APP="${ZEFLUX_APP_DEST}.bak"
rm -rf "$NEW_APP" "$BAK_APP"

ditto "$SRC_APP" "$NEW_APP"
xattr -cr "$NEW_APP" >/dev/null 2>&1 || true

if [ -d "$ZEFLUX_APP_DEST" ]; then
    mv "$ZEFLUX_APP_DEST" "$BAK_APP"
fi

if mv "$NEW_APP" "$ZEFLUX_APP_DEST"; then
    rm -rf "$BAK_APP"
else
    if [ -d "$BAK_APP" ]; then
        mv "$BAK_APP" "$ZEFLUX_APP_DEST" || true
    fi
    exit 4
fi

hdiutil detach -force "$MOUNT_POINT" >/dev/null 2>&1 || true
MOUNT_POINT=""
rm -f "$ZEFLUX_DMG" >/dev/null 2>&1 || true

open -n "$ZEFLUX_APP_DEST"
"#;

/// Injection-free POSIX helper script for Linux user-space tarball replacement.
/// Reads all dynamic paths strictly from environment variables (`ZEFLUX_PID`, `ZEFLUX_TARBALL`,
/// `ZEFLUX_INSTALL_DIR`, `ZEFLUX_RELAUNCH_BIN`).
pub const LINUX_APPLY_SCRIPT: &str = r#"#!/bin/sh
set -eu

if [ -z "${ZEFLUX_PID:-}" ] || [ -z "${ZEFLUX_TARBALL:-}" ] || [ -z "${ZEFLUX_INSTALL_DIR:-}" ]; then
    exit 2
fi

i=0
while [ "$i" -lt 150 ]; do
    if ! kill -0 "$ZEFLUX_PID" 2>/dev/null; then
        break
    fi
    sleep 0.2
    i=$((i + 1))
done

STAGE_DIR=$(mktemp -d "${TMPDIR:-/tmp}/zeflux-upd-stage.XXXXXX")
cleanup() {
    rm -rf "$STAGE_DIR" >/dev/null 2>&1 || true
}
trap cleanup EXIT

tar -xzf "$ZEFLUX_TARBALL" -C "$STAGE_DIR"
SRC_BIN=$(find "$STAGE_DIR" -maxdepth 3 -name "zeflux" -type f | head -n 1)
if [ -z "$SRC_BIN" ] || [ ! -f "$SRC_BIN" ]; then
    exit 3
fi
SRC_ROOT=$(dirname "$SRC_BIN")

mkdir -p "$ZEFLUX_INSTALL_DIR"
DEST_BIN="${ZEFLUX_INSTALL_DIR}/zeflux"
BAK_BIN="${DEST_BIN}.bak"

cp "$SRC_BIN" "${DEST_BIN}.new"
chmod 755 "${DEST_BIN}.new"
if [ -f "$DEST_BIN" ]; then
    mv "$DEST_BIN" "$BAK_BIN"
fi
if mv "${DEST_BIN}.new" "$DEST_BIN"; then
    rm -f "$BAK_BIN"
else
    if [ -f "$BAK_BIN" ]; then
        mv "$BAK_BIN" "$DEST_BIN" || true
    fi
    exit 4
fi

if [ -d "${SRC_ROOT}/bin" ]; then
    DEST_TOOLS="${ZEFLUX_INSTALL_DIR}/bin"
    rm -rf "${DEST_TOOLS}.new" "${DEST_TOOLS}.bak"
    cp -R "${SRC_ROOT}/bin" "${DEST_TOOLS}.new"
    if [ -d "$DEST_TOOLS" ]; then
        mv "$DEST_TOOLS" "${DEST_TOOLS}.bak"
    fi
    if mv "${DEST_TOOLS}.new" "$DEST_TOOLS"; then
        rm -rf "${DEST_TOOLS}.bak"
    else
        if [ -d "${DEST_TOOLS}.bak" ]; then
            mv "${DEST_TOOLS}.bak" "$DEST_TOOLS" || true
        fi
        exit 5
    fi
fi

rm -f "$ZEFLUX_TARBALL" >/dev/null 2>&1 || true

LAUNCH_BIN="${ZEFLUX_RELAUNCH_BIN:-$DEST_BIN}"
nohup "$LAUNCH_BIN" >/dev/null 2>&1 &
"#;

/// Outcome after staging a verified update package for installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateApplyOutcome {
    /// Background updater / installer has been launched; the UI should now call `cx.quit()`.
    RestartRequired,
    /// Package saved to a user-accessible location (e.g. `.deb` in Downloads) ready for manual install.
    OpenedInstaller(PathBuf),
    /// Dev build or unsupported install mode: open the GitHub Release page in browser.
    OpenReleasePage(String),
}

/// Intermediate parsed release candidate before fetching `SHA256SUMS.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUpdateCandidate {
    pub version: String,
    pub tag_name: String,
    pub release_notes: String,
    pub html_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size_bytes: u64,
    pub sha256sums_url: String,
    pub published_at: String,
    pub install_mode: UpdateInstallMode,
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseDto {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAssetDto>,
}

#[derive(Debug, Deserialize)]
struct GitHubAssetDto {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Strictly validate that a URL uses HTTPS on a trusted GitHub release host
/// (`github.com` or `*.githubusercontent.com`) with no embedded credentials.
pub fn is_trusted_github_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    lower == "github.com" || lower.ends_with(".githubusercontent.com")
}

/// Validate and return a safe single-component filename for an update artifact
/// (rejecting path traversal, slashes, leading dots, and control chars).
pub fn sanitize_update_filename(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        bail!("Unsafe update asset filename: '{trimmed}'");
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        bail!("Update asset filename contains unsupported characters: '{trimmed}'");
    }
    Ok(trimmed.to_string())
}

/// Pure, unit-testable parser for GitHub `/releases/latest` JSON:
/// - Rejects `draft` and `prerelease` releases (returns `Ok(None)`)
/// - Rejects non-newer or invalid SemVer tags (returns `Ok(None)`)
/// - Selects the exact target asset (`.dmg`, `.exe`, `.tar.gz`, or `.deb` for `LinuxSystemPackage`)
/// - Requires BOTH `asset_url` AND mandatory `SHA256SUMS.txt` on trusted GitHub HTTPS hosts
pub fn select_update_candidate_from_json(
    val: &Value,
    current_version: &str,
    target_os: &str,
    target_arch: &str,
    install_mode: UpdateInstallMode,
) -> Result<Option<ParsedUpdateCandidate>> {
    let dto: GitHubReleaseDto =
        serde_json::from_value(val.clone()).context("Failed to parse GitHub latest release JSON")?;

    if dto.draft || dto.prerelease {
        return Ok(None);
    }

    let Some(semver) = SemVer::parse(&dto.tag_name) else {
        return Ok(None);
    };
    if !is_newer_version(current_version, &dto.tag_name) {
        return Ok(None);
    }

    if !is_trusted_github_url(&dto.html_url) {
        bail!("GitHub release html_url is not a trusted HTTPS GitHub URL");
    }

    let version = semver.to_string();
    let expected_asset = match &install_mode {
        UpdateInstallMode::LinuxSystemPackage => expected_linux_deb_asset_name(&version),
        _ => expected_release_asset_name(&version, target_os, target_arch).ok_or_else(|| {
            anyhow!("No update asset naming rule for platform {target_os}/{target_arch}")
        })?,
    };

    let sums_asset = dto
        .assets
        .iter()
        .find(|a| a.name == SHA256SUMS_ASSET_NAME)
        .ok_or_else(|| {
            anyhow!(
                "Release {} is missing mandatory {SHA256SUMS_ASSET_NAME}; refusing unverified update",
                dto.tag_name
            )
        })?;
    if !is_trusted_github_url(&sums_asset.browser_download_url) {
        bail!("{SHA256SUMS_ASSET_NAME} download URL is not on a trusted GitHub HTTPS host");
    }

    let target_asset = dto
        .assets
        .iter()
        .find(|a| a.name == expected_asset)
        .ok_or_else(|| {
            anyhow!(
                "Release {} does not include expected asset '{expected_asset}'",
                dto.tag_name
            )
        })?;

    let safe_asset_name = sanitize_update_filename(&target_asset.name)?;
    if !is_trusted_github_url(&target_asset.browser_download_url) {
        bail!("Release asset download URL is not on a trusted GitHub HTTPS host");
    }
    if target_asset.size > MAX_UPDATE_ASSET_BYTES {
        bail!(
            "Release asset '{}' ({} bytes) exceeds maximum allowed size ({MAX_UPDATE_ASSET_BYTES} bytes)",
            safe_asset_name,
            target_asset.size
        );
    }

    let release_notes = dto
        .body
        .as_deref()
        .map(sanitize_multiline_text)
        .unwrap_or_default();
    let published_at = dto.published_at.unwrap_or_default().trim().to_string();

    Ok(Some(ParsedUpdateCandidate {
        version,
        tag_name: dto.tag_name.trim().to_string(),
        release_notes,
        html_url: dto.html_url.trim().to_string(),
        asset_name: safe_asset_name,
        asset_url: target_asset.browser_download_url.trim().to_string(),
        asset_size_bytes: target_asset.size,
        sha256sums_url: sums_asset.browser_download_url.trim().to_string(),
        published_at,
        install_mode,
    }))
}

/// Verify a streamed byte source into `part_path`, compute its SHA-256 while reporting progress,
/// and atomically rename to `dest_path` ONLY when the digest matches `expected_sha256` (otherwise
/// immediately deletes `part_path` and returns an error).
pub async fn write_and_verify_chunks<I, E, F>(
    chunks: I,
    total_bytes: u64,
    expected_sha256: &str,
    part_path: &Path,
    dest_path: &Path,
    on_progress: F,
) -> Result<PathBuf>
where
    I: IntoIterator<Item = std::result::Result<Vec<u8>, E>>,
    E: std::fmt::Display,
    F: Fn(UpdateProgress),
{
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("Invalid expected SHA-256 digest");
    }

    let mut file = tokio::fs::File::create(part_path)
        .await
        .with_context(|| format!("Failed to create staging file {}", part_path.display()))?;
    let mut hasher = Sha256Hasher::new();
    let mut downloaded: u64 = 0;
    let started = Instant::now();
    let mut last_emit = Instant::now()
        .checked_sub(Duration::from_millis(200))
        .unwrap_or(started);

    for item in chunks {
        let bytes = match item {
            Ok(b) => b,
            Err(err) => {
                drop(file);
                let _ = tokio::fs::remove_file(part_path).await;
                bail!("Update download interrupted: {err}");
            }
        };
        let next_total = downloaded.saturating_add(bytes.len() as u64);
        if next_total > MAX_UPDATE_ASSET_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(part_path).await;
            bail!(
                "Update download exceeded maximum allowed size ({MAX_UPDATE_ASSET_BYTES} bytes)"
            );
        }
        if let Err(err) = file.write_all(&bytes).await {
            drop(file);
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(err).context("Failed writing update chunk to disk");
        }
        hasher.update(&bytes);
        downloaded = next_total;

        if last_emit.elapsed() >= Duration::from_millis(100) {
            let elapsed = started.elapsed().as_secs_f64().max(0.001);
            on_progress(UpdateProgress {
                downloaded_bytes: downloaded,
                total_bytes: total_bytes.max(downloaded),
                speed_bps: downloaded as f64 / elapsed,
            });
            last_emit = Instant::now();
        }
    }

    if let Err(err) = file.flush().await {
        drop(file);
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(err).context("Failed flushing downloaded update file");
    }
    drop(file);

    let actual_sha256 = hasher.finalize_hex();
    if actual_sha256 != expected {
        let _ = tokio::fs::remove_file(part_path).await;
        bail!(
            "SHA-256 verification failed (expected {}, got {}); deleted unverified download",
            &expected[..12],
            &actual_sha256[..12]
        );
    }

    let elapsed = started.elapsed().as_secs_f64().max(0.001);
    on_progress(UpdateProgress {
        downloaded_bytes: downloaded,
        total_bytes: total_bytes.max(downloaded),
        speed_bps: downloaded as f64 / elapsed,
    });

    if dest_path.exists() {
        let _ = tokio::fs::remove_file(dest_path).await;
    }
    tokio::fs::rename(part_path, dest_path)
        .await
        .with_context(|| {
            format!(
                "Failed moving verified update from {} to {}",
                part_path.display(),
                dest_path.display()
            )
        })?;

    Ok(dest_path.to_path_buf())
}

/// Client for checking GitHub Releases, streaming SHA-256 verified update packages, and staging
/// atomic OS-native installers.
#[derive(Clone)]
pub struct UpdaterClient {
    http: Client,
}

impl UpdaterClient {
    pub fn new(http: Client) -> Self {
        Self { http }
    }

    /// Check GitHub `/releases/latest` for a newer stable release matching the current OS/arch,
    /// fetching and requiring its mandatory `SHA256SUMS.txt` digest.
    pub async fn check_for_update(&self, current_version: &str) -> Result<Option<UpdateRelease>> {
        let cur = current_version.trim();
        let ua = format!("Zeflux/{cur}");

        let resp = self
            .http
            .get(GITHUB_LATEST_RELEASE_URL)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", &ua)
            .send()
            .await
            .context("Failed to contact GitHub Releases API")?;

        if !resp.status().is_success() {
            bail!("GitHub Releases API returned HTTP {}", resp.status());
        }

        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("Failed to decode GitHub Releases API JSON")?;

        let install_mode = detect_current_install_mode();
        let Some(candidate) = select_update_candidate_from_json(
            &val,
            cur,
            std::env::consts::OS,
            std::env::consts::ARCH,
            install_mode,
        )?
        else {
            return Ok(None);
        };

        let sums_resp = self
            .http
            .get(&candidate.sha256sums_url)
            .header("User-Agent", &ua)
            .send()
            .await
            .context("Failed to download release SHA256SUMS.txt")?;

        if !sums_resp.status().is_success() {
            bail!(
                "Failed to fetch mandatory {SHA256SUMS_ASSET_NAME} (HTTP {})",
                sums_resp.status()
            );
        }

        let sums_text = read_bounded_text(sums_resp, MAX_SHA256SUMS_BYTES)
            .await
            .context("Failed reading SHA256SUMS.txt")?;

        let expected_sha256 =
            parse_sha256sums(&sums_text, &candidate.asset_name).ok_or_else(|| {
                anyhow!(
                    "{SHA256SUMS_ASSET_NAME} does not contain a valid SHA-256 digest for '{}'; refusing unverified update",
                    candidate.asset_name
                )
            })?;

        Ok(Some(UpdateRelease {
            version: candidate.version,
            tag_name: candidate.tag_name,
            release_notes: candidate.release_notes,
            html_url: candidate.html_url,
            asset_name: candidate.asset_name,
            asset_url: candidate.asset_url,
            asset_size_bytes: candidate.asset_size_bytes,
            expected_sha256,
            published_at: candidate.published_at,
            install_mode: candidate.install_mode,
        }))
    }

    /// Stream-download `release.asset_url` into `<app_data_dir>/updates/<asset>.part`, verify
    /// every byte against `release.expected_sha256`, delete `.part` immediately on mismatch, and
    /// atomically rename to `<app_data_dir>/updates/<asset>` on success.
    pub async fn download_and_verify_update<F>(
        &self,
        release: &UpdateRelease,
        on_progress: F,
    ) -> Result<PathBuf>
    where
        F: Fn(UpdateProgress) + Send + Sync + 'static,
    {
        if !is_trusted_github_url(&release.asset_url) {
            bail!("Refusing update download from untrusted host");
        }
        let safe_name = sanitize_update_filename(&release.asset_name)?;
        let expected = release.expected_sha256.trim().to_ascii_lowercase();
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("Update release is missing a valid 64-hex SHA-256 digest");
        }

        let updates_dir = default_app_data_dir()?.join("updates");
        ensure_private_dir(&updates_dir)?;
        let part_path = updates_dir.join(format!("{safe_name}.part"));
        let dest_path = updates_dir.join(&safe_name);

        let mut resp = self
            .http
            .get(&release.asset_url)
            .header("User-Agent", format!("Zeflux/{}", env!("CARGO_PKG_VERSION")))
            .timeout(UPDATE_DOWNLOAD_TIMEOUT)
            .send()
            .await
            .context("Failed to start update package download")?;

        if !resp.status().is_success() {
            bail!("Update package download returned HTTP {}", resp.status());
        }

        if let Some(cl) = resp.content_length() {
            if cl > MAX_UPDATE_ASSET_BYTES {
                bail!(
                    "Update package Content-Length ({cl} bytes) exceeds maximum allowed size ({MAX_UPDATE_ASSET_BYTES} bytes)"
                );
            }
        }

        let total_bytes = resp
            .content_length()
            .unwrap_or(release.asset_size_bytes);

        let mut file = tokio::fs::File::create(&part_path)
            .await
            .with_context(|| format!("Failed to create {}", part_path.display()))?;
        let mut hasher = Sha256Hasher::new();
        let mut downloaded: u64 = 0;
        let started = Instant::now();
        let mut last_emit = Instant::now()
            .checked_sub(Duration::from_millis(200))
            .unwrap_or(started);

        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    let next_total = downloaded.saturating_add(chunk.len() as u64);
                    if next_total > MAX_UPDATE_ASSET_BYTES {
                        drop(file);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        bail!(
                            "Update package exceeded maximum allowed size ({MAX_UPDATE_ASSET_BYTES} bytes)"
                        );
                    }
                    if let Err(err) = file.write_all(&chunk).await {
                        drop(file);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return Err(err).context("Failed writing update download chunk");
                    }
                    hasher.update(&chunk);
                    downloaded = next_total;

                    if last_emit.elapsed() >= Duration::from_millis(100) {
                        let elapsed = started.elapsed().as_secs_f64().max(0.001);
                        on_progress(UpdateProgress {
                            downloaded_bytes: downloaded,
                            total_bytes: total_bytes.max(downloaded),
                            speed_bps: downloaded as f64 / elapsed,
                        });
                        last_emit = Instant::now();
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    drop(file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(err).context("Update download stream failed");
                }
            }
        }

        if let Err(err) = file.flush().await {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(err).context("Failed flushing update download");
        }
        drop(file);

        let actual_sha256 = hasher.finalize_hex();
        if actual_sha256 != expected {
            let _ = tokio::fs::remove_file(&part_path).await;
            bail!(
                "SHA-256 verification failed for '{}' (expected {}, got {}); deleted unverified download",
                safe_asset_preview(&safe_name),
                &expected[..12],
                &actual_sha256[..12]
            );
        }

        let elapsed = started.elapsed().as_secs_f64().max(0.001);
        on_progress(UpdateProgress {
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.max(downloaded),
            speed_bps: downloaded as f64 / elapsed,
        });

        if dest_path.exists() {
            let _ = tokio::fs::remove_file(&dest_path).await;
        }
        tokio::fs::rename(&part_path, &dest_path)
            .await
            .with_context(|| {
                format!(
                    "Failed finalizing verified update at {}",
                    dest_path.display()
                )
            })?;

        Ok(dest_path)
    }

    /// Stage and launch the platform-appropriate updater for a SHA-256 verified package.
    pub fn stage_and_apply_update(
        &self,
        verified_path: &Path,
        release: &UpdateRelease,
    ) -> Result<UpdateApplyOutcome> {
        match &release.install_mode {
            UpdateInstallMode::DevBuild => {
                if !is_trusted_github_url(&release.html_url) {
                    bail!("Untrusted release URL");
                }
                Ok(UpdateApplyOutcome::OpenReleasePage(release.html_url.clone()))
            }
            UpdateInstallMode::MacOsAppBundle(dest_app) => {
                if !verified_path.is_file() {
                    bail!(
                        "Verified update artifact not found: {}",
                        verified_path.display()
                    );
                }
                apply_macos_bundle(verified_path, dest_app, &release.html_url)
            }
            UpdateInstallMode::WindowsInstaller => {
                if !verified_path.is_file() {
                    bail!(
                        "Verified update installer not found: {}",
                        verified_path.display()
                    );
                }
                apply_windows_installer(verified_path, &release.html_url)
            }
            UpdateInstallMode::LinuxUserTarball(install_dir) => {
                if !verified_path.is_file() {
                    bail!(
                        "Verified update archive not found: {}",
                        verified_path.display()
                    );
                }
                apply_linux_tarball(verified_path, install_dir, &release.html_url)
            }
            UpdateInstallMode::LinuxSystemPackage => {
                if !verified_path.is_file() {
                    bail!(
                        "Verified update package not found: {}",
                        verified_path.display()
                    );
                }
                let safe_name = sanitize_update_filename(&release.asset_name)?;
                if let Some(downloads) = user_downloads_dir() {
                    let _ = std::fs::create_dir_all(&downloads);
                    let dest = downloads.join(&safe_name);
                    if std::fs::copy(verified_path, &dest).is_ok() {
                        return Ok(UpdateApplyOutcome::OpenedInstaller(dest));
                    }
                }
                Ok(UpdateApplyOutcome::OpenedInstaller(
                    verified_path.to_path_buf(),
                ))
            }
        }
    }

    /// Download, verify (mandatory SHA-256 against official `SHA2-256SUMS`), and atomically
    /// install the optional `yt-dlp` fallback binary into `zeflux_core::managed_override_bin_dir()`.
    pub async fn install_optional_ytdlp_fallback<F>(&self, on_progress: F) -> Result<PathBuf>
    where
        F: Fn(UpdateProgress) + Send + Sync + 'static,
    {
        let asset_name = expected_ytdlp_release_asset_name();
        let asset_url = format!("{YTDLP_LATEST_DOWNLOAD_BASE}/{asset_name}");
        if !is_trusted_github_url(YTDLP_SHA256SUMS_URL) || !is_trusted_github_url(&asset_url) {
            bail!("Refusing to download optional yt-dlp from untrusted URL");
        }

        // 1. Fetch & parse official yt-dlp SHA2-256SUMS manifest.
        let sums_resp = self
            .http
            .get(YTDLP_SHA256SUMS_URL)
            .header("User-Agent", format!("Zeflux/{}", env!("CARGO_PKG_VERSION")))
            .send()
            .await
            .context("Failed to fetch official yt-dlp SHA2-256SUMS")?;
        if !sums_resp.status().is_success() {
            bail!(
                "Official yt-dlp SHA2-256SUMS returned HTTP {}",
                sums_resp.status()
            );
        }
        let sums_text = read_bounded_text(sums_resp, MAX_SHA256SUMS_BYTES)
            .await
            .context("Failed reading yt-dlp SHA2-256SUMS")?;
        let expected_sha256 = select_ytdlp_sha256(&sums_text, asset_name)?;

        // 2. Prepare user-writable override bin dir (`<app_data>/bin`).
        let bin_dir = managed_override_bin_dir()
            .ok_or_else(|| anyhow!("Could not locate user override bin directory"))?;
        ensure_private_dir(&bin_dir)?;
        let dest_name = normalized_tool_filename("yt-dlp", cfg!(windows));
        let dest_path = bin_dir.join(&dest_name);
        let part_path = bin_dir.join(format!("{dest_name}.part"));

        // 3. Stream-download & hash on the fly, reporting live progress.
        let mut resp = self
            .http
            .get(&asset_url)
            .header("User-Agent", format!("Zeflux/{}", env!("CARGO_PKG_VERSION")))
            .timeout(UPDATE_DOWNLOAD_TIMEOUT)
            .send()
            .await
            .context("Failed to download official yt-dlp binary")?;
        if !resp.status().is_success() {
            bail!("yt-dlp binary download returned HTTP {}", resp.status());
        }
        let total_bytes = resp.content_length().unwrap_or(0);
        if total_bytes > MAX_UPDATE_ASSET_BYTES {
            bail!("yt-dlp binary exceeds maximum allowed size ({MAX_UPDATE_ASSET_BYTES} bytes)");
        }

        let mut file = tokio::fs::File::create(&part_path)
            .await
            .with_context(|| format!("Failed to create {}", part_path.display()))?;
        let mut hasher = Sha256Hasher::new();
        let mut downloaded: u64 = 0;
        let started = Instant::now();
        let mut last_emit = Instant::now()
            .checked_sub(Duration::from_millis(200))
            .unwrap_or(started);

        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    let next_total = downloaded.saturating_add(chunk.len() as u64);
                    if next_total > MAX_UPDATE_ASSET_BYTES {
                        drop(file);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        bail!("yt-dlp download exceeded maximum allowed size");
                    }
                    if let Err(err) = file.write_all(&chunk).await {
                        drop(file);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return Err(err).context("Failed writing yt-dlp download chunk");
                    }
                    hasher.update(&chunk);
                    downloaded = next_total;

                    if last_emit.elapsed() >= Duration::from_millis(100) {
                        let elapsed = started.elapsed().as_secs_f64().max(0.001);
                        on_progress(UpdateProgress {
                            downloaded_bytes: downloaded,
                            total_bytes: total_bytes.max(downloaded),
                            speed_bps: downloaded as f64 / elapsed,
                        });
                        last_emit = Instant::now();
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    drop(file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(err).context("yt-dlp download stream failed");
                }
            }
        }

        if let Err(err) = file.flush().await {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(err).context("Failed flushing yt-dlp download");
        }
        drop(file);

        let actual_sha256 = hasher.finalize_hex();
        if actual_sha256 != expected_sha256 {
            let _ = tokio::fs::remove_file(&part_path).await;
            bail!(
                "SHA-256 verification failed for '{asset_name}' (expected {}, got {}); deleted unverified download",
                &expected_sha256[..12],
                &actual_sha256[..12]
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&part_path, perms).with_context(|| {
                format!(
                    "Failed setting executable permissions on {}",
                    part_path.display()
                )
            })?;
        }

        let elapsed = started.elapsed().as_secs_f64().max(0.001);
        on_progress(UpdateProgress {
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.max(downloaded),
            speed_bps: downloaded as f64 / elapsed,
        });

        if dest_path.exists() {
            let _ = tokio::fs::remove_file(&dest_path).await;
        }
        tokio::fs::rename(&part_path, &dest_path)
            .await
            .with_context(|| format!("Failed installing verified yt-dlp to {}", dest_path.display()))?;

        Ok(dest_path)
    }

    /// Remove the optional user-installed `yt-dlp` fallback binary from `managed_override_bin_dir()`.
    pub fn remove_optional_ytdlp_fallback(&self) -> Result<()> {
        let Some(bin_dir) = managed_override_bin_dir() else {
            return Ok(());
        };
        let dest_name = normalized_tool_filename("yt-dlp", cfg!(windows));
        let dest_path = bin_dir.join(&dest_name);
        let part_path = bin_dir.join(format!("{dest_name}.part"));
        if part_path.exists() {
            let _ = std::fs::remove_file(&part_path);
        }
        if dest_path.exists() {
            std::fs::remove_file(&dest_path).with_context(|| {
                format!(
                    "Failed removing optional yt-dlp binary at {}",
                    dest_path.display()
                )
            })?;
        }
        Ok(())
    }
}

/// Official `yt-dlp/yt-dlp` standalone release asset name for the current platform.
pub fn expected_ytdlp_release_asset_name() -> &'static str {
    expected_ytdlp_release_asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Pure OS/arch selector for official `yt-dlp/yt-dlp` standalone release binaries.
pub fn expected_ytdlp_release_asset_name_for(os: &str, arch: &str) -> &'static str {
    match os {
        "macos" => "yt-dlp_macos",
        "windows" => "yt-dlp.exe",
        _ if arch == "aarch64" => "yt-dlp_linux_aarch64",
        _ => "yt-dlp_linux",
    }
}

/// Extract and validate the 64-hex SHA-256 digest for `asset_name` from official `SHA2-256SUMS`.
pub fn select_ytdlp_sha256(sums_text: &str, asset_name: &str) -> Result<String> {
    let digest = parse_sha256sums(sums_text, asset_name).ok_or_else(|| {
        anyhow!("Official yt-dlp SHA2-256SUMS did not contain a valid digest for '{asset_name}'")
    })?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("Invalid SHA-256 digest format for '{asset_name}'");
    }
    Ok(digest.to_ascii_lowercase())
}

fn safe_asset_preview(name: &str) -> &str {
    name
}

fn user_downloads_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|h| PathBuf::from(h).join("Downloads"))
}

#[cfg(target_os = "macos")]
fn apply_macos_bundle(
    verified_dmg: &Path,
    dest_app: &Path,
    _fallback_url: &str,
) -> Result<UpdateApplyOutcome> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;

    if !dest_app.is_absolute()
        || dest_app
            .extension()
            .and_then(|e| e.to_str())
            .is_none_or(|e| !e.eq_ignore_ascii_case("app"))
    {
        bail!(
            "Refusing to overwrite non-.app target path: {}",
            dest_app.display()
        );
    }

    let updates_dir = default_app_data_dir()?.join("updates");
    ensure_private_dir(&updates_dir)?;
    let script_path = updates_dir.join("apply-update.sh");

    let mut script_file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o700)
        .open(&script_path)
        .with_context(|| format!("Failed creating updater helper {}", script_path.display()))?;
    script_file.write_all(MACOS_APPLY_SCRIPT.as_bytes())?;
    script_file.flush()?;
    drop(script_file);

    let pid = std::process::id().to_string();
    std::process::Command::new("/bin/sh")
        .arg(&script_path)
        .env("ZEFLUX_PID", &pid)
        .env("ZEFLUX_DMG", verified_dmg)
        .env("ZEFLUX_APP_DEST", dest_app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .context("Failed launching detached macOS updater script")?;

    Ok(UpdateApplyOutcome::RestartRequired)
}

#[cfg(not(target_os = "macos"))]
fn apply_macos_bundle(
    _verified_dmg: &Path,
    _dest_app: &Path,
    fallback_url: &str,
) -> Result<UpdateApplyOutcome> {
    Ok(UpdateApplyOutcome::OpenReleasePage(
        fallback_url.to_string(),
    ))
}

#[cfg(target_os = "windows")]
fn apply_windows_installer(
    verified_exe: &Path,
    _fallback_url: &str,
) -> Result<UpdateApplyOutcome> {
    use std::process::Stdio;

    let mut cmd = std::process::Command::new(verified_exe);
    crate::http::configure_background_std_command(&mut cmd);
    cmd.args(["/SILENT", "/CLOSEAPPLICATIONS", "/RESTARTAPPLICATIONS"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| {
            format!(
                "Failed launching verified Windows installer {}",
                verified_exe.display()
            )
        })?;

    Ok(UpdateApplyOutcome::RestartRequired)
}

#[cfg(not(target_os = "windows"))]
fn apply_windows_installer(
    _verified_exe: &Path,
    fallback_url: &str,
) -> Result<UpdateApplyOutcome> {
    Ok(UpdateApplyOutcome::OpenReleasePage(
        fallback_url.to_string(),
    ))
}

#[cfg(target_os = "linux")]
fn apply_linux_tarball(
    verified_tarball: &Path,
    install_dir: &Path,
    _fallback_url: &str,
) -> Result<UpdateApplyOutcome> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;

    if !install_dir.is_absolute() {
        bail!(
            "Refusing to update non-absolute Linux install dir: {}",
            install_dir.display()
        );
    }

    let updates_dir = default_app_data_dir()?.join("updates");
    ensure_private_dir(&updates_dir)?;
    let script_path = updates_dir.join("apply-update.sh");

    let mut script_file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o700)
        .open(&script_path)
        .with_context(|| format!("Failed creating updater helper {}", script_path.display()))?;
    script_file.write_all(LINUX_APPLY_SCRIPT.as_bytes())?;
    script_file.flush()?;
    drop(script_file);

    let relaunch_bin = std::env::current_exe().unwrap_or_else(|_| install_dir.join("zeflux"));
    let pid = std::process::id().to_string();

    std::process::Command::new("/bin/sh")
        .arg(&script_path)
        .env("ZEFLUX_PID", &pid)
        .env("ZEFLUX_TARBALL", verified_tarball)
        .env("ZEFLUX_INSTALL_DIR", install_dir)
        .env("ZEFLUX_RELAUNCH_BIN", &relaunch_bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .context("Failed launching detached Linux updater script")?;

    Ok(UpdateApplyOutcome::RestartRequired)
}

#[cfg(not(target_os = "linux"))]
fn apply_linux_tarball(
    _verified_tarball: &Path,
    _install_dir: &Path,
    fallback_url: &str,
) -> Result<UpdateApplyOutcome> {
    Ok(UpdateApplyOutcome::OpenReleasePage(
        fallback_url.to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn validates_trusted_github_urls_and_safe_filenames() {
        assert!(is_trusted_github_url(
            "https://github.com/zane-tv/zeflux/releases/download/v0.5.0/Zeflux-0.5.0-macos-arm64.dmg"
        ));
        assert!(is_trusted_github_url(
            "https://objects.githubusercontent.com/github-production-release-asset/foo"
        ));
        assert!(is_trusted_github_url(
            "https://release-assets.githubusercontent.com/abc"
        ));

        assert!(!is_trusted_github_url(
            "http://github.com/zane-tv/zeflux/releases/latest"
        ));
        assert!(!is_trusted_github_url(
            "https://evil-github.com/zane-tv/zeflux/releases/latest"
        ));
        assert!(!is_trusted_github_url(
            "https://github.com.evil.example/foo"
        ));
        assert!(!is_trusted_github_url(
            "https://user:pass@github.com/zane-tv/zeflux"
        ));

        assert_eq!(
            sanitize_update_filename("Zeflux-0.5.0-macos-arm64.dmg").unwrap(),
            "Zeflux-0.5.0-macos-arm64.dmg"
        );
        assert!(sanitize_update_filename("../evil.dmg").is_err());
        assert!(sanitize_update_filename("sub/file.dmg").is_err());
        assert!(sanitize_update_filename("bad name.dmg").is_err());
        assert!(sanitize_update_filename(".hidden").is_err());
    }

    #[test]
    fn rejects_draft_prerelease_not_newer_and_missing_sha256sums() {
        let base_assets = json!([
            {
                "name": "Zeflux-0.5.0-macos-arm64.dmg",
                "browser_download_url": "https://github.com/zane-tv/zeflux/releases/download/v0.5.0/Zeflux-0.5.0-macos-arm64.dmg",
                "size": 88_000_000u64
            },
            {
                "name": "SHA256SUMS.txt",
                "browser_download_url": "https://github.com/zane-tv/zeflux/releases/download/v0.5.0/SHA256SUMS.txt",
                "size": 512u64
            }
        ]);

        // 1. Draft rejected
        let draft = json!({
            "tag_name": "v0.5.0",
            "draft": true,
            "prerelease": false,
            "html_url": "https://github.com/zane-tv/zeflux/releases/tag/v0.5.0",
            "assets": base_assets
        });
        assert_eq!(
            select_update_candidate_from_json(
                &draft,
                "0.4.0",
                "macos",
                "aarch64",
                UpdateInstallMode::DevBuild
            )
            .unwrap(),
            None
        );

        // 2. Prerelease rejected
        let pre = json!({
            "tag_name": "v0.5.0-beta.1",
            "draft": false,
            "prerelease": true,
            "html_url": "https://github.com/zane-tv/zeflux/releases/tag/v0.5.0-beta.1",
            "assets": base_assets
        });
        assert_eq!(
            select_update_candidate_from_json(
                &pre,
                "0.4.0",
                "macos",
                "aarch64",
                UpdateInstallMode::DevBuild
            )
            .unwrap(),
            None
        );

        // 3. Same or older version returns Ok(None)
        let same = json!({
            "tag_name": "v0.4.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://github.com/zane-tv/zeflux/releases/tag/v0.4.0",
            "assets": base_assets
        });
        assert_eq!(
            select_update_candidate_from_json(
                &same,
                "0.4.0",
                "macos",
                "aarch64",
                UpdateInstallMode::DevBuild
            )
            .unwrap(),
            None
        );

        // 4. Missing mandatory SHA256SUMS.txt MUST return explicit Err!
        let missing_sums = json!({
            "tag_name": "v0.5.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://github.com/zane-tv/zeflux/releases/tag/v0.5.0",
            "assets": [{
                "name": "Zeflux-0.5.0-macos-arm64.dmg",
                "browser_download_url": "https://github.com/zane-tv/zeflux/releases/download/v0.5.0/Zeflux-0.5.0-macos-arm64.dmg",
                "size": 88_000_000u64
            }]
        });
        let err = select_update_candidate_from_json(
            &missing_sums,
            "0.4.0",
            "macos",
            "aarch64",
            UpdateInstallMode::DevBuild,
        )
        .expect_err("missing SHA256SUMS.txt must fail");
        assert!(err.to_string().contains("SHA256SUMS.txt"));

        // 5. Valid stable newer release parses cleanly
        let valid = json!({
            "tag_name": "v0.5.0",
            "draft": false,
            "prerelease": false,
            "body": "### Highlights\r\n- Auto-Updater &amp; Zero Setup",
            "html_url": "https://github.com/zane-tv/zeflux/releases/tag/v0.5.0",
            "published_at": "2026-12-08T00:00:00Z",
            "assets": base_assets
        });
        let cand = select_update_candidate_from_json(
            &valid,
            "0.4.0",
            "macos",
            "aarch64",
            UpdateInstallMode::MacOsAppBundle(PathBuf::from("/Applications/Zeflux.app")),
        )
        .unwrap()
        .expect("expected valid candidate");
        assert_eq!(cand.version, "0.5.0");
        assert_eq!(cand.asset_name, "Zeflux-0.5.0-macos-arm64.dmg");
        assert_eq!(cand.release_notes, "### Highlights\n- Auto-Updater & Zero Setup");
        assert_eq!(cand.asset_size_bytes, 88_000_000);
    }

    #[tokio::test]
    async fn streaming_sha256_verify_renames_on_match_and_deletes_part_on_mismatch() {
        let dir =
            std::env::temp_dir().join(format!("zeflux-upd-verify-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let part = dir.join("Zeflux-0.5.0.dmg.part");
        let dest = dir.join("Zeflux-0.5.0.dmg");

        let payload_chunks: Vec<std::result::Result<Vec<u8>, &str>> =
            vec![Ok(b"hello ".to_vec()), Ok(b"zeflux update!".to_vec())];
        let mut h = Sha256Hasher::new();
        h.update(b"hello zeflux update!");
        let good_hex = h.finalize_hex();

        let progress_hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = progress_hits.clone();
        let saved = write_and_verify_chunks(
            payload_chunks,
            20,
            &good_hex,
            &part,
            &dest,
            move |p| {
                assert!(p.downloaded_bytes <= 20);
                hits_clone.fetch_add(1, Ordering::Relaxed);
            },
        )
        .await
        .expect("matching SHA-256 must succeed");

        assert_eq!(saved, dest);
        assert!(dest.is_file());
        assert!(!part.exists(), ".part must be atomically renamed");
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello zeflux update!");
        assert!(progress_hits.load(Ordering::Relaxed) >= 1);

        // Mismatch MUST fail and delete `.part` immediately!
        let part_bad = dir.join("Zeflux-0.5.0-bad.dmg.part");
        let dest_bad = dir.join("Zeflux-0.5.0-bad.dmg");
        let bad_chunks: Vec<std::result::Result<Vec<u8>, &str>> =
            vec![Ok(b"tampered payload".to_vec())];
        let err = write_and_verify_chunks(
            bad_chunks,
            16,
            &good_hex,
            &part_bad,
            &dest_bad,
            |_| {},
        )
        .await
        .expect_err("tampered payload must fail SHA-256 verification");
        assert!(err.to_string().contains("SHA-256 verification failed"));
        assert!(!part_bad.exists(), ".part MUST be deleted on SHA-256 mismatch");
        assert!(!dest_bad.exists(), "dest MUST NOT exist on mismatch");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn helper_scripts_are_injection_free_and_dev_build_opens_release_page() {
        // Static scripts must read paths strictly via env vars and use POSIX rollback safety.
        assert!(MACOS_APPLY_SCRIPT.contains("\"$ZEFLUX_DMG\""));
        assert!(MACOS_APPLY_SCRIPT.contains("\"$ZEFLUX_APP_DEST\""));
        assert!(MACOS_APPLY_SCRIPT.contains("hdiutil attach -nobrowse -readonly"));
        assert!(MACOS_APPLY_SCRIPT.contains("ditto"));
        assert!(MACOS_APPLY_SCRIPT.contains("xattr -cr"));
        assert!(MACOS_APPLY_SCRIPT.contains(".bak"));

        assert!(LINUX_APPLY_SCRIPT.contains("\"$ZEFLUX_TARBALL\""));
        assert!(LINUX_APPLY_SCRIPT.contains("\"$ZEFLUX_INSTALL_DIR\""));
        assert!(LINUX_APPLY_SCRIPT.contains(".bak"));

        // DevBuild MUST return OpenReleasePage and never touch files.
        let client = UpdaterClient::new(crate::http::build_http_client());
        let rel = UpdateRelease {
            version: "0.5.0".into(),
            tag_name: "v0.5.0".into(),
            release_notes: "Notes".into(),
            html_url: "https://github.com/zane-tv/zeflux/releases/tag/v0.5.0".into(),
            asset_name: "Zeflux-0.5.0-macos-arm64.dmg".into(),
            asset_url: "https://github.com/zane-tv/zeflux/releases/download/v0.5.0/Zeflux-0.5.0-macos-arm64.dmg".into(),
            asset_size_bytes: 1024,
            expected_sha256: "a".repeat(64),
            published_at: "2026-12-08T00:00:00Z".into(),
            install_mode: UpdateInstallMode::DevBuild,
        };
        let outcome = client
            .stage_and_apply_update(Path::new("/nonexistent/dev.dmg"), &rel)
            .expect("DevBuild should return OpenReleasePage");
        assert_eq!(
            outcome,
            UpdateApplyOutcome::OpenReleasePage(rel.html_url)
        );
    }

    #[test]
    fn selects_platform_ytdlp_asset_and_verifies_sha256sums_manifest() {
        assert_eq!(
            expected_ytdlp_release_asset_name_for("macos", "aarch64"),
            "yt-dlp_macos"
        );
        assert_eq!(
            expected_ytdlp_release_asset_name_for("windows", "x86_64"),
            "yt-dlp.exe"
        );
        assert_eq!(
            expected_ytdlp_release_asset_name_for("linux", "x86_64"),
            "yt-dlp_linux"
        );
        assert_eq!(
            expected_ytdlp_release_asset_name_for("linux", "aarch64"),
            "yt-dlp_linux_aarch64"
        );

        let sums = format!(
            "{}  yt-dlp_macos\n{}  yt-dlp_linux\n{}  yt-dlp.exe\n",
            "a".repeat(64),
            "b".repeat(64),
            "c".repeat(64),
        );
        assert_eq!(
            select_ytdlp_sha256(&sums, "yt-dlp_macos").unwrap(),
            "a".repeat(64)
        );
        assert_eq!(
            select_ytdlp_sha256(&sums, "yt-dlp.exe").unwrap(),
            "c".repeat(64)
        );
        assert!(select_ytdlp_sha256(&sums, "yt-dlp_missing").is_err());
    }
}
