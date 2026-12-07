#[cfg(not(target_os = "macos"))]
use crate::store::default_app_data_dir;
use crate::store::{ensure_private_dir, harden_file_permissions};
#[cfg(target_os = "macos")]
use anyhow::anyhow;
use anyhow::{bail, Context, Result};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::sync::Arc;

/// macOS Login Keychain service identifier for encrypted Zeflux account credentials.
pub const KEYCHAIN_SERVICE: &str = "com.zeflux.auth";

/// Desktop browsers supported for 1-click YouTube session cookie import.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BrowserKind {
    Chrome,
    Arc,
    Brave,
    Safari,
    Firefox,
    Edge,
}

impl BrowserKind {
    pub const ALL: [Self; 6] = [
        Self::Chrome,
        Self::Arc,
        Self::Brave,
        Self::Safari,
        Self::Firefox,
        Self::Edge,
    ];

    /// Canonical lowercase browser identifier (`"chrome"`, `"arc"`, `"brave"`, `"safari"`,
    /// `"firefox"`, `"edge"`) compatible with `extract_native_browser_cookies_netscape`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Arc => "arc",
            Self::Brave => "brave",
            Self::Safari => "safari",
            Self::Firefox => "firefox",
            Self::Edge => "edge",
        }
    }

    /// Browser identifier compatible with `yt-dlp --cookies-from-browser <arg>`.
    pub fn ytdlp_arg(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Arc => "chromium",
            Self::Brave => "brave",
            Self::Safari => "safari",
            Self::Firefox => "firefox",
            Self::Edge => "edge",
        }
    }

    /// Full `yt-dlp --cookies-from-browser` specification (including macOS Arc profile path).
    pub fn ytdlp_browser_spec(self) -> String {
        match self {
            Self::Arc => {
                if let Some(data_dir) = dirs::data_dir() {
                    let arc_dir = data_dir.join("Arc").join("User Data");
                    if arc_dir.exists() {
                        return format!("chromium:{}", arc_dir.to_string_lossy());
                    }
                }
                "chromium".to_string()
            }
            _ => self.ytdlp_arg().to_string(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Arc => "Arc",
            Self::Brave => "Brave",
            Self::Safari => "Safari",
            Self::Firefox => "Firefox",
            Self::Edge => "Edge",
        }
    }
}

/// How a YouTube / YouTube Music account was authenticated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AuthMethod {
    BrowserSession(BrowserKind),
    CookiesFile,
    OAuthDeviceCode,
}

impl AuthMethod {
    pub fn label(self) -> &'static str {
        match self {
            Self::BrowserSession(browser) => browser.label(),
            Self::CookiesFile => "Cookies File",
            Self::OAuthDeviceCode => "Device Code",
        }
    }
}

/// Non-secret account metadata stored in local SQLite (`accounts` table).
/// Actual cookies and OAuth tokens live exclusively in `KeychainStore` under `keychain_key`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountProfile {
    pub id: String,
    pub display_name: String,
    pub handle: Option<String>,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub channel_id: Option<String>,
    pub auth_method: AuthMethod,
    pub is_premium: bool,
    pub is_active: bool,
    pub keychain_key: String,
    pub added_at: i64,
    pub last_synced_at: Option<i64>,
}

/// Sensitive credentials encrypted inside macOS Login Keychain (NEVER logged or stored in SQLite).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthSecrets {
    #[serde(default)]
    pub cookie_header: Option<String>,
    #[serde(default)]
    pub sapisid: Option<String>,
    #[serde(default)]
    pub netscape_cookies_txt: Option<String>,
    #[serde(default)]
    pub oauth_access_token: Option<String>,
    #[serde(default)]
    pub oauth_refresh_token: Option<String>,
    #[serde(default)]
    pub oauth_expires_at: Option<i64>,
    #[serde(default)]
    pub browser_source: Option<BrowserKind>,
}

impl AuthSecrets {
    pub fn has_cookies(&self) -> bool {
        self.cookie_header
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || self
                .netscape_cookies_txt
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn has_oauth(&self) -> bool {
        self.oauth_access_token
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || self
                .oauth_refresh_token
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn is_empty(&self) -> bool {
        !self.has_cookies() && !self.has_oauth() && self.sapisid.is_none()
    }
}

impl fmt::Debug for AuthSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthSecrets")
            .field("has_cookie_header", &self.cookie_header.is_some())
            .field("has_sapisid", &self.sapisid.is_some())
            .field("has_netscape_cookies", &self.netscape_cookies_txt.is_some())
            .field("has_oauth_access_token", &self.oauth_access_token.is_some())
            .field(
                "has_oauth_refresh_token",
                &self.oauth_refresh_token.is_some(),
            )
            .field("oauth_expires_at", &self.oauth_expires_at)
            .field("browser_source", &self.browser_source)
            .finish()
    }
}

