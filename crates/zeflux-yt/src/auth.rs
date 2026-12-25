use crate::http::{
    read_bounded_json, read_bounded_text, run_command_with_timeout, shared_http_client,
    MAX_RESPONSE_BYTES, MAX_SUBPROCESS_STDERR_BYTES, MAX_SUBPROCESS_STDOUT_BYTES,
};
use crate::text::sanitize_display_text;
use crate::ytdlp::find_ytdlp_binary;
use anyhow::{anyhow, bail, Context, Result};
use chrono::Utc;
use parking_lot::{Mutex, RwLock};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, COOKIE, SET_COOKIE};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::process::Command;
use tracing::{debug, warn};
use uuid::Uuid;
use zeflux_core::{AccountProfile, AuthMethod, AuthSecrets, BrowserKind, KeychainStore, ZefluxStore};

pub const YOUTUBE_ORIGIN: &str = "https://www.youtube.com";
pub const YOUTUBE_MUSIC_ORIGIN: &str = "https://music.youtube.com";
const ACCOUNT_MENU_URL: &str =
    "https://www.youtube.com/youtubei/v1/account/account_menu?prettyPrint=false";
const OAUTH_DEVICE_CODE_URL: &str = "https://oauth2.googleapis.com/device/code";
const OAUTH_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const DEFAULT_OAUTH_SCOPE: &str = "https://www.googleapis.com/auth/youtube";

/// Pure-Rust FIPS 180-4 / RFC 3174 SHA-1 returning 40 lowercase hex characters.
/// Used solely for YouTube InnerTube `SAPISIDHASH` authorization headers.
pub fn sha1_hex(data: &[u8]) -> String {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity((data.len() + 9 + 63) & !63);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0x00);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in msg.as_chunks::<64>().0 {
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    format!("{h0:08x}{h1:08x}{h2:08x}{h3:08x}{h4:08x}")
}

/// Build the YouTube InnerTube `SAPISIDHASH` authorization value:
/// `SAPISIDHASH <unix_ts>_<sha1("<unix_ts> <sapisid> <origin>")>`.
pub fn build_sapisidhash(sapisid: &str, origin: &str, timestamp_sec: i64) -> String {
    build_scheme_sapisidhash("SAPISIDHASH", sapisid, origin, timestamp_sec)
}

fn build_scheme_sapisidhash(
    scheme: &str,
    sapisid: &str,
    origin: &str,
    timestamp_sec: i64,
) -> String {
    let payload = format!("{timestamp_sec} {sapisid} {origin}");
    let digest = sha1_hex(payload.as_bytes());
    format!("{scheme} {timestamp_sec}_{digest}")
}

fn extract_cookie_value<'a>(cookie_header: &'a str, target_name: &str) -> Option<&'a str> {
    cookie_header.split(';').find_map(|pair| {
        let (name, val) = pair.trim().split_once('=')?;
        if name.trim() == target_name {
            let v = val.trim();
            if !v.is_empty() {
                return Some(v);
            }
        }
        None
    })
}

/// Build the full modern YouTube InnerTube `Authorization` header combining
/// `SAPISIDHASH`, `SAPISID1PHASH` (`__Secure-1PAPISID`), and `SAPISID3PHASH` (`__Secure-3PAPISID`).
pub fn build_full_sapisid_authorization(
    cookie_header: &str,
    fallback_sapisid: Option<&str>,
    origin: &str,
    timestamp_sec: i64,
) -> Option<String> {
    let mut parts = Vec::with_capacity(3);

    if let Some(sapisid) = extract_cookie_value(cookie_header, "SAPISID")
        .or(fallback_sapisid.map(str::trim).filter(|s| !s.is_empty()))
    {
        parts.push(build_scheme_sapisidhash(
            "SAPISIDHASH",
            sapisid,
            origin,
            timestamp_sec,
        ));
    }
    if let Some(p1) = extract_cookie_value(cookie_header, "__Secure-1PAPISID") {
        parts.push(build_scheme_sapisidhash(
            "SAPISID1PHASH",
            p1,
            origin,
            timestamp_sec,
        ));
    }
    if let Some(p3) = extract_cookie_value(cookie_header, "__Secure-3PAPISID") {
        parts.push(build_scheme_sapisidhash(
            "SAPISID3PHASH",
            p3,
            origin,
            timestamp_sec,
        ));
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

/// Build InnerTube authentication headers for a target origin (`https://www.youtube.com` or
/// `https://music.youtube.com`). Always returns an empty `HeaderMap` when `incognito` is `true`.
pub fn build_innertube_auth_headers(
    secrets: &AuthSecrets,
    origin: &str,
    incognito: bool,
) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if incognito || secrets.is_empty() {
        return headers;
    }

    if let Ok(origin_val) = HeaderValue::from_str(origin) {
        headers.insert(HeaderName::from_static("x-origin"), origin_val);
    }
    headers.insert(
        HeaderName::from_static("x-goog-authuser"),
        HeaderValue::from_static("0"),
    );
    headers.insert(
        HeaderName::from_static("x-youtube-bootstrap-logged-in"),
        HeaderValue::from_static("true"),
    );

    // Prefer a clean origin-scoped Cookie header built from `netscape_cookies_txt` (stripping
    // expired entries, third-party Google subdomains, and cross-origin collisions), falling back
    // to `secrets.cookie_header` when only a raw header is stored.
    let origin_cookie_hdr = secrets
        .netscape_cookies_txt
        .as_deref()
        .and_then(|ns| build_cookie_header_for_origin(ns, origin))
        .filter(|s| !s.is_empty());

    let effective_cookie_hdr = origin_cookie_hdr.as_deref().or_else(|| {
        secrets
            .cookie_header
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    });

    if let Some(cookie_hdr) = effective_cookie_hdr {
        if let Ok(val) = HeaderValue::from_str(cookie_hdr) {
            headers.insert(COOKIE, val);
        }
        let ts = Utc::now().timestamp();
        if let Some(auth_val) = build_full_sapisid_authorization(
            cookie_hdr,
            secrets.sapisid.as_deref(),
            origin,
            ts,
        ) {
            if let Ok(val) = HeaderValue::from_str(&auth_val) {
                headers.insert(AUTHORIZATION, val);
            }
        }
        return headers;
    }

    if let Some(token) = secrets
        .oauth_access_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(val) = HeaderValue::from_str(&format!("Bearer {token}")) {
            headers.insert(AUTHORIZATION, val);
        }
    }

    headers
}

/// Parsed YouTube/Google cookies extracted from a Netscape `cookies.txt` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedNetscapeCookies {
    pub cookie_header: String,
    pub sapisid: Option<String>,
    pub filtered_netscape_txt: String,
    pub cookie_count: usize,
}

/// Core Google/YouTube auth cookie names that may be inherited from `.google.com` ONLY when
/// absent from `.youtube.com` (never importing unrelated Gmail/Drive/Gemini cookies).
fn is_core_google_auth_cookie(name: &str) -> bool {
    matches!(
        name,
        "SAPISID"
            | "__Secure-1PAPISID"
            | "__Secure-3PAPISID"
            | "SID"
            | "__Secure-1PSID"
            | "__Secure-3PSID"
            | "HSID"
            | "SSID"
            | "APISID"
            | "SIDCC"
            | "__Secure-1PSIDCC"
            | "__Secure-3PSIDCC"
            | "__Secure-1PSIDTS"
            | "__Secure-3PSIDTS"
            | "LOGIN_INFO"
    )
}

/// Session/rotation cookie names accepted from YouTube HTTP `Set-Cookie` responses.
fn is_rotatable_youtube_cookie(name: &str) -> bool {
    is_core_google_auth_cookie(name)
        || matches!(name, "PREF" | "VISITOR_INFO1_LIVE" | "YSC" | "SOCS" | "GPS")
}

/// Build an origin-scoped `Cookie:` header string from a Netscape `cookies.txt` payload:
/// - `https://www.youtube.com`: prefers `www.youtube.com` > `.youtube.com` (ignores `music.youtube.com`)
/// - `https://music.youtube.com`: prefers `music.youtube.com` > `.youtube.com`
/// - Strictly prefers root path `/` over subpaths (`/embed`, etc.), drops expired entries,
///   and NEVER injects unrelated `mail.google.com` / `drive.google.com` / `gemini.google.com` cookies.
pub fn build_cookie_header_for_origin(raw: &str, origin: &str) -> Option<String> {
    let now = Utc::now().timestamp();
    let is_music = origin.contains("music.youtube.com");
    let mut selected: HashMap<String, (u8, String)> = HashMap::new();

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line = if let Some(rest) = trimmed.strip_prefix("#HttpOnly_") {
            rest
        } else if trimmed.starts_with('#') {
            continue;
        } else {
            trimmed
        };
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 7 {
            continue;
        }
        let domain = parts[0].trim().to_ascii_lowercase();
        let path = parts[2].trim();
        let expires: i64 = parts[4].trim().parse().unwrap_or(0);
        let name = parts[5].trim();
        let value = parts[6].trim();

        if name.is_empty() || value.is_empty() {
            continue;
        }
        if expires > 0 && expires < now {
            continue;
        }

        let Some(base_priority) = domain_priority_for_origin(&domain, name, is_music) else {
            continue;
        };
        // Root path `/` strictly outranks subpath cookies (e.g. `/embed`, `/s/player`).
        let path_bonus = if path == "/" || path.is_empty() { 10 } else { 0 };
        let score = base_priority + path_bonus;

        match selected.get(name) {
            Some((existing_score, _)) if *existing_score >= score => {}
            _ => {
                selected.insert(name.to_string(), (score, value.to_string()));
            }
        }
    }

    if selected.is_empty() {
        return None;
    }

    let mut pairs: Vec<(&String, &String)> = selected.iter().map(|(k, (_, v))| (k, v)).collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));

    Some(
        pairs
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

/// Parse a Netscape HTTP Cookie File (`cookies.txt`, including `#HttpOnly_` entries),
/// extracting YouTube/Google cookies, `SAPISID` / `__Secure-3PAPISID`, and a cleaned Netscape
/// subset safe for encrypted Keychain storage and transient `yt-dlp --cookies` passes.
pub fn parse_netscape_cookies_txt(raw: &str) -> Result<ParsedNetscapeCookies> {
    let now = Utc::now().timestamp();
    let mut selected: HashMap<String, (u8, String)> = HashMap::new();
    let mut netscape_lines = vec!["# Netscape HTTP Cookie File".to_string()];
    let mut seen_netscape_keys: HashMap<(String, String, String), usize> = HashMap::new();

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line = if let Some(rest) = trimmed.strip_prefix("#HttpOnly_") {
            rest
        } else if trimmed.starts_with('#') {
            continue;
        } else {
            trimmed
        };

        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 7 {
            continue;
        }

        let domain = parts[0].trim().to_ascii_lowercase();
        let path = parts[2].trim();
        let expires: i64 = parts[4].trim().parse().unwrap_or(0);
        let name = parts[5].trim();
        let value = parts[6].trim();

        if name.is_empty() || value.is_empty() {
            continue;
        }
        if expires > 0 && expires < now {
            continue;
        }

        if is_allowed_netscape_domain(&domain, name) {
            let dedup_key = (domain.clone(), path.to_string(), name.to_string());
            if let std::collections::hash_map::Entry::Vacant(e) =
                seen_netscape_keys.entry(dedup_key)
            {
                e.insert(netscape_lines.len());
                netscape_lines.push(trimmed.to_string());
            }
        } else {
            continue;
        }

        let Some(base_priority) = domain_priority_for_origin(&domain, name, false) else {
            continue;
        };
        let path_bonus = if path == "/" || path.is_empty() { 10 } else { 0 };
        let score = base_priority + path_bonus;

        match selected.get(name) {
            Some((existing_score, _)) if *existing_score >= score => {}
            _ => {
                selected.insert(name.to_string(), (score, value.to_string()));
            }
        }
    }

    if selected.is_empty() {
        bail!("no valid YouTube cookies found in cookies file");
    }

    let sapisid = selected
        .get("SAPISID")
        .or_else(|| selected.get("__Secure-3PAPISID"))
        .or_else(|| selected.get("__Secure-1PAPISID"))
        .map(|(_, v)| v.clone());

    let mut pairs: Vec<(&String, &String)> =
        selected.iter().map(|(k, (_, v))| (k, v)).collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));

    let cookie_header = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");

    Ok(ParsedNetscapeCookies {
        cookie_header,
        sapisid,
        filtered_netscape_txt: netscape_lines.join("\n") + "\n",
        cookie_count: selected.len(),
    })
}

