pub mod auth;
pub mod details;
pub mod download;
pub mod http;
pub mod innertube;
mod json;
pub mod local;
pub mod lyrics;
pub mod sponsorblock;
pub mod stream_relay;
pub mod sync;
pub mod text;
pub mod updater;
mod video_choice;
pub mod ytdlp;

use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use reqwest::header::HeaderMap;
use reqwest::Client;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::debug;
use zeflux_core::{
    AccountProfile, ChannelSubscription, ChannelVideoSort, LyricLine, MediaItem, MediaSource,
    PagedComments, SearchSort, SponsorSegment, UpdateProgress, UpdateRelease, VideoComment,
    VideoDetails, VideoQuality,
};

pub use auth::{
    build_cookie_header_for_origin, build_full_sapisid_authorization, build_innertube_auth_headers,
    build_sapisidhash, detect_ytdlp_python_interpreter, format_browser_cookie_error,
    format_native_cookie_fallback_error, merge_set_cookies_into_secrets, parse_account_menu_json,
    parse_cookie_header_or_curl_to_netscape, parse_netscape_cookies_txt, parse_shebang_python_line,
    sha1_hex, split_browser_spec, AccountIdentity, AuthManager, DeviceCodePollStatus,
    DeviceCodeSession, OAuthClientConfig, ParsedNetscapeCookies, TempCookieFile,
    YOUTUBE_MUSIC_ORIGIN, YOUTUBE_ORIGIN,
};
pub use details::{
    build_thumbnail_hd_candidates, is_valid_image_bytes, merge_player_details_json,
    parse_comments_page_json, parse_create_comment_response_json, parse_player_tags_json,
    parse_video_details_json, VideoDetailsClient,
};
pub use download::{
    build_native_ffmpeg_mux_args, build_ytdlp_download_args, extract_clen_from_url,
    parse_ytdlp_progress_line, plan_range_chunks, reveal_in_finder, sanitize_download_filename,
    DownloadManager, DownloadProgressUpdate, NATIVE_DOWNLOAD_CHUNK_BYTES,
};
pub use http::{
    build_http_client, configure_background_std_command, configure_background_tokio_command,
    is_valid_channel_id, is_valid_playlist_id, kill_process_group, sanitize_ytdlp_search_query,
    shared_http_client, validate_ytdlp_playlist_url, validate_ytdlp_target, ProcessGroupGuard,
    HTTP_CONNECT_TIMEOUT, HTTP_POOL_IDLE_TIMEOUT, HTTP_POOL_MAX_IDLE_PER_HOST,
    HTTP_REQUEST_TIMEOUT, MAX_RESPONSE_BYTES, MAX_SUBPROCESS_STDOUT_BYTES,
};
pub use innertube::{
    apply_channel_sort_fallback, build_gvs_reachability_range, canonical_16_9_thumbnail,
    extract_channel_sort_tokens, extract_continuation_token, extract_home_filter_chips,
    extract_playlist_id, extract_stream_url_expiry, has_playlist_error_alert,
    is_letterboxed_4_3_thumbnail, is_resolved_media_fresh, is_response_logged_in,
    is_stream_url_fresh, is_valid_video_id, parse_duration_text, parse_innertube_player_json,
    parse_visitor_data_json, parse_watch_next_up_next_json,
    parse_youtube_playlist_page_json, parse_youtube_url, search_sort_params,
    select_best_16_9_thumbnail, should_follow_lazy_continuation,
    stream_url_needs_reachability_probe, upgrade_thumbnail_url, watch_filter_search_spec,
    ChannelPageData, InnerTubeClient, PagedFeed, ParsedYouTubeUrl, ResolvedPlaylistPage,
    UpNextPage,
};
pub use local::{
    is_audio_file, is_supported_media_file, is_video_file, local_item_from_path_fallback,
    parse_filename_metadata, probe_local_file, scan_directory,
};
pub use lyrics::{
    clean_artist_name, clean_track_title, duration_matches_guard, parse_lrc, parse_webvtt,
    parse_youtube_json3, rank_caption_tracks, split_artist_title, LyricsClient,
    LRCLIB_MAX_DURATION_DRIFT_SEC,
};
pub use sponsorblock::{
    build_skip_segments_url, parse_sponsorblock_response, sha256_prefix_4, SponsorBlockClient,
};
pub use sync::{
    filter_inbox_items, is_youtube_short, merge_guide_and_channel_subscriptions,
    parse_account_subscriptions_json, parse_guide_subscriptions_json,
    parse_music_radio_up_next_json, parse_radio_next_json, parse_remote_playlists_json,
    AccountSyncClient, InboxItem, RemotePlaylist,
};
pub use text::{
    decode_html_entities, parse_count, sanitize_display_text, sanitize_multiline_text,
};
pub use updater::{
    expected_ytdlp_release_asset_name, expected_ytdlp_release_asset_name_for,
    is_trusted_github_url, sanitize_update_filename, select_update_candidate_from_json,
    select_ytdlp_sha256, write_and_verify_chunks, ParsedUpdateCandidate, UpdateApplyOutcome,
    UpdaterClient, GITHUB_LATEST_RELEASE_URL, LINUX_APPLY_SCRIPT, MACOS_APPLY_SCRIPT,
    MAX_UPDATE_ASSET_BYTES, UPDATE_DOWNLOAD_TIMEOUT, YTDLP_LATEST_DOWNLOAD_BASE,
    YTDLP_SHA256SUMS_URL,
};
pub use ytdlp::{
    build_playlist_ytdlp_args, build_resolve_attempt_plan, ffmpeg_location_dir, find_ffmpeg_binary,
    find_ffprobe_binary, find_ytdlp_binary, format_playlist_ytdlp_error, format_ytdlp_error,
    is_tool_available, parse_ytdlp_info_json, parse_ytdlp_info_json_with_max_height,
    prune_caption_tracks, resolved_ffmpeg_location, should_retry_ytdlp_error, CaptionTrack,
    ResolvedMedia, YtDlpAttempt, YtDlpResolver,
};

const STREAM_CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const STREAM_CACHE_MAX_ENTRIES: usize = 32;
const STREAM_EXPIRY_SAFETY_MARGIN_SEC: u64 = 5 * 60;
const MAX_CONCURRENT_PREFETCHES: usize = 2;

const METADATA_CACHE_TTL: Duration = Duration::from_secs(12 * 60);
const METADATA_CACHE_MAX_ENTRIES: usize = 24;

fn current_unix_timestamp_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct StreamCacheKey {
    video_id: String,
    max_video_height: Option<u32>,
    auth_epoch: u64,
}

#[derive(Clone)]
struct CachedStream {
    resolved: ResolvedMedia,
    fetched_at: Instant,
    last_accessed: Instant,
}

#[derive(Clone)]
enum InFlightStreamState {
    Pending,
    Done(std::result::Result<Arc<ResolvedMedia>, String>),
}

type InFlightStreamMap =
    Arc<Mutex<HashMap<StreamCacheKey, tokio::sync::watch::Receiver<InFlightStreamState>>>>;

struct InFlightCleanupGuard {
    map: InFlightStreamMap,
    key: Option<StreamCacheKey>,
    tx: Option<tokio::sync::watch::Sender<InFlightStreamState>>,
}

impl InFlightCleanupGuard {
    fn complete(mut self, state: InFlightStreamState) {
        if let Some(key) = self.key.take() {
            self.map.lock().remove(&key);
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(state);
        }
    }
}

impl Drop for InFlightCleanupGuard {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            self.map.lock().remove(&key);
        }
        drop(self.tx.take());
    }
}

struct TimedCacheEntry<V> {
    value: V,
    inserted_at: Instant,
    last_accessed: Instant,
}

struct BoundedTtlCache<K, V> {
    entries: HashMap<K, TimedCacheEntry<V>>,
    max_entries: usize,
    ttl: Duration,
}

impl<K: Eq + Hash + Clone, V: Clone> BoundedTtlCache<K, V> {
    fn new(max_entries: usize, ttl: Duration) -> Self {
        Self {
            entries: HashMap::new(),
            max_entries: max_entries.max(1),
            ttl,
        }
    }

    fn get(&mut self, key: &K) -> Option<V> {
        let is_fresh = self
            .entries
            .get(key)
            .is_some_and(|e| e.inserted_at.elapsed() < self.ttl);
        if !is_fresh {
            self.entries.remove(key);
            return None;
        }
        let entry = self.entries.get_mut(key)?;
        entry.last_accessed = Instant::now();
        Some(entry.value.clone())
    }

    fn insert(&mut self, key: K, value: V) {
        let ttl = self.ttl;
        self.entries.retain(|_, v| v.inserted_at.elapsed() < ttl);
        let now = Instant::now();
        self.entries.insert(
            key,
            TimedCacheEntry {
                value,
                inserted_at: now,
                last_accessed: now,
            },
        );
        while self.entries.len() > self.max_entries {
            if let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_accessed)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&oldest_key);
            } else {
                break;
            }
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    fn purge_expired_and_shrink(&mut self) {
        let ttl = self.ttl;
        self.entries.retain(|_, v| v.inserted_at.elapsed() < ttl);
        self.entries.shrink_to_fit();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Clone, Debug, Default)]
struct CachedChannelSortMeta {
    sort_tokens: HashMap<ChannelVideoSort, String>,
    header_avatar: Option<String>,
}

/// Unified, cheaply cloneable facade for Zeflux's YouTube, YouTube Music, SponsorBlock,
/// LRCLIB synced lyrics, and local media discovery pipelines.
#[derive(Clone)]
pub struct ZefluxYt {
    http: Client,
    innertube: InnerTubeClient,
    ytdlp: YtDlpResolver,
    sponsorblock: SponsorBlockClient,
    lyrics: LyricsClient,
    sync: AccountSyncClient,
    details: VideoDetailsClient,
    updater: UpdaterClient,
    auth: Arc<RwLock<Option<AuthManager>>>,
    auth_epoch: Arc<AtomicU64>,
    stream_cache: Arc<RwLock<HashMap<StreamCacheKey, CachedStream>>>,
    in_flight_streams: InFlightStreamMap,
    prefetch_semaphore: Arc<tokio::sync::Semaphore>,
    details_cache: Arc<RwLock<BoundedTtlCache<(String, u64), VideoDetails>>>,
    sponsor_cache: Arc<RwLock<BoundedTtlCache<String, Vec<SponsorSegment>>>>,
    lyrics_cache: Arc<RwLock<BoundedTtlCache<String, Vec<LyricLine>>>>,
    channel_sort_cache: Arc<RwLock<BoundedTtlCache<(String, u64), CachedChannelSortMeta>>>,
}

impl Default for ZefluxYt {
    fn default() -> Self {
        Self::new()
    }
}

