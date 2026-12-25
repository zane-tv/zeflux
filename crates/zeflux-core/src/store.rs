use crate::auth::{AccountProfile, AuthMethod};
use crate::model::{
    AppSettings, ChannelSubscription, Chapter, CustomEqPreset, DownloadKind, DownloadRecord,
    DownloadStatus, DspSettings, HistoryEntry, MediaItem, MediaSource, Playlist, StreamFormat,
    UserPreferences,
};
use anyhow::{Context, Result};
use chrono::Utc;
use parking_lot::{Mutex, MutexGuard};
use rusqlite::{params, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use uuid::Uuid;

const PREF_KEY_USER: &str = "user_preferences";
const PREF_KEY_APP_SETTINGS: &str = "app_settings";

/// Maximum persisted watch/listen history rows retained in SQLite.
pub const MAX_HISTORY_ROWS: usize = 5_000;
/// Maximum cached waveform peak envelopes retained in SQLite.
pub const MAX_WAVEFORM_CACHE_ROWS: usize = 2_000;
/// Maximum Smart Subscription Inbox seen markers retained in SQLite.
pub const MAX_INBOX_SEEN_ROWS: usize = 10_000;
/// Expiration window (90 days) for cached waveform peak envelopes.
pub const WAVEFORM_CACHE_TTL_SECS: i64 = 90 * 24 * 3600;
/// Expiration window (180 days) for Smart Inbox seen markers.
pub const INBOX_SEEN_TTL_SECS: i64 = 180 * 24 * 3600;
/// Periodic write interval for opportunistic background cap pruning.
const PRUNE_WRITE_INTERVAL: u32 = 64;
/// Most history rows kept decoded in memory.
const HISTORY_WINDOW_ROWS: usize = 256;
/// Longest playlist whose tracks are kept decoded in memory.
const CACHED_PLAYLIST_TRACKS: usize = 1_000;

/// Summary of rows removed during SQLite maintenance pruning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MaintenanceReport {
    pub history_pruned: usize,
    pub waveforms_pruned: usize,
    pub inbox_seen_pruned: usize,
}

/// Result of a SQLite `PRAGMA wal_checkpoint(TRUNCATE)` flush.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WalCheckpointStats {
    pub busy: i64,
    pub log_frames: i64,
    pub checkpointed_frames: i64,
}

/// Cross-platform application data directory:
/// - macOS: `~/Library/Application Support/Zeflux`
/// - Windows: `%APPDATA%\Zeflux`
/// - Linux/Unix: `$XDG_DATA_HOME/zeflux` (or `~/.local/share/zeflux`)
pub fn default_app_data_dir() -> Result<PathBuf> {
    let base = dirs::data_dir().context("could not resolve system application data directory")?;
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let dir = base.join("Zeflux");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let dir = base.join("zeflux");
    Ok(dir)
}

/// Cross-platform logs directory (used by crash reporting and diagnostics):
/// - macOS: `~/Library/Logs/Zeflux`
/// - Windows: `%LOCALAPPDATA%\Zeflux\Logs`
/// - Linux/Unix: `$XDG_STATE_HOME/zeflux` (or `~/.local/state/zeflux`)
pub fn default_logs_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir()
            .map(|h| h.join("Library").join("Logs").join("Zeflux"))
            .unwrap_or_else(|| std::env::temp_dir().join("zeflux-logs"))
    }
    #[cfg(target_os = "windows")]
    {
        dirs::data_local_dir()
            .map(|d| d.join("Zeflux").join("Logs"))
            .unwrap_or_else(|| std::env::temp_dir().join("Zeflux").join("Logs"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        dirs::state_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join(".local").join("state")))
            .map(|d| d.join("zeflux"))
            .unwrap_or_else(|| std::env::temp_dir().join("zeflux-logs"))
    }
}

#[cfg(unix)]
fn has_mode(meta: &std::fs::Metadata, mode: u32) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o7777 == mode
}