fn is_allowed_netscape_domain(domain: &str, name: &str) -> bool {
    domain == "music.youtube.com"
        || domain == ".music.youtube.com"
        || domain == "www.youtube.com"
        || domain == "youtube.com"
        || domain == ".youtube.com"
        || domain.ends_with(".youtube.com")
        || domain == "youtu.be"
        || ((domain == "google.com" || domain == ".google.com" || domain == "accounts.google.com")
            && is_core_google_auth_cookie(name))
}

fn domain_priority_for_origin(domain: &str, name: &str, for_music: bool) -> Option<u8> {
    if for_music {
        if domain == "music.youtube.com" || domain == ".music.youtube.com" {
            Some(5)
        } else if domain == ".youtube.com" || domain == "youtube.com" {
            Some(4)
        } else if (domain == "google.com" || domain == ".google.com")
            && is_core_google_auth_cookie(name)
        {
            Some(1)
        } else {
            None
        }
    } else if domain == "www.youtube.com" {
        Some(5)
    } else if domain == ".youtube.com" || domain == "youtube.com" {
        Some(4)
    } else if (domain == "google.com" || domain == ".google.com")
        && is_core_google_auth_cookie(name)
    {
        Some(1)
    } else {
        None
    }
}

/// Merge rotated `Set-Cookie` headers from a YouTube HTTP response into `cookie_header` and
/// `netscape_cookies_txt`. Returns `(any_updated, auth_cookie_rotated)`.
pub fn merge_set_cookies_into_secrets(
    secrets: &mut AuthSecrets,
    origin: &str,
    resp_headers: &HeaderMap,
) -> (bool, bool) {
    let mut updates: Vec<(String, String, Option<String>)> = Vec::new();
    for hdr in resp_headers.get_all(SET_COOKIE) {
        let Ok(raw) = hdr.to_str() else {
            continue;
        };
        let mut parts = raw.split(';');
        let Some(first) = parts.next() else {
            continue;
        };
        let Some((raw_name, raw_val)) = first.trim().split_once('=') else {
            continue;
        };
        let name = raw_name.trim();
        let val = raw_val.trim();
        if name.is_empty() || val.is_empty() || !is_rotatable_youtube_cookie(name) {
            continue;
        }
        // Ignore deletion cookies (`Max-Age=0` or `value=deleted`)
        let mut deleted = val.eq_ignore_ascii_case("deleted");
        let mut domain_override: Option<String> = None;
        for attr in parts {
            let trimmed = attr.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim().eq_ignore_ascii_case("max-age") && v.trim() == "0" {
                    deleted = true;
                } else if k.trim().eq_ignore_ascii_case("domain") {
                    let d = v.trim().to_ascii_lowercase();
                    if d.ends_with("youtube.com") {
                        domain_override = Some(d);
                    }
                }
            }
        }
        if !deleted {
            updates.push((name.to_string(), val.to_string(), domain_override));
        }
    }

    if updates.is_empty() {
        return (false, false);
    }

    let mut any_changed = false;
    let mut auth_rotated = false;
    let _ = origin;
    let default_dom = ".youtube.com";

    // 1. Update flat `cookie_header`
    let mut pairs: HashMap<String, String> = secrets
        .cookie_header
        .as_deref()
        .unwrap_or("")
        .split(';')
        .filter_map(|seg| {
            let (k, v) = seg.trim().split_once('=')?;
            let k = k.trim();
            let v = v.trim();
            (!k.is_empty() && !v.is_empty()).then(|| (k.to_string(), v.to_string()))
        })
        .collect();

    for (name, val, _) in &updates {
        if pairs.get(name).map(String::as_str) != Some(val.as_str()) {
            pairs.insert(name.clone(), val.clone());
            any_changed = true;
            if is_core_google_auth_cookie(name) {
                auth_rotated = true;
            }
        }
    }

    if !any_changed {
        return (false, false);
    }

    let mut sorted: Vec<(&String, &String)> = pairs.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    secrets.cookie_header = Some(
        sorted
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; "),
    );
    if let Some(sap) = pairs
        .get("SAPISID")
        .or_else(|| pairs.get("__Secure-3PAPISID"))
        .or_else(|| pairs.get("__Secure-1PAPISID"))
    {
        secrets.sapisid = Some(sap.clone());
    }

    // 2. Update `netscape_cookies_txt` entries in place (or append if missing)
    if let Some(ref existing_ns) = secrets.netscape_cookies_txt {
        let mut lines: Vec<String> = existing_ns.lines().map(str::to_string).collect();
        for (name, val, dom_opt) in &updates {
            let dom = dom_opt.as_deref().unwrap_or(default_dom);
            let new_line = format!("{dom}\tTRUE\t/\tTRUE\t0\t{name}\t{val}");
            let mut replaced = false;
            for line in &mut lines {
                let body = line.trim().strip_prefix("#HttpOnly_").unwrap_or(line.trim());
                let cols: Vec<&str> = body.split('\t').collect();
                if cols.len() >= 7
                    && cols[5].trim() == name.as_str()
                    && cols[0].trim().to_ascii_lowercase().ends_with("youtube.com")
                {
                    let prefix = if line.trim().starts_with("#HttpOnly_") {
                        "#HttpOnly_"
                    } else {
                        ""
                    };
                    *line = format!(
                        "{prefix}{}\t{}\t{}\t{}\t{}\t{}\t{}",
                        cols[0], cols[1], cols[2], cols[3], cols[4], name, val
                    );
                    replaced = true;
                }
            }
            if !replaced {
                lines.push(new_line);
            }
        }
        secrets.netscape_cookies_txt = Some(lines.join("\n") + "\n");
    }

    (any_changed, auth_rotated)
}

const NETSCAPE_COOKIE_HEADER: &str = "# Netscape HTTP Cookie File\n";

/// Inline Python helper invoked via `yt-dlp`'s bundled Python interpreter to extract ONLY
/// YouTube/Google browser cookies into a `0600` Netscape file in ~0.18s (zero network call).
const PY_BROWSER_COOKIE_EXPORTER: &str = r#"
import sys
from yt_dlp.cookies import YoutubeDLCookieJar, extract_cookies_from_browser

browser = sys.argv[1]
profile = sys.argv[2] or None
out_path = sys.argv[3]

src = extract_cookies_from_browser(browser, profile)
dst = YoutubeDLCookieJar(out_path)
allowed = ("youtube.com", "google.com", "googleusercontent.com", "youtu.be")
for ck in src:
    dom = (ck.domain or "").lower().lstrip(".")
    if any(dom == d or dom.endswith("." + d) for d in allowed):
        dst.set_cookie(ck)
dst.save(out_path, ignore_discard=True, ignore_expires=True)
"#;

/// RAII guard for a `0600` transient cookies file that overwrites and deletes itself on `Drop`.
pub struct TempCookieFile {
    path: PathBuf,
}

impl TempCookieFile {
    /// Allocate a `0600` temp file pre-populated with `# Netscape HTTP Cookie File\n`
    /// so `yt-dlp --cookies <path>` always accepts it as a valid Netscape cookie jar.
    pub fn allocate_netscape_stub() -> Result<Self> {
        Self::from_contents(NETSCAPE_COOKIE_HEADER)
    }

    /// Backwards-compatible alias for `allocate_netscape_stub`.
    pub fn allocate_empty() -> Result<Self> {
        Self::allocate_netscape_stub()
    }

    /// Write Netscape cookies content to a `0600` temp file (wiped immediately on `Drop`).
    pub fn from_contents(contents: &str) -> Result<Self> {
        let path = std::env::temp_dir().join(format!("zeflux-ck-{}.txt", Uuid::new_v4()));
        Self::write_with_0600(&path, contents.as_bytes())?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn write_with_0600(path: &Path, bytes: &[u8]) -> Result<()> {
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(path)
                .with_context(|| format!("failed to create 0600 temp file {}", path.display()))?
        };
        #[cfg(not(unix))]
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(path)
            .with_context(|| format!("failed to create temp file {}", path.display()))?;

        file.write_all(bytes)?;
        file.flush()?;
        Ok(())
    }
}

