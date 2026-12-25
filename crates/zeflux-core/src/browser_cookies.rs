use crate::auth::BrowserKind;
use crate::store::{ensure_private_dir, harden_file_permissions};
use crate::updater::Sha256Hasher;
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::time::SystemTime;
use uuid::Uuid;

/// Standard Chromium macOS PBKDF2 salt (`b"saltysalt"`).
pub const CHROMIUM_MACOS_PBKDF2_SALT: &[u8] = b"saltysalt";
/// Standard Chromium macOS PBKDF2 iteration count (`1003`).
pub const CHROMIUM_MACOS_PBKDF2_ITERATIONS: u32 = 1003;
/// Standard Chromium AES-128-CBC IV (16 ASCII spaces).
pub const CHROMIUM_AES_CBC_IV: [u8; 16] = [b' '; 16];

/// Offset in seconds between Chromium WebKit epoch (`1601-01-01T00:00:00Z`) and Unix epoch (`1970-01-01`).
const CHROMIUM_EPOCH_OFFSET_SECS: i64 = 11_644_473_600;
/// Chromium cookie DB schema version that prepends `SHA256(host_key)` (32 bytes) to encrypted values.
const CHROMIUM_HOST_HASH_DB_VERSION: i64 = 24;

/// Core YouTube session cookie names indicating an authenticated Google/YouTube account.
const YOUTUBE_AUTH_COOKIE_NAMES: &[&str] = &[
    "SAPISID",
    "__Secure-3PAPISID",
    "__Secure-1PAPISID",
    "SID",
    "__Secure-3PSID",
    "LOGIN_INFO",
];

// =============================================================================
// Public API
// =============================================================================

/// A browser profile whose YouTube login can be imported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserProfile {
    /// Folder name, unique within the browser: `Default`, `Profile 1`, `x1y2z3a4.default-release`.
    pub id: String,
    /// Name from the browser's own profile menu.
    pub name: String,
    /// Account the browser itself is signed in to.
    pub email: Option<String>,
    /// The profile holds a YouTube login.
    pub signed_in: bool,
}

/// Profiles of `browser`, those signed in to YouTube first and then by last use. Reads no cookie
/// values, so macOS does not ask for Keychain access. Empty when the browser is not installed or
/// keeps its cookies closed to other apps.
pub fn list_browser_profiles(browser: BrowserKind) -> Vec<BrowserProfile> {
    if browser == BrowserKind::Firefox {
        firefox_profiles(&firefox_profile_roots())
    } else {
        chromium_user_data_dir(browser).map_or_else(Vec::new, |dir| chromium_profiles(&dir))
    }
}

/// Extracts YouTube and Google cookies natively in pure Rust (zero Python / `yt-dlp`)
/// and formats them as a standard Netscape `cookies.txt` document.
///
/// Reads the folder `profile` (see [`BrowserProfile::id`]), or without one the most recently used
/// profile that is signed in to YouTube.
///
/// Supported natively:
/// - **Firefox** on **macOS, Windows, and Linux** (copies `cookies.sqlite` + WAL/SHM to a private temp dir).
/// - **Chrome, Edge, Brave** on **macOS** (reads macOS Keychain Safe Storage via `/usr/bin/security`,
///   derives the AES-128 key via pure-Rust PBKDF2-HMAC-SHA1, decrypts `v10` AES-128-CBC entries,
///   and strips Chromium DB v24+ 32-byte `SHA256(host_key)` digests).
///
/// Returns a descriptive, user-actionable error for unsupported OS/browser combinations
/// (such as Safari or Windows Chromium App-Bound Encryption v20) so callers can fall back
/// to optional `yt-dlp` or guide the user to Firefox / Paste Cookie / cURL.
pub fn extract_native_browser_cookies_netscape(
    browser: BrowserKind,
    profile: Option<&str>,
) -> Result<String> {
    match browser {
        BrowserKind::Firefox => {
            let databases = discover_firefox_cookie_dbs(&firefox_profile_roots());
            let databases = limit_to_profile(browser, databases, profile)?;
            read_first_login(browser, &databases, read_firefox_cookies_db)
        }
        BrowserKind::Safari => bail!(
            "Safari cookies are protected by macOS Sandbox/Full Disk Access and cannot be read directly. \
             Sign in via Firefox, Chrome/Edge/Brave, or use Paste Cookie / cURL."
        ),
        BrowserKind::Chrome | BrowserKind::Edge | BrowserKind::Brave => {
            extract_chromium_browser_cookies(browser, profile)
        }
    }
}

/// Converts a Chromium WebKit microsecond timestamp (`expires_utc`) to Unix epoch seconds.
/// Returns `0` for session cookies (`<= 0`) or timestamps preceding Unix epoch.
pub fn chromium_expires_to_unix_secs(expires_utc: i64) -> i64 {
    if expires_utc <= 0 {
        return 0;
    }
    (expires_utc / 1_000_000)
        .saturating_sub(CHROMIUM_EPOCH_OFFSET_SECS)
        .max(0)
}

/// Strips the leading 32-byte `SHA256(host_key)` prefix introduced in Chromium cookie DB v24+.
/// Leaves `decrypted` untouched when `db_version < 24` or when the leading 32 bytes do not
/// match `SHA256(host_key)` (e.g., legacy unmigrated rows).
pub fn strip_chromium_v24_host_hash<'a>(
    decrypted: &'a [u8],
    host_key: &str,
    db_version: i64,
) -> &'a [u8] {
    if db_version < CHROMIUM_HOST_HASH_DB_VERSION || decrypted.len() < 32 {
        return decrypted;
    }

    let mut hasher = Sha256Hasher::new();
    hasher.update(host_key.as_bytes());
    let expected = hasher.finalize();

    if decrypted.get(..32) == Some(expected.as_slice()) {
        decrypted.get(32..).unwrap_or(&[])
    } else {
        decrypted
    }
}

/// Reads YouTube and Google cookies from a Firefox `cookies.sqlite` database into Netscape format.
/// Always copies the database (and any `-wal`/`-shm` sidecars) to an isolated private temp dir
/// (`0o700` on Unix) so a running Firefox instance is never locked or mutated.
pub fn read_firefox_cookies_db(db_path: &Path) -> Result<String> {
    let snapshot = SqliteSnapshot::create(db_path)?;
    let conn = snapshot.open_query_only()?;

    let mut stmt = conn.prepare(
        "SELECT host, isSecure, path, expiry, name, value
         FROM moz_cookies
         WHERE host LIKE '%youtube.com'
            OR host LIKE '%google.com'",
    )?;

    let mut records = Vec::new();
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
        ))
    })?;

    for row in rows {
        let (host, is_secure, path, expiry, name, value) = row?;
        if !is_youtube_or_google_host(&host) {
            continue;
        }
        records.push(CookieRecord {
            host,
            path,
            is_secure: is_secure != 0,
            expiry_unix_secs: normalize_firefox_expiry(expiry),
            name,
            value,
        });
    }

    format_netscape_cookies(&records)
}

