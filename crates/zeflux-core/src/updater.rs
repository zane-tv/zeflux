use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

/// Stable semantic version (`major.minor.patch`, strictly excluding prereleases).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl SemVer {
    /// Parses a stable semantic version tag such as `"v0.4.1"` or `"0.4.1"`.
    /// Strictly rejects prerelease (`-beta.1`, `-rc.1`) and build metadata (`+...`) suffixes.
    pub fn parse(tag: &str) -> Option<Self> {
        let trimmed = tag.trim();
        let core = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);

        if core.is_empty() || core.contains('-') || core.contains('+') {
            return None;
        }

        let mut parts = core.split('.');
        let major_s = parts.next()?;
        let minor_s = parts.next()?;
        let patch_s = parts.next()?;
        if parts.next().is_some() {
            return None;
        }

        let major = parse_strict_u64(major_s)?;
        let minor = parse_strict_u64(minor_s)?;
        let patch = parse_strict_u64(patch_s)?;
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

fn parse_strict_u64(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok()
}

/// Returns `true` iff both `current` and `candidate` are valid stable `SemVer` strings and
/// `candidate > current`. Prereleases always return `false`.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (SemVer::parse(current), SemVer::parse(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Pure-Rust FIPS 180-4 streaming SHA-256 hasher (zero extra dependencies).
#[derive(Clone, Debug)]
pub struct Sha256Hasher {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_bytes: u64,
}

impl Default for Sha256Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256Hasher {
    const INIT_STATE: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    const K: [u32; 64] = [
        0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4,
        0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe,
        0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f,
        0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
        0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc,
        0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
        0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116,
        0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
        0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
        0xc671_78f2,
    ];

    pub fn new() -> Self {
        Self {
            state: Self::INIT_STATE,
            buffer: [0u8; 64],
            buffer_len: 0,
            total_bytes: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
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

    pub fn finalize(mut self) -> [u8; 32] {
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

        let mut out = [0u8; 32];
        for (dst, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            *dst = word.to_be_bytes();
        }
        out
    }

    /// Consumes the hasher and returns the 64-character lowercase hexadecimal SHA-256 digest.
    pub fn finalize_hex(self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let digest = self.finalize();
        let mut out = String::with_capacity(64);
        for b in digest {
            if let (Some(&hi), Some(&lo)) =
                (HEX.get((b >> 4) as usize), HEX.get((b & 0x0f) as usize))
            {
                out.push(hi as char);
                out.push(lo as char);
            }
        }
        out
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        let (first_words, _) = block.as_chunks::<4>();
        for (dst, &chunk) in w.iter_mut().zip(first_words) {
            *dst = u32::from_be_bytes(chunk);
        }

        for i in 16..64 {
            let w15 = w.get(i - 15).copied().unwrap_or(0);
            let w2 = w.get(i - 2).copied().unwrap_or(0);
            let w16 = w.get(i - 16).copied().unwrap_or(0);
            let w7 = w.get(i - 7).copied().unwrap_or(0);

            let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
            let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
            if let Some(slot) = w.get_mut(i) {
                *slot = w16
                    .wrapping_add(s0)
                    .wrapping_add(w7)
                    .wrapping_add(s1);
            }
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;

        for (&k, &wi) in Self::K.iter().zip(&w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        let delta = [a, b, c, d, e, f, g, h];
        for (dst, add) in state.iter_mut().zip(delta) {
            *dst = dst.wrapping_add(add);
        }
    }
}

/// Parses a GNU/BSD `SHA256SUMS.txt` manifest (`<64-hex>  <filename>` or `<64-hex> *<filename>`)
/// and returns the normalized lowercase 64-char hex digest for `asset_name` (matched by exact basename).
pub fn parse_sha256sums(content: &str, asset_name: &str) -> Option<String> {
    let target_base = basename_portable(asset_name.trim());
    if target_base.is_empty() {
        return None;
    }

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let mut split = trimmed.splitn(2, char::is_whitespace);
        let digest = split.next()?.trim();
        let rest = split.next()?.trim_start();
        let filename_raw = rest
            .strip_prefix('*')
            .unwrap_or(rest)
            .trim_start_matches("./");
        let entry_base = basename_portable(filename_raw);

        if digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
            && entry_base == target_base
        {
            return Some(digest.to_ascii_lowercase());
        }
    }

    None
}

fn basename_portable(raw: &str) -> &str {
    raw.rsplit(['/', '\\']).next().unwrap_or(raw)
}

/// Computes the expected GitHub Release asset filename for a target OS/arch pair.
pub fn expected_release_asset_name(
    version: &str,
    target_os: &str,
    target_arch: &str,
) -> Option<String> {
    let ver = strip_version_prefix(version);
    if ver.is_empty() {
        return None;
    }
    match (target_os, target_arch) {
        ("macos", "aarch64") => Some(format!("Zeflux-{ver}-macos-arm64.dmg")),
        ("macos", "x86_64") => Some(format!("Zeflux-{ver}-macos-x86_64.dmg")),
        ("windows", "x86_64") => Some(format!("Zeflux-{ver}-windows-x86_64.exe")),
        ("linux", "x86_64") => Some(format!("Zeflux-{ver}-linux-x86_64.tar.gz")),
        _ => None,
    }
}

/// Computes the expected Linux `.deb` package asset filename for system-package installations.
pub fn expected_linux_deb_asset_name(version: &str) -> String {
    let ver = strip_version_prefix(version);
    format!("Zeflux-{ver}-linux-x86_64.deb")
}

fn strip_version_prefix(version: &str) -> &str {
    let trimmed = version.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

/// Detected installation strategy determining how verified updates are staged and applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateInstallMode {
    MacOsAppBundle(PathBuf),
    WindowsInstaller,
    LinuxUserTarball(PathBuf),
    LinuxSystemPackage,
    DevBuild,
}

/// Verified metadata for a newer stable GitHub Release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateRelease {
    pub version: String,
    pub tag_name: String,
    pub release_notes: String,
    pub html_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size_bytes: u64,
    pub expected_sha256: String,
    pub published_at: String,
    pub install_mode: UpdateInstallMode,
}

/// Streaming update download progress snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: f64,
}

impl UpdateProgress {
    /// Progress fraction in `0.0..=1.0`.
    pub fn fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.downloaded_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        }
    }
}