impl Drop for TempCookieFile {
    fn drop(&mut self) {
        if let Ok(meta) = std::fs::metadata(&self.path) {
            let len = meta.len().min(512 * 1024) as usize;
            if len > 0 {
                if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(&self.path) {
                    let zeros = vec![0u8; len];
                    let _ = f.write_all(&zeros);
                    let _ = f.flush();
                }
            }
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Verified YouTube account identity parsed from InnerTube `account/account_menu`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountIdentity {
    pub display_name: String,
    pub handle: Option<String>,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub channel_id: Option<String>,
    pub is_premium: bool,
}

/// Parse InnerTube `/youtubei/v1/account/account_menu` JSON into `AccountIdentity`.
pub fn parse_account_menu_json(root: &Value) -> Option<AccountIdentity> {
    let header = find_object_by_key(root, "activeAccountHeaderRenderer")?;

    let display_name = extract_yt_text(header.get("accountName")?)
        .map(|s| sanitize_display_text(&s))
        .filter(|s| !s.is_empty())?;

    let handle = header
        .get("channelHandle")
        .and_then(extract_yt_text)
        .map(|s| sanitize_display_text(&s))
        .filter(|s| !s.is_empty());

    let email = header
        .get("email")
        .and_then(extract_yt_text)
        .map(|s| sanitize_display_text(&s))
        .filter(|s| !s.is_empty());

    let avatar_url = header
        .pointer("/accountPhoto/thumbnails")
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter()
                .filter_map(|t| {
                    let url = t.get("url")?.as_str()?;
                    let width = t.get("width").and_then(Value::as_u64).unwrap_or(0);
                    Some((width, url))
                })
                .max_by_key(|(w, _)| *w)
                .map(|(_, u)| u.to_string())
        });

    let channel_id = find_channel_browse_id(root);
    let is_premium = detect_premium_membership(root);

    Some(AccountIdentity {
        display_name,
        handle,
        email,
        avatar_url,
        channel_id,
        is_premium,
    })
}

fn find_object_by_key<'a>(val: &'a Value, key: &str) -> Option<&'a Value> {
    match val {
        Value::Object(map) => {
            if let Some(found) = map.get(key) {
                return Some(found);
            }
            map.values().find_map(|v| find_object_by_key(v, key))
        }
        Value::Array(arr) => arr.iter().find_map(|v| find_object_by_key(v, key)),
        _ => None,
    }
}

fn find_channel_browse_id(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(bid) = val
                .pointer("/browseEndpoint/browseId")
                .and_then(Value::as_str)
            {
                if bid.starts_with("UC") && bid.len() >= 20 {
                    return Some(bid.to_string());
                }
            }
            map.values().find_map(find_channel_browse_id)
        }
        Value::Array(arr) => arr.iter().find_map(find_channel_browse_id),
        _ => None,
    }
}

fn detect_premium_membership(root: &Value) -> bool {
    let serialized = root.to_string().to_ascii_lowercase();
    serialized.contains("your premium benefits")
        || serialized.contains("youtube premium")
        || serialized.contains("music premium")
        || serialized.contains("spaccount_overview")
            && serialized.contains("premium")
}

fn extract_yt_text(val: &Value) -> Option<String> {
    if let Some(s) = val.get("simpleText").and_then(Value::as_str) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(runs) = val.get("runs").and_then(Value::as_array) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(Value::as_str))
            .collect();
        let trimmed = joined.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Configurable Google OAuth 2.0 TV / Limited-Input Device Code client credentials.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthClientConfig {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub scope: String,
}

impl OAuthClientConfig {
    pub fn new(client_id: impl Into<String>, client_secret: Option<String>) -> Self {
        Self {
            client_id: client_id.into(),
            client_secret,
            scope: DEFAULT_OAUTH_SCOPE.to_string(),
        }
    }

    /// Read optional user-configured OAuth client credentials from `ZEFLUX_GOOGLE_CLIENT_ID`
    /// and `ZEFLUX_GOOGLE_CLIENT_SECRET`.
    pub fn from_env() -> Option<Self> {
        let client_id = std::env::var("ZEFLUX_GOOGLE_CLIENT_ID")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;
        let client_secret = std::env::var("ZEFLUX_GOOGLE_CLIENT_SECRET")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Some(Self::new(client_id, client_secret))
    }
}

/// Active OAuth 2.0 Device Code authorization prompt to show in the UI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCodeSession {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub expires_in_sec: u64,
    pub interval_sec: u64,
}

/// Result of polling `https://oauth2.googleapis.com/token` for an OAuth device code session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceCodePollStatus {
    Pending,
    SlowDown,
    Expired,
    AccessDenied,
    Authorized(AccountProfile),
}

#[derive(Debug, Deserialize)]
struct GoogleDeviceCodeResponse {
    device_code: String,
    user_code: String,
    #[serde(alias = "verification_uri")]
    verification_url: String,
    #[serde(default = "default_expires_in")]
    expires_in: u64,
    #[serde(default = "default_interval")]
    interval: u64,
}

fn default_expires_in() -> u64 {
    1800
}

fn default_interval() -> u64 {
    5
}

#[derive(Debug, Deserialize)]
struct GoogleTokenResponse {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

/// Thread-safe multi-account authentication manager backed by `ZefluxStore` (SQLite profiles)
/// and `KeychainStore` (native macOS Login Keychain encrypted secrets).
#[derive(Clone)]
pub struct AuthManager {
    inner: Arc<AuthManagerInner>,
}

const AUTO_REFRESH_COOLDOWN: Duration = Duration::from_secs(300);

struct AuthManagerInner {
    store: Arc<ZefluxStore>,
    keychain: KeychainStore,
    http: Client,
    incognito: RwLock<bool>,
    cached_secrets: RwLock<HashMap<String, AuthSecrets>>,
    session_expired: RwLock<bool>,
    last_auto_refresh: Mutex<Option<Instant>>,
    last_successful_refresh: Mutex<Option<Instant>>,
    refresh_lock: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for AuthManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthManager")
            .field("incognito", &*self.inner.incognito.read())
            .field("keychain", &self.inner.keychain)
            .finish()
    }
}

impl AuthManager {
    pub fn new(store: Arc<ZefluxStore>, keychain: KeychainStore) -> Self {
        Self::with_http_client(store, keychain, shared_http_client())
    }

    /// Construct an `AuthManager` sharing a caller-provided pooled `reqwest::Client`.
    pub fn with_http_client(store: Arc<ZefluxStore>, keychain: KeychainStore, http: Client) -> Self {
        let initial_incognito = store
            .load_app_settings()
            .map(|s| s.incognito_mode)
            .unwrap_or(false);

        Self {
            inner: Arc::new(AuthManagerInner {
                store,
                keychain,
                http,
                incognito: RwLock::new(initial_incognito),
                cached_secrets: RwLock::new(HashMap::new()),
                session_expired: RwLock::new(false),
                last_auto_refresh: Mutex::new(None),
                last_successful_refresh: Mutex::new(None),
                refresh_lock: tokio::sync::Mutex::new(()),
            }),
        }
    }

    /// Create an isolated in-memory `AuthManager` for automated tests (never touches OS Keychain).
    pub fn in_memory() -> Result<Self> {
        let store = Arc::new(ZefluxStore::open_in_memory()?);
        Ok(Self::new(store, KeychainStore::in_memory()))
    }

    pub fn store(&self) -> &Arc<ZefluxStore> {
        &self.inner.store
    }

    pub fn keychain(&self) -> &KeychainStore {
        &self.inner.keychain
    }

    /// Whether Incognito Mode is active (strips all auth headers/cookies & disables sync).
    pub fn is_incognito(&self) -> bool {
        *self.inner.incognito.read()
    }

    /// Toggle Incognito Mode and persist it in `AppSettings`.
    pub fn set_incognito(&self, enabled: bool) {
        *self.inner.incognito.write() = enabled;
        if enabled {
            *self.inner.session_expired.write() = false;
        }
        if let Ok(mut settings) = self.inner.store.load_app_settings() {
            settings.incognito_mode = enabled;
            let _ = self.inner.store.save_app_settings(&settings);
        }
    }

    /// Whether YouTube recently rejected the active signed-in session (`logged_in == 0`)
    /// and automatic cookie refresh could not restore it.
    pub fn is_session_expired(&self) -> bool {
        if self.is_incognito() || self.active_account().is_none() {
            return false;
        }
        *self.inner.session_expired.read()
    }

    /// Update the active session-expired flag (cleared automatically on any `logged_in == 1`
    /// response, account switch, or fresh sign-in).
    pub fn set_session_expired(&self, expired: bool) {
        *self.inner.session_expired.write() = expired;
    }

    /// Apply any rotated YouTube session `Set-Cookie` headers from an InnerTube response into
    /// the active account's in-memory cache (and Keychain if critical auth cookies rotated).
    pub fn apply_response_set_cookies(&self, origin: &str, resp_headers: &HeaderMap) {
        if self.is_incognito() {
            return;
        }
        let Some(account) = self.active_account() else {
            return;
        };
        let Some(mut secrets) = self.active_secrets() else {
            return;
        };
        let (changed, auth_rotated) =
            merge_set_cookies_into_secrets(&mut secrets, origin, resp_headers);
        if !changed {
            return;
        }
        self.inner
            .cached_secrets
            .write()
            .insert(account.keychain_key.clone(), secrets.clone());
        if auth_rotated {
            if let Err(err) = self
                .inner
                .keychain
                .save_secrets(&account.keychain_key, &secrets)
            {
                debug!("Deferred Keychain persistence for rotated YouTube cookie: {err}");
            }
        }
    }

    /// Attempt a single-flight, cooldown-guarded automatic cookie refresh from the active
    /// account's browser (`AuthMethod::BrowserSession(browser)`) after YouTube reports
    /// `logged_in == 0`. Returns `Ok(true)` if fresh cookies were loaded and verified.
    pub async fn try_refresh_active_browser_session(&self) -> Result<bool> {
        if self.is_incognito() {
            return Ok(false);
        }
        let _guard = self.inner.refresh_lock.lock().await;

        // If a sibling concurrent request (e.g. Watch + Listen at startup) JUST succeeded
        // in refreshing the session, immediately report true so the caller retries with fresh headers.
        if let Some(last_ok) = *self.inner.last_successful_refresh.lock() {
            if last_ok.elapsed() < Duration::from_secs(20) && !*self.inner.session_expired.read() {
                return Ok(true);
            }
        }

        if let Some(last_try) = *self.inner.last_auto_refresh.lock() {
            if last_try.elapsed() < AUTO_REFRESH_COOLDOWN {
                return Ok(false);
            }
        }

        let Some(account) = self.active_account() else {
            return Ok(false);
        };
        let AuthMethod::BrowserSession(browser) = account.auth_method else {
            *self.inner.session_expired.write() = true;
            return Ok(false);
        };

        *self.inner.last_auto_refresh.lock() = Some(Instant::now());
        match self.refresh_account_from_browser_unlocked(&account, browser).await {
            Ok(Some(_profile)) => {
                *self.inner.session_expired.write() = false;
                *self.inner.last_successful_refresh.lock() = Some(Instant::now());
                Ok(true)
            }
            Ok(None) => {
                *self.inner.session_expired.write() = true;
                Ok(false)
            }
            Err(err) => {
                warn!(
                    "Automatic browser cookie refresh from {} failed: {err}",
                    browser.label()
                );
                *self.inner.session_expired.write() = true;
                Ok(false)
            }
        }
    }