/// Creates `dir` (including missing parents) and enforces owner-only `0o700` permissions on Unix.
pub fn ensure_private_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    if std::fs::metadata(dir).is_ok_and(|meta| meta.is_dir() && has_mode(&meta, 0o700)) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)
        .with_context(|| format!("failed to create directory {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Enforces owner-only `0o600` permissions on an existing sensitive file on Unix.
pub fn harden_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path).is_ok_and(|meta| !has_mode(&meta, 0o600)) {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn sanitize_non_negative_f64(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn sanitize_clamped_f32(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback.clamp(min, max)
    }
}

/// Zero-clone borrowed serialization view of `MediaItem` that omits ephemeral signed
/// YouTube stream URLs (which expire within hours and are never re-used from SQLite),
/// keeping `history` and `playlist_items` rows 4–6× smaller on disk and in RAM while
/// preserving `LocalFile` stream metadata verbatim.
#[derive(Serialize)]
struct PersistedMediaItem<'a> {
    id: &'a str,
    source: &'a MediaSource,
    title: &'a str,
    channel: &'a str,
    channel_id: &'a Option<String>,
    channel_avatar_url: &'a Option<String>,
    duration_sec: f64,
    thumbnail_url: &'a Option<String>,
    view_count: Option<u64>,
    published_text: &'a Option<String>,
    is_music: bool,
    is_live: bool,
    chapters: &'a [Chapter],
    audio_stream: Option<&'a StreamFormat>,
    video_stream: Option<&'a StreamFormat>,
}

fn serialize_media_item_for_store(item: &MediaItem) -> Result<String> {
    if item.source.is_youtube() && (item.audio_stream.is_some() || item.video_stream.is_some()) {
        let compact = PersistedMediaItem {
            id: &item.id,
            source: &item.source,
            title: &item.title,
            channel: &item.channel,
            channel_id: &item.channel_id,
            channel_avatar_url: &item.channel_avatar_url,
            duration_sec: item.duration_sec,
            thumbnail_url: &item.thumbnail_url,
            view_count: item.view_count,
            published_text: &item.published_text,
            is_music: item.is_music,
            is_live: item.is_live,
            chapters: &item.chapters,
            audio_stream: None,
            video_stream: None,
        };
        Ok(serde_json::to_string(&compact)?)
    } else {
        Ok(serde_json::to_string(item)?)
    }
}

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS subscriptions (
    channel_id    TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    handle        TEXT,
    avatar_url    TEXT,
    subscribed_at INTEGER NOT NULL,
    unread        INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS playlists (
    id                   TEXT PRIMARY KEY,
    name                 TEXT NOT NULL,
    description          TEXT,
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL,
    source_playlist_id   TEXT,
    source_url           TEXT,
    source_thumbnail_url TEXT,
    last_synced_at       INTEGER
);

CREATE TABLE IF NOT EXISTS playlist_items (
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    item_id     TEXT NOT NULL,
    item_json   TEXT NOT NULL,
    added_at    INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, item_id)
);

CREATE INDEX IF NOT EXISTS idx_playlist_items_order
    ON playlist_items(playlist_id, position ASC);

CREATE TABLE IF NOT EXISTS history (
    item_id      TEXT PRIMARY KEY,
    item_json    TEXT NOT NULL,
    position_sec REAL NOT NULL DEFAULT 0.0,
    played_at    INTEGER NOT NULL,
    play_count   INTEGER NOT NULL DEFAULT 1
);

CREATE INDEX IF NOT EXISTS idx_history_played_at
    ON history(played_at DESC);

CREATE TABLE IF NOT EXISTS waveform_peaks (
    media_id   TEXT PRIMARY KEY,
    peaks_blob BLOB NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_waveform_peaks_updated_at
    ON waveform_peaks(updated_at DESC);

CREATE TABLE IF NOT EXISTS dsp_presets (
    name          TEXT PRIMARY KEY,
    settings_json TEXT NOT NULL,
    updated_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS custom_eq_presets (
    name          TEXT PRIMARY KEY,
    preamp_db     REAL NOT NULL DEFAULT 0.0,
    gains_json    TEXT NOT NULL,
    updated_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS downloads (
    id              TEXT PRIMARY KEY,
    media_id        TEXT NOT NULL,
    title           TEXT NOT NULL,
    channel         TEXT NOT NULL,
    thumbnail_url   TEXT,
    kind_json       TEXT NOT NULL,
    status_json     TEXT NOT NULL,
    progress_pct    REAL NOT NULL DEFAULT 0.0,
    speed_text      TEXT,
    eta_text        TEXT,
    output_path     TEXT,
    file_size_bytes INTEGER,
    created_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_downloads_media_id
    ON downloads(media_id, created_at DESC);

CREATE TABLE IF NOT EXISTS preferences (
    key        TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS accounts (
    id             TEXT PRIMARY KEY,
    display_name   TEXT NOT NULL,
    handle         TEXT,
    email          TEXT,
    avatar_url     TEXT,
    channel_id     TEXT,
    auth_method    TEXT NOT NULL,
    is_premium     INTEGER NOT NULL DEFAULT 0,
    is_active      INTEGER NOT NULL DEFAULT 0,
    keychain_key   TEXT NOT NULL,
    added_at       INTEGER NOT NULL,
    last_synced_at INTEGER
);

CREATE TABLE IF NOT EXISTS inbox_seen (
    account_id TEXT NOT NULL,
    video_id   TEXT NOT NULL,
    seen_at    INTEGER NOT NULL,
    PRIMARY KEY (account_id, video_id)
);

CREATE INDEX IF NOT EXISTS idx_inbox_seen_account
    ON inbox_seen(account_id, seen_at DESC);
"#;

/// The newest `history` rows in `played_at DESC, rowid ASC` order.
#[derive(Default)]
struct HistoryWindow {
    /// Row IDs and entries; every row's `item_id` is its entry's `item.id`.
    rows: VecDeque<(i64, HistoryEntry)>,
    /// `rows` is the whole table.
    complete: bool,
}

impl HistoryWindow {
    fn is_loaded(&self) -> bool {
        self.complete || !self.rows.is_empty()
    }

    fn newest(&self, limit: usize) -> Option<Vec<HistoryEntry>> {
        (self.complete || limit <= self.rows.len()).then(|| {
            self.rows
                .iter()
                .take(limit)
                .map(|(_, e)| e.clone())
                .collect()
        })
    }

    fn take(&mut self, item_id: &str) -> Option<(i64, HistoryEntry)> {
        let at = self.rows.iter().position(|(_, e)| e.item.id == item_id)?;
        self.rows.remove(at)
    }

    /// Puts a row that was just written where the table order has it.
    fn place(&mut self, rowid: i64, entry: HistoryEntry) {
        let at = self.rows.partition_point(|(id, e)| {
            (Reverse(e.played_at), *id) < (Reverse(entry.played_at), rowid)
        });
        // Behind a partial window follow rows that were never read, and some may sort before
        // this one.
        if at < self.rows.len() || self.complete {
            self.rows.insert(at, (rowid, entry));
        }
        if self.rows.len() > HISTORY_WINDOW_ROWS {
            self.rows.truncate(HISTORY_WINDOW_ROWS);
            self.complete = false;
        }
    }
}

/// Decoded copies of the lists the UI reads again after nearly every action.
///
/// They are exact for one database state, named by two counters SQLite maintains itself: rows
/// changed through this connection and commits made by any other. `StoreWriter` moves the
/// first one along with the writes it attributes; every other difference empties the cache.
#[derive(Default)]
struct ReadCache {
    total_changes: u64,
    data_version: i64,
    history: HistoryWindow,
    subscriptions: Option<Vec<ChannelSubscription>>,
    playlists: Option<Vec<Playlist>>,
    /// The playlist that was read last, with its tracks once it was read a second time:
    /// browsing from playlist to playlist does not pay for copies nobody asks for.
    playlist_items: Option<(String, Option<Vec<MediaItem>>)>,
}

/// Cached lists a write can change.
#[derive(Clone, Copy)]
enum Affects {
    /// No cached list, or one the writer updated itself.
    Nothing,
    History,
    Subscriptions,
    /// Playlists and their tracks.
    Playlists,
}

/// SQLite connection together with the lists decoded from it.
struct StoreConnection {
    conn: Connection,
    cache: ReadCache,
}

impl StoreConnection {
    /// The connection and a cache that matches the current database state.
    fn read(&mut self) -> Result<(&Connection, &mut ReadCache)> {
        let data_version = self
            .conn
            .prepare_cached("PRAGMA data_version")?
            .query_row([], |row| row.get(0))?;
        self.match_cache_to(data_version);
        Ok((&self.conn, &mut self.cache))
    }

    fn match_cache_to(&mut self, data_version: i64) {
        let total_changes = self.conn.total_changes();
        if (self.cache.total_changes, self.cache.data_version) != (total_changes, data_version) {
            self.cache = ReadCache {
                total_changes,
                data_version,
                ..Default::default()
            };
        }
    }
}

impl Deref for StoreConnection {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.conn
    }
}

impl DerefMut for StoreConnection {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}

/// Exclusive connection for one write. If any row changed by the time it is dropped, even by a
/// statement whose caller failed later, the affected lists are forgotten and the remaining
/// ones are marked as matching the new state.
struct StoreWriter<'a> {
    db: MutexGuard<'a, StoreConnection>,
    affects: Affects,
}

impl Deref for StoreWriter<'_> {
    type Target = StoreConnection;

    fn deref(&self) -> &StoreConnection {
        &self.db
    }
}

impl DerefMut for StoreWriter<'_> {
    fn deref_mut(&mut self) -> &mut StoreConnection {
        &mut self.db
    }
}

impl Drop for StoreWriter<'_> {
    fn drop(&mut self) {
        let total_changes = self.db.conn.total_changes();
        let cache = &mut self.db.cache;
        if cache.total_changes == total_changes {
            return;
        }
        cache.total_changes = total_changes;
        match self.affects {
            Affects::Nothing => {}
            Affects::History => cache.history = HistoryWindow::default(),
            Affects::Subscriptions => cache.subscriptions = None,
            Affects::Playlists => {
                cache.playlists = None;
                cache.playlist_items = None;
            }
        }
    }
}

/// Local-first SQLite persistence layer for Zeflux (`WAL` mode).
///
/// Thread-safe (`Send + Sync`) so it can be shared directly via `Arc<ZefluxStore>`.
pub struct ZefluxStore {
    conn: Mutex<StoreConnection>,
    db_path: Option<PathBuf>,
    writes_since_prune: AtomicU32,
}

impl Drop for ZefluxStore {
    fn drop(&mut self) {
        // Best-effort passive WAL checkpoint on drop so clean exits leave minimal WAL residue.
        let conn = self.conn.get_mut();
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        if let Some(ref path) = self.db_path {
            Self::harden_db_files(path);
        }
    }
}

impl ZefluxStore {
    /// Default cross-platform SQLite database path:
    /// - macOS: `~/Library/Application Support/Zeflux/zeflux.db`
    /// - Windows: `%APPDATA%\Zeflux\zeflux.db`
    /// - Linux: `$XDG_DATA_HOME/zeflux/zeflux.db` (`~/.local/share/zeflux/zeflux.db`)
    pub fn default_db_path() -> Result<PathBuf> {
        Ok(default_app_data_dir()?.join("zeflux.db"))
    }

    /// Open (or create) the persistent SQLite database at the default application support path.
    pub fn open_default() -> Result<Self> {
        let path = Self::default_db_path()?;
        Self::open(path)
    }

    /// Open (or create) a persistent SQLite database at the given path.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            let parent_existed = parent.exists();
            let is_zeflux_dir = parent
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("zeflux"));
            if !parent_existed || is_zeflux_dir {
                ensure_private_dir(parent)?;
            } else {
                std::fs::create_dir_all(parent).with_context(|| {
                    format!("failed to create database directory {}", parent.display())
                })?;
            }
        }
        let conn = Connection::open(&path)
            .with_context(|| format!("failed to open SQLite database at {}", path.display()))?;
        let store = Self::init(conn, Some(path.clone()))?;
        Self::harden_db_files(&path);
        Ok(store)
    }

    /// Open an isolated in-memory SQLite database (ideal for unit tests).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().context("failed to open in-memory SQLite")?;
        Self::init(conn, None)
    }

    fn init(conn: Connection, db_path: Option<PathBuf>) -> Result<Self> {
        const CURRENT_SCHEMA_VERSION: i64 = 1;

        conn.set_prepared_statement_cache_capacity(32);
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -2000;
             PRAGMA mmap_size = 16777216;
             PRAGMA wal_autocheckpoint = 1000;",
        )
        .context("failed to configure SQLite pragmas")?;

        let user_version: i64 = conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .unwrap_or(0);
        if user_version < CURRENT_SCHEMA_VERSION {
            conn.execute_batch(SCHEMA_SQL)
                .context("failed to initialize Zeflux SQLite schema")?;
            Self::migrate_playlists_table(&conn)
                .context("failed to migrate Zeflux playlists table")?;
            conn.execute_batch("PRAGMA user_version = 1;")
                .context("failed to stamp Zeflux SQLite schema version")?;
        }
        Ok(Self {
            conn: Mutex::new(StoreConnection {
                conn,
                cache: ReadCache::default(),
            }),
            db_path,
            writes_since_prune: AtomicU32::new(0),
        })
    }

    fn write(&self, affects: Affects) -> StoreWriter<'_> {
        let mut db = self.conn.lock();
        // Changes made outside of a `StoreWriter` must not be mistaken for this one's.
        let data_version = db.cache.data_version;
        db.match_cache_to(data_version);
        StoreWriter { db, affects }
    }

    fn migrate_playlists_table(conn: &Connection) -> Result<()> {
        let mut stmt = conn.prepare("PRAGMA table_info(playlists);")?;
        let existing_cols: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let migrations = [
            (
                "source_playlist_id",
                "ALTER TABLE playlists ADD COLUMN source_playlist_id TEXT;",
            ),
            (
                "source_url",
                "ALTER TABLE playlists ADD COLUMN source_url TEXT;",
            ),
            (
                "source_thumbnail_url",
                "ALTER TABLE playlists ADD COLUMN source_thumbnail_url TEXT;",
            ),
            (
                "last_synced_at",
                "ALTER TABLE playlists ADD COLUMN last_synced_at INTEGER;",
            ),
        ];

        for (col_name, sql) in migrations {
            if !existing_cols
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(col_name))
            {
                conn.execute_batch(sql)?;
            }
        }

        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_playlists_source_id
                 ON playlists(source_playlist_id);",
        )?;
        Ok(())
    }

    fn harden_db_files(path: &Path) {
        harden_file_permissions(path);
        let base = path.as_os_str();
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = base.to_os_string();
            sidecar.push(suffix);
            harden_file_permissions(&PathBuf::from(sidecar));
        }
    }

    /// Prunes playback history beyond `max_rows` (retaining the most recently played entries).
    pub fn prune_history(&self, max_rows: usize) -> Result<usize> {
        let conn = self.write(Affects::History);
        let total: i64 = conn
            .prepare_cached("SELECT COUNT(*) FROM history")?
            .query_row([], |row| row.get(0))?;
        if total <= max_rows as i64 {
            return Ok(0);
        }
        let deleted = conn
            .prepare_cached(
                "DELETE FROM history
                 WHERE rowid IN (
                     SELECT rowid FROM history
                     ORDER BY played_at DESC
                     LIMIT -1 OFFSET ?1
                 )",
            )?
            .execute(params![max_rows as i64])?;
        Ok(deleted)
    }

    /// Expires stale waveform caches older than `max_age_secs` and trims rows beyond `max_rows`.
    pub fn prune_waveform_cache(&self, max_rows: usize, max_age_secs: i64) -> Result<usize> {
        let conn = self.write(Affects::Nothing);
        let cutoff = Utc::now().timestamp().saturating_sub(max_age_secs.max(0));
        let expired = conn
            .prepare_cached("DELETE FROM waveform_peaks WHERE updated_at < ?1")?
            .execute(params![cutoff])?;
        let total: i64 = conn
            .prepare_cached("SELECT COUNT(*) FROM waveform_peaks")?
            .query_row([], |row| row.get(0))?;
        let capped = if total > max_rows as i64 {
            conn.prepare_cached(
                "DELETE FROM waveform_peaks
                 WHERE rowid IN (
                     SELECT rowid FROM waveform_peaks
                     ORDER BY updated_at DESC
                     LIMIT -1 OFFSET ?1
                 )",
            )?
            .execute(params![max_rows as i64])?
        } else {
            0
        };
        Ok(expired + capped)
    }

    /// Expires stale Smart Subscription Inbox seen markers older than `max_age_secs`
    /// and trims rows beyond `max_rows`.
    pub fn prune_inbox_seen(&self, max_rows: usize, max_age_secs: i64) -> Result<usize> {
        let conn = self.write(Affects::Nothing);
        let cutoff = Utc::now().timestamp().saturating_sub(max_age_secs.max(0));
        let expired = conn
            .prepare_cached("DELETE FROM inbox_seen WHERE seen_at < ?1")?
            .execute(params![cutoff])?;
        let total: i64 = conn
            .prepare_cached("SELECT COUNT(*) FROM inbox_seen")?
            .query_row([], |row| row.get(0))?;
        let capped = if total > max_rows as i64 {
            conn.prepare_cached(
                "DELETE FROM inbox_seen
                 WHERE rowid NOT IN (
                     SELECT rowid FROM inbox_seen
                     ORDER BY seen_at DESC
                     LIMIT ?1
                 )",
            )?
            .execute(params![max_rows as i64])?
        } else {
            0
        };
        Ok(expired + capped)
    }

    /// Runs bounded-growth pruning across history, waveform cache, and inbox seen markers,
    /// followed by SQLite query planner optimization (`PRAGMA optimize`).
    pub fn run_maintenance(&self) -> Result<MaintenanceReport> {
        let history_pruned = self.prune_history(MAX_HISTORY_ROWS)?;
        let waveforms_pruned =
            self.prune_waveform_cache(MAX_WAVEFORM_CACHE_ROWS, WAVEFORM_CACHE_TTL_SECS)?;
        let inbox_seen_pruned =
            self.prune_inbox_seen(MAX_INBOX_SEEN_ROWS, INBOX_SEEN_TTL_SECS)?;
        {
            let conn = self.conn.lock();
            let _ = conn.execute_batch("PRAGMA optimize; PRAGMA shrink_memory;");
        }
        Ok(MaintenanceReport {
            history_pruned,
            waveforms_pruned,
            inbox_seen_pruned,
        })
    }

    /// Releases decoded list copies and unused SQLite page-cache, lookaside, and temporary heap
    /// allocations back to the OS allocator (`PRAGMA shrink_memory;`). Safe and
    /// microsecond-fast to call on idle.
    pub fn shrink_memory(&self) {
        let mut conn = self.conn.lock();
        conn.cache = ReadCache::default();
        let _ = conn.execute_batch("PRAGMA shrink_memory;");
    }

    /// Flushes and truncates the SQLite WAL cleanly (`PRAGMA wal_checkpoint(TRUNCATE)`).
    /// Safe to invoke on graceful app shutdown.
    pub fn checkpoint_wal(&self) -> Result<WalCheckpointStats> {
        let stats = {
            let conn = self.conn.lock();
            let _ = conn.execute_batch("PRAGMA optimize;");
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE);", [], |row| {
                Ok(WalCheckpointStats {
                    busy: row.get(0)?,
                    log_frames: row.get(1)?,
                    checkpointed_frames: row.get(2)?,
                })
            })
            .unwrap_or_default()
        };
        if let Some(ref path) = self.db_path {
            Self::harden_db_files(path);
        }
        Ok(stats)
    }

    /// Graceful shutdown helper: prunes bounded caches and truncates the WAL journal cleanly.
    pub fn shutdown(&self) -> Result<WalCheckpointStats> {
        let _ = self.run_maintenance();
        self.checkpoint_wal()
    }

    fn maybe_opportunistic_prune(&self) {
        let count = self.writes_since_prune.fetch_add(1, Ordering::Relaxed) + 1;
        if count >= PRUNE_WRITE_INTERVAL
            && self
                .writes_since_prune
                .compare_exchange(count, 0, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            let _ = self.prune_history(MAX_HISTORY_ROWS);
            let _ = self.prune_waveform_cache(MAX_WAVEFORM_CACHE_ROWS, WAVEFORM_CACHE_TTL_SECS);
            self.shrink_memory();
        }
    }

    /// Returns total SQLite database footprint in bytes (including `-wal` and `-shm` sidecars
    /// for file-backed databases, or `page_count * page_size` for in-memory databases).
    pub fn db_size_bytes(&self) -> u64 {
        if let Some(ref path) = self.db_path {
            let mut total = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let base = path.as_os_str();
            for suffix in ["-wal", "-shm"] {
                let mut sidecar = base.to_os_string();
                sidecar.push(suffix);
                total += std::fs::metadata(PathBuf::from(sidecar))
                    .map(|m| m.len())
                    .unwrap_or(0);
            }
            if total > 0 {
                return total;
            }
        }
        let conn = self.conn.lock();
        let pages: i64 = conn
            .query_row("PRAGMA page_count;", [], |row| row.get(0))
            .unwrap_or(0);
        let page_size: i64 = conn
            .query_row("PRAGMA page_size;", [], |row| row.get(0))
            .unwrap_or(0);
        (pages.max(0) as u64).saturating_mul(page_size.max(0) as u64)
    }

    // -------------------------------------------------------------------------
    // Subscriptions
    // -------------------------------------------------------------------------

    pub fn upsert_subscription(&self, sub: &ChannelSubscription) -> Result<()> {
        let mut conn = self.write(Affects::Subscriptions);
        let keeps = |new: &Option<String>, stored: &Option<String>| new.is_none() || new == stored;
        // Position of the stored row, unless the list order changes with its name.
        let known = conn.read()?.1.subscriptions.as_ref().and_then(|rows| {
            let at = rows.iter().position(|r| r.channel_id == sub.channel_id)?;
            (rows[at].name == sub.name).then_some((at, &rows[at]))
        });
        // Account sync upserts every channel; most rows would be rewritten with equal values.
        if known.is_some_and(|(_, row)| {
            row.unread == sub.unread
                && keeps(&sub.handle, &row.handle)
                && keeps(&sub.avatar_url, &row.avatar_url)
        }) {
            return Ok(());
        }
        let known = known.map(|(at, _)| at);

        let ts = if sub.subscribed_at > 0 {
            sub.subscribed_at
        } else {
            Utc::now().timestamp()
        };
        conn.prepare_cached(
            "INSERT INTO subscriptions (channel_id, name, handle, avatar_url, subscribed_at, unread)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(channel_id) DO UPDATE SET
                 name = excluded.name,
                 handle = COALESCE(excluded.handle, subscriptions.handle),
                 avatar_url = COALESCE(excluded.avatar_url, subscriptions.avatar_url),
                 unread = excluded.unread",
        )?
        .execute(params![
            sub.channel_id,
            sub.name,
            sub.handle,
            sub.avatar_url,
            ts,
            i32::from(sub.unread),
        ])?;

        let rows = conn.cache.subscriptions.as_mut();
        if let Some(row) = known.and_then(|at| rows?.get_mut(at)) {
            row.unread = sub.unread;
            if sub.handle.is_some() {
                row.handle.clone_from(&sub.handle);
            }
            if sub.avatar_url.is_some() {
                row.avatar_url.clone_from(&sub.avatar_url);
            }
            conn.affects = Affects::Nothing;
        }
        Ok(())
    }

    pub fn remove_subscription(&self, channel_id: &str) -> Result<bool> {
        let conn = self.write(Affects::Subscriptions);
        let deleted = conn
            .prepare_cached("DELETE FROM subscriptions WHERE channel_id = ?1")?
            .execute(params![channel_id])?;
        Ok(deleted > 0)
    }

    pub fn is_subscribed(&self, channel_id: &str) -> Result<bool> {
        let conn = self.conn.lock();
        let exists: Option<i32> = conn
            .prepare_cached("SELECT 1 FROM subscriptions WHERE channel_id = ?1")?
            .query_row(params![channel_id], |row| row.get(0))
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn list_subscriptions(&self) -> Result<Vec<ChannelSubscription>> {
        let mut db = self.conn.lock();
        let (conn, cache) = db.read()?;
        if let Some(rows) = &cache.subscriptions {
            return Ok(rows.clone());
        }
        let mut stmt = conn.prepare_cached(
            "SELECT channel_id, name, handle, avatar_url, subscribed_at, unread
             FROM subscriptions
             ORDER BY name COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let unread: i32 = row.get(5)?;
            Ok(ChannelSubscription {
                channel_id: row.get(0)?,
                name: row.get(1)?,
                handle: row.get(2)?,
                avatar_url: row.get(3)?,
                subscribed_at: row.get(4)?,
                unread: unread != 0,
            })
        })?;
        let rows = rows.collect::<std::result::Result<Vec<_>, _>>()?;
        cache.subscriptions = Some(rows.clone());
        Ok(rows)
    }

    pub fn mark_subscription_read(&self, channel_id: &str) -> Result<()> {
        let conn = self.write(Affects::Subscriptions);
        conn.prepare_cached("UPDATE subscriptions SET unread = 0 WHERE channel_id = ?1")?
            .execute(params![channel_id])?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Playlists & Playlist Items
    // -------------------------------------------------------------------------

    pub fn create_playlist(&self, name: &str, description: Option<&str>) -> Result<Playlist> {
        let conn = self.write(Affects::Playlists);
        let now = Utc::now().timestamp();
        let id = Uuid::new_v4().to_string();
        conn.prepare_cached(
            "INSERT INTO playlists (id, name, description, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![id, name, description, now, now])?;
        Ok(Playlist {
            id,
            name: name.to_string(),
            description: description.map(ToString::to_string),
            created_at: now,
            updated_at: now,
            item_count: 0,
            source_playlist_id: None,
            source_url: None,
            source_thumbnail_url: None,
            last_synced_at: None,
        })
    }

    pub fn rename_playlist(&self, playlist_id: &str, new_name: &str) -> Result<bool> {
        let conn = self.write(Affects::Playlists);
        let now = Utc::now().timestamp();
        let updated = conn
            .prepare_cached("UPDATE playlists SET name = ?1, updated_at = ?2 WHERE id = ?3")?
            .execute(params![new_name, now, playlist_id])?;
        Ok(updated > 0)
    }

    pub fn delete_playlist(&self, playlist_id: &str) -> Result<bool> {
        let conn = self.write(Affects::Playlists);
        let deleted = conn
            .prepare_cached("DELETE FROM playlists WHERE id = ?1")?
            .execute(params![playlist_id])?;
        Ok(deleted > 0)
    }

    pub fn list_playlists(&self) -> Result<Vec<Playlist>> {
        let mut db = self.conn.lock();
        let (conn, cache) = db.read()?;
        if let Some(playlists) = &cache.playlists {
            return Ok(playlists.clone());
        }
        let mut stmt = conn.prepare_cached(
            "SELECT p.id, p.name, p.description, p.created_at, p.updated_at,
                    (SELECT COUNT(*) FROM playlist_items WHERE playlist_id = p.id) AS item_count,
                    p.source_playlist_id, p.source_url, p.source_thumbnail_url, p.last_synced_at
             FROM playlists p
             ORDER BY p.updated_at DESC, p.name COLLATE NOCASE ASC, p.id ASC",
        )?;
        let playlists = stmt
            .query_map([], Self::read_playlist_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        cache.playlists = Some(playlists.clone());
        Ok(playlists)
    }

    /// Finds an imported local playlist linked to `source_playlist_id`, if any.
    pub fn find_playlist_by_source_id(&self, source_playlist_id: &str) -> Result<Option<Playlist>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT p.id, p.name, p.description, p.created_at, p.updated_at,
                    COUNT(pi.item_id) AS item_count,
                    p.source_playlist_id, p.source_url, p.source_thumbnail_url, p.last_synced_at
             FROM playlists p
             LEFT JOIN playlist_items pi ON pi.playlist_id = p.id
             WHERE p.source_playlist_id = ?1
             GROUP BY p.id
             LIMIT 1",
        )?;
        let found = stmt
            .query_row(params![source_playlist_id], Self::read_playlist_row)
            .optional()?;
        Ok(found)
    }

    /// Imports a YouTube playlist into local storage, or re-syncs an existing linked playlist
    /// by appending ONLY new tracks (preserving existing local track order).
    /// Returns `(playlist, newly_added_count)`.
    pub fn upsert_imported_playlist(
        &self,
        name: &str,
        source_playlist_id: &str,
        source_url: Option<&str>,
        source_thumbnail_url: Option<&str>,
        items: &[MediaItem],
    ) -> Result<(Playlist, usize)> {
        let mut conn = self.write(Affects::Playlists);
        let tx = conn.transaction()?;
        let now = Utc::now().timestamp();

        let existing_id: Option<String> = tx
            .query_row(
                "SELECT id FROM playlists WHERE source_playlist_id = ?1 LIMIT 1",
                params![source_playlist_id],
                |row| row.get(0),
            )
            .optional()?;

        let playlist_id = if let Some(existing) = existing_id {
            tx.execute(
                "UPDATE playlists
                 SET updated_at = ?1,
                     last_synced_at = ?1,
                     source_url = COALESCE(?2, source_url),
                     source_thumbnail_url = COALESCE(?3, source_thumbnail_url)
                 WHERE id = ?4",
                params![now, source_url, source_thumbnail_url, existing],
            )?;
            existing
        } else {
            let new_id = Uuid::new_v4().to_string();
            let clean_name = if name.trim().is_empty() {
                "Imported Playlist"
            } else {
                name.trim()
            };
            tx.execute(
                "INSERT INTO playlists (
                     id, name, description, created_at, updated_at,
                     source_playlist_id, source_url, source_thumbnail_url, last_synced_at
                 )
                 VALUES (?1, ?2, NULL, ?3, ?3, ?4, ?5, ?6, ?3)",
                params![
                    new_id,
                    clean_name,
                    now,
                    source_playlist_id,
                    source_url,
                    source_thumbnail_url
                ],
            )?;
            new_id
        };

        let newly_added = Self::insert_playlist_items_dedup_tx(&tx, &playlist_id, items, now)?;

        let playlist = tx.query_row(
            "SELECT p.id, p.name, p.description, p.created_at, p.updated_at,
                    COUNT(pi.item_id) AS item_count,
                    p.source_playlist_id, p.source_url, p.source_thumbnail_url, p.last_synced_at
             FROM playlists p
             LEFT JOIN playlist_items pi ON pi.playlist_id = p.id
             WHERE p.id = ?1
             GROUP BY p.id",
            params![playlist_id],
            Self::read_playlist_row,
        )?;

        tx.commit()?;
        let _ = conn.execute_batch("PRAGMA shrink_memory;");
        Ok((playlist, newly_added))
    }

    /// Appends `items` to an existing playlist while skipping items already present by `item_id`
    /// (preserving existing track order). Returns the count of newly inserted items.
    pub fn append_playlist_items_dedup(
        &self,
        playlist_id: &str,
        items: &[MediaItem],
    ) -> Result<usize> {
        let mut conn = self.write(Affects::Playlists);
        let tx = conn.transaction()?;
        let now = Utc::now().timestamp();
        let newly_added = Self::insert_playlist_items_dedup_tx(&tx, playlist_id, items, now)?;
        if newly_added > 0 {
            tx.execute(
                "UPDATE playlists
                 SET updated_at = ?1,
                     last_synced_at = CASE
                         WHEN source_playlist_id IS NOT NULL THEN ?1
                         ELSE last_synced_at
                     END
                 WHERE id = ?2",
                params![now, playlist_id],
            )?;
        }
        tx.commit()?;
        if newly_added > 0 {
            let _ = conn.execute_batch("PRAGMA shrink_memory;");
        }
        Ok(newly_added)
    }

    fn insert_playlist_items_dedup_tx(
        tx: &rusqlite::Transaction<'_>,
        playlist_id: &str,
        items: &[MediaItem],
        now: i64,
    ) -> Result<usize> {
        let mut next_pos: i64 = tx.query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_items WHERE playlist_id = ?1",
            params![playlist_id],
            |row| row.get(0),
        )?;

        let mut stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO playlist_items (playlist_id, position, item_id, item_json, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;

        let mut newly_added = 0usize;
        for item in items {
            let item_json = serialize_media_item_for_store(item)?;
            let inserted = stmt.execute(params![playlist_id, next_pos, item.id, item_json, now])?;
            if inserted > 0 {
                next_pos += 1;
                newly_added += 1;
            }
        }
        Ok(newly_added)
    }

    fn read_playlist_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Playlist> {
        let count: i64 = row.get(5)?;
        let last_synced_raw: Option<i64> = row.get(9)?;
        Ok(Playlist {
            id: row.get(0)?,
            name: row.get(1)?,
            description: row.get(2)?,
            created_at: row.get(3)?,
            updated_at: row.get(4)?,
            item_count: count.max(0) as usize,
            source_playlist_id: row.get(6)?,
            source_url: row.get(7)?,
            source_thumbnail_url: row.get(8)?,
            last_synced_at: last_synced_raw.and_then(|v| u64::try_from(v).ok()),
        })
    }

    pub fn add_to_playlist(&self, playlist_id: &str, item: &MediaItem) -> Result<()> {
        let conn = self.write(Affects::Playlists);
        let now = Utc::now().timestamp();
        let next_pos: i64 = conn
            .prepare_cached(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_items WHERE playlist_id = ?1",
            )?
            .query_row(params![playlist_id], |row| row.get(0))?;
        let item_json = serialize_media_item_for_store(item)?;
        conn.prepare_cached(
            "INSERT INTO playlist_items (playlist_id, position, item_id, item_json, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(playlist_id, item_id) DO UPDATE SET
                 item_json = excluded.item_json,
                 added_at = excluded.added_at",
        )?
        .execute(params![playlist_id, next_pos, item.id, item_json, now])?;
        conn.prepare_cached("UPDATE playlists SET updated_at = ?1 WHERE id = ?2")?
            .execute(params![now, playlist_id])?;
        Ok(())
    }

    pub fn remove_from_playlist(&self, playlist_id: &str, item_id: &str) -> Result<bool> {
        let conn = self.write(Affects::Playlists);
        let deleted = conn
            .prepare_cached("DELETE FROM playlist_items WHERE playlist_id = ?1 AND item_id = ?2")?
            .execute(params![playlist_id, item_id])?;
        if deleted > 0 {
            let now = Utc::now().timestamp();
            conn.prepare_cached("UPDATE playlists SET updated_at = ?1 WHERE id = ?2")?
                .execute(params![now, playlist_id])?;
        }
        Ok(deleted > 0)
    }

    pub fn list_playlist_items(&self, playlist_id: &str) -> Result<Vec<MediaItem>> {
        let mut db = self.conn.lock();
        let (conn, cache) = db.read()?;
        let read_before = match &cache.playlist_items {
            Some((id, Some(items))) if id == playlist_id => return Ok(items.clone()),
            Some((id, None)) => id == playlist_id,
            _ => false,
        };
        let mut stmt = conn.prepare_cached(
            "SELECT item_json FROM playlist_items
             WHERE playlist_id = ?1
             ORDER BY position ASC",
        )?;
        let mut rows = stmt.query(params![playlist_id])?;
        let mut items = Vec::new();
        while let Some(row) = rows.next()? {
            let json = row.get_ref(0)?.as_str()?;
            let item: MediaItem = serde_json::from_str(json)?;
            items.push(item);
        }
        let copy = read_before && items.len() <= CACHED_PLAYLIST_TRACKS;
        cache.playlist_items = Some((playlist_id.to_string(), copy.then(|| items.clone())));
        Ok(items)
    }

    // -------------------------------------------------------------------------
    // Watch / Listen History
    // -------------------------------------------------------------------------

    pub fn record_history(&self, item: &MediaItem, position_sec: f64) -> Result<()> {
        {
            let mut conn = self.write(Affects::History);
            let now = Utc::now().timestamp();
            let item_json = serialize_media_item_for_store(item)?;
            let safe_pos = sanitize_non_negative_f64(position_sec);
            conn.prepare_cached(
                "INSERT INTO history (item_id, item_json, position_sec, played_at, play_count)
                 VALUES (?1, ?2, ?3, ?4, 1)
                 ON CONFLICT(item_id) DO UPDATE SET
                     item_json = excluded.item_json,
                     position_sec = excluded.position_sec,
                     played_at = excluded.played_at,
                     play_count = history.play_count + 1",
            )?
            .execute(params![item.id, item_json, safe_pos, now])?;
            if conn.cache.history.is_loaded() {
                let row = conn
                    .prepare_cached("SELECT rowid, play_count FROM history WHERE item_id = ?1")?
                    .query_row(params![item.id], |row| Ok((row.get(0)?, row.get(1)?)));
                // Decoding the stored text gives exactly what reading the row back would.
                if let (Ok((rowid, play_count)), Ok(item)) = (row, serde_json::from_str(&item_json))
                {
                    let entry = HistoryEntry {
                        item,
                        position_sec: safe_pos,
                        played_at: now,
                        play_count,
                    };
                    conn.cache.history.take(&entry.item.id);
                    conn.cache.history.place(rowid, entry);
                    conn.affects = Affects::Nothing;
                }
            }
        }
        self.maybe_opportunistic_prune();
        Ok(())
    }

    pub fn update_playback_position(&self, item_id: &str, position_sec: f64) -> Result<()> {
        let mut conn = self.write(Affects::History);
        let now = Utc::now().timestamp();
        let safe_pos = sanitize_non_negative_f64(position_sec);
        conn.prepare_cached(
            "UPDATE history SET position_sec = ?1, played_at = ?2 WHERE item_id = ?3",
        )?
        .execute(params![safe_pos, now, item_id])?;
        if let Some((rowid, mut entry)) = conn.cache.history.take(item_id) {
            entry.position_sec = safe_pos;
            entry.played_at = now;
            conn.cache.history.place(rowid, entry);
            conn.affects = Affects::Nothing;
        }
        Ok(())
    }

    pub fn get_resume_position(&self, item_id: &str) -> Result<Option<f64>> {
        let conn = self.conn.lock();
        let pos: Option<f64> = conn
            .prepare_cached("SELECT position_sec FROM history WHERE item_id = ?1")?
            .query_row(params![item_id], |row| row.get(0))
            .optional()?;
        Ok(pos)
    }

    pub fn list_history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut db = self.conn.lock();
        let (conn, cache) = db.read()?;
        if let Some(entries) = cache.history.newest(limit) {
            return Ok(entries);
        }
        let mut stmt = conn.prepare_cached(
            "SELECT item_json, position_sec, played_at, play_count, rowid, item_id
             FROM history
             ORDER BY played_at DESC
             LIMIT ?1",
        )?;
        let mut rows = stmt.query(params![limit as i64])?;
        let mut out = Vec::with_capacity(limit.min(256));
        let mut rowids: Vec<i64> = Vec::with_capacity(out.capacity());
        let mut keyed_by_item = true;
        while let Some(row) = rows.next()? {
            let json = row.get_ref(0)?.as_str()?;
            let item: MediaItem = serde_json::from_str(json)?;
            keyed_by_item &= row.get_ref(5)?.as_str().is_ok_and(|id| id == item.id);
            out.push(HistoryEntry {
                item,
                position_sec: row.get(1)?,
                played_at: row.get(2)?,
                play_count: row.get(3)?,
            });
            rowids.push(row.get(4)?);
        }
        if keyed_by_item {
            cache.history = HistoryWindow {
                complete: out.len() < limit && out.len() <= HISTORY_WINDOW_ROWS,
                rows: rowids
                    .into_iter()
                    .zip(out.iter().cloned())
                    .take(HISTORY_WINDOW_ROWS)
                    .collect(),
            };
        }
        Ok(out)
    }

    pub fn remove_history_item(&self, item_id: &str) -> Result<bool> {
        let conn = self.write(Affects::History);
        let deleted = conn
            .prepare_cached("DELETE FROM history WHERE item_id = ?1")?
            .execute(params![item_id])?;
        Ok(deleted > 0)
    }

    pub fn delete_history_item(&self, media_id: &str) -> Result<bool> {
        self.remove_history_item(media_id)
    }

    pub fn clear_history(&self) -> Result<()> {
        let conn = self.write(Affects::History);
        conn.execute("DELETE FROM history", [])?;
        let _ = conn.execute_batch("PRAGMA shrink_memory;");
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Cached Waveform Peaks (compact little-endian f32 BLOB)
    // -------------------------------------------------------------------------

    pub fn save_waveform_peaks(&self, media_id: &str, peaks: &[f32]) -> Result<()> {
        {
            let conn = self.write(Affects::Nothing);
            let now = Utc::now().timestamp();
            let mut blob = Vec::with_capacity(peaks.len().saturating_mul(4));
            for &p in peaks {
                let safe = sanitize_clamped_f32(p, 0.0, 1.0, 0.0);
                blob.extend_from_slice(&safe.to_le_bytes());
            }
            conn.prepare_cached(
                "INSERT INTO waveform_peaks (media_id, peaks_blob, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(media_id) DO UPDATE SET
                     peaks_blob = excluded.peaks_blob,
                     updated_at = excluded.updated_at",
            )?
            .execute(params![media_id, blob, now])?;
        }
        self.maybe_opportunistic_prune();
        Ok(())
    }

    pub fn load_waveform_peaks(&self, media_id: &str) -> Result<Option<Vec<f32>>> {
        let conn = self.conn.lock();
        let mut stmt =
            conn.prepare_cached("SELECT peaks_blob FROM waveform_peaks WHERE media_id = ?1")?;
        let mut rows = stmt.query(params![media_id])?;
        if let Some(row) = rows.next()? {
            let bytes = row.get_ref(0)?.as_bytes()?;
            let peaks = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(f32::from_le_bytes)
                .collect();
            Ok(Some(peaks))
        } else {
            Ok(None)
        }
    }

    // -------------------------------------------------------------------------
    // Named DSP / EQ Presets
    // -------------------------------------------------------------------------

    pub fn save_dsp_preset(&self, name: &str, settings: &DspSettings) -> Result<()> {
        let conn = self.write(Affects::Nothing);
        let now = Utc::now().timestamp();
        let json = serde_json::to_string(settings)?;
        conn.prepare_cached(
            "INSERT INTO dsp_presets (name, settings_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET
                 settings_json = excluded.settings_json,
                 updated_at = excluded.updated_at",
        )?
        .execute(params![name, json, now])?;
        Ok(())
    }

    pub fn load_dsp_preset(&self, name: &str) -> Result<Option<DspSettings>> {
        let conn = self.conn.lock();
        let mut stmt =
            conn.prepare_cached("SELECT settings_json FROM dsp_presets WHERE name = ?1")?;
        let mut rows = stmt.query(params![name])?;
        if let Some(row) = rows.next()? {
            let json = row.get_ref(0)?.as_str()?;
            Ok(Some(serde_json::from_str(json)?))
        } else {
            Ok(None)
        }
    }

    pub fn list_dsp_presets(&self) -> Result<Vec<(String, DspSettings)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT name, settings_json FROM dsp_presets ORDER BY name COLLATE NOCASE ASC",
        )?;
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let json = row.get_ref(1)?.as_str()?;
            let settings: DspSettings = serde_json::from_str(json)?;
            out.push((name, settings));
        }
        Ok(out)
    }

    pub fn delete_dsp_preset(&self, name: &str) -> Result<bool> {
        let conn = self.write(Affects::Nothing);
        let deleted = conn
            .prepare_cached("DELETE FROM dsp_presets WHERE name = ?1")?
            .execute(params![name])?;
        Ok(deleted > 0)
    }

    // -------------------------------------------------------------------------
    // Pro Custom 10-Band EQ Presets
    // -------------------------------------------------------------------------

    pub fn save_custom_eq_preset(
        &self,
        name: &str,
        preamp_db: f32,
        gains_db: [f32; 10],
    ) -> Result<CustomEqPreset> {
        let clamped_preamp = sanitize_clamped_f32(preamp_db, -12.0, 12.0, 0.0);
        let mut clamped_gains = [0.0f32; 10];
        for (dst, &src) in clamped_gains.iter_mut().zip(gains_db.iter()) {
            *dst = sanitize_clamped_f32(src, -12.0, 12.0, 0.0);
        }
        let now = Utc::now().timestamp();
        let gains_json = serde_json::to_string(&clamped_gains)?;
        let conn = self.write(Affects::Nothing);
        conn.prepare_cached(
            "INSERT INTO custom_eq_presets (name, preamp_db, gains_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(name) DO UPDATE SET
                 preamp_db = excluded.preamp_db,
                 gains_json = excluded.gains_json,
                 updated_at = excluded.updated_at",
        )?
        .execute(params![name, clamped_preamp, gains_json, now])?;
        Ok(CustomEqPreset {
            name: name.to_string(),
            preamp_db: clamped_preamp,
            gains_db: clamped_gains,
            updated_at: now,
        })
    }

    pub fn list_custom_eq_presets(&self) -> Result<Vec<CustomEqPreset>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT name, preamp_db, gains_json, updated_at
             FROM custom_eq_presets
             ORDER BY updated_at DESC, name COLLATE NOCASE ASC",
        )?;
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let gains_json = row.get_ref(2)?.as_str()?;
            let gains_db: [f32; 10] = serde_json::from_str(gains_json)?;
            out.push(CustomEqPreset {
                name: row.get(0)?,
                preamp_db: row.get(1)?,
                gains_db,
                updated_at: row.get(3)?,
            });
        }
        Ok(out)
    }

    pub fn delete_custom_eq_preset(&self, name: &str) -> Result<bool> {
        let conn = self.write(Affects::Nothing);
        let deleted = conn
            .prepare_cached("DELETE FROM custom_eq_presets WHERE name = ?1")?
            .execute(params![name])?;
        Ok(deleted > 0)
    }

    // -------------------------------------------------------------------------
    // Dual-Mode Smart Downloads
    // -------------------------------------------------------------------------

    pub fn upsert_download(&self, record: &DownloadRecord) -> Result<()> {
        let conn = self.write(Affects::Nothing);
        let kind_json = serde_json::to_string(&record.kind)?;
        let status_json = serde_json::to_string(&record.status)?;
        let output_path_str = record
            .output_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned());
        let file_size = record.file_size_bytes.map(|b| b as i64);
        let created_at = if record.created_at > 0 {
            record.created_at
        } else {
            Utc::now().timestamp()
        };
        conn.prepare_cached(
            "INSERT INTO downloads (
                 id, media_id, title, channel, thumbnail_url, kind_json, status_json,
                 progress_pct, speed_text, eta_text, output_path, file_size_bytes, created_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                 media_id = excluded.media_id,
                 title = excluded.title,
                 channel = excluded.channel,
                 thumbnail_url = COALESCE(excluded.thumbnail_url, downloads.thumbnail_url),
                 kind_json = excluded.kind_json,
                 status_json = excluded.status_json,
                 progress_pct = excluded.progress_pct,
                 speed_text = excluded.speed_text,
                 eta_text = excluded.eta_text,
                 output_path = COALESCE(excluded.output_path, downloads.output_path),
                 file_size_bytes = COALESCE(excluded.file_size_bytes, downloads.file_size_bytes)",
        )?
        .execute(params![
            record.id,
            record.media_id,
            record.title,
            record.channel,
            record.thumbnail_url,
            kind_json,
            status_json,
            sanitize_clamped_f32(record.progress_pct, 0.0, 100.0, 0.0),
            record.speed_text,
            record.eta_text,
            output_path_str,
            file_size,
            created_at,
        ])?;
        Ok(())
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadRecord>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, media_id, title, channel, thumbnail_url, kind_json, status_json,
                    progress_pct, speed_text, eta_text, output_path, file_size_bytes, created_at
             FROM downloads
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], Self::read_download_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(Self::decode_download_row(row?)?);
        }
        Ok(out)
    }

    /// Finds the most recent completed download for `media_id` whose output file still exists on disk.
    pub fn find_completed_download(&self, media_id: &str) -> Result<Option<DownloadRecord>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, media_id, title, channel, thumbnail_url, kind_json, status_json,
                    progress_pct, speed_text, eta_text, output_path, file_size_bytes, created_at
             FROM downloads
             WHERE media_id = ?1
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![media_id], Self::read_download_row)?;
        for row in rows {
            let record = Self::decode_download_row(row?)?;
            if record.status == DownloadStatus::Completed {
                if let Some(ref path) = record.output_path {
                    if path.exists() && path.is_file() {
                        return Ok(Some(record));
                    }
                }
            }
        }
        Ok(None)
    }

    pub fn delete_download(&self, id: &str) -> Result<bool> {
        let conn = self.write(Affects::Nothing);
        let deleted = conn
            .prepare_cached("DELETE FROM downloads WHERE id = ?1")?
            .execute(params![id])?;
        Ok(deleted > 0)
    }

    #[allow(clippy::type_complexity)]
    fn read_download_row(
        row: &rusqlite::Row<'_>,
    ) -> rusqlite::Result<(
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        String,
        f32,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        i64,
    )> {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
            row.get(6)?,
            row.get(7)?,
            row.get(8)?,
            row.get(9)?,
            row.get(10)?,
            row.get(11)?,
            row.get(12)?,
        ))
    }

    #[allow(clippy::type_complexity)]
    fn decode_download_row(
        raw: (
            String,
            String,
            String,
            String,
            Option<String>,
            String,
            String,
            f32,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<i64>,
            i64,
        ),
    ) -> Result<DownloadRecord> {
        let (
            id,
            media_id,
            title,
            channel,
            thumbnail_url,
            kind_json,
            status_json,
            progress_pct,
            speed_text,
            eta_text,
            output_path,
            file_size_bytes,
            created_at,
        ) = raw;
        let kind: DownloadKind = serde_json::from_str(&kind_json)?;
        let status: DownloadStatus = serde_json::from_str(&status_json)?;
        Ok(DownloadRecord {
            id,
            media_id,
            title,
            channel,
            thumbnail_url,
            kind,
            status,
            progress_pct,
            speed_text,
            eta_text,
            output_path: output_path.map(PathBuf::from),
            file_size_bytes: file_size_bytes.and_then(|v| u64::try_from(v).ok()),
            created_at,
        })
    }

    // -------------------------------------------------------------------------
    // User Preferences
    // -------------------------------------------------------------------------

    pub fn set_pref_raw<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let conn = self.write(Affects::Nothing);
        let now = Utc::now().timestamp();
        let json = serde_json::to_string(value)?;
        conn.prepare_cached(
            "INSERT INTO preferences (key, value_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET
                 value_json = excluded.value_json,
                 updated_at = excluded.updated_at",
        )?
        .execute(params![key, json, now])?;
        Ok(())
    }

    pub fn get_pref_raw<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached("SELECT value_json FROM preferences WHERE key = ?1")?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            let json = row.get_ref(0)?.as_str()?;
            Ok(Some(serde_json::from_str(json)?))
        } else {
            Ok(None)
        }
    }

    pub fn load_preferences(&self) -> Result<UserPreferences> {
        Ok(self
            .get_pref_raw::<UserPreferences>(PREF_KEY_USER)?
            .unwrap_or_default())
    }

    pub fn save_preferences(&self, prefs: &UserPreferences) -> Result<()> {
        self.set_pref_raw(PREF_KEY_USER, prefs)
    }

    pub fn load_app_settings(&self) -> Result<AppSettings> {
        let mut settings = self
            .get_pref_raw::<AppSettings>(PREF_KEY_APP_SETTINGS)?
            .unwrap_or_default();
        settings.max_concurrent_downloads = settings.clamped_max_concurrent_downloads();
        Ok(settings)
    }

    pub fn save_app_settings(&self, settings: &AppSettings) -> Result<()> {
        let clamped = settings.clamped_max_concurrent_downloads();
        if settings.max_concurrent_downloads == clamped {
            self.set_pref_raw(PREF_KEY_APP_SETTINGS, settings)
        } else {
            let mut normalized = settings.clone();
            normalized.max_concurrent_downloads = clamped;
            self.set_pref_raw(PREF_KEY_APP_SETTINGS, &normalized)
        }
    }

    // -------------------------------------------------------------------------
    // Multi-Account Profiles (non-secret metadata; secrets live in KeychainStore)
    // -------------------------------------------------------------------------

    pub fn upsert_account(&self, profile: &AccountProfile) -> Result<()> {
        let mut conn = self.write(Affects::Nothing);
        let tx = conn.transaction()?;
        if profile.is_active {
            tx.execute("UPDATE accounts SET is_active = 0", [])?;
        }
        let auth_method_json = serde_json::to_string(&profile.auth_method)?;
        let added_at = if profile.added_at > 0 {
            profile.added_at
        } else {
            Utc::now().timestamp()
        };
        tx.execute(
            "INSERT INTO accounts (
                 id, display_name, handle, email, avatar_url, channel_id,
                 auth_method, is_premium, is_active, keychain_key, added_at, last_synced_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                 display_name = excluded.display_name,
                 handle = COALESCE(excluded.handle, accounts.handle),
                 email = COALESCE(excluded.email, accounts.email),
                 avatar_url = COALESCE(excluded.avatar_url, accounts.avatar_url),
                 channel_id = COALESCE(excluded.channel_id, accounts.channel_id),
                 auth_method = excluded.auth_method,
                 is_premium = excluded.is_premium,
                 is_active = excluded.is_active,
                 keychain_key = excluded.keychain_key,
                 last_synced_at = COALESCE(excluded.last_synced_at, accounts.last_synced_at)",
            params![
                profile.id,
                profile.display_name,
                profile.handle,
                profile.email,
                profile.avatar_url,
                profile.channel_id,
                auth_method_json,
                i32::from(profile.is_premium),
                i32::from(profile.is_active),
                profile.keychain_key,
                added_at,
                profile.last_synced_at,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_accounts(&self) -> Result<Vec<AccountProfile>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, display_name, handle, email, avatar_url, channel_id,
                    auth_method, is_premium, is_active, keychain_key, added_at, last_synced_at
             FROM accounts
             ORDER BY is_active DESC, added_at DESC, display_name COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], Self::read_account_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(Self::decode_account_row(row?)?);
        }
        Ok(out)
    }

    pub fn get_active_account(&self) -> Result<Option<AccountProfile>> {
        let conn = self.conn.lock();
        let raw = conn
            .prepare_cached(
                "SELECT id, display_name, handle, email, avatar_url, channel_id,
                        auth_method, is_premium, is_active, keychain_key, added_at, last_synced_at
                 FROM accounts
                 WHERE is_active = 1
                 LIMIT 1",
            )?
            .query_row([], Self::read_account_row)
            .optional()?;
        match raw {
            Some(r) => Ok(Some(Self::decode_account_row(r)?)),
            None => Ok(None),
        }
    }

    pub fn set_active_account(&self, id: &str) -> Result<bool> {
        let mut conn = self.write(Affects::Nothing);
        let tx = conn.transaction()?;
        let exists: Option<i32> = tx
            .query_row(
                "SELECT 1 FROM accounts WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(false);
        }
        tx.execute("UPDATE accounts SET is_active = 0", [])?;
        tx.execute("UPDATE accounts SET is_active = 1 WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(true)
    }

    pub fn clear_active_account(&self) -> Result<()> {
        let conn = self.write(Affects::Nothing);
        conn.execute("UPDATE accounts SET is_active = 0", [])?;
        Ok(())
    }

    pub fn update_account_synced_at(&self, id: &str, synced_at: i64) -> Result<bool> {
        let conn = self.write(Affects::Nothing);
        let updated = conn.execute(
            "UPDATE accounts SET last_synced_at = ?1 WHERE id = ?2",
            params![synced_at, id],
        )?;
        Ok(updated > 0)
    }

    pub fn delete_account(&self, id: &str) -> Result<bool> {
        let mut conn = self.write(Affects::Nothing);
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM inbox_seen WHERE account_id = ?1", params![id])?;
        let deleted = tx.execute("DELETE FROM accounts WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    #[allow(clippy::type_complexity)]
    fn read_account_row(
        row: &rusqlite::Row<'_>,
    ) -> rusqlite::Result<(
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        i32,
        i32,
        String,
        i64,
        Option<i64>,
    )> {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
            row.get(6)?,
            row.get(7)?,
            row.get(8)?,
            row.get(9)?,
            row.get(10)?,
            row.get(11)?,
        ))
    }

    #[allow(clippy::type_complexity)]
    fn decode_account_row(
        raw: (
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            String,
            i32,
            i32,
            String,
            i64,
            Option<i64>,
        ),
    ) -> Result<AccountProfile> {
        let (
            id,
            display_name,
            handle,
            email,
            avatar_url,
            channel_id,
            auth_method_json,
            is_premium,
            is_active,
            keychain_key,
            added_at,
            last_synced_at,
        ) = raw;
        // An account imported from a browser that is no longer supported keeps its saved login;
        // it just cannot be refreshed from there.
        let auth_method = serde_json::from_str(&auth_method_json).unwrap_or(AuthMethod::CookiesFile);
        Ok(AccountProfile {
            id,
            display_name,
            handle,
            email,
            avatar_url,
            channel_id,
            auth_method,
            is_premium: is_premium != 0,
            is_active: is_active != 0,
            keychain_key,
            added_at,
            last_synced_at,
        })
    }

    // -------------------------------------------------------------------------
    // Smart Subscription Inbox Seen State
    // -------------------------------------------------------------------------

    pub fn mark_inbox_seen(&self, account_id: &str, video_id: &str) -> Result<()> {
        let conn = self.write(Affects::Nothing);
        let now = Utc::now().timestamp();
        conn.prepare_cached(
            "INSERT INTO inbox_seen (account_id, video_id, seen_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id, video_id) DO UPDATE SET
                 seen_at = excluded.seen_at",
        )?
        .execute(params![account_id, video_id, now])?;
        Ok(())
    }

    pub fn unmark_inbox_seen(&self, account_id: &str, video_id: &str) -> Result<bool> {
        let conn = self.write(Affects::Nothing);
        let deleted = conn
            .prepare_cached("DELETE FROM inbox_seen WHERE account_id = ?1 AND video_id = ?2")?
            .execute(params![account_id, video_id])?;
        Ok(deleted > 0)
    }

    pub fn is_inbox_seen(&self, account_id: &str, video_id: &str) -> Result<bool> {
        let conn = self.conn.lock();
        let exists: Option<i32> = conn
            .prepare_cached("SELECT 1 FROM inbox_seen WHERE account_id = ?1 AND video_id = ?2")?
            .query_row(params![account_id, video_id], |row| row.get(0))
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn list_seen_video_ids(&self, account_id: &str) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT video_id FROM inbox_seen
             WHERE account_id = ?1
             ORDER BY seen_at DESC",
        )?;
        let rows = stmt.query_map(params![account_id], |row| row.get::<_, String>(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Atmosphere, EcoRenderPolicy, EqPreset, VisualizerMode};
    use std::path::PathBuf;

    #[test]
    fn subscriptions_crud() {
        let store = ZefluxStore::open_in_memory().unwrap();
        assert!(store.list_subscriptions().unwrap().is_empty());

        let sub = ChannelSubscription {
            channel_id: "UC_test_01".into(),
            name: "Channel A".into(),
            handle: Some("@channel_a".into()),
            avatar_url: None,
            subscribed_at: 1_700_000_000,
            unread: true,
        };
        store.upsert_subscription(&sub).unwrap();
        assert!(store.is_subscribed("UC_test_01").unwrap());

        let subs = store.list_subscriptions().unwrap();
        assert_eq!(subs.len(), 1);
        assert!(subs[0].unread);

        store.mark_subscription_read("UC_test_01").unwrap();
        assert!(!store.list_subscriptions().unwrap()[0].unread);

        assert!(store.remove_subscription("UC_test_01").unwrap());
        assert!(!store.is_subscribed("UC_test_01").unwrap());
    }

    #[test]
    fn playlists_and_cascade_delete() {
        let store = ZefluxStore::open_in_memory().unwrap();
        let pl = store.create_playlist("Queue A", Some("Notes")).unwrap();
        assert_eq!(pl.item_count, 0);

        let item1 = MediaItem::from_local_file(PathBuf::from("/tmp/a.flac"), "Track 1", "Artist 1");
        let item2 = MediaItem::from_local_file(PathBuf::from("/tmp/b.flac"), "Track 2", "Artist 2");
        store.add_to_playlist(&pl.id, &item1).unwrap();
        store.add_to_playlist(&pl.id, &item2).unwrap();

        let lists = store.list_playlists().unwrap();
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].item_count, 2);

        let items = store.list_playlist_items(&pl.id).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Track 1");
        assert_eq!(items[1].title, "Track 2");

        assert!(store.rename_playlist(&pl.id, "Renamed").unwrap());
        assert_eq!(store.list_playlists().unwrap()[0].name, "Renamed");

        assert!(store.remove_from_playlist(&pl.id, &item1.id).unwrap());
        assert_eq!(store.list_playlist_items(&pl.id).unwrap().len(), 1);

        assert!(store.delete_playlist(&pl.id).unwrap());
        assert!(store.list_playlist_items(&pl.id).unwrap().is_empty());
    }

    #[test]
    fn history_resume_and_play_count() {
        let store = ZefluxStore::open_in_memory().unwrap();
        let item = MediaItem::from_local_file(PathBuf::from("/tmp/song.wav"), "Song", "Artist");

        store.record_history(&item, 12.5).unwrap();
        store.record_history(&item, 48.25).unwrap();

        assert_eq!(store.get_resume_position(&item.id).unwrap(), Some(48.25));
        let hist = store.list_history(10).unwrap();
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].play_count, 2);

        store.update_playback_position(&item.id, 99.0).unwrap();
        assert_eq!(store.get_resume_position(&item.id).unwrap(), Some(99.0));

        store.clear_history().unwrap();
        assert!(store.list_history(10).unwrap().is_empty());
    }

    #[test]
    fn waveform_peaks_blob_roundtrip() {
        let store = ZefluxStore::open_in_memory().unwrap();
        let peaks: Vec<f32> = (0..140).map(|i| (i as f32) / 140.0).collect();
        store.save_waveform_peaks("media-1", &peaks).unwrap();

        let loaded = store.load_waveform_peaks("media-1").unwrap().unwrap();
        assert_eq!(loaded, peaks);
        assert!(store.load_waveform_peaks("missing").unwrap().is_none());
    }

    #[test]
    fn dsp_presets_and_user_preferences_roundtrip() {
        let store = ZefluxStore::open_in_memory().unwrap();

        let mut dsp = DspSettings::default();
        dsp.apply_preset(EqPreset::Warm);
        dsp.crossfade_sec = 4.0;
        store.save_dsp_preset("Late Night", &dsp).unwrap();
        assert_eq!(store.load_dsp_preset("Late Night").unwrap(), Some(dsp.clone()));
        assert_eq!(store.list_dsp_presets().unwrap().len(), 1);
        assert!(store.delete_dsp_preset("Late Night").unwrap());

        let defaults = store.load_preferences().unwrap();
        assert_eq!(defaults, UserPreferences::default());

        let updated = UserPreferences {
            atmosphere: Atmosphere::ObsidianCinema,
            visualizer_mode: VisualizerMode::Ridge,
            eco_policy: EcoRenderPolicy::Balanced60Fps,
            volume: 0.62,
            sponsorblock_enabled: false,
            rail_collapsed: true,
            dsp,
            ambient: Default::default(),
        };
        store.save_preferences(&updated).unwrap();
        assert_eq!(store.load_preferences().unwrap(), updated);
    }

    #[test]
    fn custom_eq_presets_crud() {
        let store = ZefluxStore::open_in_memory().unwrap();
        assert!(store.list_custom_eq_presets().unwrap().is_empty());

        let saved = store
            .save_custom_eq_preset(
                "Studio Reference",
                -1.5,
                [1.0, 2.0, 0.5, 0.0, -0.5, 0.0, 1.0, 1.5, 2.0, 1.0],
            )
            .unwrap();
        assert_eq!(saved.name, "Studio Reference");
        assert_eq!(saved.preamp_db, -1.5);

        // Overwrite clamps out-of-range values cleanly
        let updated = store
            .save_custom_eq_preset("Studio Reference", 24.0, [20.0; 10])
            .unwrap();
        assert_eq!(updated.preamp_db, 12.0);
        assert_eq!(updated.gains_db, [12.0; 10]);

        let list = store.list_custom_eq_presets().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].preamp_db, 12.0);

        assert!(store.delete_custom_eq_preset("Studio Reference").unwrap());
        assert!(store.list_custom_eq_presets().unwrap().is_empty());
    }

    #[test]
    fn downloads_crud_and_disk_existence_check() {
        let store = ZefluxStore::open_in_memory().unwrap();
        let tmp_file = std::env::temp_dir().join(format!("zeflux_dl_test_{}.m4a", Uuid::new_v4()));
        std::fs::write(&tmp_file, b"audio-bytes").unwrap();

        let rec = DownloadRecord {
            id: "job-1".into(),
            media_id: "vid-abc".into(),
            title: "Sample Track".into(),
            channel: "Sample Artist".into(),
            thumbnail_url: None,
            kind: DownloadKind::AudioM4a,
            status: DownloadStatus::Completed,
            progress_pct: 100.0,
            speed_text: Some("4.2 MiB/s".into()),
            eta_text: Some("00:00".into()),
            output_path: Some(tmp_file.clone()),
            file_size_bytes: Some(11),
            created_at: 1_700_000_001,
        };
        store.upsert_download(&rec).unwrap();

        let listed = store.list_downloads().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0], rec);

        // File exists on disk -> found
        let found = store.find_completed_download("vid-abc").unwrap();
        assert_eq!(found, Some(rec));

        // Remove file from disk -> find_completed_download returns None
        std::fs::remove_file(&tmp_file).unwrap();
        assert!(store.find_completed_download("vid-abc").unwrap().is_none());

        assert!(store.delete_download("job-1").unwrap());
        assert!(store.list_downloads().unwrap().is_empty());
    }

    /// Arc could be imported from up to v0.7.3. Its accounts must not take the others down.
    #[test]
    fn account_from_a_dropped_browser_stays_signed_in() {
        use crate::auth::{AuthSecrets, BrowserKind};

        let store = ZefluxStore::open_in_memory().unwrap();
        for id in ["arc", "chrome"] {
            let account = AccountProfile {
                id: id.into(),
                display_name: id.into(),
                handle: None,
                email: None,
                avatar_url: None,
                channel_id: None,
                auth_method: AuthMethod::BrowserSession(BrowserKind::Chrome),
                is_premium: false,
                is_active: id == "chrome",
                keychain_key: id.into(),
                added_at: 1,
                last_synced_at: None,
            };
            store.upsert_account(&account).unwrap();
        }
        store
            .write(Affects::Nothing)
            .execute(
                "UPDATE accounts SET auth_method = '{\"BrowserSession\":\"Arc\"}' WHERE id = 'arc'",
                [],
            )
            .unwrap();

        assert!(store.set_active_account("arc").unwrap());
        assert_eq!(store.list_accounts().unwrap().len(), 2);
        let active = store.get_active_account().unwrap().unwrap();
        assert_eq!((active.id.as_str(), active.auth_method), ("arc", AuthMethod::CookiesFile));

        let saved = r#"{"cookie_header":"SID=1","sapisid":"2","browser_source":"Arc"}"#;
        assert!(serde_json::from_str::<AuthSecrets>(saved).unwrap().has_cookies());
    }

    #[test]
    fn accounts_multi_account_switching_and_delete() {
        use crate::auth::{AuthMethod, BrowserKind};

        let store = ZefluxStore::open_in_memory().unwrap();
        assert!(store.list_accounts().unwrap().is_empty());
        assert!(store.get_active_account().unwrap().is_none());

        let acct1 = AccountProfile {
            id: "acct-1".into(),
            display_name: "Personal".into(),
            handle: Some("@personal".into()),
            email: Some("personal@example.com".into()),
            avatar_url: None,
            channel_id: Some("UC111".into()),
            auth_method: AuthMethod::BrowserSession(BrowserKind::Chrome),
            is_premium: true,
            is_active: true,
            keychain_key: "zeflux-acct-1".into(),
            added_at: 1_700_000_001,
            last_synced_at: None,
        };
        let acct2 = AccountProfile {
            id: "acct-2".into(),
            display_name: "Studio".into(),
            handle: Some("@studio".into()),
            email: None,
            avatar_url: None,
            channel_id: Some("UC222".into()),
            auth_method: AuthMethod::CookiesFile,
            is_premium: false,
            is_active: true,
            keychain_key: "zeflux-acct-2".into(),
            added_at: 1_700_000_002,
            last_synced_at: Some(1_700_000_100),
        };

        store.upsert_account(&acct1).unwrap();
        assert_eq!(store.get_active_account().unwrap().unwrap().id, "acct-1");

        // Upserting acct2 as active automatically deactivates acct1
        store.upsert_account(&acct2).unwrap();
        assert_eq!(store.get_active_account().unwrap().unwrap().id, "acct-2");
        let accounts = store.list_accounts().unwrap();
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].id, "acct-2");
        assert!(accounts[0].is_active);
        assert!(!accounts[1].is_active);

        // Switch active back to acct-1
        assert!(store.set_active_account("acct-1").unwrap());
        assert!(!store.set_active_account("missing").unwrap());
        assert_eq!(store.get_active_account().unwrap().unwrap().id, "acct-1");

        assert!(store.update_account_synced_at("acct-1", 1_700_000_999).unwrap());
        assert_eq!(
            store.get_active_account().unwrap().unwrap().last_synced_at,
            Some(1_700_000_999)
        );

        assert!(store.delete_account("acct-1").unwrap());
        assert!(store.get_active_account().unwrap().is_none());
        assert_eq!(store.list_accounts().unwrap().len(), 1);
    }

    #[test]
    fn inbox_seen_isolated_per_account_and_account_settings() {
        let store = ZefluxStore::open_in_memory().unwrap();
        assert!(!store.is_inbox_seen("acct-1", "vid-1").unwrap());

        store.mark_inbox_seen("acct-1", "vid-1").unwrap();
        store.mark_inbox_seen("acct-1", "vid-2").unwrap();
        assert!(store.is_inbox_seen("acct-1", "vid-1").unwrap());
        assert!(!store.is_inbox_seen("acct-2", "vid-1").unwrap());

        let seen = store.list_seen_video_ids("acct-1").unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen.contains(&"vid-1".to_string()));
        assert!(seen.contains(&"vid-2".to_string()));

        assert!(store.unmark_inbox_seen("acct-1", "vid-1").unwrap());
        assert!(!store.is_inbox_seen("acct-1", "vid-1").unwrap());

        let defaults = store.load_app_settings().unwrap();
        assert!(!defaults.incognito_mode);
        assert!(defaults.filter_shorts);
        assert_eq!(defaults.max_concurrent_downloads, 3);

        let updated = AppSettings {
            language: crate::model::AppLanguage::Vi,
            preferred_video_quality: crate::model::VideoQuality::Max4k,
            marquee_enabled: false,
            marquee_speed_px_sec: 48.0,
            auto_cinema_on_video: false,
            video_morph_grace_sec: 0,
            max_concurrent_downloads: 10, // clamped to 4 on save
            incognito_mode: true,
            filter_shorts: false,
            ..AppSettings::default()
        };
        store.save_app_settings(&updated).unwrap();
        let reloaded = store.load_app_settings().unwrap();
        assert_eq!(reloaded.language, crate::model::AppLanguage::Vi);
        assert_eq!(
            reloaded.preferred_video_quality,
            crate::model::VideoQuality::Max4k
        );
        assert_eq!(reloaded.max_concurrent_downloads, 4);
        assert!(reloaded.incognito_mode);
        assert!(!reloaded.filter_shorts);

        // In-memory DB reports non-zero SQLite page footprint
        assert!(store.db_size_bytes() > 0);
    }

    #[test]
    fn file_backed_db_reports_size_bytes() {
        let tmp_db = std::env::temp_dir().join(format!("zeflux_size_test_{}.db", Uuid::new_v4()));
        {
            let store = ZefluxStore::open(&tmp_db).unwrap();
            store.save_app_settings(&AppSettings::default()).unwrap();
            assert!(store.db_size_bytes() > 0);
        }
        for suffix in ["", "-wal", "-shm"] {
            let mut p = tmp_db.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }

    #[test]
    fn delete_history_item_removes_matching_entry() {
        let store = ZefluxStore::open_in_memory().unwrap();
        let item_a = MediaItem::from_youtube("vid_a", "Video A", "Channel A");
        let item_b = MediaItem::from_youtube("vid_b", "Video B", "Channel B");

        store.record_history(&item_a, 30.0).unwrap();
        store.record_history(&item_b, 45.0).unwrap();

        assert!(store.delete_history_item("vid_a").unwrap());
        assert!(!store.delete_history_item("vid_a").unwrap());
        assert!(store.get_resume_position("vid_a").unwrap().is_none());
        assert_eq!(store.get_resume_position("vid_b").unwrap(), Some(45.0));

        let remaining = store.list_history(10).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].item.id, "vid_b");
    }

    #[test]
    fn production_pragmas_pruning_checkpoint_and_unix_permissions() {
        let tmp_dir =
            std::env::temp_dir().join(format!("zeflux_prod_test_{}", Uuid::new_v4()));
        let tmp_db = tmp_dir.join("zeflux.db");

        {
            let store = ZefluxStore::open(&tmp_db).unwrap();

            // Verify production SQLite PRAGMAs are active.
            {
                let conn = store.conn.lock();
                let fk: i64 = conn
                    .query_row("PRAGMA foreign_keys;", [], |r| r.get(0))
                    .unwrap();
                let temp_store: i64 = conn
                    .query_row("PRAGMA temp_store;", [], |r| r.get(0))
                    .unwrap();
                let cache_size: i64 = conn
                    .query_row("PRAGMA cache_size;", [], |r| r.get(0))
                    .unwrap();
                let wal_auto: i64 = conn
                    .query_row("PRAGMA wal_autocheckpoint;", [], |r| r.get(0))
                    .unwrap();
                let mmap_size: i64 = conn
                    .query_row("PRAGMA mmap_size;", [], |r| r.get(0))
                    .unwrap();
                let user_version: i64 = conn
                    .query_row("PRAGMA user_version;", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(fk, 1);
                assert_eq!(temp_store, 2); // MEMORY
                assert_eq!(cache_size, -2000);
                assert_eq!(wal_auto, 1000);
                assert_eq!(mmap_size, 16_777_216);
                assert_eq!(user_version, 1);
            }

            // PRAGMA shrink_memory runs cleanly without disturbing queries.
            store.shrink_memory();

            // Verify Unix permissions (0o700 dir, 0o600 db file).
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let dir_mode = std::fs::metadata(&tmp_dir).unwrap().permissions().mode() & 0o777;
                let db_mode = std::fs::metadata(&tmp_db).unwrap().permissions().mode() & 0o777;
                assert_eq!(dir_mode, 0o700);
                assert_eq!(db_mode, 0o600);
            }

            // Insert 8 history items with explicit distinct timestamps and prune to 3.
            for idx in 0..8_i64 {
                let item = MediaItem::from_youtube(
                    format!("vid_{idx}"),
                    format!("Title {idx}"),
                    "Channel",
                );
                let json = serde_json::to_string(&item).unwrap();
                store
                    .conn
                    .lock()
                    .execute(
                        "INSERT INTO history (item_id, item_json, position_sec, played_at, play_count)
                         VALUES (?1, ?2, 0.0, ?3, 1)",
                        params![item.id, json, 1_700_000_000 + idx],
                    )
                    .unwrap();
            }
            assert_eq!(store.prune_history(3).unwrap(), 5);
            let kept = store.list_history(10).unwrap();
            assert_eq!(kept.len(), 3);
            assert_eq!(kept[0].item.id, "vid_7");
            assert_eq!(kept[2].item.id, "vid_5");

            // Insert stale waveform + fresh waveform, verify TTL + cap pruning.
            store
                .conn
                .lock()
                .execute(
                    "INSERT INTO waveform_peaks (media_id, peaks_blob, updated_at) VALUES (?1, ?2, ?3)",
                    params!["stale", vec![0u8; 4], 1_000_i64],
                )
                .unwrap();
            store.save_waveform_peaks("fresh_1", &[0.5, f32::NAN]).unwrap();
            store.save_waveform_peaks("fresh_2", &[0.25]).unwrap();
            assert_eq!(
                store.load_waveform_peaks("fresh_1").unwrap(),
                Some(vec![0.5, 0.0])
            );
            assert_eq!(store.prune_waveform_cache(1, 3600).unwrap(), 2);

            // Non-finite inputs sanitize cleanly without corrupting SQLite / JSON.
            let eq = store
                .save_custom_eq_preset("Safe", f32::NAN, [f32::INFINITY; 10])
                .unwrap();
            assert_eq!(eq.preamp_db, 0.0);
            assert_eq!(eq.gains_db, [0.0; 10]);

            // Graceful shutdown flushes WAL cleanly.
            let stats = store.shutdown().unwrap();
            assert_eq!(stats.busy, 0);
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn cross_platform_data_and_logs_dirs_resolve() {
        let data_dir = default_app_data_dir().unwrap();
        assert!(data_dir
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("zeflux")));

        let db_path = ZefluxStore::default_db_path().unwrap();
        assert_eq!(db_path.file_name().and_then(|s| s.to_str()), Some("zeflux.db"));

        let logs_dir = default_logs_dir();
        assert!(!logs_dir.as_os_str().is_empty());
        #[cfg(target_os = "macos")]
        assert!(logs_dir.ends_with("Library/Logs/Zeflux"));
        #[cfg(target_os = "windows")]
        assert!(logs_dir.ends_with("Zeflux\\Logs"));
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        assert!(logs_dir
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.contains("zeflux")));
    }

    #[test]
    fn legacy_playlists_schema_migrates_idempotently_without_data_loss() {
        let tmp_dir =
            std::env::temp_dir().join(format!("zeflux_pl_mig_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let tmp_db = tmp_dir.join("zeflux.db");

        // Seed a legacy v0.3 DB lacking source_* / last_synced_at columns.
        {
            let conn = Connection::open(&tmp_db).unwrap();
            conn.execute_batch(
                "CREATE TABLE playlists (
                    id          TEXT PRIMARY KEY,
                    name        TEXT NOT NULL,
                    description TEXT,
                    created_at  INTEGER NOT NULL,
                    updated_at  INTEGER NOT NULL
                 );
                 INSERT INTO playlists (id, name, description, created_at, updated_at)
                 VALUES ('legacy-1', 'Old Local List', 'Kept intact', 1700000000, 1700000001);",
            )
            .unwrap();
        }

        // Opening via ZefluxStore migrates cleanly and preserves existing rows.
        {
            let store = ZefluxStore::open(&tmp_db).unwrap();
            let lists = store.list_playlists().unwrap();
            assert_eq!(lists.len(), 1);
            assert_eq!(lists[0].id, "legacy-1");
            assert_eq!(lists[0].name, "Old Local List");
            assert_eq!(lists[0].source_playlist_id, None);
            assert_eq!(lists[0].last_synced_at, None);

            // Re-opening is completely idempotent.
            drop(store);
            let store2 = ZefluxStore::open(&tmp_db).unwrap();
            let track = MediaItem::from_youtube("vid_1", "Track 1", "Channel");
            let (imported, added) = store2
                .upsert_imported_playlist(
                    "YT Mix",
                    "PL_migrated",
                    Some("https://youtube.com/playlist?list=PL_migrated"),
                    None,
                    &[track],
                )
                .unwrap();
            assert_eq!(added, 1);
            assert_eq!(imported.source_playlist_id.as_deref(), Some("PL_migrated"));
            assert_eq!(store2.list_playlists().unwrap().len(), 2);
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn upsert_imported_playlist_resync_and_append_dedup_preserve_order() {
        let store = ZefluxStore::open_in_memory().unwrap();
        let t1 = MediaItem::from_youtube("vid_1", "First", "Ch A");
        let t2 = MediaItem::from_youtube("vid_2", "Second", "Ch B");
        let t3 = MediaItem::from_youtube("vid_3", "Third", "Ch C");
        let t4 = MediaItem::from_youtube("vid_4", "Fourth", "Ch D");

        // Fresh import deduplicates repeated items in input while preserving order.
        let (pl, added1) = store
            .upsert_imported_playlist(
                "Lo-Fi Beats",
                "PL_lofi_123",
                Some("https://music.youtube.com/playlist?list=PL_lofi_123"),
                Some("https://i.ytimg.com/vi/vid_1/hq720.jpg"),
                &[t1.clone(), t2.clone(), t1.clone()],
            )
            .unwrap();
        assert_eq!(added1, 2);
        assert_eq!(pl.item_count, 2);
        assert_eq!(pl.source_playlist_id.as_deref(), Some("PL_lofi_123"));
        assert!(pl.last_synced_at.is_some());

        // Rename locally; re-sync keeps local name and existing order, appending only new track t3.
        assert!(store.rename_playlist(&pl.id, "My Lo-Fi").unwrap());
        let (synced, added2) = store
            .upsert_imported_playlist(
                "Lo-Fi Beats",
                "PL_lofi_123",
                None,
                Some("https://i.ytimg.com/vi/vid_3/hq720.jpg"),
                &[t2.clone(), t3.clone(), t1.clone()],
            )
            .unwrap();
        assert_eq!(synced.id, pl.id);
        assert_eq!(synced.name, "My Lo-Fi");
        assert_eq!(added2, 1);
        assert_eq!(synced.item_count, 3);
        assert_eq!(
            synced.source_thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/vid_3/hq720.jpg")
        );

        let items = store.list_playlist_items(&pl.id).unwrap();
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["vid_1", "vid_2", "vid_3"]);

        // Load More append deduplicates existing items and appends t4 at the end.
        let appended = store
            .append_playlist_items_dedup(&pl.id, &[t1, t3, t4])
            .unwrap();
        assert_eq!(appended, 1);

        let items_after = store.list_playlist_items(&pl.id).unwrap();
        let ids_after: Vec<&str> = items_after.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids_after, vec!["vid_1", "vid_2", "vid_3", "vid_4"]);

        // find_playlist_by_source_id resolves cleanly.
        let found = store
            .find_playlist_by_source_id("PL_lofi_123")
            .unwrap()
            .unwrap();
        assert_eq!(found.id, pl.id);
        assert_eq!(found.item_count, 4);
    }

    #[test]
    fn persistence_strips_ephemeral_youtube_stream_urls_but_preserves_local_streams() {
        let store = ZefluxStore::open_in_memory().unwrap();

        let mut yt_item = MediaItem::from_youtube("vid_ephem", "Track", "Channel");
        yt_item.audio_stream = Some(StreamFormat {
            url: "https://rr3---sn.googlevideo.com/videoplayback?expire=999999999&sig=long".into(),
            codec: "opus".into(),
            is_audio_only: true,
            ..Default::default()
        });
        yt_item.video_stream = Some(StreamFormat {
            url: "https://rr3---sn.googlevideo.com/videoplayback?expire=999999999&video=1".into(),
            codec: "avc1".into(),
            height: Some(1080),
            is_video_only: true,
            ..Default::default()
        });

        let mut local_video =
            MediaItem::from_local_file(PathBuf::from("/tmp/clip.mp4"), "Clip", "Local");
        local_video.video_stream = Some(StreamFormat {
            url: "/tmp/clip.mp4".into(),
            codec: "h264".into(),
            height: Some(1080),
            ..Default::default()
        });

        store.record_history(&yt_item, 12.0).unwrap();
        store.record_history(&local_video, 5.0).unwrap();

        let pl = store.create_playlist("Mix", None).unwrap();
        store.add_to_playlist(&pl.id, &yt_item).unwrap();
        store.add_to_playlist(&pl.id, &local_video).unwrap();

        let hist = store.list_history(10).unwrap();
        let yt_hist = hist.iter().find(|h| h.item.id == "vid_ephem").unwrap();
        assert!(yt_hist.item.audio_stream.is_none());
        assert!(yt_hist.item.video_stream.is_none());

        let local_hist = hist.iter().find(|h| h.item.id == local_video.id).unwrap();
        assert!(local_hist.item.video_stream.is_some());

        let pl_items = store.list_playlist_items(&pl.id).unwrap();
        assert!(pl_items[0].audio_stream.is_none());
        assert!(pl_items[0].video_stream.is_none());
        assert!(pl_items[1].video_stream.is_some());
    }

    type CachedLists = (
        Vec<HistoryEntry>,
        Vec<ChannelSubscription>,
        Vec<Playlist>,
        Vec<Vec<MediaItem>>,
    );

    fn read_cached_lists(store: &ZefluxStore, history_limit: usize) -> CachedLists {
        let playlists = store.list_playlists().unwrap();
        let tracks = playlists
            .iter()
            .map(|p| store.list_playlist_items(&p.id).unwrap())
            .collect();
        (
            store.list_history(history_limit).unwrap(),
            store.list_subscriptions().unwrap(),
            playlists,
            tracks,
        )
    }

    /// Reads every cached list until it is served from memory, then once more from SQLite.
    fn assert_cache_matches_database(store: &ZefluxStore, history_limit: usize) -> CachedLists {
        let cached = (0..3)
            .map(|_| read_cached_lists(store, history_limit))
            .last()
            .unwrap();
        store.shrink_memory();
        assert_eq!(cached, read_cached_lists(store, history_limit));
        cached
    }

    fn track(id: &str) -> MediaItem {
        let mut item = MediaItem::from_youtube(id, format!("Title {id}"), "Artist");
        // Changes in its last digit when it takes the way through JSON.
        item.duration_sec = 1_234.567_890_123_456_7;
        item
    }

    fn channel(id: &str, name: &str) -> ChannelSubscription {
        ChannelSubscription {
            channel_id: id.into(),
            name: name.into(),
            handle: Some(format!("@{id}")),
            avatar_url: None,
            subscribed_at: 1_700_000_000,
            unread: true,
        }
    }

    #[test]
    fn cached_lists_notice_raw_writes_and_other_connections() {
        let dir = std::env::temp_dir().join(format!("zeflux-cache-{}", Uuid::new_v4()));
        let path = dir.join("zeflux.db");
        let store = ZefluxStore::open(&path).unwrap();
        store.record_history(&track("a"), 1.0).unwrap();
        store.upsert_subscription(&channel("UC1", "One")).unwrap();
        let mix = store.create_playlist("Mix", None).unwrap();
        store.add_to_playlist(&mix.id, &track("a")).unwrap();
        assert_cache_matches_database(&store, 10);
        read_cached_lists(&store, 10);

        // A statement that bypasses the store's own bookkeeping.
        store
            .conn
            .lock()
            .execute("UPDATE subscriptions SET unread = 0", [])
            .unwrap();
        assert!(!store.list_subscriptions().unwrap()[0].unread);
        // The same, followed by an attributed write before anything is read.
        store
            .conn
            .lock()
            .execute("DELETE FROM subscriptions", [])
            .unwrap();
        store.record_history(&track("b"), 1.0).unwrap();
        assert!(store.list_subscriptions().unwrap().is_empty());

        // Another connection commits while everything is cached here, once followed by a read
        // and once by a write of this connection.
        let other = ZefluxStore::open(&path).unwrap();
        for (id, name) in [("c", "Renamed"), ("d", "Renamed again")] {
            read_cached_lists(&store, 10);
            let before = read_cached_lists(&store, 10);
            other.record_history(&track(id), 3.0).unwrap();
            other.rename_playlist(&mix.id, name).unwrap();
            other.add_to_playlist(&mix.id, &track(id)).unwrap();
            if id == "d" {
                store.update_playback_position("a", 9.0).unwrap();
            }
            let after = read_cached_lists(&store, 10);
            assert_eq!(after, read_cached_lists(&other, 10));
            assert_eq!(after.0.len(), before.0.len() + 1);
            assert_eq!(after.2[0].name, name);
            assert_eq!(after.3[0].len(), before.3[0].len() + 1);
        }

        drop((store, other));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cached_history_keeps_sqlite_order_for_ties_clock_skew_and_partial_reads() {
        let store = ZefluxStore::open_in_memory().unwrap();
        for i in 0..8 {
            store.record_history(&track(&format!("t{i}")), 0.0).unwrap();
        }
        // The clock used to be ahead for one row and behind for another.
        store
            .conn
            .lock()
            .execute_batch(
                "UPDATE history SET played_at = played_at + 500 WHERE item_id = 't2';
                 UPDATE history SET played_at = played_at - 500 WHERE item_id = 't6';",
            )
            .unwrap();
        for limit in [1, 3, 8, 50] {
            store.list_history(limit).unwrap();
            store.record_history(&track("t4"), 1.0).unwrap();
            store.record_history(&track("t6"), 2.0).unwrap();
            store.update_playback_position("t2", 3.0).unwrap();
            store
                .record_history(&track(&format!("new{limit}")), 4.0)
                .unwrap();
            assert_cache_matches_database(&store, limit);
        }
        assert_eq!(store.list_history(50).unwrap().len(), 12);

        // A row whose key differs from the ID inside its JSON is a row of its own.
        store
            .conn
            .lock()
            .execute(
                "UPDATE history SET item_id = 'moved' WHERE item_id = 't1'",
                [],
            )
            .unwrap();
        store.list_history(50).unwrap();
        store.record_history(&track("t1"), 5.0).unwrap();
        assert_eq!(assert_cache_matches_database(&store, 50).0.len(), 13);
    }

    #[test]
    fn deletes_and_prunes_reach_cached_lists() {
        let store = ZefluxStore::open_in_memory().unwrap();
        for i in 0..6 {
            store.record_history(&track(&format!("t{i}")), 0.0).unwrap();
        }
        let mix = store.create_playlist("Mix", None).unwrap();
        store
            .append_playlist_items_dedup(&mix.id, &[track("a"), track("b")])
            .unwrap();
        read_cached_lists(&store, 10);
        read_cached_lists(&store, 10);

        assert_eq!(store.prune_history(4).unwrap(), 2);
        assert_eq!(assert_cache_matches_database(&store, 10).0.len(), 4);
        read_cached_lists(&store, 10);
        assert!(store.remove_history_item("t0").unwrap());
        assert_eq!(assert_cache_matches_database(&store, 10).0.len(), 3);
        read_cached_lists(&store, 10);
        store.clear_history().unwrap();
        assert!(store.list_history(10).unwrap().is_empty());
        store.record_history(&track("again"), 0.0).unwrap();
        assert_eq!(assert_cache_matches_database(&store, 10).0.len(), 1);

        // Tracks are kept for the playlist read last, never for the one read next.
        let other = store.create_playlist("Other", None).unwrap();
        store.add_to_playlist(&other.id, &track("c")).unwrap();
        for _ in 0..3 {
            assert_eq!(store.list_playlist_items(&mix.id).unwrap().len(), 2);
        }
        assert_eq!(store.list_playlist_items(&other.id).unwrap()[0].id, "c");
        for _ in 0..3 {
            store.list_playlist_items(&mix.id).unwrap();
        }
        assert!(store.delete_playlist(&mix.id).unwrap());
        assert_eq!(store.list_playlists().unwrap().len(), 1);
        assert!(store.list_playlist_items(&mix.id).unwrap().is_empty());
    }

    #[test]
    fn failed_writes_leave_cached_lists_matching_the_database() {
        let store = ZefluxStore::open_in_memory().unwrap();
        store.record_history(&track("a"), 1.0).unwrap();
        let mix = store.create_playlist("Mix", None).unwrap();
        store.add_to_playlist(&mix.id, &track("a")).unwrap();
        // The first trigger fails the commit of an insert that itself succeeded, the second
        // one a transaction that already changed rows.
        store
            .conn
            .lock()
            .execute_batch(
                "CREATE TABLE guard (
                     id TEXT REFERENCES playlists(id) DEFERRABLE INITIALLY DEFERRED
                 );
                 CREATE TRIGGER fail_commit AFTER INSERT ON history
                     BEGIN INSERT INTO guard VALUES ('missing'); END;
                 CREATE TRIGGER fail_insert BEFORE INSERT ON playlist_items
                     WHEN NEW.item_id = 'bad'
                     BEGIN SELECT RAISE(ABORT, 'rejected'); END;",
            )
            .unwrap();
        let before = read_cached_lists(&store, 10);
        read_cached_lists(&store, 10);

        assert!(store.record_history(&track("b"), 1.0).is_err());
        assert!(store
            .append_playlist_items_dedup(&mix.id, &[track("good"), track("bad")])
            .is_err());
        assert_eq!(assert_cache_matches_database(&store, 10), before);
    }

    #[test]
    fn repeated_subscription_upserts_write_only_changes_and_merge_like_sqlite() {
        let store = ZefluxStore::open_in_memory().unwrap();
        store.upsert_subscription(&channel("UC1", "Beta")).unwrap();
        store.upsert_subscription(&channel("UC2", "alpha")).unwrap();
        let before = store.list_subscriptions().unwrap();
        let changes = |store: &ZefluxStore| store.conn.lock().total_changes();

        let written = changes(&store);
        let mut sparse = channel("UC1", "Beta");
        sparse.handle = None;
        sparse.subscribed_at = 5;
        store.upsert_subscription(&sparse).unwrap();
        assert_eq!(changes(&store), written);
        assert_eq!(store.list_subscriptions().unwrap(), before);

        // Merged in place: a missing handle keeps the stored one.
        sparse.unread = false;
        sparse.avatar_url = Some("https://example.invalid/a.jpg".into());
        store.upsert_subscription(&sparse).unwrap();
        assert_eq!(changes(&store), written + 1);
        let merged = assert_cache_matches_database(&store, 0).1;
        assert_eq!(merged[1].handle.as_deref(), Some("@UC1"));
        assert_eq!(merged[1].subscribed_at, 1_700_000_000);
        assert!(!merged[1].unread);

        // A new name moves the row.
        read_cached_lists(&store, 0);
        store.upsert_subscription(&channel("UC1", "Aaron")).unwrap();
        assert_eq!(assert_cache_matches_database(&store, 0).1[0].name, "Aaron");
    }
}