/// Reads and decrypts YouTube and Google cookies from a Chromium `Cookies` SQLite database
/// using the provided 16-byte AES-128 key (`IV = [b' '; 16]`).
/// Automatically detects Chromium DB v24+ via `meta(key = 'version')` and strips the
/// 32-byte `SHA256(host_key)` prefix before UTF-8 decoding.
/// Always copies the database (and any `-wal`/`-shm` sidecars) to an isolated private temp dir.
pub fn read_chromium_cookies_db_with_key(db_path: &Path, aes_key: &[u8; 16]) -> Result<String> {
    let snapshot = SqliteSnapshot::create(db_path)?;
    let conn = snapshot.open_query_only()?;

    let db_version: i64 = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |row| {
            row.get::<_, rusqlite::types::Value>(0)
        })
        .optional()
        .ok()
        .flatten()
        .and_then(|val| match val {
            rusqlite::types::Value::Integer(n) => Some(n),
            rusqlite::types::Value::Text(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        })
        .unwrap_or(0);

    // Detect modern Chromium v24+ CHIPS (`top_frame_site_key`) and recency columns so we
    // exclude third-party partitioned embed iframe cookies and prefer freshly rotated rows.
    let mut table_cols: HashSet<String> = HashSet::new();
    if let Ok(mut col_stmt) = conn.prepare("PRAGMA table_info(cookies)") {
        if let Ok(col_rows) = col_stmt.query_map([], |row| row.get::<_, String>(1)) {
            for col in col_rows.flatten() {
                table_cols.insert(col.to_ascii_lowercase());
            }
        }
    }
    let has_partition_col = table_cols.contains("top_frame_site_key");
    let order_col = if table_cols.contains("last_update_utc") {
        " ORDER BY last_update_utc DESC"
    } else if table_cols.contains("last_access_utc") {
        " ORDER BY last_access_utc DESC"
    } else {
        ""
    };
    let partition_clause = if has_partition_col {
        " AND (top_frame_site_key = '' OR top_frame_site_key IS NULL)"
    } else {
        ""
    };
    let sql = format!(
        "SELECT host_key, is_secure, path, expires_utc, name, value, encrypted_value
         FROM cookies
         WHERE (host_key LIKE '%youtube.com' OR host_key LIKE '%google.com'){partition_clause}{order_col}"
    );
    let mut stmt = conn.prepare(&sql)?;

    let mut records = Vec::new();
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, Vec<u8>>(6)?,
        ))
    })?;

    for row in rows {
        let (host_key, is_secure, path, expires_utc, name, plain_value, encrypted_value) = row?;
        if !is_youtube_or_google_host(&host_key) {
            continue;
        }

        let resolved_value = if !plain_value.is_empty() {
            plain_value
        } else if let Some(ciphertext) = encrypted_value
            .strip_prefix(b"v10")
            .or_else(|| encrypted_value.strip_prefix(b"v11"))
        {
            let Ok(decrypted) =
                aes128_cbc_decrypt_pkcs7(aes_key, &CHROMIUM_AES_CBC_IV, ciphertext)
            else {
                continue;
            };
            let stripped = strip_chromium_v24_host_hash(&decrypted, &host_key, db_version);
            match std::str::from_utf8(stripped) {
                Ok(text) => text.to_string(),
                Err(_) => continue,
            }
        } else {
            continue;
        };

        if resolved_value.is_empty() {
            continue;
        }

        records.push(CookieRecord {
            host: host_key,
            path,
            is_secure: is_secure != 0,
            expiry_unix_secs: chromium_expires_to_unix_secs(expires_utc),
            name,
            value: resolved_value,
        });
    }

    format_netscape_cookies(&records)
}

// =============================================================================
// Pure-Rust Cryptography: SHA-1, HMAC-SHA1, PBKDF2-HMAC-SHA1, AES-128-CBC
// =============================================================================

/// Derives a 16-byte key using pure-Rust PBKDF2-HMAC-SHA1 (RFC 2898 / RFC 6070).
/// For macOS Chromium cookies, pass `salt = b"saltysalt"` and `iterations = 1003`.
pub fn pbkdf2_hmac_sha1_16(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 16] {
    let mut out = [0u8; 16];
    pbkdf2_hmac_sha1(password, salt, iterations, &mut out);
    out
}

fn pbkdf2_hmac_sha1(password: &[u8], salt: &[u8], iterations: u32, out: &mut [u8]) {
    if out.is_empty() || iterations == 0 {
        return;
    }

    // Precompute HMAC-SHA1 inner/outer padded key states once so every PBKDF2 iteration
    // executes strictly on the stack with zero heap allocations and 2× fewer SHA-1 blocks.
    let hmac = HmacSha1Key::new(password);

    let mut block_index: u32 = 1;
    let mut offset = 0usize;

    while offset < out.len() {
        let mut u = hmac.mac_two_parts(salt, &block_index.to_be_bytes());
        let mut t = u;

        for _ in 1..iterations {
            u = hmac.mac(&u);
            for (dst, src) in t.iter_mut().zip(u) {
                *dst ^= src;
            }
        }

        let take = out.len().saturating_sub(offset).min(t.len());
        if let (Some(dst), Some(src)) = (out.get_mut(offset..offset + take), t.get(..take)) {
            dst.copy_from_slice(src);
        }

        offset += take;
        block_index = block_index.wrapping_add(1);
    }
}

struct HmacSha1Key {
    inner_base: Sha1State,
    outer_base: Sha1State,
}

impl HmacSha1Key {
    fn new(key: &[u8]) -> Self {
        let mut key_block = [0u8; 64];
        if key.len() > 64 {
            let mut hasher = Sha1State::new();
            hasher.update(key);
            let digest = hasher.finalize();
            key_block[..20].copy_from_slice(&digest);
        } else if let Some(dst) = key_block.get_mut(..key.len()) {
            dst.copy_from_slice(key);
        }

        let mut ipad = [0x36u8; 64];
        let mut opad = [0x5cu8; 64];
        for ((ip, op), k) in ipad.iter_mut().zip(opad.iter_mut()).zip(key_block) {
            *ip ^= k;
            *op ^= k;
        }

        let mut inner_base = Sha1State::new();
        inner_base.update(&ipad);
        let mut outer_base = Sha1State::new();
        outer_base.update(&opad);

        Self {
            inner_base,
            outer_base,
        }
    }

    fn mac(&self, data: &[u8]) -> [u8; 20] {
        let mut inner = self.inner_base;
        inner.update(data);
        let inner_digest = inner.finalize();

        let mut outer = self.outer_base;
        outer.update(&inner_digest);
        outer.finalize()
    }

    fn mac_two_parts(&self, part_a: &[u8], part_b: &[u8]) -> [u8; 20] {
        let mut inner = self.inner_base;
        inner.update(part_a);
        inner.update(part_b);
        let inner_digest = inner.finalize();

        let mut outer = self.outer_base;
        outer.update(&inner_digest);
        outer.finalize()
    }
}

#[derive(Clone, Copy)]
struct Sha1State {
    state: [u32; 5],
    buffer: [u8; 64],
    buffer_len: usize,
    total_bytes: u64,
}