#[derive(Clone)]
enum KeychainBackend {
    #[cfg(target_os = "macos")]
    MacOsSecurity { service: String },
    FileBacked {
        path: PathBuf,
        lock: Arc<Mutex<()>>,
    },
    InMemory(Arc<Mutex<HashMap<String, String>>>),
}

/// Cross-platform credential store:
/// - macOS: encrypted natively inside macOS Login Keychain (`/usr/bin/security`).
/// - Linux / Windows: private file-backed store (`0o600` on Unix) inside the app data dir.
/// - Tests: deterministic in-memory mock (`KeychainStore::in_memory()`).
#[derive(Clone)]
pub struct KeychainStore {
    backend: KeychainBackend,
}

impl Default for KeychainStore {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for KeychainStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.backend {
            #[cfg(target_os = "macos")]
            KeychainBackend::MacOsSecurity { service } => f
                .debug_struct("KeychainStore")
                .field("backend", &"macos_security")
                .field("service", service)
                .finish(),
            KeychainBackend::FileBacked { path, .. } => f
                .debug_struct("KeychainStore")
                .field("backend", &"file_backed")
                .field("path", path)
                .finish(),
            KeychainBackend::InMemory(map) => f
                .debug_struct("KeychainStore")
                .field("backend", &"in_memory")
                .field("entries", &map.lock().len())
                .finish(),
        }
    }
}

impl KeychainStore {
    /// Default OS credential store using service `com.zeflux.auth`.
    pub fn new() -> Self {
        Self::with_service(KEYCHAIN_SERVICE)
    }

    /// OS credential store using a custom service identifier.
    /// Uses macOS Login Keychain on macOS and a `0o600` file-backed store on Linux/Windows.
    pub fn with_service(service: impl Into<String>) -> Self {
        let service = service.into();
        #[cfg(target_os = "macos")]
        {
            Self {
                backend: KeychainBackend::MacOsSecurity { service },
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let file_stem = sanitize_service_filename(&service);
            let path = default_app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("zeflux"))
                .join(format!("{file_stem}.secrets"));
            Self::file_backed(path)
        }
    }

    /// Private file-backed credential store (`0o700` dir, `0o600` file on Unix).
    pub fn file_backed(path: impl Into<PathBuf>) -> Self {
        Self {
            backend: KeychainBackend::FileBacked {
                path: path.into(),
                lock: Arc::new(Mutex::new(())),
            },
        }
    }

    /// Isolated in-memory store for unit tests (never touches OS Keychain or disk).
    pub fn in_memory() -> Self {
        Self {
            backend: KeychainBackend::InMemory(Arc::new(Mutex::new(HashMap::new()))),
        }
    }

