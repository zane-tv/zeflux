use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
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
    MacOsSecurity { service: String },
    InMemory(Arc<Mutex<HashMap<String, String>>>),
}

/// Encrypted credential store backed by native macOS Login Keychain (`/usr/bin/security`),
/// with a deterministic in-memory mock backend for automated tests.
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
            KeychainBackend::MacOsSecurity { service } => f
                .debug_struct("KeychainStore")
                .field("backend", &"macos_security")
                .field("service", service)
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
    /// Native macOS Login Keychain store using service `com.zeflux.auth`.
    pub fn new() -> Self {
        Self::with_service(KEYCHAIN_SERVICE)
    }

    /// Native macOS Login Keychain store using a custom service identifier.
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            backend: KeychainBackend::MacOsSecurity {
                service: service.into(),
            },
        }
    }

    /// Isolated in-memory store for unit tests (never touches OS Keychain).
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
            KeychainBackend::InMemory(map) => Ok(map.lock().remove(account_key).is_some()),
        }
    }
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
    if hex.len() % 2 != 0 {
        bail!("odd-length hex string");
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for pair in bytes.chunks_exact(2) {
        let [hi_b, lo_b] = *pair else {
            bail!("unexpected hex chunk length");
        };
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
    fn hex_roundtrip_preserves_multiline_utf8() {
        let raw = "line1\tvalue\nTiếng Việt 🔐";
        let enc = hex_encode(raw.as_bytes());
        assert!(enc.bytes().all(|b| b.is_ascii_hexdigit()));
        let dec = hex_decode(&enc).unwrap();
        assert_eq!(String::from_utf8(dec).unwrap(), raw);
    }
}