    /// Manually refresh the active account's session cookies from its source browser
    /// (bypassing the automatic cooldown).
    pub async fn refresh_active_session_from_browser(&self) -> Result<AccountProfile> {
        let _guard = self.inner.refresh_lock.lock().await;
        let account = self
            .active_account()
            .ok_or_else(|| anyhow!("No active signed-in YouTube account"))?;
        let AuthMethod::BrowserSession(browser) = account.auth_method else {
            bail!("Active account was not imported from a browser. Please sign in again.");
        };

        *self.inner.last_auto_refresh.lock() = Some(Instant::now());
        match self.refresh_account_from_browser_unlocked(&account, browser).await? {
            Some(profile) => {
                *self.inner.session_expired.write() = false;
                *self.inner.last_successful_refresh.lock() = Some(Instant::now());
                Ok(profile)
            }
            None => {
                *self.inner.session_expired.write() = true;
                bail!(
                    "{} is currently signed in to a different YouTube account. Switch accounts in {} or sign in again.",
                    browser.label(),
                    browser.label()
                )
            }
        }
    }

    async fn refresh_account_from_browser_unlocked(
        &self,
        account: &AccountProfile,
        browser: BrowserKind,
    ) -> Result<Option<AccountProfile>> {
        let browser_profile = self.secrets_of(account).and_then(|s| s.browser_profile);
        let raw_cookies =
            extract_browser_cookies_netscape(browser, browser_profile.as_deref()).await?;
        let parsed = parse_netscape_cookies_txt(&raw_cookies)?;
        let secrets = AuthSecrets {
            cookie_header: Some(parsed.cookie_header),
            sapisid: parsed.sapisid,
            netscape_cookies_txt: Some(parsed.filtered_netscape_txt),
            oauth_access_token: None,
            oauth_refresh_token: None,
            oauth_expires_at: None,
            browser_profile,
        };
        let identity = self.fetch_account_identity(&secrets).await?;

        // Guard multi-account setups: don't silently overwrite account A with cookies from account B
        // unless this is the only stored account.
        let account_count = self.inner.store.list_accounts().map(|v| v.len()).unwrap_or(1);
        if account_count > 1 {
            if let (Some(a_cid), Some(b_cid)) =
                (account.channel_id.as_deref(), identity.channel_id.as_deref())
            {
                if a_cid != b_cid {
                    return Ok(None);
                }
            }
        }

        let profile = self.persist_authenticated_account(
            identity,
            secrets,
            AuthMethod::BrowserSession(browser),
        )?;
        Ok(Some(profile))
    }

    /// List all stored YouTube accounts (active account first).
    pub fn list_accounts(&self) -> Result<Vec<AccountProfile>> {
        self.inner.store.list_accounts()
    }

    /// Return the currently active `AccountProfile` (even when Incognito is enabled,
    /// so the UI can show the avatar + Incognito badge).
    pub fn active_account(&self) -> Option<AccountProfile> {
        self.inner.store.get_active_account().ok().flatten()
    }

    /// Switch the active account by `account_id`.
    pub fn switch_account(&self, account_id: &str) -> Result<Option<AccountProfile>> {
        if self.inner.store.set_active_account(account_id)? {
            *self.inner.session_expired.write() = false;
            *self.inner.last_auto_refresh.lock() = None;
            *self.inner.last_successful_refresh.lock() = None;
            self.inner.store.get_active_account()
        } else {
            Ok(None)
        }
    }

    /// Sign out and delete an account from both macOS Keychain and SQLite.
    pub fn sign_out(&self, account_id: &str) -> Result<bool> {
        let accounts = self.inner.store.list_accounts()?;
        if let Some(acct) = accounts.into_iter().find(|a| a.id == account_id) {
            let _ = self.inner.keychain.delete_secrets(&acct.keychain_key);
            self.inner.cached_secrets.write().remove(&acct.keychain_key);
        }
        *self.inner.session_expired.write() = false;
        *self.inner.last_auto_refresh.lock() = None;
        *self.inner.last_successful_refresh.lock() = None;
        self.inner.store.delete_account(account_id)
    }

    /// Load active account secrets — ALWAYS returns `None` when Incognito Mode is enabled!
    pub fn active_secrets(&self) -> Option<AuthSecrets> {
        if self.is_incognito() {
            return None;
        }
        self.secrets_of(&self.active_account()?)
    }

    fn secrets_of(&self, account: &AccountProfile) -> Option<AuthSecrets> {
        if let Some(cached) = self.inner.cached_secrets.read().get(&account.keychain_key) {
            return Some(cached.clone());
        }
        match self.inner.keychain.load_secrets(&account.keychain_key) {
            Ok(Some(secrets)) => {
                self.inner
                    .cached_secrets
                    .write()
                    .insert(account.keychain_key.clone(), secrets.clone());
                Some(secrets)
            }
            Ok(None) => None,
            Err(err) => {
                warn!("Failed to load Keychain secrets for account: {err}");
                None
            }
        }
    }

    /// Build InnerTube auth headers for `origin` (returns empty `HeaderMap` if signed out or Incognito).
    pub fn auth_headers_for_origin(&self, origin: &str) -> HeaderMap {
        if self.is_incognito() {
            return HeaderMap::new();
        }
        match self.active_secrets() {
            Some(secrets) => build_innertube_auth_headers(&secrets, origin, false),
            None => HeaderMap::new(),
        }
    }

    /// Write active account Netscape cookies to a transient `0600` temp file for `yt-dlp`.
    /// Returns `None` when Incognito, signed out, or no cookies are stored.
    /// The returned `TempCookieFile` securely wipes and deletes itself on `Drop`.
    pub fn materialize_temp_cookies_for_ytdlp(&self) -> Option<TempCookieFile> {
        let secrets = self.active_secrets()?;
        let txt = secrets.netscape_cookies_txt.as_deref()?;
        if txt.trim().is_empty() {
            return None;
        }
        TempCookieFile::from_contents(txt).ok()
    }

    /// 1-Click Browser Session Import using `yt-dlp`'s browser cookie extractor.
    /// Fast path invokes `yt-dlp`'s bundled Python `extract_cookies_from_browser` (~0.18s,
    /// exporting ONLY YouTube/Google domains to a `0600` temp file wiped immediately on `Drop`),
    /// falling back automatically to `yt-dlp --cookies-from-browser --cookies <netscape_stub>`.
    /// Verifies account identity via InnerTube `account/account_menu`, stores `AuthSecrets`
    /// exclusively in macOS Keychain, and saves `AccountProfile` to SQLite.
    ///
    /// Later refreshes read the same `profile` (a [`zeflux_core::BrowserProfile::id`]). Without
    /// one, every import takes the most recently used profile that is signed in to YouTube.
    pub async fn sign_in_from_browser(
        &self,
        browser: BrowserKind,
        profile: Option<String>,
    ) -> Result<AccountProfile> {
        let raw_cookies = extract_browser_cookies_netscape(browser, profile.as_deref()).await?;
        self.complete_cookie_sign_in(&raw_cookies, AuthMethod::BrowserSession(browser), profile)
            .await
    }

    /// Sign in using a user-selected Netscape `cookies.txt` file.
    pub async fn sign_in_from_cookies_file(&self, path: impl AsRef<Path>) -> Result<AccountProfile> {
        let path = path.as_ref();
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read cookies file {}", path.display()))?;
        self.complete_cookie_sign_in(&raw, AuthMethod::CookiesFile, None)
            .await
    }

    /// Sign in using pasted clipboard text: accepts Netscape `cookies.txt`, a raw `Cookie:` header
    /// string, DevTools `Copy as cURL (bash)`, OR DevTools `Copy as cURL (cmd)` (with Windows `^`
    /// escaping). Validates live via InnerTube `account_menu` and persists to Keychain / local vault.
    pub async fn sign_in_with_cookie_text(&self, raw_input: &str) -> Result<AccountProfile> {
        let netscape = parse_cookie_header_or_curl_to_netscape(raw_input)?;
        self.complete_cookie_sign_in(&netscape, AuthMethod::CookiesFile, None)
            .await
    }

    async fn complete_cookie_sign_in(
        &self,
        raw_netscape_txt: &str,
        method: AuthMethod,
        browser_profile: Option<String>,
    ) -> Result<AccountProfile> {
        let parsed = parse_netscape_cookies_txt(raw_netscape_txt)?;
        let secrets = AuthSecrets {
            cookie_header: Some(parsed.cookie_header),
            sapisid: parsed.sapisid,
            netscape_cookies_txt: Some(parsed.filtered_netscape_txt),
            oauth_access_token: None,
            oauth_refresh_token: None,
            oauth_expires_at: None,
            browser_profile,
        };

        let identity = self
            .fetch_account_identity(&secrets)
            .await
            .context("Cookies were loaded, but YouTube did not recognize an active signed-in session. Please verify you are logged in to youtube.com.")?;

        self.persist_authenticated_account(identity, secrets, method)
    }