/// Detects the current process's update installation mode from `std::env::current_exe()`.
pub fn detect_current_install_mode() -> UpdateInstallMode {
    let Ok(exe) = std::env::current_exe() else {
        return UpdateInstallMode::DevBuild;
    };
    let resolved = std::fs::canonicalize(&exe).unwrap_or(exe);
    detect_install_mode_for_exe(&resolved, cfg!(debug_assertions))
}

/// Detects the update installation mode for an explicit executable path and build mode.
/// Recognizes dev `target/{debug,release}` paths, macOS `.app/Contents/MacOS/<bin>`,
/// Windows `.exe` installs, and Linux user vs system paths.
pub fn detect_install_mode_for_exe(exe_path: &Path, is_debug_build: bool) -> UpdateInstallMode {
    let inferred_os = infer_os_from_exe_path(exe_path);
    detect_install_mode_for_platform(exe_path, is_debug_build, inferred_os)
}

/// Deterministic platform-explicit helper used by `detect_install_mode_for_exe` and tests.
pub fn detect_install_mode_for_platform(
    exe_path: &Path,
    is_debug_build: bool,
    target_os: &str,
) -> UpdateInstallMode {
    if is_debug_build || is_cargo_target_path(exe_path) {
        return UpdateInstallMode::DevBuild;
    }

    if let Some(app_bundle) = extract_macos_app_bundle(exe_path) {
        return UpdateInstallMode::MacOsAppBundle(app_bundle);
    }

    match target_os {
        "macos" => UpdateInstallMode::DevBuild,
        "windows" => UpdateInstallMode::WindowsInstaller,
        "linux" => {
            let Some(parent) = exe_path.parent() else {
                return UpdateInstallMode::DevBuild;
            };
            if is_linux_system_dir(parent) {
                UpdateInstallMode::LinuxSystemPackage
            } else {
                UpdateInstallMode::LinuxUserTarball(parent.to_path_buf())
            }
        }
        _ => UpdateInstallMode::DevBuild,
    }
}