impl Sha1State {
    fn new() -> Self {
        Self {
            state: [
                0x6745_2301,
                0xEFCD_AB89,
                0x98BA_DCFE,
                0x1032_5476,
                0xC3D2_E1F0,
            ],
            buffer: [0u8; 64],
            buffer_len: 0,
            total_bytes: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.saturating_add(data.len() as u64);

        if self.buffer_len > 0 {
            let space = 64usize.saturating_sub(self.buffer_len);
            let take = data.len().min(space);
            if let (Some(dst), Some(src)) = (
                self.buffer.get_mut(self.buffer_len..self.buffer_len + take),
                data.get(..take),
            ) {
                dst.copy_from_slice(src);
            }
            self.buffer_len += take;
            data = data.get(take..).unwrap_or(&[]);

            if self.buffer_len == 64 {
                let block = self.buffer;
                Self::compress(&mut self.state, &block);
                self.buffer_len = 0;
            }
        }

        let (blocks, remainder) = data.as_chunks::<64>();
        for block in blocks {
            Self::compress(&mut self.state, block);
        }

        if !remainder.is_empty() {
            if let Some(dst) = self.buffer.get_mut(..remainder.len()) {
                dst.copy_from_slice(remainder);
            }
            self.buffer_len = remainder.len();
        }
    }

    fn finalize(mut self) -> [u8; 20] {
        let bit_len = self.total_bytes.wrapping_mul(8);
        let mut block = [0u8; 64];
        let filled = self.buffer_len.min(64);
        if let (Some(dst), Some(src)) = (block.get_mut(..filled), self.buffer.get(..filled)) {
            dst.copy_from_slice(src);
        }

        if let Some(slot) = block.get_mut(filled) {
            *slot = 0x80;
        }

        if filled >= 56 {
            Self::compress(&mut self.state, &block);
            block = [0u8; 64];
        }

        if let Some(len_slot) = block.get_mut(56..64) {
            len_slot.copy_from_slice(&bit_len.to_be_bytes());
        }
        Self::compress(&mut self.state, &block);

        let mut out = [0u8; 20];
        for (dst, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            *dst = word.to_be_bytes();
        }
        out
    }

    fn compress(state: &mut [u32; 5], chunk: &[u8; 64]) {
        let mut w = [0u32; 80];
        for (dst, word) in w.iter_mut().zip(chunk.as_chunks::<4>().0) {
            *dst = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            let w3 = w.get(i - 3).copied().unwrap_or(0);
            let w8 = w.get(i - 8).copied().unwrap_or(0);
            let w14 = w.get(i - 14).copied().unwrap_or(0);
            let w16 = w.get(i - 16).copied().unwrap_or(0);
            if let Some(slot) = w.get_mut(i) {
                *slot = (w3 ^ w8 ^ w14 ^ w16).rotate_left(1);
            }
        }

        let [mut a, mut b, mut c, mut d, mut e] = *state;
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

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
    }
}

/// Decrypts an AES-128-CBC ciphertext with strict PKCS#7 unpadding (FIPS-197, pure Rust).
pub fn aes128_cbc_decrypt_pkcs7(
    key: &[u8; 16],
    iv: &[u8; 16],
    ciphertext: &[u8],
) -> Result<Vec<u8>> {
    if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(16) {
        bail!(
            "invalid AES-128-CBC ciphertext length: {} bytes",
            ciphertext.len()
        );
    }

    let round_keys = expand_aes128_key(key);
    let mut plaintext = Vec::with_capacity(ciphertext.len());
    let mut prev_block = *iv;

    for block in ciphertext.as_chunks::<16>().0 {
        let mut decrypted = aes128_decrypt_block(&round_keys, block);
        for (dst, prev) in decrypted.iter_mut().zip(prev_block) {
            *dst ^= prev;
        }
        plaintext.extend_from_slice(&decrypted);
        prev_block = *block;
    }

    let pad_byte = *plaintext
        .last()
        .context("AES-128-CBC plaintext unexpectedly empty")?;
    let pad_len = usize::from(pad_byte);
    if !(1..=16).contains(&pad_len) || pad_len > plaintext.len() {
        bail!("invalid PKCS#7 padding length: {pad_len}");
    }

    let pad_start = plaintext.len() - pad_len;
    let valid_padding = plaintext
        .get(pad_start..)
        .is_some_and(|slice| slice.iter().all(|&b| b == pad_byte));
    if !valid_padding {
        bail!("invalid PKCS#7 padding bytes");
    }

    plaintext.truncate(pad_start);
    Ok(plaintext)
}

#[rustfmt::skip]
const AES_SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

#[rustfmt::skip]
const AES_INV_SBOX: [u8; 256] = [
    0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb,
    0x7c, 0xe3, 0x39, 0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb,
    0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2, 0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e,
    0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76, 0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25,
    0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc, 0x5d, 0x65, 0xb6, 0x92,
    0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d, 0x84,
    0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06,
    0xd0, 0x2c, 0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b,
    0x3a, 0x91, 0x11, 0x41, 0x4f, 0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73,
    0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85, 0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e,
    0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62, 0x0e, 0xaa, 0x18, 0xbe, 0x1b,
    0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd, 0x5a, 0xf4,
    0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f,
    0x60, 0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef,
    0xa0, 0xe0, 0x3b, 0x4d, 0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61,
    0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6, 0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
];

const AES_RCON: [u8; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];

fn expand_aes128_key(key: &[u8; 16]) -> [[u8; 16]; 11] {
    let mut words = [[0u8; 4]; 44];
    for (dst, src) in words.iter_mut().zip(key.as_chunks::<4>().0) {
        *dst = *src;
    }

    for i in 4..44 {
        let mut temp = words[i - 1];
        if i.is_multiple_of(4) {
            temp.rotate_left(1);
            for b in &mut temp {
                *b = AES_SBOX[usize::from(*b)];
            }
            temp[0] ^= AES_RCON[(i / 4) - 1];
        }
        let prev = words[i - 4];
        words[i] = [
            prev[0] ^ temp[0],
            prev[1] ^ temp[1],
            prev[2] ^ temp[2],
            prev[3] ^ temp[3],
        ];
    }

    let mut round_keys = [[0u8; 16]; 11];
    for (round, rk) in round_keys.iter_mut().enumerate() {
        for col in 0..4 {
            let word = words[round * 4 + col];
            rk[col * 4..col * 4 + 4].copy_from_slice(&word);
        }
    }
    round_keys
}

fn aes128_decrypt_block(round_keys: &[[u8; 16]; 11], block: &[u8; 16]) -> [u8; 16] {
    let mut state = *block;
    add_round_key(&mut state, &round_keys[10]);

    for round in (1..=9).rev() {
        inv_shift_rows(&mut state);
        inv_sub_bytes(&mut state);
        add_round_key(&mut state, &round_keys[round]);
        inv_mix_columns(&mut state);
    }

    inv_shift_rows(&mut state);
    inv_sub_bytes(&mut state);
    add_round_key(&mut state, &round_keys[0]);
    state
}

fn add_round_key(state: &mut [u8; 16], round_key: &[u8; 16]) {
    for (s, k) in state.iter_mut().zip(*round_key) {
        *s ^= k;
    }
}

fn inv_sub_bytes(state: &mut [u8; 16]) {
    for byte in state.iter_mut() {
        *byte = AES_INV_SBOX[usize::from(*byte)];
    }
}

fn inv_shift_rows(state: &mut [u8; 16]) {
    // Row 1: shift right by 1
    let t = state[13];
    state[13] = state[9];
    state[9] = state[5];
    state[5] = state[1];
    state[1] = t;

    // Row 2: shift right by 2
    state.swap(2, 10);
    state.swap(6, 14);

    // Row 3: shift right by 3 (= shift left by 1)
    let t = state[3];
    state[3] = state[7];
    state[7] = state[11];
    state[11] = state[15];
    state[15] = t;
}

fn inv_mix_columns(state: &mut [u8; 16]) {
    for col in 0..4 {
        let idx = col * 4;
        let s0 = state[idx];
        let s1 = state[idx + 1];
        let s2 = state[idx + 2];
        let s3 = state[idx + 3];

        state[idx] = gf_mul(s0, 0x0e) ^ gf_mul(s1, 0x0b) ^ gf_mul(s2, 0x0d) ^ gf_mul(s3, 0x09);
        state[idx + 1] =
            gf_mul(s0, 0x09) ^ gf_mul(s1, 0x0e) ^ gf_mul(s2, 0x0b) ^ gf_mul(s3, 0x0d);
        state[idx + 2] =
            gf_mul(s0, 0x0d) ^ gf_mul(s1, 0x09) ^ gf_mul(s2, 0x0e) ^ gf_mul(s3, 0x0b);
        state[idx + 3] =
            gf_mul(s0, 0x0b) ^ gf_mul(s1, 0x0d) ^ gf_mul(s2, 0x09) ^ gf_mul(s3, 0x0e);
    }
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut result = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            result ^= a;
        }
        let hi_bit = a & 0x80;
        a <<= 1;
        if hi_bit != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    result
}

// =============================================================================
// Browser Profile Discovery & Platform Integration
// =============================================================================