    /// Probe InnerTube `account/account_menu` to verify credentials and fetch profile metadata.
    pub async fn fetch_account_identity(&self, secrets: &AuthSecrets) -> Result<AccountIdentity> {
        let headers = build_innertube_auth_headers(secrets, YOUTUBE_ORIGIN, false);
        if headers.is_empty() {
            bail!("no credentials available to verify YouTube account");
        }

        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": "2.20260401.00.00",
                    "hl": "en"
                }
            },
            "deviceTheme": "DEVICE_THEME_SUPPORTED",
            "userInterfaceTheme": "USER_INTERFACE_THEME_LIGHT"
        });

        let resp = self
            .inner
            .http
            .post(ACCOUNT_MENU_URL)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .header("X-YouTube-Client-Name", "1")
            .header("X-YouTube-Client-Version", "2.20260401.00.00")
            .headers(headers)
            .json(&body)
            .send()
            .await
            .context("InnerTube account_menu request failed")?;

        if !resp.status().is_success() {
            bail!("InnerTube account_menu returned status {}", resp.status());
        }

        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube account_menu JSON decode failed")?;

        parse_account_menu_json(&val)
            .ok_or_else(|| anyhow!("account_menu response did not include an active signed-in profile"))
    }

    /// Start a Google OAuth 2.0 TV / Limited-Input Device Code sign-in session.
    pub async fn start_device_code_flow(
        &self,
        config: &OAuthClientConfig,
    ) -> Result<DeviceCodeSession> {
        if config.client_id.trim().is_empty() {
            bail!("OAuth client_id is required for Device Code sign-in");
        }

        let resp = self
            .inner
            .http
            .post(OAUTH_DEVICE_CODE_URL)
            .form(&[
                ("client_id", config.client_id.as_str()),
                ("scope", config.scope.as_str()),
            ])
            .send()
            .await
            .context("failed to request Google OAuth device code")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = read_bounded_text(resp, 16 * 1024).await.unwrap_or_default();
            bail!("Google device code endpoint returned {status}: {text}");
        }

        let parsed: GoogleDeviceCodeResponse = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("failed to parse Google device code response")?;

        Ok(DeviceCodeSession {
            device_code: parsed.device_code,
            user_code: parsed.user_code,
            verification_url: parsed.verification_url,
            expires_in_sec: parsed.expires_in,
            interval_sec: parsed.interval.max(2),
        })
    }

    /// Poll Google's OAuth token endpoint for a previously started `DeviceCodeSession`.
    /// When authorized, stores OAuth tokens in `KeychainStore` and saves `AccountProfile` to SQLite.
    pub async fn poll_device_code(
        &self,
        config: &OAuthClientConfig,
        session: &DeviceCodeSession,
    ) -> Result<DeviceCodePollStatus> {
        let mut form = vec![
            ("client_id", config.client_id.as_str()),
            ("device_code", session.device_code.as_str()),
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:device_code",
            ),
        ];
        if let Some(secret) = config.client_secret.as_deref().filter(|s| !s.is_empty()) {
            form.push(("client_secret", secret));
        }

        let resp = self
            .inner
            .http
            .post(OAUTH_TOKEN_URL)
            .form(&form)
            .send()
            .await
            .context("failed to poll Google OAuth token endpoint")?;

        let parsed: GoogleTokenResponse = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("failed to parse Google OAuth token response")?;

        if let Some(err) = parsed.error.as_deref() {
            return match err {
                "authorization_pending" => Ok(DeviceCodePollStatus::Pending),
                "slow_down" => Ok(DeviceCodePollStatus::SlowDown),
                "expired_token" => Ok(DeviceCodePollStatus::Expired),
                "access_denied" => Ok(DeviceCodePollStatus::AccessDenied),
                other => bail!(
                    "OAuth device flow error ({other}): {}",
                    parsed.error_description.as_deref().unwrap_or("")
                ),
            };
        }

        let access_token = parsed
            .access_token
            .filter(|t| !t.is_empty())
            .ok_or_else(|| anyhow!("OAuth response missing access_token"))?;

        let now = Utc::now().timestamp();
        let secrets = AuthSecrets {
            cookie_header: None,
            sapisid: None,
            netscape_cookies_txt: None,
            oauth_access_token: Some(access_token),
            oauth_refresh_token: parsed.refresh_token,
            oauth_expires_at: parsed.expires_in.map(|secs| now + secs),
            browser_profile: None,
        };

        let identity = self
            .fetch_account_identity(&secrets)
            .await
            .unwrap_or(AccountIdentity {
                display_name: "YouTube Account".to_string(),
                handle: None,
                email: None,
                avatar_url: None,
                channel_id: None,
                is_premium: false,
            });

        let profile =
            self.persist_authenticated_account(identity, secrets, AuthMethod::OAuthDeviceCode)?;
        Ok(DeviceCodePollStatus::Authorized(profile))
    }

    /// Persist a verified account into Keychain (secrets) and SQLite (non-secret profile).
    pub fn persist_authenticated_account(
        &self,
        identity: AccountIdentity,
        secrets: AuthSecrets,
        auth_method: AuthMethod,
    ) -> Result<AccountProfile> {
        let now = Utc::now().timestamp();
        let stable_slug = identity
            .channel_id
            .clone()
            .or_else(|| identity.handle.clone())
            .or_else(|| identity.email.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let account_id = format!("acct:{stable_slug}");
        let keychain_key = format!("zeflux-acct-{stable_slug}");

        self.inner.keychain.save_secrets(&keychain_key, &secrets)?;
        self.inner
            .cached_secrets
            .write()
            .insert(keychain_key.clone(), secrets);

        let profile = AccountProfile {
            id: account_id,
            display_name: identity.display_name,
            handle: identity.handle,
            email: identity.email,
            avatar_url: identity.avatar_url,
            channel_id: identity.channel_id,
            auth_method,
            is_premium: identity.is_premium,
            is_active: true,
            keychain_key,
            added_at: now,
            last_synced_at: Some(now),
        };

        self.inner.store.upsert_account(&profile)?;
        *self.inner.session_expired.write() = false;
        *self.inner.last_successful_refresh.lock() = Some(Instant::now());
        Ok(profile)
    }
}

/// Split a `yt-dlp --cookies-from-browser` spec (`"edge"` or `"edge:Profile 1"`)
/// into `(browser_name, optional_profile)`.
pub fn split_browser_spec(spec: &str) -> (&str, Option<&str>) {
    match spec.split_once(':') {
        Some((browser, rest)) if !rest.trim().is_empty() => (browser.trim(), Some(rest.trim())),
        _ => (spec.trim(), None),
    }
}

/// Inspect a `yt-dlp` script's `#!` shebang line to find its bundled Python interpreter
/// (e.g. `#!/opt/homebrew/Cellar/yt-dlp/.../libexec/bin/python`).
pub fn parse_shebang_python_line(first_line: &str) -> Option<PathBuf> {
    let trimmed = first_line.trim();
    let rest = trimmed.strip_prefix("#!")?.trim();
    if rest.is_empty() {
        return None;
    }
    let mut parts = rest.split_whitespace();
    let first = parts.next()?;
    if first.ends_with("/env") {
        let interp = parts.next()?;
        if interp.to_ascii_lowercase().contains("python") {
            return Some(PathBuf::from(interp));
        }
        return None;
    }
    if first.to_ascii_lowercase().contains("python") {
        Some(PathBuf::from(first))
    } else {
        None
    }
}

/// Inspect only the first 2 bytes of `ytdlp_path` and return its Python shebang interpreter
/// ONLY when the file actually begins with `b"#!"`. Standalone native PyInstaller executables
/// (`yt-dlp_macos` Mach-O, `yt-dlp_linux` ELF, `yt-dlp.exe` PE) immediately return `None`.
pub fn detect_ytdlp_python_interpreter(ytdlp_path: &Path) -> Option<PathBuf> {
    use std::io::{BufRead, BufReader, Read};
    let mut file = std::fs::File::open(ytdlp_path).ok()?;
    let mut magic = [0u8; 2];
    if file.read_exact(&mut magic).is_err() || magic != *b"#!" {
        return None;
    }
    let mut reader = BufReader::new(file.take(512));
    let mut rest = String::new();
    let n = reader.read_line(&mut rest).ok()?;
    if n == 0 {
        return None;
    }
    let full_line = format!("#!{rest}");
    let interp = parse_shebang_python_line(&full_line)?;
    if interp.is_absolute() && !interp.is_file() {
        return None;
    }
    Some(interp)
}

fn has_cookie_entries(raw: &str) -> bool {
    raw.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return false;
        }
        let body = trimmed.strip_prefix("#HttpOnly_").unwrap_or(trimmed);
        !body.starts_with('#') && body.split('\t').count() >= 7
    })
}

/// Parse pasted authentication cookie input into Netscape `cookies.txt` format for `.youtube.com`.
///
/// Accepts ANY of:
/// 1. Direct Netscape `cookies.txt` contents
/// 2. Raw `Cookie:` header string (`SAPISID=...; __Secure-3PAPISID=...; SID=...`, with or without `Cookie:`)
/// 3. DevTools `Copy as cURL (bash)` (`-H 'cookie: ...'` / `-b '...'`)
/// 4. DevTools `Copy as cURL (cmd)` (`-H ^"cookie: ...^"` / `--cookie ^"...^"` with Windows `^` escaping)
///
/// Validates that at least one YouTube auth cookie (`SAPISID`, `__Secure-3PAPISID`, or
/// `__Secure-1PAPISID`) is present.
pub fn parse_cookie_header_or_curl_to_netscape(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Clipboard is empty. Copy a Cookie header, cURL command, or Netscape cookies.txt from a logged-in youtube.com session.");
    }

    // 1. Direct Netscape `cookies.txt` passthrough (validated for YouTube auth cookies).
    if has_cookie_entries(trimmed) {
        let parsed = parse_netscape_cookies_txt(trimmed)?;
        if parsed.sapisid.is_none()
            && !has_youtube_auth_cookie_in_header(&parsed.cookie_header)
        {
            bail!(
                "No YouTube login cookies found in pasted cookies.txt (missing SAPISID / __Secure-3PAPISID). Make sure you are signed in to youtube.com."
            );
        }
        return Ok(parsed.filtered_netscape_txt);
    }

    // 2. Extract raw `Cookie:` value from cURL (bash or Windows cmd) or plain `Cookie: ...` line.
    let cookie_header = extract_cookie_header_from_text(trimmed)?;

    // 3. Parse `;`-separated `name=value` pairs (preserving `=` inside cookie values).
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut has_auth_cookie = false;

    for segment in cookie_header.split(';') {
        let seg = segment.trim();
        if seg.is_empty() {
            continue;
        }
        let Some((raw_name, raw_val)) = seg.split_once('=') else {
            continue;
        };
        let name = raw_name.trim();
        let val = raw_val.trim();
        if name.is_empty()
            || val.is_empty()
            || name.chars().any(|c| c.is_whitespace() || c.is_control())
            || val.chars().any(|c| c.is_control() || c == '\t')
        {
            continue;
        }
        if matches!(name, "SAPISID" | "__Secure-3PAPISID" | "__Secure-1PAPISID") {
            has_auth_cookie = true;
        }
        pairs.push((name.to_string(), val.to_string()));
    }

    if pairs.is_empty() || !has_auth_cookie {
        bail!(
            "No YouTube login cookies found (missing SAPISID / __Secure-3PAPISID). On youtube.com press F12 -> Network -> right-click a youtube.com request -> Copy as cURL (or copy the Cookie header)."
        );
    }

    let mut out = String::from("# Netscape HTTP Cookie File\n");
    for (name, val) in &pairs {
        out.push_str(&format!(".youtube.com\tTRUE\t/\tTRUE\t0\t{name}\t{val}\n"));
    }
    Ok(out)
}

fn has_youtube_auth_cookie_in_header(header: &str) -> bool {
    extract_cookie_value(header, "SAPISID").is_some()
        || extract_cookie_value(header, "__Secure-3PAPISID").is_some()
        || extract_cookie_value(header, "__Secure-1PAPISID").is_some()
}