fn infer_os_from_exe_path(exe_path: &Path) -> &'static str {
    let raw = exe_path.to_string_lossy();
    let lower = raw.to_ascii_lowercase();
    if extract_macos_app_bundle(exe_path).is_some() {
        return "macos";
    }
    if lower.ends_with(".exe")
        || raw.contains('\\')
        || (raw.len() >= 2 && raw.as_bytes().get(1) == Some(&b':'))
    {
        return "windows";
    }
    if std::env::consts::OS == "linux"
        || lower.starts_with("/usr/lib/zeflux")
        || lower.starts_with("/usr/bin/")
        || lower.starts_with("/home/")
    {
        return "linux";
    }
    std::env::consts::OS
}

fn is_cargo_target_path(exe_path: &Path) -> bool {
    let normalized = exe_path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    if normalized.contains("/target/debug/") || normalized.contains("/target/release/") {
        return true;
    }
    // Also detect Cargo cross-target output paths such as `/target/aarch64-apple-darwin/release/`.
    if let Some((_, after_target)) = normalized.split_once("/target/") {
        let mut parts = after_target.split('/');
        let _triple = parts.next();
        if let Some(profile) = parts.next() {
            if matches!(profile, "debug" | "release") {
                return true;
            }
        }
    }
    false
}

fn extract_macos_app_bundle(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if !macos_dir
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("MacOS"))
    {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if !contents_dir
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("Contents"))
    {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    let app_name = app_dir.file_name().and_then(|s| s.to_str())?;
    if app_name.to_ascii_lowercase().ends_with(".app") {
        Some(app_dir.to_path_buf())
    } else {
        None
    }
}

fn is_linux_system_dir(dir: &Path) -> bool {
    let s = dir.to_string_lossy();
    if s == "/usr"
        || s.starts_with("/usr/")
        || s == "/opt"
        || s.starts_with("/opt/")
        || s == "/bin"
        || s.starts_with("/bin/")
        || s == "/sbin"
        || s.starts_with("/sbin/")
        || s == "/lib"
        || s.starts_with("/lib/")
        || s.starts_with("/snap/")
    {
        return true;
    }
    if dir.exists() {
        return !is_dir_writable(dir);
    }
    false
}

