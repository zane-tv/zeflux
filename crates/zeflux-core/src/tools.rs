use crate::store::default_app_data_dir;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static OVERRIDE_BIN_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
static BUNDLED_BIN_DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();

fn cached_override_bin_dir() -> Option<&'static Path> {
    OVERRIDE_BIN_DIR
        .get_or_init(|| default_app_data_dir().ok().map(|d| d.join("bin")))
        .as_deref()
}

fn cached_bundled_bin_dirs() -> &'static [PathBuf] {
    BUNDLED_BIN_DIRS.get_or_init(|| {
        let raw_exe = std::env::current_exe().ok();
        let canonical_exe = raw_exe
            .as_deref()
            .and_then(|p| std::fs::canonicalize(p).ok());
        let raw_dir = raw_exe
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        let canonical_dir = canonical_exe
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        bundled_bin_dirs_for(raw_dir.as_deref(), canonical_dir.as_deref())
    })
}

/// User-writable override directory for managed runtime tools (`ffmpeg`, `ffprobe`, `yt-dlp`):
/// - macOS: `~/Library/Application Support/Zeflux/bin`
/// - Windows: `%APPDATA%\Zeflux\bin`
/// - Linux/Unix: `$XDG_DATA_HOME/zeflux/bin` (`~/.local/share/zeflux/bin`)
///
/// Cached process-wide via `OnceLock` for zero repeated OS directory lookups.
pub fn managed_override_bin_dir() -> Option<PathBuf> {
    cached_override_bin_dir().map(Path::to_path_buf)
}

/// Candidate bundled binary directories derived from the running `zeflux` executable location
/// (inspecting both raw and canonicalized executable paths so symlinks such as
/// `/usr/bin/zeflux -> /usr/lib/zeflux/zeflux` resolve cleanly).
///
/// Cached process-wide via `OnceLock` so repeated lookups avoid `current_exe()` and `canonicalize()`.
pub fn bundled_bin_dirs() -> Vec<PathBuf> {
    cached_bundled_bin_dirs().to_vec()
}