    /// Store or update `AuthSecrets` for `account_key`.
    pub fn save_secrets(&self, account_key: &str, secrets: &AuthSecrets) -> Result<()> {
        validate_account_key(account_key)?;
        let json = serde_json::to_vec(secrets).context("failed to serialize AuthSecrets")?;
        let encoded = hex_encode(&json);

        match &self.backend {
            #[cfg(target_os = "macos")]
            KeychainBackend::MacOsSecurity { service } => {
                let output = Command::new("/usr/bin/security")
                    .args([
                        "add-generic-password",
                        "-U",
                        "-s",
                        service,
                        "-a",
                        account_key,
                        "-w",
                        &encoded,
                    ])
                    .output()
                    .context("failed to invoke /usr/bin/security add-generic-password")?;
                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    return Err(anyhow!(
                        "macOS Keychain save failed for '{account_key}' (code {:?}): {}",
                        output.status.code(),
                        stderr.trim()
                    ));
                }
                Ok(())
            }
            KeychainBackend::FileBacked { path, lock } => {
                let _guard = lock.lock();
                let mut entries = read_file_vault(path)?;
                entries.insert(account_key.to_string(), encoded);
                write_file_vault(path, &entries)
            }
            KeychainBackend::InMemory(map) => {
                map.lock().insert(account_key.to_string(), encoded);
                Ok(())
            }
        }
    }

    /// Load `AuthSecrets` for `account_key`, returning `Ok(None)` if not present.
    pub fn load_secrets(&self, account_key: &str) -> Result<Option<AuthSecrets>> {
        validate_account_key(account_key)?;

        let maybe_raw = match &self.backend {
            #[cfg(target_os = "macos")]
            KeychainBackend::MacOsSecurity { service } => {
                let output = Command::new("/usr/bin/security")
                    .args([
                        "find-generic-password",
                        "-s",
                        service,
                        "-a",
                        account_key,
                        "-w",
                    ])
                    .output()
                    .context("failed to invoke /usr/bin/security find-generic-password")?;
                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    if is_keychain_not_found(output.status.code(), &stderr) {
                        return Ok(None);
                    }
                    return Err(anyhow!(
                        "macOS Keychain load failed for '{account_key}' (code {:?}): {}",
                        output.status.code(),
                        stderr.trim()
                    ));
                }
                Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
            }
            KeychainBackend::FileBacked { path, lock } => {
                let _guard = lock.lock();
                read_file_vault(path)?.remove(account_key)
            }
            KeychainBackend::InMemory(map) => map.lock().get(account_key).cloned(),
        };

        let Some(raw) = maybe_raw else {
            return Ok(None);
        };
        if raw.is_empty() {
            return Ok(None);
        }

        let bytes = if raw.starts_with('{') {
            raw.into_bytes()
        } else {
            hex_decode(&raw).context("failed to decode hex payload from Keychain")?
        };
        let secrets: AuthSecrets =
            serde_json::from_slice(&bytes).context("failed to parse AuthSecrets from Keychain")?;
        Ok(Some(secrets))
    }

    /// Remove stored credentials for `account_key`. Returns `Ok(true)` if an entry was deleted.
    pub fn delete_secrets(&self, account_key: &str) -> Result<bool> {
        validate_account_key(account_key)?;

        match &self.backend {
            #[cfg(target_os = "macos")]
            KeychainBackend::MacOsSecurity { service } => {
                let output = Command::new("/usr/bin/security")
                    .args(["delete-generic-password", "-s", service, "-a", account_key])
                    .output()
                    .context("failed to invoke /usr/bin/security delete-generic-password")?;
                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    if is_keychain_not_found(output.status.code(), &stderr) {
                        return Ok(false);
                    }
                    return Err(anyhow!(
                        "macOS Keychain delete failed for '{account_key}' (code {:?}): {}",
                        output.status.code(),
                        stderr.trim()
                    ));
                }
                Ok(true)
            }
            KeychainBackend::FileBacked { path, lock } => {
                let _guard = lock.lock();
                let mut entries = read_file_vault(path)?;
                let removed = entries.remove(account_key).is_some();
                if removed {
                    write_file_vault(path, &entries)?;
                }
                Ok(removed)
            }
            KeychainBackend::InMemory(map) => Ok(map.lock().remove(account_key).is_some()),
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn sanitize_service_filename(service: &str) -> String {
    let cleaned: String = service
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "auth".to_string()
    } else {
        cleaned
    }
}

fn read_file_vault(path: &Path) -> Result<HashMap<String, String>> {
    match std::fs::read_to_string(path) {
        Ok(raw) => {
            if raw.trim().is_empty() {
                return Ok(HashMap::new());
            }
            serde_json::from_str(&raw).context("failed to parse file-backed auth store")
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(err) => Err(err).with_context(|| format!("failed to read {}", path.display())),
    }
}

fn write_file_vault(path: &Path, entries: &HashMap<String, String>) -> Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let payload = serde_json::to_vec(entries).context("failed to serialize file-backed auth store")?;
    let mut tmp_name = path.as_os_str().to_os_string();
    tmp_name.push(".tmp");
    let tmp_path = PathBuf::from(tmp_name);

    std::fs::write(&tmp_path, &payload)
        .with_context(|| format!("failed to write temporary vault {}", tmp_path.display()))?;
    harden_file_permissions(&tmp_path);

    if std::fs::rename(&tmp_path, path).is_err() {
        // Fallback for Windows when target file already exists.
        std::fs::write(path, &payload)
            .with_context(|| format!("failed to write vault {}", path.display()))?;
        let _ = std::fs::remove_file(&tmp_path);
    }
    harden_file_permissions(path);
    Ok(())
}