fn unescape_windows_cmd_curl(input: &str) -> String {
    let joined = input.replace("^\r\n", " ").replace("^\n", " ");
    let mut out = String::with_capacity(joined.len());
    let mut chars = joined.chars();
    while let Some(ch) = chars.next() {
        if ch == '^' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn tokenize_shell_words(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
        } else if in_double {
            if ch == '"' {
                in_double = false;
            } else if ch == '\\' {
                if let Some(&next) = chars.peek() {
                    if matches!(next, '"' | '\\' | '$' | '`') {
                        chars.next();
                        current.push(next);
                    } else {
                        current.push(ch);
                    }
                }
            } else {
                current.push(ch);
            }
        } else {
            match ch {
                '\'' => in_single = true,
                '"' => in_double = true,
                '\\' => {
                    if let Some(next) = chars.next() {
                        if next != '\n' && next != '\r' {
                            current.push(next);
                        }
                    }
                }
                c if c.is_whitespace() => {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                }
                _ => current.push(ch),
            }
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn strip_cookie_header_prefix(s: &str) -> Option<&str> {
    let trimmed = s.trim();
    let (head, tail) = trimmed.split_once(':')?;
    if head.trim().eq_ignore_ascii_case("cookie") {
        let v = tail.trim();
        if !v.is_empty() {
            return Some(v);
        }
    }
    None
}

fn extract_cookie_header_from_text(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let looks_like_cmd_curl =
        trimmed.contains("^\"") || trimmed.contains("^\n") || trimmed.contains("^\r\n");
    let normalized = if looks_like_cmd_curl {
        unescape_windows_cmd_curl(trimmed)
    } else {
        trimmed.replace("\\\r\n", " ").replace("\\\n", " ")
    };

    let lower = normalized.to_ascii_lowercase();
    let looks_like_curl = lower.starts_with("curl ")
        || lower.starts_with("curl.exe ")
        || normalized.contains(" -H ")
        || normalized.contains(" --header ")
        || normalized.contains(" -b ")
        || normalized.contains(" --cookie ")
        || normalized.starts_with("-H ")
        || normalized.starts_with("--header ")
        || normalized.starts_with("-b ")
        || normalized.starts_with("--cookie ");

    if looks_like_curl {
        let tokens = tokenize_shell_words(&normalized);
        let mut i = 0;
        while i < tokens.len() {
            let tok = tokens[i].as_str();
            if tok == "-b" || tok == "--cookie" {
                if let Some(val) = tokens.get(i + 1) {
                    let clean = strip_cookie_header_prefix(val).unwrap_or(val.as_str()).trim();
                    if !clean.is_empty() {
                        return Ok(clean.to_string());
                    }
                }
                i += 2;
                continue;
            }
            if let Some(rest) = tok.strip_prefix("--cookie=") {
                let clean = strip_cookie_header_prefix(rest).unwrap_or(rest).trim();
                if !clean.is_empty() {
                    return Ok(clean.to_string());
                }
            }
            if tok == "-H" || tok == "--header" {
                if let Some(val) = tokens.get(i + 1) {
                    if let Some(cookie_val) = strip_cookie_header_prefix(val) {
                        return Ok(cookie_val.to_string());
                    }
                }
                i += 2;
                continue;
            }
            if let Some(rest) = tok.strip_prefix("--header=") {
                if let Some(cookie_val) = strip_cookie_header_prefix(rest) {
                    return Ok(cookie_val.to_string());
                }
            }
            i += 1;
        }
        bail!(
            "Could not find a Cookie header (`-H 'cookie: ...'` or `-b '...'`) in the pasted cURL command."
        );
    }

    // Raw Cookie header line(s), with or without leading `Cookie:` / surrounding quotes.
    for line in normalized.lines() {
        if let Some(val) = strip_cookie_header_prefix(line) {
            return Ok(val.trim_matches(|c| c == '"' || c == '\'').to_string());
        }
    }

    let cleaned = normalized
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string();
    Ok(cleaned)
}

/// Convert raw `yt-dlp` / OS stderr errors into clean, actionable messages without leaking
/// temporary file paths.
pub fn format_browser_cookie_error(browser: BrowserKind, raw_stderr: &str) -> String {
    let name = browser.label();
    let lower = raw_stderr.to_ascii_lowercase();

    if lower.contains("could not find")
        && (lower.contains("cookies database") || lower.contains("profile"))
    {
        return format!(
            "No {name} profile found on this device. Make sure {name} is installed and you have signed in to YouTube there."
        );
    }

    if lower.contains("failed to decrypt")
        || lower.contains("dpapi")
        || lower.contains("app-bound")
        || lower.contains("app_bound")
        || lower.contains("v20")
    {
        return format!(
            "{name} (Chrome 127+) uses Windows App-Bound Encryption, which blocks external cookie readers. Sign in instantly using Firefox, Paste Cookie / cURL, or cookies.txt."
        );
    }

    if (lower.contains("operation not permitted") || lower.contains("permission denied"))
        && browser == BrowserKind::Safari
    {
        return "macOS blocked access to Safari cookies. Grant Full Disk Access to Zeflux in System Settings -> Privacy & Security, or sign in with Edge, Chrome, or cookies.txt.".to_string();
    }

    if lower.contains("could not copy")
        || lower.contains("issues/7271")
        || lower.contains("winerror 32")
        || lower.contains("being used by another process")
        || (lower.contains("permissionerror") && !lower.contains("operation not permitted"))
    {
        return format!(
            "{name} on Windows exclusively locks its cookie database while running (including background tray processes). Quit {name} completely and try again, or sign in instantly using Firefox, Paste Cookie / cURL, or cookies.txt."
        );
    }

    if lower.contains("operation not permitted") || lower.contains("permission denied") {
        return format!(
            "OS blocked access to {name} cookies. Check privacy settings or sign in using Paste Cookie / cURL or cookies.txt."
        );
    }

    if lower.contains("keychain")
        || lower.contains("user canceled")
        || lower.contains("user cancelled")
        || lower.contains("errsecauthfailed")
        || lower.contains("safe storage")
    {
        return format!(
            "macOS Keychain access was denied for {name}. Click Allow when macOS prompts for {name} Safe Storage."
        );
    }

    if lower.contains("database is locked") || lower.contains("busy") {
        return format!(
            "{name}'s cookies database is momentarily busy. Quit {name} completely and retry, or use Firefox, Paste Cookie / cURL, or cookies.txt."
        );
    }

    if raw_stderr.trim().is_empty() {
        return format!(
            "No signed-in YouTube session found in {name}. Sign in to youtube.com in {name} first, then try again."
        );
    }

    // Strip noisy traceback/temp paths while keeping the concise root cause.
    let concise = raw_stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.contains("zeflux-ck-"))
        .unwrap_or("cookie extraction failed");
    let cleaned = concise
        .strip_prefix("ERROR:")
        .or_else(|| concise.strip_prefix("yt_dlp.cookies."))
        .unwrap_or(concise)
        .trim();

    format!("Could not read YouTube cookies from {name}: {cleaned}")
}

/// Format crisp OS-specific sign-in guidance when pure-Rust native browser cookie reading fails
/// and optional `yt-dlp` is not installed.
pub fn format_native_cookie_fallback_error(browser: BrowserKind, native_err: &str) -> String {
    let trimmed = native_err.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("paste cookie") || lower.contains("firefox") || lower.contains("keychain") {
        return trimmed.to_string();
    }
    let name = browser.label();
    if browser == BrowserKind::Safari {
        return "Safari binary cookies require macOS Full Disk Access. For instant 1-click sign-in, use Chrome, Brave, Firefox, or Paste Cookie / cURL.".to_string();
    }
    #[cfg(target_os = "windows")]
    {
        if matches!(
            browser,
            BrowserKind::Chrome | BrowserKind::Edge | BrowserKind::Brave
        ) {
            return format!(
                "{name} encrypts cookies with Windows App-Bound Encryption. Use 1-click Paste Cookie / cURL (DevTools -> Copy as cURL) or sign in with Firefox."
            );
        }
    }
    if trimmed.is_empty() {
        format!(
            "Could not read YouTube cookies from {name}. Sign in to youtube.com in {name}, or use Firefox or 1-click Paste Cookie / cURL."
        )
    } else {
        format!(
            "Could not read YouTube cookies from {name}: {trimmed} (Try Firefox or 1-click Paste Cookie / cURL.)"
        )
    }
}

/// Extract YouTube/Google cookies from `browser` (only from `profile`, if given) into Netscape format:
/// 1. Pure-Rust native cookie reader (`zeflux_core::extract_native_browser_cookies_netscape`,
///    ~30 ms, ZERO Python — supports Firefox across macOS/Windows/Linux and Chrome/Edge/Brave on macOS).
/// 2. Secondary fallback to `yt-dlp --cookies-from-browser` ONLY if optional `yt-dlp` is installed.
async fn extract_browser_cookies_netscape(
    browser: BrowserKind,
    profile: Option<&str>,
) -> Result<String> {
    #[cfg(not(target_os = "macos"))]
    if browser == BrowserKind::Safari {
        bail!(
            "Safari cookie sign-in is only supported on macOS. Sign in with Firefox, Paste Cookie / cURL, or cookies.txt."
        );
    }

    // 1. Native Pure-Rust Cookie Reader (~30 ms, zero Python subprocess).
    let folder = profile.map(str::to_owned);
    let native_res = tokio::task::spawn_blocking(move || {
        zeflux_core::extract_native_browser_cookies_netscape(browser, folder.as_deref())
    })
    .await;

    let native_err_msg = match native_res {
        Ok(Ok(raw_cookies)) if has_cookie_entries(&raw_cookies) => {
            debug!(
                "Extracted YouTube cookies from {} via pure-Rust native reader",
                browser.label()
            );
            return Ok(raw_cookies);
        }
        Ok(Ok(_)) => format!(
            "No YouTube sign-in cookies found in {}. Make sure you are signed in to youtube.com.",
            browser.label()
        ),
        Ok(Err(err)) => {
            debug!(
                "Pure-Rust native cookie reader could not read {}: {err}",
                browser.label()
            );
            err.to_string()
        }
        Err(join_err) => join_err.to_string(),
    };

    // 2. Only fall back to `yt-dlp --cookies-from-browser` if optional `yt-dlp` is actually installed.
    if !zeflux_core::is_managed_tool_available("yt-dlp") {
        bail!("{}", format_native_cookie_fallback_error(browser, &native_err_msg));
    }

    let ytdlp = find_ytdlp_binary();
    let browser_spec = browser.ytdlp_browser_spec(profile);
    let mut last_stderr = String::new();

    // Fast path (~0.18s, zero network I/O, exports ONLY YouTube/Google cookies):
    // invoke `yt-dlp`'s bundled Python `yt_dlp.cookies.extract_cookies_from_browser`.
    if let Some(python_bin) = detect_ytdlp_python_interpreter(&ytdlp) {
        let temp_file = TempCookieFile::allocate_netscape_stub()?;
        let temp_path_str = temp_file.path().to_string_lossy().to_string();
        let (browser_name, profile) = split_browser_spec(&browser_spec);

        debug!(
            "Extracting YouTube cookies from {} via yt-dlp Python fast path ({:?})",
            browser.label(),
            python_bin
        );

        let mut py_cmd = Command::new(&python_bin);
        py_cmd.args([
            "-c",
            PY_BROWSER_COOKIE_EXPORTER,
            browser_name,
            profile.unwrap_or(""),
            &temp_path_str,
        ]);
        let py_res = run_command_with_timeout(
            py_cmd,
            Duration::from_secs(20),
            MAX_SUBPROCESS_STDOUT_BYTES,
            MAX_SUBPROCESS_STDERR_BYTES,
        )
        .await;

        let raw_cookies = std::fs::read_to_string(temp_file.path()).unwrap_or_default();
        drop(temp_file);

        match py_res {
            Ok(output) if output.status.success() && has_cookie_entries(&raw_cookies) => {
                return Ok(raw_cookies);
            }
            Ok(output) => {
                last_stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                let lower = last_stderr.to_ascii_lowercase();
                // User/OS-level errors (missing browser profile, permission denied, Keychain cancel)
                // won't succeed in the CLI fallback either — report immediately with clean message.
                if lower.contains("could not find")
                    || lower.contains("operation not permitted")
                    || lower.contains("permission denied")
                    || lower.contains("user canceled")
                    || lower.contains("user cancelled")
                    || lower.contains("could not copy")
                    || lower.contains("issues/7271")
                    || lower.contains("winerror 32")
                    || lower.contains("failed to decrypt")
                    || lower.contains("dpapi")
                    || lower.contains("app-bound")
                {
                    bail!("{}", format_browser_cookie_error(browser, &last_stderr));
                }
                debug!(
                    "Python fast cookie path fell back to yt-dlp CLI for {}: {}",
                    browser.label(),
                    last_stderr
                );
            }
            Err(err) => {
                if err.to_string().contains("timed out") {
                    bail!(
                        "Timed out reading cookies from {}. Check if macOS is showing a Keychain permission prompt.",
                        browser.label()
                    );
                }
                debug!("Failed to spawn {:?} for cookie fast path: {err}", python_bin);
            }
        }
    }

    // Universal fallback: invoke `yt-dlp --cookies-from-browser <spec> --cookies <netscape_stub>`.
    // Pre-populating `# Netscape HTTP Cookie File\n` guarantees yt-dlp accepts the file on load
    // and writes the merged browser cookie jar back on exit.
    let temp_file = TempCookieFile::allocate_netscape_stub()?;
    let temp_path_str = temp_file.path().to_string_lossy().to_string();
    debug!(
        "Extracting YouTube cookies from {} via {:?} CLI fallback",
        browser.label(),
        ytdlp
    );

    let mut cli_cmd = Command::new(&ytdlp);
    cli_cmd.args([
        "--cookies-from-browser",
        &browser_spec,
        "--cookies",
        &temp_path_str,
        "--skip-download",
        "--flat-playlist",
        "--playlist-items",
        "0",
        "--no-warnings",
        "--",
        "https://www.youtube.com/",
    ]);
    let output = run_command_with_timeout(
        cli_cmd,
        Duration::from_secs(25),
        MAX_SUBPROCESS_STDOUT_BYTES,
        MAX_SUBPROCESS_STDERR_BYTES,
    )
    .await
    .map_err(|err| {
        if err.to_string().contains("timed out") {
            anyhow!(
                "Timed out reading cookies from {}. Check if macOS is showing a Keychain permission prompt.",
                browser.label()
            )
        } else {
            anyhow!("failed to run {:?}: {err}", ytdlp)
        }
    })?;

    let raw_cookies = std::fs::read_to_string(temp_file.path()).unwrap_or_default();
    drop(temp_file);

    if has_cookie_entries(&raw_cookies) {
        return Ok(raw_cookies);
    }

    let cli_stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let best_err = if !cli_stderr.is_empty() {
        &cli_stderr
    } else {
        &last_stderr
    };
    bail!("{}", format_browser_cookie_error(browser, best_err))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_rfc_3174_vectors() {
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            sha1_hex(b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn sapisidhash_header_matches_exact_formula() {
        // Known inputs: ts=1700000000, sapisid="TEST_SAPISID/123", origin="https://www.youtube.com"
        let ts = 1_700_000_000_i64;
        let expected_sha1 = sha1_hex(b"1700000000 TEST_SAPISID/123 https://www.youtube.com");
        let hdr = build_sapisidhash("TEST_SAPISID/123", YOUTUBE_ORIGIN, ts);
        assert_eq!(hdr, format!("SAPISIDHASH 1700000000_{expected_sha1}"));

        let full = build_full_sapisid_authorization(
            "SAPISID=S0; __Secure-1PAPISID=S1; __Secure-3PAPISID=S3",
            None,
            YOUTUBE_ORIGIN,
            ts,
        )
        .unwrap();
        assert!(full.contains("SAPISIDHASH 1700000000_"));
        assert!(full.contains("SAPISID1PHASH 1700000000_"));
        assert!(full.contains("SAPISID3PHASH 1700000000_"));
    }

    #[test]
    fn incognito_mode_strips_all_auth_headers_and_secrets() {
        let secrets = AuthSecrets {
            cookie_header: Some("SID=abc; SAPISID=xyz123".into()),
            sapisid: Some("xyz123".into()),
            netscape_cookies_txt: Some("# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\txyz123\n".into()),
            ..Default::default()
        };

        let active_headers = build_innertube_auth_headers(&secrets, YOUTUBE_ORIGIN, false);
        assert!(active_headers.contains_key(AUTHORIZATION));
        assert!(active_headers.contains_key(COOKIE));
        assert_eq!(
            active_headers.get("x-origin").and_then(|v| v.to_str().ok()),
            Some(YOUTUBE_ORIGIN)
        );
        assert!(active_headers
            .get(AUTHORIZATION)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("SAPISIDHASH "));

        // Incognito must strip EVERYTHING.
        let incognito_headers = build_innertube_auth_headers(&secrets, YOUTUBE_ORIGIN, true);
        assert!(incognito_headers.is_empty());

        // End-to-end AuthManager incognito guard.
        let mgr = AuthManager::in_memory().unwrap();
        mgr.persist_authenticated_account(
            AccountIdentity {
                display_name: "Test User".into(),
                handle: Some("@testuser".into()),
                email: None,
                avatar_url: None,
                channel_id: Some("UC1234567890123456789012".into()),
                is_premium: true,
            },
            secrets,
            AuthMethod::CookiesFile,
        )
        .unwrap();

        assert!(mgr.active_secrets().is_some());
        assert!(!mgr.auth_headers_for_origin(YOUTUBE_ORIGIN).is_empty());
        assert!(mgr.materialize_temp_cookies_for_ytdlp().is_some());

        mgr.set_incognito(true);
        assert!(mgr.active_secrets().is_none());
        assert!(mgr.auth_headers_for_origin(YOUTUBE_ORIGIN).is_empty());
        assert!(mgr.materialize_temp_cookies_for_ytdlp().is_none());
    }

    #[test]
    fn parses_netscape_cookies_including_httponly_and_filters_domains() {
        let raw = r#"
# Netscape HTTP Cookie File
# Comment line
.example.com	TRUE	/	TRUE	0	IGNORE_ME	nope
.google.com	TRUE	/	TRUE	0	SAPISID	google_sapisid
#HttpOnly_.youtube.com	TRUE	/	TRUE	0	SID	yt_sid_value
.youtube.com	TRUE	/	TRUE	0	SAPISID	yt_sapisid_value
.youtube.com	TRUE	/	TRUE	1000000000	EXPIRED_CK	old_value
.youtube.com	TRUE	/	TRUE	0	__Secure-3PAPISID	secure_3p_val
"#;

        let parsed = parse_netscape_cookies_txt(raw).unwrap();
        assert_eq!(parsed.sapisid.as_deref(), Some("yt_sapisid_value"));
        assert_eq!(parsed.cookie_count, 3);
        assert!(parsed.cookie_header.contains("SID=yt_sid_value"));
        assert!(parsed.cookie_header.contains("SAPISID=yt_sapisid_value"));
        assert!(!parsed.cookie_header.contains("IGNORE_ME"));
        assert!(!parsed.cookie_header.contains("EXPIRED_CK"));
    }

    #[test]
    fn temp_cookie_file_wipes_itself_on_drop() {
        let path = {
            let guard = TempCookieFile::from_contents("secret_cookie_line").unwrap();
            let p = guard.path().to_path_buf();
            assert!(p.is_file());
            p
        };
        assert!(!path.exists());
    }

    #[test]
    fn parses_account_menu_identity_and_premium_flag() {
        let sample = json!({
            "actions": [{
                "openPopupAction": {
                    "popup": {
                        "multiPageMenuRenderer": {
                            "header": {
                                "activeAccountHeaderRenderer": {
                                    "accountName": { "simpleText": "Nguyen Van A" },
                                    "channelHandle": { "simpleText": "@nguyenvana" },
                                    "email": { "simpleText": "a@example.com" },
                                    "accountPhoto": {
                                        "thumbnails": [
                                            { "url": "https://yt3.ggpht.com/s48", "width": 48 },
                                            { "url": "https://yt3.ggpht.com/s176", "width": 176 }
                                        ]
                                    }
                                }
                            },
                            "sections": [{
                                "multiPageMenuSectionRenderer": {
                                    "items": [{
                                        "compactLinkRenderer": {
                                            "title": { "simpleText": "Your Premium benefits" },
                                            "navigationEndpoint": {
                                                "browseEndpoint": { "browseId": "UC1234567890123456789012" }
                                            }
                                        }
                                    }]
                                }
                            }]
                        }
                    }
                }
            }]
        });

        let id = parse_account_menu_json(&sample).unwrap();
        assert_eq!(id.display_name, "Nguyen Van A");
        assert_eq!(id.handle.as_deref(), Some("@nguyenvana"));
        assert_eq!(id.email.as_deref(), Some("a@example.com"));
        assert_eq!(id.avatar_url.as_deref(), Some("https://yt3.ggpht.com/s176"));
        assert_eq!(id.channel_id.as_deref(), Some("UC1234567890123456789012"));
        assert!(id.is_premium);
    }

    #[test]
    fn netscape_stub_has_valid_header_and_wipes_on_drop() {
        let path = {
            let stub = TempCookieFile::allocate_netscape_stub().unwrap();
            let p = stub.path().to_path_buf();
            let text = std::fs::read_to_string(&p).unwrap();
            assert!(text.starts_with("# Netscape HTTP Cookie File"));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600);
            }
            p
        };
        assert!(!path.exists());
    }

    #[test]
    fn parses_ytdlp_python_shebang_and_browser_specs() {
        assert_eq!(
            parse_shebang_python_line("#!/opt/homebrew/Cellar/yt-dlp/2026.8.19_1/libexec/bin/python\n"),
            Some(PathBuf::from("/opt/homebrew/Cellar/yt-dlp/2026.8.19_1/libexec/bin/python"))
        );
        assert_eq!(
            parse_shebang_python_line("#!/usr/bin/env python3"),
            Some(PathBuf::from("python3"))
        );
        assert_eq!(parse_shebang_python_line("#!/bin/sh"), None);
        assert_eq!(parse_shebang_python_line("not a shebang"), None);

        assert_eq!(split_browser_spec("edge"), ("edge", None));
        assert_eq!(
            split_browser_spec("edge:Profile 1"),
            ("edge", Some("Profile 1"))
        );
    }

    #[test]
    fn native_standalone_binary_headers_skip_python_shebang_fast_path() {
        let dir = std::env::temp_dir().join(format!("zeflux-magic-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let cases: &[(&str, &[u8])] = &[
            ("yt-dlp_macho64", &[0xCF, 0xFA, 0xED, 0xFE, 0x0C, 0x00, 0x00, 0x01]),
            ("yt-dlp_fat", &[0xCA, 0xFE, 0xBA, 0xBE, 0x00, 0x00, 0x00, 0x02]),
            ("yt-dlp_elf", &[0x7F, b'E', b'L', b'F', 0x02, 0x01, 0x01, 0x00]),
            ("yt-dlp.exe", &[b'M', b'Z', 0x90, 0x00, 0x03, 0x00, 0x00, 0x00]),
        ];
        for (name, bytes) in cases {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            assert_eq!(
                detect_ytdlp_python_interpreter(&p),
                None,
                "native executable {name} must skip Python #! fast path"
            );
        }

        let script = dir.join("yt-dlp-script");
        std::fs::write(&script, b"#!/usr/bin/env python3\nimport sys\n").unwrap();
        assert_eq!(
            detect_ytdlp_python_interpreter(&script),
            Some(PathBuf::from("python3"))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn formats_friendly_browser_cookie_errors_without_leaking_temp_paths() {
        let missing = format_browser_cookie_error(
            BrowserKind::Firefox,
            "ERROR: could not find firefox cookies database in '/Users/demo/Library/Application Support/Firefox/Profiles'",
        );
        assert!(missing.contains("No Firefox profile found"));
        assert!(!missing.contains("zeflux-ck-"));

        let safari_perm = format_browser_cookie_error(
            BrowserKind::Safari,
            "PermissionError: [Errno 1] Operation not permitted: '~/Library/Containers/com.apple.Safari'",
        );
        assert!(safari_perm.contains("Full Disk Access"));

        let keychain_deny = format_browser_cookie_error(
            BrowserKind::Edge,
            "ERROR: Failed to get Edge Safe Storage password from macOS Keychain (user canceled)",
        );
        assert!(keychain_deny.contains("Keychain"));
        assert!(keychain_deny.contains("Edge"));

        let empty = format_browser_cookie_error(BrowserKind::Chrome, "");
        assert!(empty.contains("No signed-in YouTube session found in Chrome"));

        let win_lock = format_browser_cookie_error(
            BrowserKind::Chrome,
            "ERROR: Could not copy Chrome cookie database. See https://github.com/yt-dlp/yt-dlp/issues/7271 for more info",
        );
        assert!(win_lock.contains("locks its cookie database"));
        assert!(win_lock.contains("Firefox"));
        assert!(win_lock.contains("Paste Cookie / cURL"));

        let win_dpapi = format_browser_cookie_error(
            BrowserKind::Chrome,
            "ERROR: Failed to decrypt with DPAPI (Chrome 127+ App-Bound v20)",
        );
        assert!(win_dpapi.contains("App-Bound Encryption"));
        assert!(win_dpapi.contains("Paste Cookie / cURL"));
    }

    #[test]
    fn parses_cookie_header_bash_curl_windows_cmd_curl_and_netscape_passthrough() {
        // 1. Raw Cookie header (with and without `Cookie:` prefix, preserving `=` in values)
        let raw_hdr = "Cookie: SID=sid_val==; SAPISID=sap_123/abc; __Secure-3PAPISID=p3_xyz";
        let ns1 = parse_cookie_header_or_curl_to_netscape(raw_hdr).unwrap();
        let p1 = parse_netscape_cookies_txt(&ns1).unwrap();
        assert_eq!(p1.sapisid.as_deref(), Some("sap_123/abc"));
        assert!(p1.cookie_header.contains("SID=sid_val=="));
        assert!(p1.cookie_header.contains("__Secure-3PAPISID=p3_xyz"));

        // 2. DevTools `Copy as cURL (bash)` with `-b` and `-H 'cookie: ...'`
        let bash_curl = "curl 'https://www.youtube.com/youtubei/v1/browse' \\\n  -H 'accept: */*' \\\n  -H 'cookie: SID=bash_sid; SAPISID=bash_sap; __Secure-1PAPISID=bash_1p' \\\n  --compressed";
        let ns2 = parse_cookie_header_or_curl_to_netscape(bash_curl).unwrap();
        let p2 = parse_netscape_cookies_txt(&ns2).unwrap();
        assert_eq!(p2.sapisid.as_deref(), Some("bash_sap"));
        assert!(p2.cookie_header.contains("SID=bash_sid"));
        assert!(p2.cookie_header.contains("__Secure-1PAPISID=bash_1p"));

        let bash_b = "curl 'https://www.youtube.com/' -b 'SID=b_sid; __Secure-3PAPISID=b_3p'";
        let ns2b = parse_cookie_header_or_curl_to_netscape(bash_b).unwrap();
        let p2b = parse_netscape_cookies_txt(&ns2b).unwrap();
        assert_eq!(p2b.sapisid.as_deref(), Some("b_3p"));

        // 3. DevTools `Copy as cURL (cmd)` on Windows with caret `^` escaping & `^\r\n` continuations
        let win_cmd_curl = "curl ^\"https://www.youtube.com/youtubei/v1/browse^\" ^\r\n  -H ^\"accept: */*^\" ^\r\n  -H ^\"cookie: SID=win_sid^&v=1; SAPISID=win_sap^%2Fabc; __Secure-3PAPISID=win_3p^\"";
        let ns3 = parse_cookie_header_or_curl_to_netscape(win_cmd_curl).unwrap();
        let p3 = parse_netscape_cookies_txt(&ns3).unwrap();
        assert_eq!(p3.sapisid.as_deref(), Some("win_sap%2Fabc"));
        assert!(p3.cookie_header.contains("SID=win_sid&v=1"));
        assert!(p3.cookie_header.contains("__Secure-3PAPISID=win_3p"));

        // 4. Netscape `cookies.txt` passthrough
        let netscape = "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tns_sap\n.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tns_sid\n";
        let ns4 = parse_cookie_header_or_curl_to_netscape(netscape).unwrap();
        let p4 = parse_netscape_cookies_txt(&ns4).unwrap();
        assert_eq!(p4.sapisid.as_deref(), Some("ns_sap"));

        // 5. Missing YouTube auth cookies must fail cleanly
        assert!(parse_cookie_header_or_curl_to_netscape("Cookie: PREF=tz=UTC; VISITOR_INFO1_LIVE=xyz").is_err());
        assert!(parse_cookie_header_or_curl_to_netscape("curl 'https://www.youtube.com/' -H 'accept: */*'").is_err());
    }

    #[test]
    fn formats_native_cookie_fallback_guidance_with_paste_curl_and_firefox() {
        let safari_msg = format_native_cookie_fallback_error(BrowserKind::Safari, "unsupported");
        assert!(safari_msg.contains("Paste Cookie / cURL"));
        assert!(safari_msg.contains("Firefox"));

        let empty_chrome = format_native_cookie_fallback_error(BrowserKind::Chrome, "");
        assert!(empty_chrome.contains("Paste Cookie / cURL"));
        assert!(empty_chrome.contains("Firefox"));

        let passthrough = format_native_cookie_fallback_error(
            BrowserKind::Edge,
            "Use 1-click Paste Cookie / cURL on Windows.",
        );
        assert!(passthrough.contains("Paste Cookie / cURL"));
    }

    #[test]
    fn origin_cookie_header_isolates_domains_prefers_root_path_and_excludes_unrelated_google() {
        let raw = "\
# Netscape HTTP Cookie File
mail.google.com\tFALSE\t/\tTRUE\t0\tCOMPASS\tgmail_junk
drive.google.com\tFALSE\t/\tTRUE\t0\tOSID\tdrive_junk
.google.com\tTRUE\t/\tTRUE\t0\tSAPISID\tgoogle_sapisid
.google.com\tTRUE\t/\tTRUE\t0\tNID\tgoogle_non_auth
.youtube.com\tTRUE\t/embed\tTRUE\t0\tVISITOR_INFO1_LIVE\tembed_visitor
.youtube.com\tTRUE\t/\tTRUE\t0\tVISITOR_INFO1_LIVE\troot_visitor
.youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tyt_sapisid
.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tyt_sid
music.youtube.com\tFALSE\t/\tTRUE\t0\tPREF\tmusic_pref
www.youtube.com\tFALSE\t/\tTRUE\t0\tPREF\tweb_pref
";
        let web_hdr = build_cookie_header_for_origin(raw, YOUTUBE_ORIGIN).unwrap();
        assert!(web_hdr.contains("SAPISID=yt_sapisid"));
        assert!(web_hdr.contains("VISITOR_INFO1_LIVE=root_visitor"));
        assert!(web_hdr.contains("PREF=web_pref"));
        assert!(!web_hdr.contains("music_pref"));
        assert!(!web_hdr.contains("COMPASS"));
        assert!(!web_hdr.contains("OSID"));
        assert!(!web_hdr.contains("NID"));

        let music_hdr = build_cookie_header_for_origin(raw, YOUTUBE_MUSIC_ORIGIN).unwrap();
        assert!(music_hdr.contains("SAPISID=yt_sapisid"));
        assert!(music_hdr.contains("PREF=music_pref"));
        assert!(!music_hdr.contains("web_pref"));
        assert!(!music_hdr.contains("COMPASS"));
    }

    #[test]
    fn merges_rotated_set_cookies_into_secrets() {
        let mut secrets = AuthSecrets {
            cookie_header: Some("SAPISID=sap1; SIDCC=old_sidcc; __Secure-1PSIDTS=old_ts".into()),
            sapisid: Some("sap1".into()),
            netscape_cookies_txt: Some(
                "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t0\tSIDCC\told_sidcc\n.youtube.com\tTRUE\t/\tTRUE\t0\t__Secure-1PSIDTS\told_ts\n"
                    .into(),
            ),
            ..Default::default()
        };
        let mut resp = HeaderMap::new();
        resp.append(
            SET_COOKIE,
            HeaderValue::from_static("SIDCC=new_sidcc_999; Domain=.youtube.com; Path=/; Secure"),
        );
        resp.append(
            SET_COOKIE,
            HeaderValue::from_static("__Secure-1PSIDTS=new_ts_888; Domain=.youtube.com; Path=/; Secure"),
        );
        resp.append(
            SET_COOKIE,
            HeaderValue::from_static("YSC=deleted; Max-Age=0; Domain=.youtube.com; Path=/"),
        );

        let (changed, auth_rotated) =
            merge_set_cookies_into_secrets(&mut secrets, YOUTUBE_ORIGIN, &resp);
        assert!(changed);
        assert!(auth_rotated);
        assert!(secrets
            .cookie_header
            .as_deref()
            .unwrap()
            .contains("SIDCC=new_sidcc_999"));
        assert!(secrets
            .cookie_header
            .as_deref()
            .unwrap()
            .contains("__Secure-1PSIDTS=new_ts_888"));
        assert!(!secrets.cookie_header.as_deref().unwrap().contains("YSC=deleted"));
        assert!(secrets
            .netscape_cookies_txt
            .as_deref()
            .unwrap()
            .contains("SIDCC\tnew_sidcc_999"));
    }
}