/// Cookie database of one profile folder.
struct ProfileDb {
    profile: String,
    path: PathBuf,
}

/// Folder with `Local State` and one folder per profile. `None` for browsers that are not Chromium,
/// and on Windows, where App-Bound Encryption ties the cookies to the browser itself.
fn chromium_user_data_dir(browser: BrowserKind) -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        return None;
    }
    let mac = cfg!(target_os = "macos");
    let folder = match browser {
        BrowserKind::Chrome if mac => "Google/Chrome",
        BrowserKind::Chrome => "google-chrome",
        BrowserKind::Edge if mac => "Microsoft Edge",
        BrowserKind::Edge => "microsoft-edge",
        BrowserKind::Brave => "BraveSoftware/Brave-Browser",
        BrowserKind::Safari | BrowserKind::Firefox => return None,
    };
    // `~/Library/Application Support` on macOS, `~/.config` on Linux.
    Some(dirs::config_dir()?.join(folder))
}

fn chromium_profiles(user_data_dir: &Path) -> Vec<BrowserProfile> {
    let state: serde_json::Value = std::fs::read(user_data_dir.join("Local State"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    describe_profiles(discover_chromium_cookie_dbs(user_data_dir), |db| {
        let info = &state["profile"]["info_cache"][db.profile.as_str()];
        let text = |key: &str| {
            let value = info[key].as_str().unwrap_or_default().trim();
            (!value.is_empty()).then(|| value.to_string())
        };
        // The browser shows the account's name until the profile gets one of its own.
        let name = if info["is_using_default_name"] == true {
            text("gaia_name").or_else(|| text("name"))
        } else {
            text("name")
        };
        BrowserProfile {
            name: name.unwrap_or_else(|| db.profile.clone()),
            email: text("user_name"),
            signed_in: holds_youtube_login(&db.path, "cookies", "host_key").unwrap_or(false),
            id: db.profile,
        }
    })
}

fn firefox_profiles(roots: &[PathBuf]) -> Vec<BrowserProfile> {
    let mut names = HashMap::new();
    for root in roots {
        // `profiles.ini` lies beside the `Profiles` folder, or among the profiles on Linux.
        for ini in [root.with_file_name("profiles.ini"), root.join("profiles.ini")] {
            let mut name = None;
            for line in std::fs::read_to_string(ini).unwrap_or_default().lines() {
                match line.trim().split_once('=') {
                    Some(("Name", value)) => name = Some(value.to_string()),
                    Some(("Path", value)) => {
                        if let (Some(name), Some(folder)) = (name.take(), value.rsplit(['/', '\\']).next()) {
                            names.insert(folder.to_string(), name);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    describe_profiles(discover_firefox_cookie_dbs(roots), |db| BrowserProfile {
        name: names.remove(&db.profile).unwrap_or_else(|| {
            // Folders are called `<random>.<name>`.
            let (_, name) = db.profile.split_once('.').unwrap_or(("", &db.profile));
            name.to_string()
        }),
        email: None,
        signed_in: holds_youtube_login(&db.path, "moz_cookies", "host").unwrap_or(false),
        id: db.profile,
    })
}

fn describe_profiles(
    databases: Vec<ProfileDb>,
    mut describe: impl FnMut(ProfileDb) -> BrowserProfile,
) -> Vec<BrowserProfile> {
    let mut seen = HashSet::new();
    let mut profiles: Vec<BrowserProfile> = databases
        .into_iter()
        .filter(|db| seen.insert(db.profile.clone()))
        .map(&mut describe)
        .collect();
    profiles.sort_by_key(|profile| !profile.signed_in);
    profiles
}

/// Whether a cookie database holds a YouTube login. Cookie names are never encrypted.
fn holds_youtube_login(db_path: &Path, table: &str, host_column: &str) -> Result<bool> {
    let snapshot = SqliteSnapshot::create(db_path)?;
    let conn = snapshot.open_query_only()?;
    let sql = format!("SELECT name FROM {table} WHERE {host_column} LIKE '%youtube.com'");
    let mut stmt = conn.prepare(&sql)?;
    let mut names = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let signed_in = names.any(|name| {
        name.is_ok_and(|name| YOUTUBE_AUTH_COOKIE_NAMES.contains(&name.as_str()))
    });
    Ok(signed_in)
}

/// Databases of the folder `profile`, or all of them without one. Fails when none is left.
fn limit_to_profile(
    browser: BrowserKind,
    mut databases: Vec<ProfileDb>,
    profile: Option<&str>,
) -> Result<Vec<ProfileDb>> {
    databases.retain(|db| profile.is_none_or(|id| db.profile == id));
    let label = browser.label();
    if !databases.is_empty() {
        Ok(databases)
    } else if profile.is_some() {
        bail!(
            "This {label} profile is no longer there. \
             Sign in again with another profile, or use Paste Cookie / cURL."
        )
    } else {
        bail!(
            "No {label} profile found. \
             Open {label}, sign in to YouTube, or use Firefox / Paste Cookie / cURL."
        )
    }
}

/// Cookies of the first database with a YouTube login, or else of the first readable one.
fn read_first_login(
    browser: BrowserKind,
    databases: &[ProfileDb],
    read: impl Fn(&Path) -> Result<String>,
) -> Result<String> {
    let mut best = Err(anyhow!("no cookie database"));
    for db in databases {
        match read(&db.path) {
            Ok(netscape) if has_youtube_auth_cookie(&netscape) => return Ok(netscape),
            other if best.is_err() => best = other,
            _ => {}
        }
    }
    best.with_context(|| format!("failed to read {} cookies", browser.label()))
}

#[cfg(target_os = "macos")]
fn extract_chromium_browser_cookies(browser: BrowserKind, profile: Option<&str>) -> Result<String> {
    let databases = chromium_user_data_dir(browser)
        .map_or_else(Vec::new, |dir| discover_chromium_cookie_dbs(&dir));
    let databases = limit_to_profile(browser, databases, profile)?;
    let password = read_macos_keychain_password(match browser {
        BrowserKind::Edge => "Microsoft Edge Safe Storage",
        BrowserKind::Brave => "Brave Safe Storage",
        _ => "Chrome Safe Storage",
    })?;
    let aes_key = pbkdf2_hmac_sha1_16(
        password.as_bytes(),
        CHROMIUM_MACOS_PBKDF2_SALT,
        CHROMIUM_MACOS_PBKDF2_ITERATIONS,
    );
    read_first_login(browser, &databases, |path| {
        read_chromium_cookies_db_with_key(path, &aes_key)
    })
}

#[cfg(target_os = "windows")]
fn extract_chromium_browser_cookies(browser: BrowserKind, _profile: Option<&str>) -> Result<String> {
    bail!(
        "{} on Windows uses App-Bound Encryption (v20), which blocks direct native cookie reads. \
         Sign in via Firefox (supported natively on Windows) or use 1-click Paste Cookie / cURL.",
        browser.label()
    )
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn extract_chromium_browser_cookies(browser: BrowserKind, _profile: Option<&str>) -> Result<String> {
    bail!(
        "Direct native {} cookie decryption is not supported on Linux desktop keyrings. \
         Sign in via Firefox (supported natively on Linux), install optional yt-dlp in Settings, \
         or use 1-click Paste Cookie / cURL.",
        browser.label()
    )
}

#[cfg(target_os = "macos")]
fn read_macos_keychain_password(service: &str) -> Result<String> {
    let output = Command::new("/usr/bin/security")
        .args(["find-generic-password", "-w", "-s", service])
        .output()
        .with_context(|| {
            format!("failed to execute /usr/bin/security to read Keychain entry '{service}'")
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        if detail.is_empty() {
            bail!(
                "macOS Keychain did not grant access to '{service}'. \
                 Approve the Keychain prompt, or use Firefox / Paste Cookie / cURL."
            );
        }
        bail!(
            "macOS Keychain could not read '{service}' ({detail}). \
             Approve the Keychain prompt, or use Firefox / Paste Cookie / cURL."
        );
    }

    let password = String::from_utf8(output.stdout)
        .context("macOS Keychain returned non-UTF-8 Safe Storage password")?
        .trim_end_matches(['\r', '\n'])
        .to_string();
    if password.is_empty() {
        bail!("macOS Keychain returned an empty Safe Storage password for '{service}'");
    }
    Ok(password)
}

fn firefox_profile_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();

    #[cfg(target_os = "macos")]
    {
        if let Some(data_dir) = dirs::data_dir() {
            roots.push(data_dir.join("Firefox").join("Profiles"));
            roots.push(data_dir.join("Firefox"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(config_dir) = dirs::config_dir() {
            roots.push(config_dir.join("Mozilla").join("Firefox").join("Profiles"));
        }
        if let Some(data_dir) = dirs::data_dir() {
            let candidate = data_dir.join("Mozilla").join("Firefox").join("Profiles");
            if !roots.contains(&candidate) {
                roots.push(candidate);
            }
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join(".mozilla").join("firefox"));
            roots.push(
                home.join("snap")
                    .join("firefox")
                    .join("common")
                    .join(".mozilla")
                    .join("firefox"),
            );
            roots.push(
                home.join(".var")
                    .join("app")
                    .join("org.mozilla.firefox")
                    .join(".mozilla")
                    .join("firefox"),
            );
        }
    }

    roots
}

fn discover_firefox_cookie_dbs(roots: &[PathBuf]) -> Vec<ProfileDb> {
    let mut found = Vec::new();

    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let candidate = path.join("cookies.sqlite");
            if candidate.is_file() {
                found.push(ProfileDb {
                    profile: entry.file_name().to_string_lossy().into_owned(),
                    path: candidate,
                });
            }
        }
    }

    sort_by_recent_mtime(&mut found);
    found
}

fn discover_chromium_cookie_dbs(user_data_dir: &Path) -> Vec<ProfileDb> {
    let mut found = Vec::new();

    let Ok(entries) = std::fs::read_dir(user_data_dir) else {
        return found;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let is_profile = name == "Default" || name.starts_with("Profile ");
        if !is_profile {
            continue;
        }

        for candidate in [path.join("Cookies"), path.join("Network").join("Cookies")] {
            if candidate.is_file() {
                found.push(ProfileDb {
                    profile: name.to_string(),
                    path: candidate,
                });
            }
        }
    }

    sort_by_recent_mtime(&mut found);
    found
}

fn sort_by_recent_mtime(databases: &mut [ProfileDb]) {
    databases.sort_by_cached_key(|db| std::cmp::Reverse(effective_sqlite_mtime(&db.path)));
}

fn effective_sqlite_mtime(db_path: &Path) -> SystemTime {
    let mut newest = std::fs::metadata(db_path)
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let mut wal = db_path.as_os_str().to_os_string();
    wal.push("-wal");
    if let Ok(wal_mtime) = std::fs::metadata(PathBuf::from(wal)).and_then(|m| m.modified()) {
        if wal_mtime > newest {
            newest = wal_mtime;
        }
    }
    newest
}

// =============================================================================
// Private Snapshot & Netscape Formatting Helpers
// =============================================================================

struct SqliteSnapshot {
    temp_dir: PathBuf,
    db_copy: PathBuf,
}

impl SqliteSnapshot {
    fn create(source_db: &Path) -> Result<Self> {
        if !source_db.is_file() {
            bail!(
                "cookie database does not exist at {}",
                source_db.display()
            );
        }

        let temp_dir = std::env::temp_dir().join(format!("zeflux_cookies_{}", Uuid::new_v4()));
        ensure_private_dir(&temp_dir)?;

        let file_name = source_db
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("cookies.sqlite");
        let db_copy = temp_dir.join(file_name);

        if let Err(err) = std::fs::copy(source_db, &db_copy) {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Err(err).with_context(|| {
                format!(
                    "failed to copy browser cookie database from {}",
                    source_db.display()
                )
            });
        }
        harden_file_permissions(&db_copy);

        // Copy WAL/SHM sidecars if present so recent in-memory browser logins are visible.
        for suffix in ["-wal", "-shm"] {
            let mut src_sidecar = source_db.as_os_str().to_os_string();
            src_sidecar.push(suffix);
            let src_path = PathBuf::from(src_sidecar);
            if src_path.is_file() {
                let mut dst_sidecar = db_copy.as_os_str().to_os_string();
                dst_sidecar.push(suffix);
                let dst_path = PathBuf::from(dst_sidecar);
                if std::fs::copy(&src_path, &dst_path).is_ok() {
                    harden_file_permissions(&dst_path);
                }
            }
        }

        Ok(Self { temp_dir, db_copy })
    }

    fn open_query_only(&self) -> Result<Connection> {
        // Open our isolated temp snapshot read-write first so SQLite can recover/read a copied
        // WAL journal cleanly without ever touching the browser's live files, then lock query_only.
        let conn = Connection::open_with_flags(
            &self.db_copy,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .or_else(|_| {
            Connection::open_with_flags(
                &self.db_copy,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
        })
        .with_context(|| {
            format!(
                "failed to open copied cookie database at {}",
                self.db_copy.display()
            )
        })?;
        let _ = conn.execute_batch("PRAGMA query_only = ON;");
        Ok(conn)
    }
}

impl Drop for SqliteSnapshot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp_dir);
    }
}

struct CookieRecord {
    host: String,
    path: String,
    is_secure: bool,
    expiry_unix_secs: i64,
    name: String,
    value: String,
}

fn normalize_firefox_expiry(raw: i64) -> i64 {
    if raw <= 0 {
        0
    } else if raw > 10_000_000_000 {
        // Guard against millisecond timestamps in newer/forked Firefox builds.
        raw / 1_000
    } else {
        raw
    }
}

fn is_youtube_or_google_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    let bare = lower.trim_start_matches('.');
    bare == "youtube.com"
        || bare.ends_with(".youtube.com")
        || bare == "google.com"
        || bare == "accounts.google.com"
        || bare == "www.google.com"
}

fn contains_netscape_forbidden_chars(s: &str) -> bool {
    s.bytes()
        .any(|b| matches!(b, b'\t' | b'\r' | b'\n' | 0))
}

fn format_netscape_cookies(records: &[CookieRecord]) -> Result<String> {
    let mut lines = Vec::with_capacity(records.len() + 1);
    lines.push("# Netscape HTTP Cookie File".to_string());

    for rec in records {
        let host = rec.host.trim();
        let name = rec.name.trim();
        let value = rec.value.trim();
        if host.is_empty()
            || name.is_empty()
            || value.is_empty()
            || contains_netscape_forbidden_chars(host)
            || contains_netscape_forbidden_chars(name)
            || contains_netscape_forbidden_chars(value)
        {
            continue;
        }
        let path = if rec.path.trim().is_empty() || contains_netscape_forbidden_chars(&rec.path) {
            "/"
        } else {
            rec.path.trim()
        };
        let include_subdomains = if host.starts_with('.') { "TRUE" } else { "FALSE" };
        let secure = if rec.is_secure { "TRUE" } else { "FALSE" };
        let expiry = rec.expiry_unix_secs.max(0);
        lines.push(format!(
            "{host}\t{include_subdomains}\t{path}\t{secure}\t{expiry}\t{name}\t{value}"
        ));
    }

    if lines.len() <= 1 {
        bail!("no valid YouTube or Google cookies found in browser database");
    }

    Ok(lines.join("\n") + "\n")
}

fn has_youtube_auth_cookie(netscape_txt: &str) -> bool {
    for line in netscape_txt.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(name) = trimmed.split('\t').nth(5) {
            if YOUTUBE_AUTH_COOKIE_NAMES.contains(&name) {
                return true;
            }
        }
    }
    false
}

// =============================================================================
// Unit Tests
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8]) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(bytes.len() * 2);
        for &b in bytes {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
        out
    }

    fn from_hex(hex: &str) -> Vec<u8> {
        let bytes = hex.as_bytes();
        assert!(bytes.len().is_multiple_of(2));
        let mut out = Vec::with_capacity(bytes.len() / 2);
        for pair in bytes.as_chunks::<2>().0 {
            let hi = (pair[0] as char).to_digit(16).unwrap() as u8;
            let lo = (pair[1] as char).to_digit(16).unwrap() as u8;
            out.push((hi << 4) | lo);
        }
        out
    }

    /// Test-only AES-128-CBC PKCS#7 encrypter used to build realistic encrypted Chromium DB fixtures.
    fn aes128_cbc_encrypt_pkcs7_for_test(
        key: &[u8; 16],
        iv: &[u8; 16],
        plaintext: &[u8],
    ) -> Vec<u8> {
        let round_keys = expand_aes128_key(key);
        let pad_len = 16 - (plaintext.len() % 16);
        let mut padded = Vec::with_capacity(plaintext.len() + pad_len);
        padded.extend_from_slice(plaintext);
        padded.extend(std::iter::repeat_n(pad_len as u8, pad_len));

        let mut out = Vec::with_capacity(padded.len());
        let mut prev = *iv;
        for block in padded.as_chunks::<16>().0 {
            let mut xored = *block;
            for (dst, p) in xored.iter_mut().zip(prev) {
                *dst ^= p;
            }
            let encrypted = aes128_encrypt_block_for_test(&round_keys, &xored);
            out.extend_from_slice(&encrypted);
            prev = encrypted;
        }
        out
    }

    fn aes128_encrypt_block_for_test(round_keys: &[[u8; 16]; 11], block: &[u8; 16]) -> [u8; 16] {
        let mut state = *block;
        add_round_key(&mut state, &round_keys[0]);

        for rk in &round_keys[1..10] {
            for b in &mut state {
                *b = AES_SBOX[usize::from(*b)];
            }
            // ShiftRows
            let t = state[1];
            state[1] = state[5];
            state[5] = state[9];
            state[9] = state[13];
            state[13] = t;
            state.swap(2, 10);
            state.swap(6, 14);
            let t = state[15];
            state[15] = state[11];
            state[11] = state[7];
            state[7] = state[3];
            state[3] = t;
            // MixColumns
            for col in 0..4 {
                let idx = col * 4;
                let s0 = state[idx];
                let s1 = state[idx + 1];
                let s2 = state[idx + 2];
                let s3 = state[idx + 3];
                state[idx] = gf_mul(s0, 2) ^ gf_mul(s1, 3) ^ s2 ^ s3;
                state[idx + 1] = s0 ^ gf_mul(s1, 2) ^ gf_mul(s2, 3) ^ s3;
                state[idx + 2] = s0 ^ s1 ^ gf_mul(s2, 2) ^ gf_mul(s3, 3);
                state[idx + 3] = gf_mul(s0, 3) ^ s1 ^ s2 ^ gf_mul(s3, 2);
            }
            add_round_key(&mut state, rk);
        }

        for b in &mut state {
            *b = AES_SBOX[usize::from(*b)];
        }
        let t = state[1];
        state[1] = state[5];
        state[5] = state[9];
        state[9] = state[13];
        state[13] = t;
        state.swap(2, 10);
        state.swap(6, 14);
        let t = state[15];
        state[15] = state[11];
        state[11] = state[7];
        state[7] = state[3];
        state[3] = t;
        add_round_key(&mut state, &round_keys[10]);
        state
    }

    #[test]
    fn aes_sbox_and_inv_sbox_are_exact_bijections() {
        for x in 0u8..=255 {
            assert_eq!(AES_INV_SBOX[usize::from(AES_SBOX[usize::from(x)])], x);
            assert_eq!(AES_SBOX[usize::from(AES_INV_SBOX[usize::from(x)])], x);
        }
    }

    #[test]
    fn pbkdf2_hmac_sha1_matches_rfc_6070_vectors() {
        // RFC 6070 Section 2 vectors (iterations = 1, 2, 4096)
        assert_eq!(
            to_hex(&pbkdf2_hmac_sha1_16(b"password", b"salt", 1)),
            "0c60c80f961f0e71f3a9b524af601206"
        );
        assert_eq!(
            to_hex(&pbkdf2_hmac_sha1_16(b"password", b"salt", 2)),
            "ea6c014dc72d6f8ccd1ed92ace1d41f0"
        );
        assert_eq!(
            to_hex(&pbkdf2_hmac_sha1_16(b"password", b"salt", 4096)),
            "4b007901b765489abead49d926f721d0"
        );

        let mut full_20 = [0u8; 20];
        pbkdf2_hmac_sha1(b"password", b"salt", 4096, &mut full_20);
        assert_eq!(
            to_hex(&full_20),
            "4b007901b765489abead49d926f721d065a429c1"
        );

        // Well-known Chromium key derivation vectors ("peanuts" / "saltysalt"):
        // Linux (1 iteration) and macOS (1003 iterations)
        let chromium_linux_key = pbkdf2_hmac_sha1_16(b"peanuts", CHROMIUM_MACOS_PBKDF2_SALT, 1);
        assert_eq!(
            to_hex(&chromium_linux_key),
            "fd621fe5a2b402539dfa147ca9272778"
        );
        let chromium_macos_key = pbkdf2_hmac_sha1_16(
            b"peanuts",
            CHROMIUM_MACOS_PBKDF2_SALT,
            CHROMIUM_MACOS_PBKDF2_ITERATIONS,
        );
        assert_eq!(
            to_hex(&chromium_macos_key),
            "d9a09d499b4e1b7461f28e67972c6dbd"
        );
    }

    #[test]
    fn aes128_decrypt_matches_nist_fips_197_and_sp800_38a_cbc_vectors() {
        // NIST FIPS-197 Appendix C.1 single-block AES-128
        let key: [u8; 16] = from_hex("000102030405060708090a0b0c0d0e0f")
            .try_into()
            .unwrap();
        let expected_plain: [u8; 16] = from_hex("00112233445566778899aabbccddeeff")
            .try_into()
            .unwrap();
        let cipher: [u8; 16] = from_hex("69c4e0d86a7b0430d8cdb78070b4c55a")
            .try_into()
            .unwrap();
        let rks = expand_aes128_key(&key);
        assert_eq!(aes128_encrypt_block_for_test(&rks, &expected_plain), cipher);
        assert_eq!(aes128_decrypt_block(&rks, &cipher), expected_plain);

        // NIST SP 800-38A Section F.2.1 / F.2.2 CBC-AES128 (4 blocks) + PKCS#7 16-byte final pad block
        let cbc_key: [u8; 16] = from_hex("2b7e151628aed2a6abf7158809cf4f3c")
            .try_into()
            .unwrap();
        let cbc_iv: [u8; 16] = from_hex("000102030405060708090a0b0c0d0e0f")
            .try_into()
            .unwrap();
        let plain_4blocks = from_hex(
            "6bc1bee22e409f96e93d7e117393172a\
             ae2d8a571e03ac9c9eb76fac45af8e51\
             30c81c46a35ce411e5fbc1191a0a52ef\
             f69f2445df4f9b17ad2b417be66c3710",
        );
        let expected_nist_cipher = from_hex(
            "7649abac8119b246cee98e9b12e9197d\
             5086cb9b507219ee95db113a917678b2\
             73bed6b8e3c1743b7116e69e22229516\
             3ff1caa1681fac09120eca307586e1a7",
        );
        let full_cipher = aes128_cbc_encrypt_pkcs7_for_test(&cbc_key, &cbc_iv, &plain_4blocks);
        assert_eq!(&full_cipher[..64], expected_nist_cipher.as_slice());

        let decrypted = aes128_cbc_decrypt_pkcs7(&cbc_key, &cbc_iv, &full_cipher).unwrap();
        assert_eq!(decrypted, plain_4blocks);

        // Invalid padding & malformed lengths must fail cleanly
        assert!(aes128_cbc_decrypt_pkcs7(&cbc_key, &cbc_iv, &[]).is_err());
        assert!(aes128_cbc_decrypt_pkcs7(&cbc_key, &cbc_iv, &[0u8; 15]).is_err());
        let mut corrupted = full_cipher.clone();
        *corrupted.last_mut().unwrap() ^= 0x01;
        assert!(aes128_cbc_decrypt_pkcs7(&cbc_key, &cbc_iv, &corrupted).is_err());
    }

    #[test]
    fn strip_chromium_v24_host_hash_strips_only_when_version_24_and_digest_matches() {
        let host = ".youtube.com";
        let cookie_val = b"SAPISID_VALUE_12345";

        let mut hasher = Sha256Hasher::new();
        hasher.update(host.as_bytes());
        let digest = hasher.finalize();

        let mut v24_payload = Vec::with_capacity(32 + cookie_val.len());
        v24_payload.extend_from_slice(&digest);
        v24_payload.extend_from_slice(cookie_val);

        assert_eq!(
            strip_chromium_v24_host_hash(&v24_payload, host, 24),
            cookie_val
        );
        assert_eq!(
            strip_chromium_v24_host_hash(&v24_payload, host, 25),
            cookie_val
        );
        // DB version 23 leaves bytes untouched
        assert_eq!(
            strip_chromium_v24_host_hash(&v24_payload, host, 23),
            v24_payload.as_slice()
        );
        // Wrong host digest leaves bytes untouched
        assert_eq!(
            strip_chromium_v24_host_hash(&v24_payload, ".example.com", 24),
            v24_payload.as_slice()
        );
    }

    #[test]
    fn firefox_moz_cookies_temp_db_roundtrip() {
        let tmp_dir = std::env::temp_dir().join(format!("zeflux_ff_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db_path = tmp_dir.join("cookies.sqlite");

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE moz_cookies (
                     id INTEGER PRIMARY KEY,
                     host TEXT,
                     isSecure INTEGER,
                     path TEXT,
                     expiry INTEGER,
                     name TEXT,
                     value TEXT
                 );
                 INSERT INTO moz_cookies (host, isSecure, path, expiry, name, value) VALUES
                     ('.youtube.com', 1, '/', 1893456000, 'SAPISID', 'ff_sapisid_abc'),
                     ('www.youtube.com', 1, '/', 0, 'PREF', 'tz=Asia.Ho_Chi_Minh'),
                     ('.google.com', 1, '/', 1893456000000, '__Secure-3PAPISID', 'ff_3p_xyz'),
                     ('.example.com', 0, '/', 1893456000, 'IGNORE_ME', 'not_yt');",
            )
            .unwrap();
        }

        let netscape = read_firefox_cookies_db(&db_path).unwrap();
        assert!(netscape.starts_with("# Netscape HTTP Cookie File\n"));
        assert!(netscape.contains(".youtube.com\tTRUE\t/\tTRUE\t1893456000\tSAPISID\tff_sapisid_abc"));
        assert!(netscape.contains("www.youtube.com\tFALSE\t/\tTRUE\t0\tPREF\ttz=Asia.Ho_Chi_Minh"));
        // Millisecond expiry normalized cleanly to seconds
        assert!(netscape.contains(".google.com\tTRUE\t/\tTRUE\t1893456000\t__Secure-3PAPISID\tff_3p_xyz"));
        assert!(!netscape.contains("IGNORE_ME"));
        assert!(has_youtube_auth_cookie(&netscape));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn chromium_v10_encrypted_v24_db_roundtrip() {
        let tmp_dir = std::env::temp_dir().join(format!("zeflux_cr_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db_path = tmp_dir.join("Cookies");

        let aes_key = pbkdf2_hmac_sha1_16(
            b"test-safe-storage-secret",
            CHROMIUM_MACOS_PBKDF2_SALT,
            CHROMIUM_MACOS_PBKDF2_ITERATIONS,
        );

        let encrypt_v24 = |host: &str, value: &str| -> Vec<u8> {
            let mut hasher = Sha256Hasher::new();
            hasher.update(host.as_bytes());
            let digest = hasher.finalize();

            let mut payload = Vec::with_capacity(32 + value.len());
            payload.extend_from_slice(&digest);
            payload.extend_from_slice(value.as_bytes());

            let cipher = aes128_cbc_encrypt_pkcs7_for_test(&aes_key, &CHROMIUM_AES_CBC_IV, &payload);
            let mut out = Vec::with_capacity(3 + cipher.len());
            out.extend_from_slice(b"v10");
            out.extend_from_slice(&cipher);
            out
        };

        // 2026-01-01T00:00:00Z -> Unix 1_767_225_600 -> WebKit microseconds
        let unix_ts: i64 = 1_767_225_600;
        let chromium_ts: i64 = (unix_ts + CHROMIUM_EPOCH_OFFSET_SECS) * 1_000_000;
        assert_eq!(chromium_expires_to_unix_secs(chromium_ts), unix_ts);
        assert_eq!(chromium_expires_to_unix_secs(0), 0);

        let enc_sapisid = encrypt_v24(".youtube.com", "cr_sapisid_secret_987");
        let enc_3p = encrypt_v24(".google.com", "cr_3papisid_token_456");

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
                 INSERT INTO meta (key, value) VALUES ('version', '24');
                 CREATE TABLE cookies (
                     host_key TEXT NOT NULL,
                     is_secure INTEGER NOT NULL,
                     path TEXT NOT NULL,
                     expires_utc INTEGER NOT NULL,
                     name TEXT NOT NULL,
                     value TEXT NOT NULL,
                     encrypted_value BLOB NOT NULL
                 );",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO cookies (host_key, is_secure, path, expires_utc, name, value, encrypted_value)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![".youtube.com", 1, "/", chromium_ts, "SAPISID", "", enc_sapisid],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO cookies (host_key, is_secure, path, expires_utc, name, value, encrypted_value)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![".google.com", 1, "/", 0, "__Secure-3PAPISID", "", enc_3p],
            )
            .unwrap();
            // Plaintext fallback row + unrelated domain row
            conn.execute(
                "INSERT INTO cookies (host_key, is_secure, path, expires_utc, name, value, encrypted_value)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params!["www.youtube.com", 1, "/", 0, "PREF", "f6=400", Vec::<u8>::new()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO cookies (host_key, is_secure, path, expires_utc, name, value, encrypted_value)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![".unrelated.org", 0, "/", 0, "FOO", "BAR", Vec::<u8>::new()],
            )
            .unwrap();
        }

        let netscape = read_chromium_cookies_db_with_key(&db_path, &aes_key).unwrap();
        assert!(netscape.starts_with("# Netscape HTTP Cookie File\n"));
        assert!(netscape.contains(".youtube.com\tTRUE\t/\tTRUE\t1767225600\tSAPISID\tcr_sapisid_secret_987"));
        assert!(netscape.contains(".google.com\tTRUE\t/\tTRUE\t0\t__Secure-3PAPISID\tcr_3papisid_token_456"));
        assert!(netscape.contains("www.youtube.com\tFALSE\t/\tTRUE\t0\tPREF\tf6=400"));
        assert!(!netscape.contains("unrelated.org"));
        assert!(has_youtube_auth_cookie(&netscape));

        // Profile discovery helper picks up both Default and Profile 1 (ignoring Guest Profile)
        let data_root = tmp_dir.join("UserData");
        std::fs::create_dir_all(data_root.join("Default")).unwrap();
        std::fs::create_dir_all(data_root.join("Profile 1").join("Network")).unwrap();
        std::fs::create_dir_all(data_root.join("Guest Profile")).unwrap();
        std::fs::copy(&db_path, data_root.join("Default").join("Cookies")).unwrap();
        std::fs::copy(
            &db_path,
            data_root.join("Profile 1").join("Network").join("Cookies"),
        )
        .unwrap();
        std::fs::copy(&db_path, data_root.join("Guest Profile").join("Cookies")).unwrap();

        let discovered = discover_chromium_cookie_dbs(&data_root);
        assert_eq!(discovered.len(), 2);

        // Safari returns a crisp descriptive guidance error
        let safari_err =
            extract_native_browser_cookies_netscape(BrowserKind::Safari, None).unwrap_err();
        assert!(safari_err.to_string().contains("Safari"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    /// Write a cookie database holding one `.youtube.com` cookie, last used `age_sec` ago.
    fn write_profile(folder: &Path, file: &str, schema: &str, cookie: &str, age_sec: u64) {
        std::fs::create_dir_all(folder).unwrap();
        let db_path = folder.join(file);
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(&schema.replace("{name}", cookie)).unwrap();
        drop(conn);
        let used = SystemTime::now() - std::time::Duration::from_secs(age_sec);
        std::fs::File::options()
            .write(true)
            .open(&db_path)
            .unwrap()
            .set_modified(used)
            .unwrap();
    }

    const CHROMIUM_SCHEMA: &str = "CREATE TABLE cookies (host_key TEXT, name TEXT);
         INSERT INTO cookies VALUES ('.youtube.com', '{name}'), ('.google.com', 'SAPISID');";
    const FIREFOX_SCHEMA: &str = "CREATE TABLE moz_cookies (
             host TEXT, isSecure INTEGER, path TEXT, expiry INTEGER, name TEXT, value TEXT);
         INSERT INTO moz_cookies VALUES ('.youtube.com', 1, '/', 0, '{name}', 'value-of-{name}');";

    #[test]
    fn chromium_profiles_show_names_accounts_and_youtube_logins() {
        let root = std::env::temp_dir().join(format!("zeflux_profiles_{}", Uuid::new_v4()));
        for (folder, cookie, age_sec) in [
            ("Default", "PREF", 5),
            ("Profile 1", "SAPISID", 60),
            ("Profile 2", "LOGIN_INFO", 30),
            ("Guest Profile", "SAPISID", 0),
        ] {
            write_profile(&root.join(folder), "Cookies", CHROMIUM_SCHEMA, cookie, age_sec);
        }
        std::fs::write(
            root.join("Local State"),
            r#"{"profile":{"info_cache":{
                "Default":{"name":"Person 1","gaia_name":"Lan","user_name":"lan@example.com","is_using_default_name":true},
                "Profile 1":{"name":"Work","gaia_name":"Lan Tran","user_name":"","is_using_default_name":false}
            }}}"#,
        )
        .unwrap();

        let profiles: Vec<_> = chromium_profiles(&root)
            .into_iter()
            .map(|p| (p.id, p.name, p.email, p.signed_in))
            .collect();
        let _ = std::fs::remove_dir_all(&root);
        let row = |id: &str, name: &str, email: Option<&str>, signed_in| {
            (id.to_string(), name.to_string(), email.map(str::to_string), signed_in)
        };
        assert_eq!(
            profiles,
            [
                row("Profile 2", "Profile 2", None, true),
                row("Profile 1", "Work", None, true),
                row("Default", "Lan", Some("lan@example.com"), false),
            ]
        );
    }

    #[test]
    fn firefox_import_reads_only_the_chosen_profile() {
        let home = std::env::temp_dir().join(format!("zeflux_profiles_{}", Uuid::new_v4()));
        let root = home.join("Profiles");
        for (folder, cookie, age_sec) in [
            ("aaaa1111.default-release", "SAPISID", 0),
            ("bbbb2222.work", "LOGIN_INFO", 60),
            ("cccc3333.empty", "PREF", 30),
        ] {
            write_profile(&root.join(folder), "cookies.sqlite", FIREFOX_SCHEMA, cookie, age_sec);
        }
        std::fs::write(
            home.join("profiles.ini"),
            "[Install4F96D1932A9F858E]\nDefault=Profiles/aaaa1111.default-release\n\n\
             [Profile1]\nName=Studio\nIsRelative=1\nPath=Profiles/bbbb2222.work\n\n\
             [Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/aaaa1111.default-release\n",
        )
        .unwrap();
        let roots = [root];

        let names: Vec<_> = firefox_profiles(&roots)
            .into_iter()
            .map(|p| (p.name, p.signed_in))
            .collect();
        let import = |profile: Option<&str>| {
            let databases = discover_firefox_cookie_dbs(&roots);
            let databases = limit_to_profile(BrowserKind::Firefox, databases, profile)?;
            read_first_login(BrowserKind::Firefox, &databases, read_firefox_cookies_db)
        };
        let any = import(None).unwrap();
        let chosen = import(Some("bbbb2222.work")).unwrap();
        let signed_out = import(Some("cccc3333.empty")).unwrap();
        let gone = import(Some("dddd4444.deleted")).unwrap_err().to_string();
        let _ = std::fs::remove_dir_all(&home);

        assert_eq!(
            names,
            [
                ("default-release".to_string(), true),
                ("Studio".to_string(), true),
                ("empty".to_string(), false),
            ]
        );
        assert!(any.contains("value-of-SAPISID"));
        assert!(chosen.contains("value-of-LOGIN_INFO") && !chosen.contains("value-of-SAPISID"));
        assert!(signed_out.contains("value-of-PREF") && !has_youtube_auth_cookie(&signed_out));
        assert!(gone.contains("no longer there"), "{gone}");
    }

    #[test]
    fn chromium_chips_partitioned_and_unrelated_google_subdomains_excluded() {
        let tmp_dir = std::env::temp_dir().join(format!("zeflux_chips_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db_path = tmp_dir.join("Cookies");
        let aes_key = [0u8; 16];

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
                 INSERT INTO meta (key, value) VALUES ('version', '24');
                 CREATE TABLE cookies (
                     host_key TEXT NOT NULL,
                     top_frame_site_key TEXT NOT NULL,
                     is_secure INTEGER NOT NULL,
                     path TEXT NOT NULL,
                     expires_utc INTEGER NOT NULL,
                     last_update_utc INTEGER NOT NULL,
                     name TEXT NOT NULL,
                     value TEXT NOT NULL,
                     encrypted_value BLOB NOT NULL
                 );
                 INSERT INTO cookies VALUES
                     ('.youtube.com', '', 1, '/', 0, 200, 'VISITOR_INFO1_LIVE', 'first_party_visitor', X''),
                     ('.youtube.com', 'https://embedded-blog.example', 1, '/', 0, 500, 'VISITOR_INFO1_LIVE', 'third_party_embed_junk', X''),
                     ('.youtube.com', '', 1, '/', 0, 300, 'SAPISID', 'real_sapisid', X''),
                     ('mail.google.com', '', 1, '/', 0, 400, 'COMPASS', 'gmail_junk', X''),
                     ('drive.google.com', '', 1, '/', 0, 400, 'OSID', 'drive_junk', X'');",
            )
            .unwrap();
        }

        let netscape = read_chromium_cookies_db_with_key(&db_path, &aes_key).unwrap();
        assert!(netscape.contains("first_party_visitor"));
        assert!(!netscape.contains("third_party_embed_junk"));
        assert!(netscape.contains("real_sapisid"));
        assert!(!netscape.contains("gmail_junk"));
        assert!(!netscape.contains("drive_junk"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