fn validate_account_key(key: &str) -> Result<()> {
    if key.trim().is_empty() {
        bail!("keychain account key cannot be empty");
    }
    if key.chars().any(char::is_control) {
        bail!("keychain account key cannot contain control characters");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn is_keychain_not_found(exit_code: Option<i32>, stderr: &str) -> bool {
    exit_code == Some(44) || stderr.to_ascii_lowercase().contains("could not be found")
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for &b in bytes {
        if let (Some(&hi), Some(&lo)) = (HEX.get((b >> 4) as usize), HEX.get((b & 0x0f) as usize)) {
            out.push(hi as char);
            out.push(lo as char);
        }
    }
    out
}

fn hex_decode(hex: &str) -> Result<Vec<u8>> {
    let hex = hex.trim();
    if !hex.len().is_multiple_of(2) {
        bail!("odd-length hex string");
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let (chunks, _) = hex.as_bytes().as_chunks::<2>();
    for &[hi_b, lo_b] in chunks {
        let hi = decode_nibble(hi_b)?;
        let lo = decode_nibble(lo_b)?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn decode_nibble(b: u8) -> Result<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => bail!("invalid hex character byte 0x{b:02x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_kind_mappings_cover_all_variants() {
        assert_eq!(BrowserKind::ALL.len(), 6);
        assert_eq!(BrowserKind::Chrome.as_str(), "chrome");
        assert_eq!(BrowserKind::Arc.as_str(), "arc");
        assert_eq!(BrowserKind::Brave.as_str(), "brave");
        assert_eq!(BrowserKind::Safari.as_str(), "safari");
        assert_eq!(BrowserKind::Firefox.as_str(), "firefox");
        assert_eq!(BrowserKind::Edge.as_str(), "edge");
        assert_eq!(BrowserKind::Chrome.ytdlp_arg(), "chrome");
        assert_eq!(BrowserKind::Arc.ytdlp_arg(), "chromium");
        assert_eq!(BrowserKind::Brave.ytdlp_arg(), "brave");
        assert_eq!(BrowserKind::Safari.ytdlp_arg(), "safari");
        assert_eq!(BrowserKind::Firefox.ytdlp_arg(), "firefox");
        assert_eq!(BrowserKind::Edge.ytdlp_arg(), "edge");
        assert_eq!(BrowserKind::Arc.label(), "Arc");
    }

    #[test]
    fn auth_secrets_debug_redacts_all_sensitive_values() {
        let secrets = AuthSecrets {
            cookie_header: Some("SAPISID=super_secret_cookie_value".into()),
            sapisid: Some("super_secret_sapisid".into()),
            netscape_cookies_txt: Some(".youtube.com\tTRUE\t/\tTRUE\t0\tSID\tsecret_sid".into()),
            oauth_access_token: Some("ya29.super_secret_token".into()),
            oauth_refresh_token: Some("1//super_secret_refresh".into()),
            oauth_expires_at: Some(1_900_000_000),
            browser_source: Some(BrowserKind::Chrome),
        };
        let dbg = format!("{secrets:?}");
        assert!(!dbg.contains("super_secret"));
        assert!(!dbg.contains("secret_sid"));
        assert!(dbg.contains("has_cookie_header: true"));
        assert!(dbg.contains("has_oauth_access_token: true"));
    }

    #[test]
    fn in_memory_keychain_roundtrip_and_delete() {
        let kc = KeychainStore::in_memory();
        assert!(kc.load_secrets("acct-1").unwrap().is_none());
        assert!(!kc.delete_secrets("acct-1").unwrap());

        let secrets = AuthSecrets {
            cookie_header: Some("SID=abc; SAPISID=xyz".into()),
            sapisid: Some("xyz".into()),
            netscape_cookies_txt: Some("# Netscape HTTP Cookie File\n.youtube.com\tTRUE\n".into()),
            oauth_access_token: None,
            oauth_refresh_token: None,
            oauth_expires_at: None,
            browser_source: Some(BrowserKind::Arc),
        };

        kc.save_secrets("acct-1", &secrets).unwrap();
        let loaded = kc.load_secrets("acct-1").unwrap().unwrap();
        assert_eq!(loaded, secrets);
        assert!(loaded.has_cookies());
        assert!(!loaded.has_oauth());

        assert!(kc.delete_secrets("acct-1").unwrap());
        assert!(kc.load_secrets("acct-1").unwrap().is_none());
    }

    #[test]
    fn file_backed_keychain_roundtrip_permissions_and_delete() {
        let tmp_dir =
            std::env::temp_dir().join(format!("zeflux_vault_test_{}", uuid::Uuid::new_v4()));
        let vault_path = tmp_dir.join("auth.secrets");
        let kc = KeychainStore::file_backed(&vault_path);

        assert!(kc.load_secrets("acct-1").unwrap().is_none());
        assert!(!kc.delete_secrets("acct-1").unwrap());

        let secrets = AuthSecrets {
            cookie_header: Some("SID=abc; SAPISID=xyz".into()),
            sapisid: Some("xyz".into()),
            oauth_access_token: Some("ya29.token".into()),
            ..Default::default()
        };
        kc.save_secrets("acct-1", &secrets).unwrap();
        assert_eq!(kc.load_secrets("acct-1").unwrap(), Some(secrets));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = std::fs::metadata(&tmp_dir).unwrap().permissions().mode() & 0o777;
            let file_mode = std::fs::metadata(&vault_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }

        assert!(kc.delete_secrets("acct-1").unwrap());
        assert!(kc.load_secrets("acct-1").unwrap().is_none());
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn hex_roundtrip_preserves_multiline_utf8() {
        let raw = "line1\tvalue\nTiếng Việt 🔐";
        let enc = hex_encode(raw.as_bytes());
        assert!(enc.bytes().all(|b| b.is_ascii_hexdigit()));
        let dec = hex_decode(&enc).unwrap();
        assert_eq!(String::from_utf8(dec).unwrap(), raw);
    }
}