fn is_dir_writable(dir: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(dir)
            .map(|m| m.is_dir() && (m.permissions().mode() & 0o222 != 0))
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        std::fs::metadata(dir)
            .map(|m| m.is_dir() && !m.permissions().readonly())
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parse_and_compare_rejects_prereleases() {
        assert_eq!(
            SemVer::parse("v0.4.1"),
            Some(SemVer {
                major: 0,
                minor: 4,
                patch: 1
            })
        );
        assert_eq!(
            SemVer::parse("0.10.2"),
            Some(SemVer {
                major: 0,
                minor: 10,
                patch: 2
            })
        );
        assert_eq!(SemVer::parse("V1.2.3").unwrap().to_string(), "1.2.3");

        // Strictly reject prereleases, build metadata, and malformed strings.
        assert_eq!(SemVer::parse("v0.4.1-beta.1"), None);
        assert_eq!(SemVer::parse("0.5.0-rc.1"), None);
        assert_eq!(SemVer::parse("0.5.0+build1"), None);
        assert_eq!(SemVer::parse("0.5"), None);
        assert_eq!(SemVer::parse("0.5.0.1"), None);
        assert_eq!(SemVer::parse(""), None);

        assert!(is_newer_version("0.4.0", "v0.4.1"));
        assert!(is_newer_version("v0.4.0", "0.5.0"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(!is_newer_version("0.4.0", "v0.4.0"));
        assert!(!is_newer_version("0.4.1", "v0.4.0"));
        assert!(!is_newer_version("0.4.0", "v0.5.0-beta.1"));
    }

    #[test]
    fn sha256_matches_official_fips_180_4_test_vectors() {
        // Vector 1: empty string ""
        assert_eq!(
            Sha256Hasher::new().finalize_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        // Vector 2: "abc"
        let mut h = Sha256Hasher::new();
        h.update(b"abc");
        assert_eq!(
            h.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // Vector 3: 56 bytes (exact padding boundary requiring extra compression block)
        let msg56 = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        let mut h56 = Sha256Hasher::new();
        h56.update(msg56);
        assert_eq!(
            h56.finalize_hex(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        // Vector 4: 112 bytes streamed in odd-sized chunks (multi-block streaming test)
        let msg112 = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
        let mut h112 = Sha256Hasher::new();
        for chunk in msg112.chunks(7) {
            h112.update(chunk);
        }
        assert_eq!(
            h112.finalize_hex(),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
        );
    }

    #[test]
    fn parse_sha256sums_handles_gnu_bsd_and_paths() {
        let sums = "\
# Zeflux checksums
AABBCCDDEEFF00112233445566778899AABBCCDDEEFF00112233445566778899  Zeflux-0.4.1-macos-arm64.dmg
1111111111111111111111111111111111111111111111111111111111111111 *dist/Zeflux-0.4.1-windows-x86_64.exe
not-a-valid-hex  Zeflux-0.4.1-linux-x86_64.tar.gz
2222222222222222222222222222222222222222222222222222222222222222  ./Zeflux-0.4.1-linux-x86_64.tar.gz
";
        assert_eq!(
            parse_sha256sums(sums, "Zeflux-0.4.1-macos-arm64.dmg"),
            Some("aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899".into())
        );
        assert_eq!(
            parse_sha256sums(sums, "Zeflux-0.4.1-windows-x86_64.exe"),
            Some("1111111111111111111111111111111111111111111111111111111111111111".into())
        );
        assert_eq!(
            parse_sha256sums(sums, "Zeflux-0.4.1-linux-x86_64.tar.gz"),
            Some("2222222222222222222222222222222222222222222222222222222222222222".into())
        );
        assert_eq!(parse_sha256sums(sums, "missing.dmg"), None);
    }

    #[test]
    fn expected_release_asset_names_match_all_4_targets() {
        assert_eq!(
            expected_release_asset_name("v0.4.1", "macos", "aarch64"),
            Some("Zeflux-0.4.1-macos-arm64.dmg".into())
        );
        assert_eq!(
            expected_release_asset_name("0.4.1", "macos", "x86_64"),
            Some("Zeflux-0.4.1-macos-x86_64.dmg".into())
        );
        assert_eq!(
            expected_release_asset_name("0.4.1", "windows", "x86_64"),
            Some("Zeflux-0.4.1-windows-x86_64.exe".into())
        );
        assert_eq!(
            expected_release_asset_name("v0.4.1", "linux", "x86_64"),
            Some("Zeflux-0.4.1-linux-x86_64.tar.gz".into())
        );
        assert_eq!(
            expected_linux_deb_asset_name("v0.4.1"),
            "Zeflux-0.4.1-linux-x86_64.deb"
        );
        assert_eq!(expected_release_asset_name("0.4.1", "freebsd", "x86_64"), None);
    }

    #[test]
    fn detect_install_mode_covers_dev_macos_windows_and_linux() {
        // Debug build is always DevBuild.
        assert_eq!(
            detect_install_mode_for_exe(Path::new("/Applications/Zeflux.app/Contents/MacOS/zeflux"), true),
            UpdateInstallMode::DevBuild
        );

        // Cargo target dirs are always DevBuild.
        assert_eq!(
            detect_install_mode_for_exe(Path::new("/workspace/Zeflux/target/release/zeflux"), false),
            UpdateInstallMode::DevBuild
        );
        assert_eq!(
            detect_install_mode_for_exe(Path::new(r"C:\work\Zeflux\target\release\zeflux.exe"), false),
            UpdateInstallMode::DevBuild
        );

        // macOS .app bundle
        assert_eq!(
            detect_install_mode_for_exe(
                Path::new("/Applications/Zeflux.app/Contents/MacOS/zeflux"),
                false
            ),
            UpdateInstallMode::MacOsAppBundle(PathBuf::from("/Applications/Zeflux.app"))
        );

        // Windows installed exe
        assert_eq!(
            detect_install_mode_for_exe(
                Path::new(r"C:\Users\demo\AppData\Local\Programs\Zeflux\Zeflux.exe"),
                false
            ),
            UpdateInstallMode::WindowsInstaller
        );

        // Linux system package (.deb under /usr/lib/zeflux)
        assert_eq!(
            detect_install_mode_for_exe(Path::new("/usr/lib/zeflux/zeflux"), false),
            UpdateInstallMode::LinuxSystemPackage
        );

        // Linux user tarball (~/.local/lib/zeflux)
        assert_eq!(
            detect_install_mode_for_exe(Path::new("/home/demo/.local/lib/zeflux/zeflux"), false),
            UpdateInstallMode::LinuxUserTarball(PathBuf::from("/home/demo/.local/lib/zeflux"))
        );
    }
}