/// Pure helper computing platform-appropriate bundled tool directories from raw and canonical
/// executable parent directories.
pub fn bundled_bin_dirs_for(
    raw_exe_dir: Option<&Path>,
    canonical_exe_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    #[cfg(target_os = "macos")]
    {
        for exe_dir in [canonical_exe_dir, raw_exe_dir].into_iter().flatten() {
            // `Zeflux.app/Contents/MacOS` -> `Zeflux.app/Contents/Resources/bin`
            if let Some(contents_dir) = exe_dir.parent() {
                push_unique(&mut dirs, contents_dir.join("Resources").join("bin"));
            }
            push_unique(&mut dirs, exe_dir.join("bin"));
            push_unique(&mut dirs, exe_dir.to_path_buf());
        }
    }

    #[cfg(target_os = "windows")]
    {
        for exe_dir in [canonical_exe_dir, raw_exe_dir].into_iter().flatten() {
            push_unique(&mut dirs, exe_dir.join("bin"));
            push_unique(&mut dirs, exe_dir.to_path_buf());
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(canon) = canonical_exe_dir {
            push_unique(&mut dirs, canon.join("bin"));
        }
        if let Some(raw) = raw_exe_dir {
            push_unique(&mut dirs, raw.join("bin"));
        }
        push_unique(&mut dirs, PathBuf::from("/usr/lib/zeflux/bin"));
        if let Some(canon) = canonical_exe_dir {
            push_unique(&mut dirs, canon.to_path_buf());
        }
        if let Some(raw) = raw_exe_dir {
            push_unique(&mut dirs, raw.to_path_buf());
        }
    }

    dirs
}

/// Normalizes a tool binary filename (appending `.exe` on Windows when missing).
pub fn normalized_tool_filename(tool_name: &str, is_windows: bool) -> String {
    let trimmed = tool_name.trim();
    if is_windows && !trimmed.is_empty() && !trimmed.to_ascii_lowercase().ends_with(".exe") {
        format!("{trimmed}.exe")
    } else {
        trimmed.to_string()
    }
}

/// Resolves a managed runtime tool (`"ffmpeg"`, `"ffprobe"`, `"yt-dlp"`) in strict priority order:
/// 1. User override dir (`managed_override_bin_dir()`)
/// 2. Bundled app dirs (`bundled_bin_dirs()`)
/// 3. System `PATH` + OS standard fallback directories (queried lazily only on Tier 1–2 miss)
/// 4. Bare executable name fallback (`PathBuf::from(...)`) if not installed on disk.
pub fn resolve_managed_tool(tool_name: &str) -> PathBuf {
    if let Some(found) = resolve_managed_tool_cached(tool_name) {
        return found;
    }

    PathBuf::from(normalized_tool_filename(tool_name, cfg!(windows)))
}

/// Returns `true` ONLY if `tool_name` resolves to an existing executable file on disk in
/// tiers 1–3 (override dir, bundled app dir, or system `PATH`/standard dirs).
pub fn is_managed_tool_available(tool_name: &str) -> bool {
    resolve_managed_tool_cached(tool_name).is_some()
}

fn resolve_managed_tool_cached(tool_name: &str) -> Option<PathBuf> {
    let bin_name = validated_tool_filename(tool_name)?;

    if let Some(dir) = cached_override_bin_dir() {
        let candidate = dir.join(&bin_name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }

    if let Some(found) = find_tool_in_dirs(&bin_name, cached_bundled_bin_dirs()) {
        return Some(found);
    }

    let system = system_tool_search_dirs();
    find_tool_in_dirs(&bin_name, &system)
}

/// Deterministic, unit-testable tool lookup searching `override_dir` -> `bundled_dirs` -> `system_dirs`.
/// Returns `Some(path)` only for an existing executable file on disk.
pub fn resolve_managed_tool_with_dirs(
    tool_name: &str,
    override_dir: Option<&Path>,
    bundled_dirs: &[PathBuf],
    system_dirs: &[PathBuf],
) -> Option<PathBuf> {
    let bin_name = validated_tool_filename(tool_name)?;

    if let Some(dir) = override_dir {
        let candidate = dir.join(&bin_name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }

    if let Some(found) = find_tool_in_dirs(&bin_name, bundled_dirs) {
        return Some(found);
    }

    find_tool_in_dirs(&bin_name, system_dirs)
}

fn validated_tool_filename(tool_name: &str) -> Option<String> {
    let bin_name = normalized_tool_filename(tool_name, cfg!(windows));
    if bin_name.is_empty()
        || bin_name.contains('/')
        || bin_name.contains('\\')
        || bin_name.chars().any(char::is_control)
    {
        return None;
    }
    Some(bin_name)
}

fn find_tool_in_dirs(bin_name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        let candidate = dir.join(bin_name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn system_tool_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    if let Some(path_os) = std::env::var_os("PATH") {
        for entry in std::env::split_paths(&path_os) {
            if !entry.as_os_str().is_empty() {
                push_unique(&mut dirs, entry);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        push_unique(&mut dirs, PathBuf::from("/opt/homebrew/bin"));
        push_unique(&mut dirs, PathBuf::from("/usr/local/bin"));
        push_unique(&mut dirs, PathBuf::from("/usr/bin"));
        push_unique(&mut dirs, PathBuf::from("/bin"));
        if let Some(home) = dirs::home_dir() {
            push_unique(&mut dirs, home.join(".local").join("bin"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(local_app_data) = dirs::data_local_dir() {
            push_unique(
                &mut dirs,
                local_app_data
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links"),
            );
        }
        if let Some(home) = dirs::home_dir() {
            push_unique(&mut dirs, home.join("scoop").join("shims"));
        }
        let choco_root = std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
        push_unique(&mut dirs, choco_root.join("chocolatey").join("bin"));
        push_unique(&mut dirs, PathBuf::from(r"C:\ffmpeg\bin"));
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        push_unique(&mut dirs, PathBuf::from("/usr/local/bin"));
        push_unique(&mut dirs, PathBuf::from("/usr/bin"));
        push_unique(&mut dirs, PathBuf::from("/bin"));
        if let Some(home) = dirs::home_dir() {
            push_unique(&mut dirs, home.join(".local").join("bin"));
        }
    }

    dirs
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

fn push_unique(list: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !list.iter().any(|existing| existing == &candidate) {
        list.push(candidate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn write_tool(dir: &Path, name: &str, executable: bool) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let file_name = normalized_tool_filename(name, cfg!(windows));
        let path = dir.join(file_name);
        std::fs::write(&path, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if executable { 0o755 } else { 0o644 };
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(not(unix))]
        {
            let _ = executable;
        }
        path
    }

    #[test]
    fn normalized_tool_filename_handles_windows_exe_suffix() {
        assert_eq!(normalized_tool_filename("ffmpeg", false), "ffmpeg");
        assert_eq!(normalized_tool_filename("yt-dlp", false), "yt-dlp");
        assert_eq!(normalized_tool_filename("ffmpeg", true), "ffmpeg.exe");
        assert_eq!(normalized_tool_filename("yt-dlp.exe", true), "yt-dlp.exe");
        assert_eq!(normalized_tool_filename("FFMPEG.EXE", true), "FFMPEG.EXE");
        assert_eq!(normalized_tool_filename("  ffprobe  ", true), "ffprobe.exe");
    }

    #[test]
    fn resolves_strict_priority_override_over_bundled_over_system() {
        let root = std::env::temp_dir().join(format!("zeflux_tools_test_{}", Uuid::new_v4()));
        let override_dir = root.join("override");
        let bundled_dir = root.join("bundled");
        let system_dir = root.join("system");

        let sys_bin = write_tool(&system_dir, "ffmpeg", true);
        let bundled_bin = write_tool(&bundled_dir, "ffmpeg", true);
        let override_bin = write_tool(&override_dir, "ffmpeg", true);

        // Tier 1 (override) beats Tier 2 (bundled) and Tier 3 (system).
        let got1 = resolve_managed_tool_with_dirs(
            "ffmpeg",
            Some(&override_dir),
            std::slice::from_ref(&bundled_dir),
            std::slice::from_ref(&system_dir),
        );
        assert_eq!(got1, Some(override_bin));

        // Without override, Tier 2 (bundled) beats Tier 3 (system).
        let got2 = resolve_managed_tool_with_dirs(
            "ffmpeg",
            None,
            std::slice::from_ref(&bundled_dir),
            std::slice::from_ref(&system_dir),
        );
        assert_eq!(got2, Some(bundled_bin));

        // Without override or bundled, falls through to Tier 3 (system).
        let got3 = resolve_managed_tool_with_dirs(
            "ffmpeg",
            None,
            &[],
            std::slice::from_ref(&system_dir),
        );
        assert_eq!(got3, Some(sys_bin));

        // Missing tool returns None.
        let missing = resolve_managed_tool_with_dirs(
            "definitely-nonexistent-tool",
            Some(&override_dir),
            std::slice::from_ref(&bundled_dir),
            std::slice::from_ref(&system_dir),
        );
        assert_eq!(missing, None);

        // Invalid tool names containing path separators are rejected cleanly.
        assert_eq!(
            resolve_managed_tool_with_dirs(
                "../ffmpeg",
                Some(&override_dir),
                std::slice::from_ref(&bundled_dir),
                std::slice::from_ref(&system_dir),
            ),
            None
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn skips_non_executable_files_on_unix() {
        let root = std::env::temp_dir().join(format!("zeflux_tools_nonexec_{}", Uuid::new_v4()));
        let override_dir = root.join("override");
        let bundled_dir = root.join("bundled");

        // Non-executable file in override must be skipped in favor of executable in bundled.
        let _non_exec = write_tool(&override_dir, "yt-dlp", false);
        let exec_bundled = write_tool(&bundled_dir, "yt-dlp", true);

        let resolved = resolve_managed_tool_with_dirs(
            "yt-dlp",
            Some(&override_dir),
            std::slice::from_ref(&bundled_dir),
            &[],
        );
        assert_eq!(resolved, Some(exec_bundled));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bundled_bin_dirs_for_deduplicates_and_includes_platform_locations() {
        let raw = PathBuf::from("/opt/app/Contents/MacOS");
        let canon = PathBuf::from("/opt/real/Contents/MacOS");
        let dirs = bundled_bin_dirs_for(Some(&raw), Some(&canon));
        assert!(!dirs.is_empty());

        #[cfg(target_os = "macos")]
        {
            assert!(dirs.contains(&PathBuf::from("/opt/real/Contents/Resources/bin")));
            assert!(dirs.contains(&PathBuf::from("/opt/app/Contents/Resources/bin")));
            assert!(dirs.contains(&raw.join("bin")));
            assert!(dirs.contains(&raw));
        }

        #[cfg(target_os = "windows")]
        {
            assert!(dirs.contains(&canon.join("bin")));
            assert!(dirs.contains(&raw.join("bin")));
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            assert!(dirs.contains(&canon.join("bin")));
            assert!(dirs.contains(&raw.join("bin")));
            assert!(dirs.contains(&PathBuf::from("/usr/lib/zeflux/bin")));
        }

        // Identical raw & canonical dirs produce zero duplicates.
        let deduped = bundled_bin_dirs_for(Some(&raw), Some(&raw));
        let unique_count = {
            let mut seen = Vec::new();
            for d in &deduped {
                if !seen.contains(d) {
                    seen.push(d.clone());
                }
            }
            seen.len()
        };
        assert_eq!(deduped.len(), unique_count);
    }

    #[test]
    fn managed_override_bin_dir_ends_with_bin() {
        let dir = managed_override_bin_dir().unwrap();
        assert_eq!(dir.file_name().and_then(|s| s.to_str()), Some("bin"));
        // Repeated lookups return the cached OnceLock value deterministically.
        assert_eq!(managed_override_bin_dir(), Some(dir));
        assert_eq!(bundled_bin_dirs(), bundled_bin_dirs());
    }
}