impl ZefluxYt {
    pub fn new() -> Self {
        let shared_http = shared_http_client();

        let ytdlp = YtDlpResolver::new();
        Self {
            http: shared_http.clone(),
            innertube: InnerTubeClient::with_components(shared_http.clone(), ytdlp.clone()),
            ytdlp,
            sponsorblock: SponsorBlockClient::with_client(shared_http.clone()),
            lyrics: LyricsClient::with_client(shared_http.clone()),
            sync: AccountSyncClient::new(shared_http.clone()),
            details: VideoDetailsClient::new(shared_http.clone()),
            updater: UpdaterClient::new(shared_http),
            auth: Arc::new(RwLock::new(None)),
            auth_epoch: Arc::new(AtomicU64::new(0)),
            stream_cache: Arc::new(RwLock::new(HashMap::new())),
            in_flight_streams: Arc::new(Mutex::new(HashMap::new())),
            prefetch_semaphore: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_PREFETCHES)),
            details_cache: Arc::new(RwLock::new(BoundedTtlCache::new(
                METADATA_CACHE_MAX_ENTRIES,
                METADATA_CACHE_TTL,
            ))),
            sponsor_cache: Arc::new(RwLock::new(BoundedTtlCache::new(
                METADATA_CACHE_MAX_ENTRIES,
                METADATA_CACHE_TTL,
            ))),
            lyrics_cache: Arc::new(RwLock::new(BoundedTtlCache::new(
                METADATA_CACHE_MAX_ENTRIES,
                METADATA_CACHE_TTL,
            ))),
            channel_sort_cache: Arc::new(RwLock::new(BoundedTtlCache::new(
                METADATA_CACHE_MAX_ENTRIES,
                METADATA_CACHE_TTL,
            ))),
        }
    }

    /// Create a `ZefluxYt` wired to an `AuthManager` for personalized feeds, Premium stream
    /// bitrate unlock, Two-Way Sync, Auto-Radio, and Smart Subscription Inbox.
    pub fn with_auth(auth: AuthManager) -> Self {
        let client = Self::new();
        client.set_auth(auth);
        client
    }

    /// Attach or replace the active `AuthManager` (visible immediately across all clones).
    pub fn set_auth(&self, auth: AuthManager) {
        *self.auth.write() = Some(auth);
        self.innertube.invalidate_home_filter_chips();
        self.invalidate_stream_cache();
    }

    /// Update the InnerTube `hl` language hint across Watch, Listen, Sync and Info clients.
    pub fn set_locale_hl(&self, hl: &str) {
        self.innertube.set_locale_hl(hl);
        self.sync.set_locale_hl(hl);
        self.details.set_locale_hl(hl);
        self.details_cache.write().clear();
        self.innertube.invalidate_home_filter_chips();
    }

    /// Return the single shared HTTP/2 connection pool used by all `ZefluxYt` sub-clients.
    pub fn http_client(&self) -> Client {
        self.http.clone()
    }

    /// Return the attached `AuthManager`, if configured.
    pub fn auth(&self) -> Option<AuthManager> {
        self.auth.read().clone()
    }

    /// Sign in using pasted cookie text (`cookies.txt`, raw `Cookie:` header, Bash cURL, or
    /// Windows CMD cURL) via the attached `AuthManager`.
    pub async fn sign_in_with_cookie_text(&self, raw_input: &str) -> Result<AccountProfile> {
        let auth = self
            .auth
            .read()
            .clone()
            .ok_or_else(|| anyhow::anyhow!("No AuthManager configured"))?;
        auth.sign_in_with_cookie_text(raw_input).await
    }

    pub fn innertube(&self) -> &InnerTubeClient {
        &self.innertube
    }

    pub fn ytdlp(&self) -> &YtDlpResolver {
        &self.ytdlp
    }

    pub fn sponsorblock(&self) -> &SponsorBlockClient {
        &self.sponsorblock
    }

    pub fn lyrics(&self) -> &LyricsClient {
        &self.lyrics
    }

    pub fn sync_client(&self) -> &AccountSyncClient {
        &self.sync
    }

    pub fn details_client(&self) -> &VideoDetailsClient {
        &self.details
    }

    pub fn updater_client(&self) -> &UpdaterClient {
        &self.updater
    }

    fn auth_headers(&self, origin: &str) -> HeaderMap {
        self.auth
            .read()
            .as_ref()
            .map(|a| a.auth_headers_for_origin(origin))
            .unwrap_or_default()
    }

    /// Real-time YouTube or YouTube Music search (injects auth headers when signed in & not Incognito).
    pub async fn search(&self, query: &str, music_only: bool) -> Result<Vec<MediaItem>> {
        Ok(self
            .search_paged_with_sort(query, music_only, SearchSort::Relevance, None)
            .await?
            .items)
    }

    /// Real-time YouTube search with server-side `SearchSort` (`Relevance`, `UploadDate`,
    /// `ViewCount`) and immediate client-side duration ordering for `DurationDesc`/`DurationAsc`.
    pub async fn search_with_sort(&self, query: &str, sort: SearchSort) -> Result<Vec<MediaItem>> {
        let headers = self.auth_headers(YOUTUBE_ORIGIN);
        self.innertube
            .search_with_sort_and_headers(query, sort, &headers)
            .await
    }

    /// Paginated real-time YouTube or YouTube Music search for Infinite Scroll.
    pub async fn search_paged(
        &self,
        query: &str,
        music_only: bool,
        continuation: Option<&str>,
    ) -> Result<PagedFeed> {
        self.search_paged_with_sort(query, music_only, SearchSort::Relevance, continuation)
            .await
    }

    /// Paginated real-time YouTube or YouTube Music search with server-side `SearchSort`
    /// (`UploadDate` -> `CAISAhAB`, `ViewCount` -> `CAMSAhAB`, others -> `EgIQAQ%3D%3D`).
    pub async fn search_paged_with_sort(
        &self,
        query: &str,
        music_only: bool,
        sort: SearchSort,
        continuation: Option<&str>,
    ) -> Result<PagedFeed> {
        let origin = if music_only {
            YOUTUBE_MUSIC_ORIGIN
        } else {
            YOUTUBE_ORIGIN
        };
        let headers = self.auth_headers(origin);
        self.innertube
            .search_paged_with_sort_and_headers(query, music_only, sort, continuation, &headers)
            .await
    }

    /// Fetch the live Watch Home video feed (personalized `FEwhat_to_watch` when signed in & not Incognito).
    pub async fn fetch_watch_feed(&self) -> Result<Vec<MediaItem>> {
        Ok(self.fetch_watch_feed_paged(None).await?.items)
    }

    /// Paginated Watch Home feed for Infinite Scroll (supports InnerTube continuation + automatic
    /// browser cookie refresh when YouTube reports `logged_in == 0`).
    pub async fn fetch_watch_feed_paged(&self, continuation: Option<&str>) -> Result<PagedFeed> {
        let auth_mgr = self.auth.read().clone();
        self.innertube
            .fetch_watch_feed_paged_with_auth(continuation, auth_mgr.as_ref())
            .await
    }

    /// Paginated server-backed Watch Filter feed:
    /// - `0` (`All` / `Tất cả`): `fetch_watch_feed_paged(continuation)`
    /// - `1` (`Music` / `Âm nhạc`): account-personalized Watch Music chip / YT Music Home (`is_music = true`)
    /// - `2` (`Live` / `Trực tiếp`): account-personalized Watch Live chip / subscribed live streams (`is_live = true`)
    /// - `3` (`Long` / `Video dài`): account-personalized long-form videos (`>= 20 min`) from Watch Home
    pub async fn fetch_watch_filter_feed_paged(
        &self,
        filter_idx: usize,
        continuation: Option<&str>,
    ) -> Result<PagedFeed> {
        let auth_mgr = self.auth.read().clone();
        self.innertube
            .fetch_watch_filter_feed_paged_with_auth(filter_idx, continuation, auth_mgr.as_ref())
            .await
    }

    /// Fetch the live Listen Home music feed (personalized `FEmusic_home` Supermix/Quick Picks when signed in & not Incognito).
    pub async fn fetch_listen_feed(&self) -> Result<Vec<MediaItem>> {
        Ok(self.fetch_listen_feed_paged(None).await?.items)
    }

    /// Paginated Listen Home feed for Infinite Scroll (`WEB_REMIX` continuation + automatic
    /// browser cookie refresh when YouTube Music reports `logged_in == 0`).
    pub async fn fetch_listen_feed_paged(&self, continuation: Option<&str>) -> Result<PagedFeed> {
        let auth_mgr = self.auth.read().clone();
        self.innertube
            .fetch_listen_feed_paged_with_auth(continuation, auth_mgr.as_ref())
            .await
    }

    /// Fetch paginated videos for a real YouTube channel (`browseId: UC...` Videos tab
    /// with continuation support, falling back cleanly to channel-name search).
    /// Automatically backfills `channel_avatar_url` from the channel header or stored subscription.
    pub async fn fetch_channel_videos_paged(
        &self,
        channel_id: &str,
        channel_name: &str,
        continuation: Option<&str>,
    ) -> Result<PagedFeed> {
        Ok(self
            .fetch_channel_videos_paged_with_sort(
                channel_id,
                channel_name,
                ChannelVideoSort::Latest,
                continuation,
            )
            .await?
            .into_paged_feed())
    }

    /// Fetch paginated videos for a real YouTube channel with server-side sort chips
    /// (`Latest`, `Popular`, `Oldest`), returning `ChannelPageData { items, continuation, sort_tokens }`.
    ///
    /// Caches parsed sort chip tokens + header avatar in a bounded 12-minute TTL cache so
    /// switching `Latest -> Popular / Oldest` completes in a single HTTP request, and falls back
    /// gracefully to client-side `ViewsDesc`/reversed order if YouTube omits chips on tiny channels.
    pub async fn fetch_channel_videos_paged_with_sort(
        &self,
        channel_id: &str,
        channel_name: &str,
        sort: ChannelVideoSort,
        continuation: Option<&str>,
    ) -> Result<ChannelPageData> {
        let auth_mgr = self.auth.read().clone();
        let auth_epoch = self.effective_auth_epoch(auth_mgr.as_ref());
        let headers = auth_mgr
            .as_ref()
            .map(|a| a.auth_headers_for_origin(YOUTUBE_ORIGIN))
            .unwrap_or_default();

        let cid = channel_id.trim();
        let cache_key = (!cid.is_empty()).then(|| (cid.to_string(), auth_epoch));
        let cached_meta = cache_key
            .as_ref()
            .and_then(|key| self.channel_sort_cache.write().get(key));

        let hint = innertube::ChannelSortHint {
            sort_tokens: cached_meta.as_ref().map(|m| &m.sort_tokens),
            header_avatar: cached_meta
                .as_ref()
                .and_then(|m| m.header_avatar.as_deref()),
        };

        let mut page = self
            .innertube
            .fetch_channel_videos_paged_with_sort_hint(
                channel_id,
                channel_name,
                sort,
                continuation,
                hint,
                &headers,
            )
            .await?;

        // Backfill missing channel_avatar_url from local subscription record if available.
        let sub_avatar = auth_mgr
            .as_ref()
            .and_then(|a| a.store().list_subscriptions().ok())
            .and_then(|subs| {
                subs.into_iter()
                    .find(|s| s.channel_id == channel_id)
                    .and_then(|s| s.avatar_url)
            });
        if let Some(av) = sub_avatar {
            for item in &mut page.items {
                if item.channel_avatar_url.is_none() {
                    item.channel_avatar_url = Some(av.clone());
                }
            }
        }

        if let Some(key) = cache_key {
            let discovered_avatar = page
                .items
                .iter()
                .find_map(|i| i.channel_avatar_url.clone())
                .or_else(|| cached_meta.as_ref().and_then(|m| m.header_avatar.clone()));
            let merged_tokens = if !page.sort_tokens.is_empty() {
                page.sort_tokens.clone()
            } else {
                cached_meta
                    .as_ref()
                    .map(|m| m.sort_tokens.clone())
                    .unwrap_or_default()
            };
            if !merged_tokens.is_empty() || discovered_avatar.is_some() {
                self.channel_sort_cache.write().insert(
                    key,
                    CachedChannelSortMeta {
                        sort_tokens: merged_tokens,
                        header_avatar: discovered_avatar,
                    },
                );
            }
        }

        Ok(page)
    }

    /// Resolve a YouTube video ID or URL into adaptive audio/video streams, chapters, and metadata.
    /// Uses the 30-minute bounded LRU cache + in-flight deduplication, tries the native Rust
    /// InnerTube `ANDROID_VR` `/youtubei/v1/player` fast-path (`~0.4–0.5s`) first, and seamlessly
    /// falls back to `yt-dlp` (with transient `0600` account cookies when signed in & not Incognito)
    /// for private, age-gated, or live HLS streams.
    pub async fn resolve_stream(&self, video_id_or_url: &str) -> Result<ResolvedMedia> {
        let max_height = self
            .auth
            .read()
            .as_ref()
            .and_then(|a| a.store().load_app_settings().ok())
            .map(|s| s.preferred_video_quality.max_height());
        self.resolve_stream_inner(video_id_or_url, max_height).await
    }

    /// Resolve a YouTube stream with an explicit `VideoQuality` preference (`Hd720p`/`Auto1080p`/`Max4k`).
    pub async fn resolve_stream_with_quality(
        &self,
        video_id_or_url: &str,
        quality: VideoQuality,
    ) -> Result<ResolvedMedia> {
        self.resolve_stream_inner(video_id_or_url, Some(quality.max_height()))
            .await
    }

    /// Directly invoke the pure-Rust multi-client InnerTube `/youtubei/v1/player` cascade
    /// (`ANDROID_VR` -> `IOS` incl. live `hlsManifestUrl` -> authenticated `/player` when signed in)
    /// without invoking `yt-dlp`.
    pub async fn resolve_stream_innertube_fast(
        &self,
        video_id: &str,
        max_video_height: Option<u32>,
    ) -> Result<ResolvedMedia> {
        let headers = self.auth_headers(YOUTUBE_ORIGIN);
        self.innertube
            .resolve_stream_innertube_cascade(video_id, max_video_height, &headers)
            .await
    }

    /// Warm the bounded stream URL cache in the background for an upcoming track.
    /// - Short-circuits in O(1) if already cached or already resolving.
    /// - Strictly bounded to `MAX_CONCURRENT_PREFETCHES` (`2`) concurrent speculative requests
    ///   so rapid queue/playlist changes never trigger a network/RAM spike.
    /// - Concurrent `resolve_stream*` calls for the same key automatically join this in-flight
    ///   resolution instead of issuing a duplicate network request.
    pub async fn prefetch_stream(&self, video_id: &str, max_video_height: Option<u32>) {
        let trimmed = video_id.trim();
        if trimmed.is_empty() {
            return;
        }
        let base_id = parse_youtube_url(trimmed)
            .and_then(|p| p.video_id)
            .unwrap_or_else(|| trimmed.to_string());
        let auth_mgr = self.auth.read().clone();
        let key = StreamCacheKey {
            video_id: base_id,
            max_video_height,
            auth_epoch: self.effective_auth_epoch(auth_mgr.as_ref()),
        };
        if self.get_cached_stream(&key).is_some()
            || self.in_flight_streams.lock().contains_key(&key)
        {
            return;
        }
        let Ok(_permit) = self.prefetch_semaphore.clone().try_acquire_owned() else {
            debug!("Skipping speculative prefetch for '{trimmed}': max concurrent prefetches active");
            return;
        };
        if let Err(err) = self.resolve_stream_inner(trimmed, max_video_height).await {
            debug!("Background stream prefetch skipped for '{trimmed}': {err}");
        }
    }

    fn effective_auth_epoch(&self, auth_mgr: Option<&AuthManager>) -> u64 {
        let base_epoch = self.auth_epoch.load(Ordering::Relaxed);
        let mut hasher = DefaultHasher::new();
        base_epoch.hash(&mut hasher);
        if let Some(auth) = auth_mgr {
            let incognito = auth.is_incognito();
            incognito.hash(&mut hasher);
            if !incognito {
                if let Some(acct) = auth.active_account() {
                    acct.id.hash(&mut hasher);
                    acct.is_premium.hash(&mut hasher);
                }
                auth.active_secrets().is_some().hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    async fn resolve_stream_inner(
        &self,
        video_id_or_url: &str,
        max_video_height: Option<u32>,
    ) -> Result<ResolvedMedia> {
        let base_id = parse_youtube_url(video_id_or_url)
            .and_then(|p| p.video_id)
            .unwrap_or_else(|| video_id_or_url.trim().to_string());
        let auth_mgr = self.auth.read().clone();
        let raw_epoch_before = self.auth_epoch.load(Ordering::Relaxed);
        let key = StreamCacheKey {
            video_id: base_id.clone(),
            max_video_height,
            auth_epoch: self.effective_auth_epoch(auth_mgr.as_ref()),
        };

        // At most 2 attempts in case an in-flight leader task is cancelled before finishing.
        for _ in 0..2 {
            if let Some(hit) = self.get_cached_stream(&key) {
                return Ok(hit);
            }

            let maybe_waiter = {
                let mut map = self.in_flight_streams.lock();
                if let Some(hit) = self.get_cached_stream(&key) {
                    return Ok(hit);
                }
                if let Some(existing_rx) = map.get(&key).cloned() {
                    Ok(existing_rx)
                } else {
                    let (tx, rx) = tokio::sync::watch::channel(InFlightStreamState::Pending);
                    map.insert(key.clone(), rx);
                    Err(InFlightCleanupGuard {
                        map: Arc::clone(&self.in_flight_streams),
                        key: Some(key.clone()),
                        tx: Some(tx),
                    })
                }
            };

            match maybe_waiter {
                Ok(mut rx) => {
                    match rx
                        .wait_for(|state| !matches!(state, InFlightStreamState::Pending))
                        .await
                    {
                        Ok(state) => match &*state {
                            InFlightStreamState::Done(Ok(resolved)) => {
                                return Ok((**resolved).clone());
                            }
                            InFlightStreamState::Done(Err(msg)) => {
                                return Err(anyhow::anyhow!("{msg}"));
                            }
                            InFlightStreamState::Pending => continue,
                        },
                        Err(_) => {
                            // Leader task was dropped/cancelled; retry and become the new leader.
                            continue;
                        }
                    }
                }
                Err(guard) => {
                    let result = self
                        .resolve_stream_uncached(
                            video_id_or_url,
                            &base_id,
                            max_video_height,
                            auth_mgr.as_ref(),
                        )
                        .await;
                    match result {
                        Ok(resolved) => {
                            if self.auth_epoch.load(Ordering::Relaxed) == raw_epoch_before {
                                self.put_cached_stream(key.clone(), resolved.clone());
                            }
                            guard.complete(InFlightStreamState::Done(Ok(Arc::new(
                                resolved.clone(),
                            ))));
                            return Ok(resolved);
                        }
                        Err(err) => {
                            let msg = err.to_string();
                            guard.complete(InFlightStreamState::Done(Err(msg)));
                            return Err(err);
                        }
                    }
                }
            }
        }

        // Fallback if repeated leader cancellations occurred under extreme contention.
        self.resolve_stream_uncached(
            video_id_or_url,
            &base_id,
            max_video_height,
            auth_mgr.as_ref(),
        )
        .await
    }

    async fn resolve_stream_uncached(
        &self,
        video_id_or_url: &str,
        base_id: &str,
        max_video_height: Option<u32>,
        auth_mgr: Option<&AuthManager>,
    ) -> Result<ResolvedMedia> {
        let auth_headers = auth_mgr
            .map(|a| a.auth_headers_for_origin(YOUTUBE_ORIGIN))
            .unwrap_or_default();

        // 1. Pure-Rust Multi-Client InnerTube `/player` cascade:
        //    ANDROID_VR (~370ms) -> IOS (+ live hlsManifestUrl) -> Authenticated /player (private/age-gated/Premium).
        let native_err = if is_valid_video_id(base_id) {
            match self
                .innertube
                .resolve_stream_innertube_cascade(base_id, max_video_height, &auth_headers)
                .await
            {
                Ok(resolved) => return Ok(resolved),
                Err(err) => {
                    debug!(
                        "Pure-Rust InnerTube cascade failed for '{base_id}': {err}"
                    );
                    Some(err)
                }
            }
        } else {
            None
        };

        // 2. Optional yt-dlp fallback — ONLY invoked when `yt-dlp` is actually installed on disk.
        if !zeflux_core::is_managed_tool_available("yt-dlp") {
            let reason = native_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "Unsupported stream URL".to_string());
            return Err(anyhow::anyhow!(
                "Could not play this video with the native engine ({reason}). If it is private or age-restricted, refresh your YouTube sign-in or install optional yt-dlp in Settings."
            ));
        }

        // Materialize transient 0600 temp cookies for optional yt-dlp (wiped immediately on drop!).
        let is_premium = auth_mgr
            .filter(|a| !a.is_incognito())
            .and_then(|a| a.active_account())
            .is_some_and(|acct| acct.is_premium);
        let temp_cookies = auth_mgr.and_then(|a| a.materialize_temp_cookies_for_ytdlp());
        let cookies_path = temp_cookies.as_ref().map(|c| c.path());

        let resolved = self
            .ytdlp
            .resolve_stream_with_policy(
                video_id_or_url,
                cookies_path,
                is_premium,
                max_video_height,
            )
            .await?;
        drop(temp_cookies);
        Ok(resolved)
    }

    /// Fetch a curated YouTube Music Auto-Mix / Start Radio queue (`RDAMVM<video_id>`).
    pub async fn fetch_radio_queue(
        &self,
        video_id: &str,
        limit: usize,
    ) -> Result<Vec<MediaItem>> {
        let auth_mgr = self.auth.read().clone();
        self.sync
            .fetch_radio_queue(video_id, limit, auth_mgr.as_ref())
            .await
    }

    /// Fetch paginated Smart Up Next / Autoplay recommendations for the active track:
    /// - `prefer_music == true` (Music / Audio Studio): YouTube Music Auto-Mix Radio
    ///   (`RDAMVM<video_id>` + `nextRadioContinuationData` / `seed:<vid>` continuation),
    ///   gracefully falling back to Watch Next if Music Radio returns empty for non-music videos.
    /// - `prefer_music == false` (Video / Watch / Cinema): InnerTube WEB `/next` Watch Next
    ///   `secondaryResults` (`lockupViewModel` + `compactVideoRenderer` + `continuationItemRenderer`).
    pub async fn fetch_up_next_recommendations(
        &self,
        video_id: &str,
        prefer_music: bool,
        continuation: Option<&str>,
        limit: usize,
    ) -> Result<UpNextPage> {
        let effective_limit = limit.clamp(1, 50);
        let auth_mgr = self.auth.read().clone();
        if prefer_music {
            let music_res = self
                .sync
                .fetch_radio_up_next(video_id, continuation, effective_limit, auth_mgr.as_ref())
                .await;
            match music_res {
                Ok(page) if !page.items.is_empty() || continuation.is_some() => return Ok(page),
                Ok(_) | Err(_) if continuation.is_none() => {
                    // Fallback to Watch Next when a non-music video is played in Audio Studio.
                    return self
                        .innertube
                        .fetch_watch_next_up_next_with_auth(
                            video_id,
                            None,
                            effective_limit,
                            auth_mgr.as_ref(),
                        )
                        .await;
                }
                Ok(page) => return Ok(page),
                Err(err) => return Err(err),
            }
        }

        self.innertube
            .fetch_watch_next_up_next_with_auth(
                video_id,
                continuation,
                effective_limit,
                auth_mgr.as_ref(),
            )
            .await
    }

    /// Fetch Smart Subscription Inbox uploads (`FEsubscriptions`) with Shorts filtering and seen state.
    pub async fn fetch_subscription_inbox(&self, filter_shorts: bool) -> Result<Vec<InboxItem>> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(Vec::new());
        };
        self.sync
            .fetch_subscription_inbox(&auth, filter_shorts)
            .await
    }

    /// Paginated Smart Subscription Inbox (`FEsubscriptions` continuation) for Infinite Scroll.
    pub async fn fetch_subscription_inbox_paged(
        &self,
        filter_shorts: bool,
        continuation: Option<&str>,
    ) -> Result<(Vec<InboxItem>, Option<String>)> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok((Vec::new(), None));
        };
        self.sync
            .fetch_subscription_inbox_paged(&auth, filter_shorts, continuation)
            .await
    }

    /// Mark a video as seen inside the active account's Smart Subscription Inbox.
    pub fn mark_inbox_seen(&self, video_id: &str) -> Result<()> {
        if let Some(auth) = self.auth.read().clone() {
            if let Some(acct) = auth.active_account() {
                auth.store().mark_inbox_seen(&acct.id, video_id)?;
            }
        }
        Ok(())
    }

    /// Fetch the signed-in user's YouTube Watch Later playlist (`VLWL`).
    pub async fn fetch_watch_later(&self) -> Result<Vec<MediaItem>> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(Vec::new());
        };
        self.sync.fetch_watch_later(&auth).await
    }

    /// Fetch the signed-in user's YouTube Music Liked Songs (`VLLM`).
    pub async fn fetch_liked_music(&self) -> Result<Vec<MediaItem>> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(Vec::new());
        };
        self.sync.fetch_liked_music(&auth).await
    }

    /// Fetch the signed-in user's YouTube & YouTube Music playlists.
    pub async fn fetch_user_playlists(&self) -> Result<Vec<RemotePlaylist>> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(Vec::new());
        };
        self.sync.fetch_user_playlists(&auth).await
    }

    /// Fetch the signed-in user's YouTube channel subscriptions.
    pub async fn fetch_account_subscriptions(&self) -> Result<Vec<ChannelSubscription>> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(Vec::new());
        };
        self.sync.fetch_account_subscriptions(&auth).await
    }

    /// Two-way Like / Remove Like sync (no-op when Incognito or signed out).
    pub async fn set_like_status(&self, video_id: &str, liked: bool) -> Result<bool> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(false);
        };
        self.sync.set_like_status(&auth, video_id, liked).await
    }

    /// Two-way Subscribe / Unsubscribe sync (no-op when Incognito or signed out).
    pub async fn set_subscription(&self, channel_id: &str, subscribed: bool) -> Result<bool> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(false);
        };
        self.sync
            .set_subscription(&auth, channel_id, subscribed)
            .await
    }

    /// Two-way Add to YouTube Playlist sync (no-op when Incognito or signed out).
    pub async fn add_to_youtube_playlist(
        &self,
        playlist_id: &str,
        video_id: &str,
    ) -> Result<bool> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(false);
        };
        self.sync
            .add_to_youtube_playlist(&auth, playlist_id, video_id)
            .await
    }

    /// Cross-Device Resume watchtime report (no-op when Incognito, signed out, or history sync disabled).
    pub async fn report_playback_progress(
        &self,
        video_id: &str,
        position_sec: f64,
        duration_sec: f64,
    ) -> Result<bool> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(false);
        };
        self.sync
            .report_playback_progress(&auth, video_id, position_sec, duration_sec)
            .await
    }

    /// Resolve a YouTube playlist URL into `Vec<MediaItem>` via optional `yt-dlp`
    /// (passing transient `0600` account cookies when signed in & not Incognito).
    pub async fn resolve_playlist(
        &self,
        playlist_url: &str,
        max_items: usize,
        is_music: bool,
    ) -> Result<Vec<MediaItem>> {
        let auth_mgr = self.auth.read().clone();
        let temp_cookies = auth_mgr
            .as_ref()
            .and_then(|a| a.materialize_temp_cookies_for_ytdlp());
        let cookies_path = temp_cookies.as_ref().map(|c| c.path());
        let items = self
            .ytdlp
            .resolve_playlist_with_cookies(playlist_url, max_items, is_music, cookies_path)
            .await?;
        drop(temp_cookies);
        Ok(items)
    }

    /// Fast InnerTube YouTube / YouTube Music playlist page fetcher (`VL<playlist_id>` +
    /// continuation hops up to `max_items`, e.g. `200/page`):
    /// 1. Tries authenticated `WEB` (`/browse` with `YOUTUBE_ORIGIN`)
    /// 2. Tries authenticated `WEB_REMIX` (`music.youtube.com/youtubei/v1/browse` with `YOUTUBE_MUSIC_ORIGIN`)
    /// 3. Returns genuinely empty playlists (`!title.is_empty()` with `0` items) cleanly without error
    /// 4. Falls back to `yt-dlp --cookies` ONLY if InnerTube found no playlist header AND `yt-dlp` is installed.
    pub async fn fetch_youtube_playlist_page(
        &self,
        playlist_id_or_url: &str,
        continuation: Option<&str>,
        max_items: usize,
    ) -> Result<ResolvedPlaylistPage> {
        let web_headers = self.auth_headers(YOUTUBE_ORIGIN);
        let music_headers = self.auth_headers(YOUTUBE_MUSIC_ORIGIN);
        let initial_is_none = continuation
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none();
        let cap = max_items.clamp(1, 500);

        let (mut combined, has_valid_header, is_music_hint) = self
            .innertube
            .fetch_youtube_playlist_innertube(
                playlist_id_or_url,
                continuation,
                cap,
                &web_headers,
                &music_headers,
            )
            .await?;

        if initial_is_none && combined.items.is_empty() && !has_valid_header {
            if zeflux_core::is_managed_tool_available("yt-dlp") {
                let auth_mgr = self.auth.read().clone();
                let temp_cookies = auth_mgr
                    .as_ref()
                    .and_then(|a| a.materialize_temp_cookies_for_ytdlp());
                let cookies_path = temp_cookies.as_ref().map(|c| c.path());
                let canonical_url = if is_music_hint {
                    format!(
                        "https://music.youtube.com/playlist?list={}",
                        combined.playlist_id
                    )
                } else {
                    format!(
                        "https://www.youtube.com/playlist?list={}",
                        combined.playlist_id
                    )
                };
                let fallback_items = self
                    .ytdlp
                    .resolve_playlist_with_cookies(&canonical_url, cap, is_music_hint, cookies_path)
                    .await?;
                drop(temp_cookies);
                if combined.thumbnail_url.is_none() {
                    combined.thumbnail_url = fallback_items
                        .first()
                        .and_then(|i| i.thumbnail_url.clone());
                }
                combined.items = fallback_items;
                combined.continuation = None;
            } else {
                return Err(anyhow::anyhow!(
                    "This playlist is private, empty, or unavailable. If it's a private playlist, try refreshing your YouTube sign-in (or install optional yt-dlp in Settings)."
                ));
            }
        }

        if combined.title.is_empty() {
            combined.title = format!("YouTube Playlist ({})", combined.playlist_id);
        }
        if combined.thumbnail_url.is_none() {
            combined.thumbnail_url = combined.items.first().and_then(|i| i.thumbnail_url.clone());
        }

        Ok(combined)
    }

    /// Resolve playable stream formats and chapters for any `MediaItem` (YouTube or LocalFile).
    pub async fn resolve_media_item(&self, item: &MediaItem) -> Result<MediaItem> {
        match &item.source {
            MediaSource::YouTube(video_id) => {
                let mut resolved = self.resolve_stream(video_id).await?.item;
                if item.is_music {
                    resolved.is_music = true;
                }
                if resolved.thumbnail_url.is_none() {
                    resolved.thumbnail_url = item.thumbnail_url.clone();
                }
                Ok(resolved)
            }
            MediaSource::LocalFile(path) => probe_local_file(path).await,
        }
    }

    /// Fetch privacy-preserving SponsorBlock skip segments (empty Vec on 404/offline),
    /// backed by a bounded 12-minute micro-cache (`0 ms` on replay).
    pub async fn fetch_sponsor_segments(&self, video_id: &str) -> Vec<SponsorSegment> {
        let key = video_id.trim().to_string();
        if key.is_empty() {
            return Vec::new();
        }
        if let Some(hit) = self.sponsor_cache.write().get(&key) {
            return hit;
        }
        let segments = self.sponsorblock.fetch_segments(&key).await;
        self.sponsor_cache.write().insert(key, segments.clone());
        segments
    }

    /// Fetch full video details (views, likes, publish date, channel avatar & subscriber count,
    /// multiline description, tags/keywords, HD thumbnail URL, and comments continuation + sort tokens),
    /// backed by a bounded 12-minute micro-cache (`0 ms` when re-opening Info).
    pub async fn fetch_video_details(&self, video_id: &str) -> Result<VideoDetails> {
        let auth_mgr = self.auth.read().clone();
        let raw_epoch_before = self.auth_epoch.load(Ordering::Relaxed);
        let cache_key = (
            video_id.trim().to_string(),
            self.effective_auth_epoch(auth_mgr.as_ref()),
        );
        if let Some(hit) = self.details_cache.write().get(&cache_key) {
            return Ok(hit);
        }
        let details = self
            .details
            .fetch_video_details(video_id, auth_mgr.as_ref())
            .await?;
        if self.auth_epoch.load(Ordering::Relaxed) == raw_epoch_before {
            self.details_cache.write().insert(cache_key, details.clone());
        }
        Ok(details)
    }

    /// Fetch a page of YouTube comments using a continuation token (initial load, `Top` / `Newest`
    /// sort token, or next-page pagination token).
    pub async fn fetch_comments_paged(&self, continuation: &str) -> Result<PagedComments> {
        let auth_mgr = self.auth.read().clone();
        self.details
            .fetch_comments_paged(continuation, auth_mgr.as_ref())
            .await
    }

    /// Fetch replies for a comment thread using its `replies_continuation` token.
    pub async fn fetch_comment_replies(
        &self,
        replies_continuation: &str,
    ) -> Result<PagedComments> {
        let auth_mgr = self.auth.read().clone();
        self.details
            .fetch_comment_replies(replies_continuation, auth_mgr.as_ref())
            .await
    }

    /// Post a new top-level comment on a video via authenticated InnerTube
    /// `/youtubei/v1/comment/create_comment`. Strictly refuses when signed out or in Incognito mode.
    pub async fn post_comment(
        &self,
        create_comment_params: &str,
        text: &str,
    ) -> Result<VideoComment> {
        let auth_mgr = self.auth.read().clone();
        self.details
            .post_comment(auth_mgr.as_ref(), create_comment_params, text)
            .await
    }

    /// Download the highest-resolution available thumbnail (`maxresdefault` -> `sddefault` ->
    /// `hq720` -> `fallback_url` -> `hqdefault`) and save it to `dest`.
    pub async fn download_thumbnail_hd(
        &self,
        video_id: &str,
        fallback_url: Option<&str>,
        dest: &Path,
    ) -> Result<PathBuf> {
        self.details
            .download_thumbnail_hd(video_id, fallback_url, dest)
            .await
    }

    /// Check GitHub Releases (`/releases/latest`) for a newer stable Zeflux release and
    /// validate its mandatory `SHA256SUMS.txt` digest.
    pub async fn check_for_update(&self, current_version: &str) -> Result<Option<UpdateRelease>> {
        self.updater.check_for_update(current_version).await
    }

    /// Stream-download a verified release package into `<app_data_dir>/updates/<asset>.part`,
    /// check SHA-256 against `release.expected_sha256` (deleting `.part` on mismatch), and
    /// atomically rename to the verified destination path.
    pub async fn download_and_verify_update<F>(
        &self,
        release: &UpdateRelease,
        on_progress: F,
    ) -> Result<PathBuf>
    where
        F: Fn(UpdateProgress) + Send + Sync + 'static,
    {
        self.updater
            .download_and_verify_update(release, on_progress)
            .await
    }

    /// Stage and launch the platform-appropriate updater for a SHA-256 verified release package.
    pub fn stage_and_apply_update(
        &self,
        verified_path: &Path,
        release: &UpdateRelease,
    ) -> Result<UpdateApplyOutcome> {
        self.updater.stage_and_apply_update(verified_path, release)
    }

    /// Download, SHA-256 verify against official `SHA2-256SUMS`, and atomically install the
    /// optional `yt-dlp` fallback binary into `zeflux_core::managed_override_bin_dir()`.
    pub async fn install_optional_ytdlp_fallback<F>(&self, on_progress: F) -> Result<PathBuf>
    where
        F: Fn(UpdateProgress) + Send + Sync + 'static,
    {
        self.updater
            .install_optional_ytdlp_fallback(on_progress)
            .await
    }

    /// Remove the optional user-installed `yt-dlp` fallback binary from `managed_override_bin_dir()`.
    pub fn remove_optional_ytdlp_fallback(&self) -> Result<()> {
        self.updater.remove_optional_ytdlp_fallback()
    }

    /// Fetch synced LRC lyrics from LRCLIB (empty Vec if unavailable/offline),
    /// backed by a bounded 12-minute micro-cache (`0 ms` on replay / re-open).
    pub async fn fetch_lyrics(
        &self,
        title: &str,
        artist: &str,
        duration_sec: Option<f64>,
    ) -> Vec<LyricLine> {
        let dur_key = duration_sec
            .filter(|d| d.is_finite() && *d > 0.0)
            .map(|d| d.round() as i64)
            .unwrap_or(-1);
        let cache_key = format!(
            "lrclib:{}|{}|{dur_key}",
            title.trim().to_lowercase(),
            artist.trim().to_lowercase()
        );
        if let Some(hit) = self.lyrics_cache.write().get(&cache_key) {
            return hit;
        }
        let lines = self
            .lyrics
            .fetch_synced_lyrics(title, artist, duration_sec)
            .await;
        self.lyrics_cache.write().insert(cache_key, lines.clone());
        lines
    }

    /// Fetch synced lyrics for a `MediaItem`:
    /// 1. Tries LRCLIB with strict `±12s` duration matching (prevents wrong-duration mismatches on mashups/remixes).
    /// 2. Falls back automatically to YouTube's native timed captions (`subtitles` / `automatic_captions`
    ///    `json3`/`vtt` already extracted during `resolve_stream`) when LRCLIB has no accurate match!
    pub async fn fetch_lyrics_for_item(&self, item: &MediaItem) -> Vec<LyricLine> {
        let dur = (item.duration_sec > 0.0).then_some(item.duration_sec);
        let lrclib_lines = self.fetch_lyrics(&item.title, &item.channel, dur).await;
        if !lrclib_lines.is_empty() {
            return lrclib_lines;
        }

        if let Some(video_id) = item.source.youtube_id() {
            return self.fetch_youtube_captions(video_id, &item.title).await;
        }

        Vec::new()
    }

    /// Fetch YouTube native timed captions (`subtitles` first, then `automatic_captions`)
    /// using cached `resolve_stream` caption tracks (0ms lookup) or resolving on demand.
    pub async fn fetch_youtube_captions(
        &self,
        video_id: &str,
        title_hint: &str,
    ) -> Vec<LyricLine> {
        let cache_key = format!(
            "ytcap:{}|{}",
            video_id.trim(),
            title_hint.trim().to_lowercase()
        );
        if let Some(hit) = self.lyrics_cache.write().get(&cache_key) {
            return hit;
        }
        let cached_tracks = self.get_cached_captions_for_video(video_id);
        let tracks = match cached_tracks {
            Some(t) => t,
            None => match self.resolve_stream(video_id).await {
                Ok(resolved) => resolved.caption_tracks,
                Err(_) => return Vec::new(),
            },
        };
        if tracks.is_empty() {
            return Vec::new();
        }
        let lines = self.lyrics.fetch_youtube_captions(&tracks, title_hint).await;
        self.lyrics_cache.write().insert(cache_key, lines.clone());
        lines
    }

    fn get_cached_captions_for_video(&self, video_id: &str) -> Option<Vec<CaptionTrack>> {
        let trimmed = video_id.trim();
        let guard = self.stream_cache.read();
        guard
            .iter()
            .find(|(k, v)| k.video_id == trimmed && v.fetched_at.elapsed() < STREAM_CACHE_TTL)
            .map(|(_, v)| v.resolved.caption_tracks.clone())
    }

    /// Probe a single local audio/video file into a `MediaItem`.
    pub async fn scan_local_file(&self, path: impl AsRef<Path>) -> Result<MediaItem> {
        probe_local_file(path).await
    }

    /// Scan a local directory for audio/video media files.
    pub async fn scan_local_directory(
        &self,
        dir: impl AsRef<Path>,
        recursive: bool,
    ) -> Result<Vec<MediaItem>> {
        scan_directory(dir, recursive).await
    }

    /// Clear all cached stream URLs and metadata micro-caches (e.g. on account switch,
    /// sign-out, or Incognito toggle), release hash-table capacity, and bump `auth_epoch`.
    pub fn invalidate_stream_cache(&self) {
        self.auth_epoch.fetch_add(1, Ordering::Relaxed);
        {
            let mut guard = self.stream_cache.write();
            guard.clear();
            guard.shrink_to_fit();
        }
        self.details_cache.write().clear();
        self.sponsor_cache.write().clear();
        self.lyrics_cache.write().clear();
        self.channel_sort_cache.write().clear();
        self.innertube.invalidate_home_filter_chips();
    }

    /// Purge expired / near-expiry entries across stream & metadata caches and shrink map
    /// allocations during idle/background periods without disturbing fresh hot entries.
    pub fn trim_idle_caches(&self) {
        let now_unix = current_unix_timestamp_sec();
        {
            let mut guard = self.stream_cache.write();
            guard.retain(|_, v| {
                v.fetched_at.elapsed() < STREAM_CACHE_TTL
                    && is_resolved_media_fresh(
                        &v.resolved,
                        now_unix,
                        STREAM_EXPIRY_SAFETY_MARGIN_SEC,
                    )
            });
            guard.shrink_to_fit();
        }
        self.details_cache.write().purge_expired_and_shrink();
        self.sponsor_cache.write().purge_expired_and_shrink();
        self.lyrics_cache.write().purge_expired_and_shrink();
        self.channel_sort_cache.write().purge_expired_and_shrink();
    }

    /// Evict all cached stream URLs matching `video_id_or_url` (regardless of quality or auth
    /// epoch) AND clear cached `visitorData` so the UI forces a clean fresh resolve after a
    /// playback error or HTTP 403.
    pub fn invalidate_cached_stream(&self, video_id_or_url: &str) {
        let base_id = parse_youtube_url(video_id_or_url)
            .and_then(|p| p.video_id)
            .unwrap_or_else(|| video_id_or_url.trim().to_string());
        if !base_id.is_empty() {
            self.stream_cache
                .write()
                .retain(|k, _| k.video_id != base_id);
        }
        self.innertube.invalidate_visitor_data();
    }

    /// Alias for `invalidate_cached_stream`.
    pub fn invalidate_stream_for(&self, video_id: &str) {
        self.invalidate_cached_stream(video_id);
    }

    fn get_cached_stream(&self, key: &StreamCacheKey) -> Option<ResolvedMedia> {
        let now_unix = current_unix_timestamp_sec();
        let mut guard = self.stream_cache.write();
        let is_valid = guard.get(key).is_some_and(|entry| {
            entry.fetched_at.elapsed() < STREAM_CACHE_TTL
                && is_resolved_media_fresh(
                    &entry.resolved,
                    now_unix,
                    STREAM_EXPIRY_SAFETY_MARGIN_SEC,
                )
        });
        if !is_valid {
            guard.remove(key);
            return None;
        }
        let entry = guard.get_mut(key)?;
        entry.last_accessed = Instant::now();
        Some(entry.resolved.clone())
    }

    fn put_cached_stream(&self, key: StreamCacheKey, resolved: ResolvedMedia) {
        let now_unix = current_unix_timestamp_sec();
        let mut guard = self.stream_cache.write();
        guard.retain(|_, v| {
            v.fetched_at.elapsed() < STREAM_CACHE_TTL
                && is_resolved_media_fresh(&v.resolved, now_unix, STREAM_EXPIRY_SAFETY_MARGIN_SEC)
        });
        let now = Instant::now();
        guard.insert(
            key,
            CachedStream {
                resolved,
                fetched_at: now,
                last_accessed: now,
            },
        );
        while guard.len() > STREAM_CACHE_MAX_ENTRIES {
            if let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, v)| v.last_accessed)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest_key);
            } else {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn scan_local_directory_finds_media_and_ignores_other_files() {
        let dir = std::env::temp_dir().join(format!("zeflux-yt-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let audio_file = dir.join("01 - Bonobo - Kerala.flac");
        let video_file = dir.join("Studio Film.mp4");
        let ignored_file = dir.join("notes.txt");
        let hidden_file = dir.join(".hidden.mp3");

        std::fs::write(&audio_file, b"not-real-flac").unwrap();
        std::fs::write(&video_file, b"not-real-mp4").unwrap();
        std::fs::write(&ignored_file, b"hello").unwrap();
        std::fs::write(&hidden_file, b"hidden").unwrap();

        let yt = ZefluxYt::new();
        let items = yt.scan_local_directory(&dir, false).await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(items.len(), 2);
        let kerala = items.iter().find(|i| i.title == "Kerala").expect("Kerala expected");
        assert_eq!(kerala.channel, "Bonobo");
        assert!(kerala.is_music);
        assert!(kerala.source.is_local());

        let film = items
            .iter()
            .find(|i| i.title == "Studio Film")
            .expect("Studio Film expected");
        assert!(!film.is_music);
        assert!(film.video_stream.is_some());
    }

    #[tokio::test]
    #[ignore = "live network integration smoke test"]
    async fn live_end_to_end_feeds_search_resolve_lyrics_sponsorblock() {
        let yt = ZefluxYt::new();

        let watch = yt.fetch_watch_feed().await.expect("watch feed");
        assert!(!watch.is_empty(), "watch feed should not be empty");
        println!(
            "Watch feed: {} items (first: '{}' by '{}' [{}s])",
            watch.len(),
            watch[0].title,
            watch[0].channel,
            watch[0].duration_sec
        );

        let listen = yt.fetch_listen_feed().await.expect("listen feed");
        assert!(!listen.is_empty(), "listen feed should not be empty");
        println!(
            "Listen feed: {} items (first: '{}' by '{}')",
            listen.len(),
            listen[0].title,
            listen[0].channel
        );

        let music_search = yt.search("Nils Frahm Says", true).await.expect("music search");
        assert!(!music_search.is_empty(), "music search should return items");

        let resolved = yt
            .resolve_stream(&watch[0].id)
            .await
            .expect("resolve stream");
        assert!(resolved.audio_stream.is_some(), "expected audio stream");
        let vstream = resolved.video_stream.as_ref().expect("expected video stream");
        println!(
            "Resolved '{}': audio={:?}, video={:?} ({}), thumb={:?}, chapters={}",
            resolved.item.title,
            resolved.audio_stream.as_ref().map(|s| s.badge_label()),
            Some(vstream.badge_label()),
            vstream.codec,
            resolved.item.thumbnail_url,
            resolved.chapters.len()
        );

        // Verify ffmpeg decodes 1 full BGRA frame directly from the resolved video_stream.url.
        let mut ff_cmd = tokio::process::Command::new(find_ffmpeg_binary());
        configure_background_tokio_command(&mut ff_cmd);
        #[cfg(target_os = "macos")]
        ff_cmd.args(["-hwaccel", "videotoolbox"]);
        let ff_out = ff_cmd
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-i",
                &vstream.url,
                "-an",
                "-frames:v",
                "1",
                "-vf",
                "scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2",
                "-pix_fmt",
                "bgra",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()
            .await
            .expect("spawn ffmpeg probe");
        assert!(
            ff_out.status.success(),
            "ffmpeg probe failed: {}",
            String::from_utf8_lossy(&ff_out.stderr)
        );
        assert_eq!(
            ff_out.stdout.len(),
            1280 * 720 * 4,
            "expected 1 exact 1280x720 BGRA frame from resolved video stream"
        );
        println!("ffmpeg VideoToolbox 1-frame probe OK ({} bytes)", ff_out.stdout.len());

        let segments = yt.fetch_sponsor_segments(&watch[0].id).await;
        println!("SponsorBlock segments: {}", segments.len());

        let lyrics = yt
            .fetch_lyrics("Never Gonna Give You Up", "Rick Astley", Some(213.0))
            .await;
        assert!(!lyrics.is_empty(), "expected synced lyrics from LRCLIB");
        println!("LRCLIB synced lines: {} (first: {:?})", lyrics.len(), lyrics[0]);

        let radio = yt.fetch_radio_queue("luXZuPTJ3f8", 10).await.expect("radio queue");
        assert!(!radio.is_empty(), "expected live YT Music radio tracks");
        println!(
            "Auto-Radio queue: {} tracks (next: '{}' by '{}')",
            radio.len(),
            radio[0].title,
            radio[0].channel
        );

        // Verify live Infinite Scroll continuation pagination across Watch, Listen & Search.
        let watch_p1 = yt.fetch_watch_feed_paged(None).await.expect("watch p1");
        assert!(!watch_p1.items.is_empty());
        assert!(watch_p1.continuation.is_some(), "expected watch continuation");
        let watch_p2 = yt
            .fetch_watch_feed_paged(watch_p1.continuation.as_deref())
            .await
            .expect("watch p2");
        assert!(!watch_p2.items.is_empty(), "expected watch page 2 items");
        println!(
            "Watch paged: p1={}, p2={}, has_next={}",
            watch_p1.items.len(),
            watch_p2.items.len(),
            watch_p2.continuation.is_some()
        );

        let listen_p1 = yt.fetch_listen_feed_paged(None).await.expect("listen p1");
        assert!(!listen_p1.items.is_empty());
        assert!(listen_p1.continuation.is_some(), "expected listen continuation");
        let listen_p2 = yt
            .fetch_listen_feed_paged(listen_p1.continuation.as_deref())
            .await
            .expect("listen p2");
        assert!(!listen_p2.items.is_empty(), "expected listen page 2 items");
        println!(
            "Listen paged: p1={}, p2={}, has_next={}",
            listen_p1.items.len(),
            listen_p2.items.len(),
            listen_p2.continuation.is_some()
        );

        let search_p1 = yt
            .search_paged("cinematic documentary 4k", false, None)
            .await
            .expect("search p1");
        assert!(!search_p1.items.is_empty());
        assert!(search_p1.continuation.is_some(), "expected search continuation");
        let search_p2 = yt
            .search_paged("cinematic documentary 4k", false, search_p1.continuation.as_deref())
            .await
            .expect("search p2");
        assert!(!search_p2.items.is_empty(), "expected search page 2 items");
        println!(
            "Search paged: p1={}, p2={}, has_next={}",
            search_p1.items.len(),
            search_p2.items.len(),
            search_p2.continuation.is_some()
        );

        // Verify live Edge browser cookie sign-in into isolated in-memory store/keychain (no PII printed)
        // and clean error message for missing Firefox profile.
        let auth = AuthManager::in_memory().unwrap();
        let edge_res = auth
            .sign_in_from_browser(zeflux_core::BrowserKind::Edge, None)
            .await;
        assert!(edge_res.is_ok(), "Edge sign-in failed: {:?}", edge_res.err());
        let profile = edge_res.unwrap();
        println!(
            "Edge sign-in OK: has_display_name={}, has_handle={}, has_avatar={}, is_premium={}",
            !profile.display_name.is_empty(),
            profile.handle.is_some(),
            profile.avatar_url.is_some(),
            profile.is_premium
        );

        let ff_err = auth
            .sign_in_from_browser(zeflux_core::BrowserKind::Firefox, None)
            .await
            .expect_err("Firefox should report missing profile")
            .to_string();
        assert!(!ff_err.contains("zeflux-ck-"), "raw temp path leaked: {ff_err}");
        println!("Missing browser error (sanitized): {ff_err}");

        // Verify live resolution of `jPjQJYKhhk4` BOTH via signed-in `ZefluxYt::with_auth(auth)`
        // AND forcing cookies-first (`resolve_stream_with_options`) to prove the automatic fallback
        // recovers cleanly from YouTube's "The page needs to be reloaded." error!
        let auth_yt = ZefluxYt::with_auth(auth.clone());

        // Verify REAL personalized Watch & Listen feeds (using lockupViewModel + full SAPISID auth)
        // and confirm Watch Home does NOT fall back to anonymous 4K wildlife videos!
        let auth_watch = auth_yt
            .fetch_watch_feed_paged(None)
            .await
            .expect("authenticated watch feed");
        assert!(
            !auth_watch.items.is_empty(),
            "authenticated Watch Home must return real personalized videos"
        );
        assert!(
            auth_watch
                .continuation
                .as_deref()
                .is_some_and(|c| c.starts_with("browse:")),
            "authenticated Watch Home should return real browse continuation, got {:?}",
            auth_watch.continuation
        );
        println!(
            "Authenticated Watch Home OK: {} personalized videos, has_browse_cont=true",
            auth_watch.items.len()
        );

        let auth_listen = auth_yt
            .fetch_listen_feed_paged(None)
            .await
            .expect("authenticated listen feed");
        assert!(
            !auth_listen.items.is_empty(),
            "authenticated Listen Home must return real personalized music items"
        );
        println!(
            "Authenticated Listen Home OK: {} personalized music items, has_next={}",
            auth_listen.items.len(),
            auth_listen.continuation.is_some()
        );

        let auth_inbox = auth_yt
            .fetch_subscription_inbox_paged(true, None)
            .await
            .expect("authenticated subscription inbox");
        assert!(
            !auth_inbox.0.is_empty(),
            "authenticated Smart Subscription Inbox must return real subscribed uploads"
        );
        println!(
            "Authenticated Subscription Inbox OK: {} non-Short uploads, has_next={}",
            auth_inbox.0.len(),
            auth_inbox.1.is_some()
        );

        let subs = auth_yt
            .fetch_account_subscriptions()
            .await
            .expect("authenticated account subscriptions");
        assert!(!subs.is_empty(), "expected real subscribed channels");
        let with_https_avatar = subs
            .iter()
            .filter(|s| {
                s.avatar_url
                    .as_deref()
                    .is_some_and(|u| u.starts_with("https://"))
            })
            .count();
        let unread_count = subs.iter().filter(|s| s.unread).count();
        assert_eq!(
            with_https_avatar,
            subs.len(),
            "every subscription avatar should normalize to https://"
        );
        if unread_count > 0 {
            assert!(subs[0].unread, "unread/active channels must sort first");
        }
        println!(
            "Authenticated Subscriptions OK: total={}, https_avatars={}, unread_first={}",
            subs.len(),
            with_https_avatar,
            unread_count
        );

        // Verify real Channel Videos page + continuation on BBC Earth (`UCwmZiChSryoWQCZMIQezgTg`).
        let ch_p1 = auth_yt
            .fetch_channel_videos_paged("UCwmZiChSryoWQCZMIQezgTg", "BBC Earth", None)
            .await
            .expect("channel videos page 1");
        assert!(!ch_p1.items.is_empty(), "expected real channel videos");
        assert_eq!(ch_p1.items[0].channel, "BBC Earth");
        assert!(ch_p1.continuation.is_some(), "expected channel continuation");
        let ch_p2 = auth_yt
            .fetch_channel_videos_paged(
                "UCwmZiChSryoWQCZMIQezgTg",
                "BBC Earth",
                ch_p1.continuation.as_deref(),
            )
            .await
            .expect("channel videos page 2");
        assert!(!ch_p2.items.is_empty(), "expected channel page 2 videos");
        println!(
            "Channel Videos Paged OK: p1={}, p2={}, first_channel='{}', has_next={}",
            ch_p1.items.len(),
            ch_p2.items.len(),
            ch_p1.items[0].channel,
            ch_p2.continuation.is_some()
        );

        let resolved_signed_in = auth_yt
            .resolve_stream("jPjQJYKhhk4")
            .await
            .expect("signed-in jPjQJYKhhk4 resolve");
        assert!(resolved_signed_in.audio_stream.is_some());
        assert!(resolved_signed_in.video_stream.is_some());
        println!(
            "jPjQJYKhhk4 signed-in OK: title='{}', audio={:?}, video={:?}",
            resolved_signed_in.item.title,
            resolved_signed_in.audio_stream.as_ref().map(|s| s.badge_label()),
            resolved_signed_in.video_stream.as_ref().map(|s| s.badge_label()),
        );

        let ck = auth.materialize_temp_cookies_for_ytdlp().expect("edge cookies");
        let resolved_cookies_first = auth_yt
            .ytdlp()
            .resolve_stream_with_options("jPjQJYKhhk4", Some(ck.path()), Some(1080))
            .await
            .expect("cookies-first fallback on jPjQJYKhhk4 must recover cleanly");
        assert!(resolved_cookies_first.audio_stream.is_some());
        assert!(resolved_cookies_first.video_stream.is_some());
        println!("jPjQJYKhhk4 cookies-first fallback recovery OK");
    }

    #[tokio::test]
    #[ignore = "live read-only video details, comments, replies & HD thumbnail check (no posting)"]
    async fn live_details_and_comments_readonly() {
        let yt = ZefluxYt::new();
        let details = yt
            .fetch_video_details("dQw4w9WgXcQ")
            .await
            .expect("fetch_video_details");

        assert_eq!(details.video_id, "dQw4w9WgXcQ");
        assert!(!details.title.is_empty(), "expected video title");
        assert!(!details.channel.is_empty(), "expected channel name");
        assert!(details.channel_id.is_some(), "expected channel_id");
        assert!(
            details
                .channel_avatar_url
                .as_deref()
                .is_some_and(|u| u.starts_with("https://")),
            "expected https channel avatar"
        );
        assert!(details.view_count_text.is_some(), "expected view_count_text");
        assert!(details.like_count_text.is_some(), "expected like_count_text");
        assert!(
            details.publish_date_text.is_some(),
            "expected publish_date_text"
        );
        assert!(
            details.description.contains('\n'),
            "expected multiline description preserving newlines"
        );
        assert!(
            details.comments_continuation.is_some(),
            "expected initial comments continuation token"
        );
        assert!(
            details.top_comments_continuation.is_some(),
            "expected Top comments sort continuation token"
        );
        assert!(
            details.newest_comments_continuation.is_some(),
            "expected Newest comments sort continuation token"
        );
        println!(
            "Details OK: title='{}', ch='{}', subs={:?}, views={:?}, likes={:?}, date={:?}, desc_len={}, tags={}, comment_count={:?}",
            details.title,
            details.channel,
            details.subscriber_count_text,
            details.view_count_text,
            details.like_count_text,
            details.publish_date_text,
            details.description.len(),
            details.tags.len(),
            details.comment_count_text
        );

        let page1 = yt
            .fetch_comments_paged(details.comments_continuation.as_deref().unwrap())
            .await
            .expect("fetch_comments_paged page 1");
        assert!(!page1.items.is_empty(), "expected real top-level comments");
        assert!(
            page1.continuation.is_some(),
            "expected next-page comments continuation"
        );
        assert!(
            page1.total_count_text.is_some(),
            "expected total comment count from commentsHeaderRenderer"
        );
        assert!(
            page1.sort_top_continuation.is_some() && page1.sort_newest_continuation.is_some(),
            "expected Top and Newest sort continuations from commentsHeaderRenderer"
        );
        println!(
            "Comments p1 OK: items={}, total={:?}, has_next={}, has_top_sort={}, has_newest_sort={}",
            page1.items.len(),
            page1.total_count_text,
            page1.continuation.is_some(),
            page1.sort_top_continuation.is_some(),
            page1.sort_newest_continuation.is_some()
        );

        let page2 = yt
            .fetch_comments_paged(page1.continuation.as_deref().unwrap())
            .await
            .expect("fetch_comments_paged page 2");
        assert!(!page2.items.is_empty(), "expected page 2 comments");
        assert_ne!(
            page1.items[0].id, page2.items[0].id,
            "page 2 must advance past page 1"
        );
        println!("Comments p2 OK: items={}", page2.items.len());

        // Test Newest sort token
        let newest = yt
            .fetch_comments_paged(details.newest_comments_continuation.as_deref().unwrap())
            .await
            .expect("fetch_comments_paged newest");
        assert!(!newest.items.is_empty(), "expected newest comments");
        println!("Newest sort OK: items={}", newest.items.len());

        // Test replies continuation on the first comment that has replies
        let with_replies = page1
            .items
            .iter()
            .find(|c| c.replies_continuation.is_some())
            .expect("expected at least one top comment with replies_continuation");
        let replies = yt
            .fetch_comment_replies(with_replies.replies_continuation.as_deref().unwrap())
            .await
            .expect("fetch_comment_replies");
        assert!(!replies.items.is_empty(), "expected parsed reply comments");
        println!(
            "Replies OK: parent='{}' (reply_count={}) -> loaded {} replies, has_more={}",
            with_replies.author,
            with_replies.reply_count,
            replies.items.len(),
            replies.continuation.is_some()
        );

        // Test HD thumbnail download into a temp file and clean up immediately
        let tmp_thumb = std::env::temp_dir().join(format!(
            "zeflux-thumb-test-{}.jpg",
            uuid::Uuid::new_v4()
        ));
        let saved = yt
            .download_thumbnail_hd("dQw4w9WgXcQ", None, &tmp_thumb)
            .await
            .expect("download_thumbnail_hd");
        let meta = std::fs::metadata(&saved).expect("saved thumbnail metadata");
        assert!(meta.len() > 5_000, "expected real HD thumbnail > 5KB");
        let bytes = std::fs::read(&saved).unwrap();
        assert!(is_valid_image_bytes(&bytes), "expected valid JPEG/PNG/WebP");
        let _ = std::fs::remove_file(&saved);
        println!("HD Thumbnail OK: {} bytes downloaded & verified", meta.len());
    }

    #[tokio::test]
    #[ignore = "live read-only Smart Up Next & Autoplay recommendations smoke test"]
    async fn live_up_next_recommendations_readonly() {
        let yt = ZefluxYt::new();

        // 1. Video Watch Next (prefer_music = false) + page 2 continuation
        let vid_p1 = yt
            .fetch_up_next_recommendations("dQw4w9WgXcQ", false, None, 20)
            .await
            .expect("video up next p1");
        assert!(!vid_p1.items.is_empty(), "expected Watch Next video items");
        assert!(
            vid_p1.items.iter().all(|i| i.id != "dQw4w9WgXcQ"),
            "seed video must be excluded"
        );
        let with_dur = vid_p1.items.iter().filter(|i| i.duration_sec > 0.0).count();
        assert!(with_dur > 0, "expected parsed durations > 0");
        assert!(vid_p1.continuation.is_some(), "expected Watch Next continuation");

        let vid_p2 = yt
            .fetch_up_next_recommendations(
                "dQw4w9WgXcQ",
                false,
                vid_p1.continuation.as_deref(),
                20,
            )
            .await
            .expect("video up next p2");
        assert!(!vid_p2.items.is_empty(), "expected Watch Next page 2 items");
        println!(
            "Watch Next OK: p1={} (with_dur={}), p2={}, first='{}' ({}s), has_next={}",
            vid_p1.items.len(),
            with_dur,
            vid_p2.items.len(),
            vid_p1.items[0].title,
            vid_p1.items[0].duration_sec,
            vid_p2.continuation.is_some()
        );

        // 2. Music Auto-Mix (prefer_music = true) + page 2 continuation
        let mus_p1 = yt
            .fetch_up_next_recommendations("luXZuPTJ3f8", true, None, 20)
            .await
            .expect("music up next p1");
        assert!(!mus_p1.items.is_empty(), "expected Music Auto-Mix tracks");
        assert!(mus_p1.items.iter().all(|i| i.is_music && i.id != "luXZuPTJ3f8"));
        assert!(
            mus_p1.items.iter().any(|i| i.duration_sec > 0.0),
            "expected Music track durations > 0"
        );
        assert!(mus_p1.continuation.is_some(), "expected Music radio continuation");

        let mus_p2 = yt
            .fetch_up_next_recommendations(
                "luXZuPTJ3f8",
                true,
                mus_p1.continuation.as_deref(),
                20,
            )
            .await
            .expect("music up next p2");
        assert!(!mus_p2.items.is_empty(), "expected Music page 2 tracks");
        println!(
            "Music Auto-Mix OK: p1={}, p2={}, first='{}' ({}s), has_next={}",
            mus_p1.items.len(),
            mus_p2.items.len(),
            mus_p1.items[0].title,
            mus_p1.items[0].duration_sec,
            mus_p2.continuation.is_some()
        );
    }

    #[tokio::test]
    #[ignore = "live bundled yt-dlp + ffmpeg 403/11MiB regression check"]
    async fn live_bundled_ytdlp_ffmpeg_no_403_and_large_json() {
        let bundled_ytdlp = Path::new("../../dist/Zeflux.app/Contents/Resources/bin/yt-dlp");
        let bundled_ffmpeg = Path::new("../../dist/Zeflux.app/Contents/Resources/bin/ffmpeg");
        let resolver = if bundled_ytdlp.is_file() {
            YtDlpResolver::with_binary(bundled_ytdlp.to_path_buf())
        } else {
            YtDlpResolver::new()
        };
        let ffmpeg_bin = if bundled_ffmpeg.is_file() {
            bundled_ffmpeg.to_path_buf()
        } else {
            find_ffmpeg_binary()
        };

        for vid in ["2MS2A872EJY", "FM38ZmsMXU0", "dQw4w9WgXcQ"] {
            let resolved = resolver
                .resolve_stream(vid)
                .await
                .unwrap_or_else(|e| panic!("resolve_stream({vid}) failed: {e}"));
            let astream = resolved
                .audio_stream
                .as_ref()
                .unwrap_or_else(|| panic!("expected audio stream for {vid}"));
            let vstream = resolved
                .video_stream
                .as_ref()
                .unwrap_or_else(|| panic!("expected video stream for {vid}"));
            assert!(
                !vstream.url.contains("c=TVHTML5") && !astream.url.contains("c=TVHTML5"),
                "stream URL for {vid} must not select 403-prone c=TVHTML5 client"
            );

            // Prove bundled ffmpeg decodes BOTH audio & video streams with rc=0 (no HTTP 403!).
            let v_out = tokio::process::Command::new(&ffmpeg_bin)
                .args([
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-i",
                    &vstream.url,
                    "-an",
                    "-frames:v",
                    "1",
                    "-f",
                    "null",
                    "-",
                ])
                .output()
                .await
                .expect("spawn ffmpeg video probe");
            assert!(
                v_out.status.success(),
                "bundled ffmpeg video probe failed for {vid}: {}",
                String::from_utf8_lossy(&v_out.stderr)
            );

            let a_out = tokio::process::Command::new(&ffmpeg_bin)
                .args([
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-i",
                    &astream.url,
                    "-vn",
                    "-t",
                    "0.2",
                    "-f",
                    "null",
                    "-",
                ])
                .output()
                .await
                .expect("spawn ffmpeg audio probe");
            assert!(
                a_out.status.success(),
                "bundled ffmpeg audio probe failed for {vid}: {}",
                String::from_utf8_lossy(&a_out.stderr)
            );

            println!(
                "Bundled 0-403 OK for {vid}: title='{}', audio={}, video={}",
                resolved.item.title,
                astream.badge_label(),
                vstream.badge_label()
            );
        }
    }

    #[tokio::test]
    #[ignore = "live read-only expired-auth fallback & all 4 Watch filter feeds smoke test"]
    async fn live_expired_auth_watch_fallback_and_filter_feeds() {
        let yt = ZefluxYt::new();

        // 1. Expired/stale synthetic cookies MUST NEVER return empty page 1 on Watch Home!
        let mut stale_headers = HeaderMap::new();
        stale_headers.insert(
            reqwest::header::COOKIE,
            reqwest::header::HeaderValue::from_static("SID=expired_dummy; SAPISID=expired_dummy"),
        );
        stale_headers.insert(
            reqwest::header::AUTHORIZATION,
            reqwest::header::HeaderValue::from_static(
                "SAPISIDHASH 1700000000_0000000000000000000000000000000000000000",
            ),
        );
        let recovered = yt
            .innertube()
            .fetch_watch_feed_paged_with_headers(None, &stale_headers)
            .await
            .expect("stale auth watch feed must recover via discovery");
        assert!(
            !recovered.items.is_empty(),
            "Watch Home page 1 must NEVER return empty on expired auth cookies"
        );
        println!(
            "Expired-auth recovery OK: {} items, has_next={}",
            recovered.items.len(),
            recovered.continuation.is_some()
        );

        // 2. All 4 dedicated server-backed Watch filter tabs return live paginated videos!
        let f_music = yt
            .fetch_watch_filter_feed_paged(1, None)
            .await
            .expect("filter 1 Music");
        assert!(!f_music.items.is_empty());
        assert!(f_music.items.iter().all(|i| i.is_music));

        let f_live = yt
            .fetch_watch_filter_feed_paged(2, None)
            .await
            .expect("filter 2 Live");
        assert!(!f_live.items.is_empty());
        assert!(f_live.items.iter().all(|i| i.is_live));

        let f_long = yt
            .fetch_watch_filter_feed_paged(3, None)
            .await
            .expect("filter 3 Long");
        assert!(!f_long.items.is_empty());
        assert!(
            f_long.items.iter().any(|i| i.duration_sec >= 1200.0),
            "expected >20m long-form videos"
        );
        let f_long_p2 = yt
            .fetch_watch_filter_feed_paged(3, f_long.continuation.as_deref())
            .await
            .expect("filter 3 Long p2");
        assert!(!f_long_p2.items.is_empty());

        println!(
            "Watch Filters OK: Music={}, Live={}, Long p1={} / p2={}",
            f_music.items.len(),
            f_live.items.len(),
            f_long.items.len(),
            f_long_p2.items.len()
        );
    }

    #[tokio::test]
    #[ignore = "live read-only GitHub Releases updater check against zane-tv/zeflux"]
    async fn live_github_updater_check_readonly() {
        let yt = ZefluxYt::new();
        let newer = yt
            .check_for_update("0.3.0")
            .await
            .expect("check_for_update(0.3.0)");
        let rel = newer.expect("expected live v0.4.0+ release newer than 0.3.0");
        assert_eq!(rel.expected_sha256.len(), 64);
        assert!(is_trusted_github_url(&rel.asset_url));
        assert!(rel.asset_size_bytes > 10_000_000);
        println!(
            "Live Updater Check OK: {} -> asset='{}' ({} B), sha256={}..., mode={:?}",
            rel.tag_name,
            rel.asset_name,
            rel.asset_size_bytes,
            &rel.expected_sha256[..12],
            rel.install_mode
        );

        let same = yt
            .check_for_update(&rel.version)
            .await
            .expect("check_for_update(latest)");
        assert!(same.is_none(), "current == latest must return Ok(None)");
    }

    #[tokio::test]
    #[ignore = "live read-only YouTube Playlist InnerTube VL fetcher smoke test"]
    async fn live_youtube_playlist_page_fetcher_readonly() {
        let yt = ZefluxYt::new();
        let page1 = yt
            .fetch_youtube_playlist_page(
                "https://www.youtube.com/playlist?list=PLHD44KRu8Ods",
                None,
                200,
            )
            .await
            .expect("fetch_youtube_playlist_page p1");
        assert_eq!(page1.playlist_id, "PLHD44KRu8Ods");
        assert!(!page1.title.is_empty());
        assert_eq!(page1.items.len(), 200, "expected 200 tracks in 2 fast InnerTube hops");
        assert!(page1.continuation.is_some(), "expected Load More continuation token");

        let page2 = yt
            .fetch_youtube_playlist_page(
                "PLHD44KRu8Ods",
                page1.continuation.as_deref(),
                100,
            )
            .await
            .expect("fetch_youtube_playlist_page p2");
        assert!(!page2.items.is_empty());
        assert_ne!(page1.items[0].id, page2.items[0].id);
        println!(
            "Live Playlist OK: title='{}', author={:?}, count={:?}, p1={}, p2={}, has_more={}",
            page1.title,
            page1.author,
            page1.total_count_text,
            page1.items.len(),
            page2.items.len(),
            page2.continuation.is_some()
        );
    }

    fn make_dummy_resolved_media(video_id: &str, expire_unix_sec: u64) -> ResolvedMedia {
        let audio = zeflux_core::StreamFormat {
            url: format!(
                "https://rr1.googlevideo.com/videoplayback?id={video_id}&expire={expire_unix_sec}&c=ANDROID_VR"
            ),
            itag: Some(251),
            container: "webm".into(),
            codec: "opus".into(),
            bitrate_kbps: Some(129),
            sample_rate_hz: Some(48_000),
            width: None,
            height: None,
            fps: None,
            is_audio_only: true,
            is_video_only: false,
        };
        let mut item = MediaItem::from_youtube(video_id, format!("Title {video_id}"), "Channel");
        item.audio_stream = Some(audio.clone());
        ResolvedMedia {
            item,
            audio_stream: Some(audio),
            video_stream: None,
            chapters: Vec::new(),
            loudness_db: Some(-1.5),
            caption_tracks: Vec::new(),
            available_qualities: vec![720, 1080],
        }
    }

    #[test]
    fn stream_cache_hits_enforces_lru_64_cap_expiry_margin_and_invalidation() {
        let yt = ZefluxYt::new();
        let now = current_unix_timestamp_sec();
        let fresh_exp = now + 3600;
        let stale_exp = now + 120; // within 5-minute safety margin -> must evict

        let epoch = yt.effective_auth_epoch(None);
        let stale_key = StreamCacheKey {
            video_id: "staleVid001".into(),
            max_video_height: Some(1080),
            auth_epoch: epoch,
        };
        yt.put_cached_stream(
            stale_key.clone(),
            make_dummy_resolved_media("staleVid001", stale_exp),
        );
        assert!(
            yt.get_cached_stream(&stale_key).is_none(),
            "URL within 5 min of expire= must be evicted on read"
        );

        // Insert 64 fresh entries, touch entry 0 so it becomes MRU, then insert 6 more -> entry 0 survives, entry 1 evicted
        let key0 = StreamCacheKey {
            video_id: "vid_0000000".into(),
            max_video_height: Some(1080),
            auth_epoch: epoch,
        };
        let key1 = StreamCacheKey {
            video_id: "vid_0000001".into(),
            max_video_height: Some(1080),
            auth_epoch: epoch,
        };
        for i in 0..STREAM_CACHE_MAX_ENTRIES {
            let vid = format!("vid_{i:07}");
            let k = StreamCacheKey {
                video_id: vid.clone(),
                max_video_height: Some(1080),
                auth_epoch: epoch,
            };
            yt.put_cached_stream(k, make_dummy_resolved_media(&vid, fresh_exp));
            if i == 1 {
                // Ensure monotonic separation before touching key0 after all 64 inserts
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        std::thread::sleep(Duration::from_millis(2));
        assert!(yt.get_cached_stream(&key0).is_some(), "key0 should hit and refresh LRU");

        for i in STREAM_CACHE_MAX_ENTRIES..(STREAM_CACHE_MAX_ENTRIES + 6) {
            let vid = format!("vid_{i:07}");
            let k = StreamCacheKey {
                video_id: vid.clone(),
                max_video_height: Some(1080),
                auth_epoch: epoch,
            };
            yt.put_cached_stream(k, make_dummy_resolved_media(&vid, fresh_exp));
        }

        assert_eq!(yt.stream_cache.read().len(), STREAM_CACHE_MAX_ENTRIES);
        assert!(yt.get_cached_stream(&key0).is_some(), "MRU key0 must survive LRU eviction");
        assert!(yt.get_cached_stream(&key1).is_none(), "LRU key1 must be evicted");

        // Targeted single-video invalidation (`invalidate_cached_stream` evicts across all qualities/epochs!)
        let key0_720 = StreamCacheKey {
            video_id: "vid_0000000".into(),
            max_video_height: Some(720),
            auth_epoch: epoch.wrapping_add(42),
        };
        yt.put_cached_stream(key0_720.clone(), make_dummy_resolved_media("vid_0000000", fresh_exp));
        yt.invalidate_cached_stream("https://www.youtube.com/watch?v=vid_0000000");
        assert!(yt.get_cached_stream(&key0).is_none());
        assert!(yt.get_cached_stream(&key0_720).is_none());
        assert_eq!(yt.stream_cache.read().len(), STREAM_CACHE_MAX_ENTRIES - 2);

        // Full invalidation clears stream cache + bumps auth_epoch
        let epoch_before = yt.effective_auth_epoch(None);
        yt.invalidate_stream_cache();
        assert!(yt.stream_cache.read().is_empty());
        assert_ne!(yt.effective_auth_epoch(None), epoch_before);
    }

    #[tokio::test]
    async fn stream_in_flight_deduplication_shares_result_and_recovers_on_cancel() {
        let yt = ZefluxYt::new();
        let now = current_unix_timestamp_sec();
        let vid = "dedupVid001";
        let epoch = yt.effective_auth_epoch(None);
        let key = StreamCacheKey {
            video_id: vid.into(),
            max_video_height: Some(1080),
            auth_epoch: epoch,
        };

        // Simulate an in-flight prefetch leader for `key`
        let (tx, rx) = tokio::sync::watch::channel(InFlightStreamState::Pending);
        yt.in_flight_streams.lock().insert(key.clone(), rx);
        let guard = InFlightCleanupGuard {
            map: Arc::clone(&yt.in_flight_streams),
            key: Some(key.clone()),
            tx: Some(tx),
        };

        // Spawn a concurrent caller (`resolve_stream_with_quality` -> max_height 1080) that MUST join in-flight
        let yt_waiter = yt.clone();
        let waiter_task = tokio::spawn(async move {
            yt_waiter
                .resolve_stream_with_quality(vid, VideoQuality::Auto1080p)
                .await
        });

        // Give waiter a moment to attach to the watch channel, then complete the leader
        tokio::time::sleep(Duration::from_millis(15)).await;
        let expected = make_dummy_resolved_media(vid, now + 3600);
        guard.complete(InFlightStreamState::Done(Ok(Arc::new(expected.clone()))));

        let got = waiter_task.await.unwrap().expect("waiter must receive leader result");
        assert_eq!(got.item.id, expected.item.id);
        assert_eq!(got.loudness_db, expected.loudness_db);
        assert!(yt.in_flight_streams.lock().is_empty());

        // Verify drop/cancellation cleanup guard removes map entry and wakes waiter with Err(RecvError)
        let (tx2, mut rx2) = tokio::sync::watch::channel(InFlightStreamState::Pending);
        yt.in_flight_streams.lock().insert(key.clone(), rx2.clone());
        let cancel_guard = InFlightCleanupGuard {
            map: Arc::clone(&yt.in_flight_streams),
            key: Some(key.clone()),
            tx: Some(tx2),
        };
        drop(cancel_guard);
        assert!(yt.in_flight_streams.lock().is_empty());
        assert!(rx2
            .wait_for(|s| !matches!(s, InFlightStreamState::Pending))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn metadata_micro_caches_enforce_32_cap_lru_and_zero_ms_hits() {
        let mut cache: BoundedTtlCache<String, usize> =
            BoundedTtlCache::new(METADATA_CACHE_MAX_ENTRIES, METADATA_CACHE_TTL);
        for i in 0..METADATA_CACHE_MAX_ENTRIES {
            cache.insert(format!("k{i}"), i);
            if i == 1 {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(cache.get(&"k0".to_string()), Some(0)); // refresh k0 as MRU
        for i in METADATA_CACHE_MAX_ENTRIES..(METADATA_CACHE_MAX_ENTRIES + 4) {
            cache.insert(format!("k{i}"), i);
        }
        assert_eq!(cache.len(), METADATA_CACHE_MAX_ENTRIES);
        assert_eq!(cache.get(&"k0".to_string()), Some(0));
        assert_eq!(cache.get(&"k1".to_string()), None);

        // Verify ZefluxYt serves cached VideoDetails, SponsorSegments, and Lyrics in 0ms without network
        let yt = ZefluxYt::new();
        let epoch = yt.effective_auth_epoch(None);
        yt.details_cache.write().insert(
            ("dQw4w9WgXcQ".to_string(), epoch),
            VideoDetails {
                video_id: "dQw4w9WgXcQ".into(),
                title: "Cached Details".into(),
                ..Default::default()
            },
        );
        yt.sponsor_cache.write().insert(
            "dQw4w9WgXcQ".to_string(),
            vec![SponsorSegment {
                uuid: "seg-1".into(),
                category: zeflux_core::SponsorCategory::Intro,
                start_sec: 0.0,
                end_sec: 5.0,
            }],
        );
        yt.lyrics_cache.write().insert(
            "lrclib:never gonna give you up|rick astley|213".to_string(),
            vec![LyricLine {
                time_sec: 18.0,
                text: "We're no strangers to love".into(),
            }],
        );

        let d = yt.fetch_video_details("dQw4w9WgXcQ").await.unwrap();
        assert_eq!(d.title, "Cached Details");
        let s = yt.fetch_sponsor_segments("dQw4w9WgXcQ").await;
        assert_eq!(s.len(), 1);
        let l = yt
            .fetch_lyrics("Never Gonna Give You Up", "Rick Astley", Some(213.0))
            .await;
        assert_eq!(l.len(), 1);

        // invalidate_stream_cache wipes all metadata micro-caches too
        yt.invalidate_stream_cache();
        assert_eq!(yt.details_cache.read().len(), 0);
        assert_eq!(yt.sponsor_cache.read().len(), 0);
        assert_eq!(yt.lyrics_cache.read().len(), 0);
    }

    #[tokio::test]
    async fn prunes_caption_tracks_trims_idle_caches_and_caps_prefetch_concurrency() {
        // 1. 200 caption tracks prune to <= 16 with manual + en/vi prioritized
        let mut raw_tracks = Vec::new();
        for i in 0..190 {
            raw_tracks.push(CaptionTrack {
                lang: format!("xx-{i}"),
                ext: "vtt".into(),
                url: format!("https://example.invalid/{i}"),
                is_auto: true,
            });
        }
        raw_tracks.push(CaptionTrack {
            lang: "vi".into(),
            ext: "json3".into(),
            url: "https://example.invalid/vi".into(),
            is_auto: false,
        });
        raw_tracks.push(CaptionTrack {
            lang: "en".into(),
            ext: "json3".into(),
            url: "https://example.invalid/en".into(),
            is_auto: false,
        });
        let pruned = prune_caption_tracks(raw_tracks);
        assert_eq!(pruned.len(), 16);
        assert!(pruned.iter().any(|t| t.lang == "en" && !t.is_auto));
        assert!(pruned.iter().any(|t| t.lang == "vi" && !t.is_auto));

        // 2. trim_idle_caches evicts near-expiry streams while keeping fresh entries
        let yt = ZefluxYt::new();
        let now = current_unix_timestamp_sec();
        let epoch = yt.effective_auth_epoch(None);
        let fresh_key = StreamCacheKey {
            video_id: "freshVid001".into(),
            max_video_height: Some(1080),
            auth_epoch: epoch,
        };
        let stale_key = StreamCacheKey {
            video_id: "staleVid002".into(),
            max_video_height: Some(1080),
            auth_epoch: epoch,
        };
        yt.stream_cache.write().insert(
            fresh_key.clone(),
            CachedStream {
                resolved: make_dummy_resolved_media("freshVid001", now + 3600),
                fetched_at: Instant::now(),
                last_accessed: Instant::now(),
            },
        );
        yt.stream_cache.write().insert(
            stale_key.clone(),
            CachedStream {
                resolved: make_dummy_resolved_media("staleVid002", now + 60),
                fetched_at: Instant::now(),
                last_accessed: Instant::now(),
            },
        );
        yt.trim_idle_caches();
        assert!(yt.stream_cache.read().contains_key(&fresh_key));
        assert!(!yt.stream_cache.read().contains_key(&stale_key));

        // 3. Prefetch concurrency cap strictly enforces MAX_CONCURRENT_PREFETCHES (2)
        let _p1 = yt.prefetch_semaphore.clone().try_acquire_owned().unwrap();
        let _p2 = yt.prefetch_semaphore.clone().try_acquire_owned().unwrap();
        assert!(yt.prefetch_semaphore.clone().try_acquire_owned().is_err());
        // Speculative prefetch returns immediately without blocking when semaphore is saturated
        yt.prefetch_stream("dQw4w9WgXcQ", Some(1080)).await;
    }

    #[tokio::test]
    #[ignore = "live read-only timed InnerTube ANDROID_VR /player fast-path & cache test"]
    async fn live_innertube_player_fast_resolve_and_cache_timing() {
        let yt = ZefluxYt::new();

        let t0 = Instant::now();
        let resolved = yt
            .resolve_stream("dQw4w9WgXcQ")
            .await
            .expect("fast InnerTube /player resolve_stream(dQw4w9WgXcQ)");
        let cold_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(
            cold_ms < 2_500.0,
            "cold native InnerTube /player resolve took {cold_ms:.1} ms (expected < 2500 ms)"
        );

        let audio = resolved
            .audio_stream
            .as_ref()
            .expect("expected direct audio stream");
        let video = resolved
            .video_stream
            .as_ref()
            .expect("expected direct video stream");
        assert!(!audio.url.contains("c=TVHTML5"));
        assert!(!video.url.contains("c=TVHTML5"));
        assert!(resolved.loudness_db.is_some(), "expected loudness_db from playerConfig");
        assert!(!resolved.available_qualities.is_empty(), "expected available_qualities");
        assert!(!resolved.caption_tracks.is_empty(), "expected caption_tracks");
        assert!(
            extract_stream_url_expiry(&audio.url).is_some(),
            "expected expire= query parameter on audio URL"
        );

        // Verify direct audio URL responds HTTP 200 or 206 immediately
        let range_t0 = Instant::now();
        let range_resp = yt
            .http_client()
            .get(&audio.url)
            .header(reqwest::header::RANGE, "bytes=0-1023")
            .send()
            .await
            .expect("HTTP Range probe on resolved audio URL");
        let range_ms = range_t0.elapsed().as_secs_f64() * 1000.0;
        assert!(
            range_resp.status().as_u16() == 200 || range_resp.status().as_u16() == 206,
            "expected HTTP 200/206 from direct audio URL, got {}",
            range_resp.status()
        );

        // Cached second call MUST return in < 5 ms
        let t1 = Instant::now();
        let cached = yt
            .resolve_stream("dQw4w9WgXcQ")
            .await
            .expect("cached resolve_stream(dQw4w9WgXcQ)");
        let warm_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(cached.item.id, "dQw4w9WgXcQ");
        assert!(
            warm_ms < 5.0,
            "warm cached resolve took {warm_ms:.3} ms (expected < 5 ms)"
        );

        println!(
            "Live InnerTube /player Fast-Path OK: cold={cold_ms:.1} ms, range_206={range_ms:.1} ms (HTTP {}), warm_cache={warm_ms:.3} ms, audio={}, video={}, loudness={:?} dB, qualities={:?}, captions={}",
            range_resp.status().as_u16(),
            audio.badge_label(),
            video.badge_label(),
            resolved.loudness_db,
            resolved.available_qualities,
            resolved.caption_tracks.len()
        );
    }

    #[tokio::test]
    #[ignore = "live read-only VISIONOS + visitorData + past-64KB probe verification on kJQP7kiw5Fk & dQw4w9WgXcQ"]
    async fn live_visionos_resolve_and_past_64kb_probe_readonly() {
        let yt = ZefluxYt::new();

        for vid in ["kJQP7kiw5Fk", "dQw4w9WgXcQ"] {
            let t0 = Instant::now();
            let resolved = yt
                .resolve_stream_innertube_fast(vid, Some(1080))
                .await
                .unwrap_or_else(|e| panic!("VISIONOS fast resolve failed for {vid}: {e}"));
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let audio = resolved
                .audio_stream
                .as_ref()
                .unwrap_or_else(|| panic!("expected audio stream for {vid}"));
            let video = resolved
                .video_stream
                .as_ref()
                .unwrap_or_else(|| panic!("expected video stream for {vid}"));

            assert!(
                audio.url.contains("c=VISIONOS"),
                "expected VISIONOS client for {vid}, got audio URL: {}",
                &audio.url[..audio.url.len().min(120)]
            );
            assert!(
                yt.innertube()
                    .probe_stream_url_playable(&audio.url, None)
                    .await,
                "audio URL for {vid} must pass past-64KB HTTP 206 probe"
            );
            assert!(
                yt.innertube()
                    .probe_stream_url_playable(&video.url, None)
                    .await,
                "video URL for {vid} must pass past-64KB HTTP 206 probe"
            );

            println!(
                "Live VISIONOS OK ({vid}): {elapsed_ms:.1} ms, audio={} (past-64KB HTTP 206), video={} (past-64KB HTTP 206)",
                audio.badge_label(),
                video.badge_label()
            );
        }
    }

    #[tokio::test]
    #[ignore = "live read-only server-side SearchSort & ChannelVideoSort verification against YouTube InnerTube"]
    async fn live_search_and_channel_server_sort_readonly() {
        let yt = ZefluxYt::new();

        // 1. Server-side SearchSort: UploadDate (`CAISAhAB`) & ViewCount (`CAMSAhAB`)
        let newest = yt
            .search_with_sort("ambient piano", SearchSort::UploadDate)
            .await
            .expect("search_with_sort UploadDate");
        assert!(
            newest.len() >= 5,
            "expected >= 5 results for UploadDate search, got {}",
            newest.len()
        );

        let most_viewed = yt
            .search_with_sort("ambient piano", SearchSort::ViewCount)
            .await
            .expect("search_with_sort ViewCount");
        assert!(
            most_viewed.len() >= 5,
            "expected >= 5 results for ViewCount search, got {}",
            most_viewed.len()
        );
        let top_views = most_viewed
            .iter()
            .take(5)
            .filter_map(|i| i.view_count)
            .max()
            .unwrap_or(0);
        assert!(
            top_views >= 100_000,
            "expected ViewCount top-5 to include high-view video (>=100K), got {top_views}"
        );

        // Client-side DurationDesc via search_with_sort
        let longest = yt
            .search_with_sort("ambient piano", SearchSort::DurationDesc)
            .await
            .expect("search_with_sort DurationDesc");
        assert!(longest.len() >= 5);
        let known_durs: Vec<f64> = longest
            .iter()
            .map(|i| i.duration_sec)
            .filter(|&d| d.is_finite() && d > 0.0)
            .collect();
        for w in known_durs.windows(2) {
            assert!(
                w[0] >= w[1],
                "DurationDesc results must be non-increasing: {} < {}",
                w[0],
                w[1]
            );
        }

        // 2. Server-side ChannelVideoSort on Rick Astley (`UCuAXFkgsw1L7xaCfnd5JJOw`)
        let latest_ch = yt
            .fetch_channel_videos_paged_with_sort(
                "UCuAXFkgsw1L7xaCfnd5JJOw",
                "Rick Astley",
                ChannelVideoSort::Latest,
                None,
            )
            .await
            .expect("channel Latest");
        assert!(latest_ch.items.len() >= 5);
        assert!(
            latest_ch.sort_tokens.contains_key(&ChannelVideoSort::Popular),
            "expected Popular sort chip token on channel Videos tab"
        );
        assert!(
            latest_ch.sort_tokens.contains_key(&ChannelVideoSort::Oldest),
            "expected Oldest sort chip token on channel Videos tab"
        );

        let t_pop = Instant::now();
        let popular_ch = yt
            .fetch_channel_videos_paged_with_sort(
                "UCuAXFkgsw1L7xaCfnd5JJOw",
                "Rick Astley",
                ChannelVideoSort::Popular,
                None,
            )
            .await
            .expect("channel Popular");
        let pop_ms = t_pop.elapsed().as_secs_f64() * 1000.0;
        assert!(popular_ch.items.len() >= 5);
        assert!(
            popular_ch
                .items
                .iter()
                .take(3)
                .any(|i| i.id == "dQw4w9WgXcQ"),
            "expected dQw4w9WgXcQ in top 3 Popular videos for Rick Astley, got: {:?}",
            popular_ch
                .items
                .iter()
                .take(5)
                .map(|i| (&i.id, &i.title, i.view_count))
                .collect::<Vec<_>>()
        );

        let oldest_ch = yt
            .fetch_channel_videos_paged_with_sort(
                "UCuAXFkgsw1L7xaCfnd5JJOw",
                "Rick Astley",
                ChannelVideoSort::Oldest,
                None,
            )
            .await
            .expect("channel Oldest");
        assert!(oldest_ch.items.len() >= 5);
        assert_ne!(
            latest_ch.items[0].id, oldest_ch.items[0].id,
            "Oldest and Latest first video should differ on multi-year channel"
        );

        println!(
            "Live Hybrid Sort OK: search(UploadDate={}, ViewCount={} top_views={}, DurationDesc={}), channel(Latest={}, Popular={} [1-RTT {:.1} ms, #1={}], Oldest={} [#1={}])",
            newest.len(),
            most_viewed.len(),
            top_views,
            longest.len(),
            latest_ch.items.len(),
            popular_ch.items.len(),
            pop_ms,
            popular_ch.items[0].id,
            oldest_ch.items.len(),
            oldest_ch.items[0].id
        );
    }
}
