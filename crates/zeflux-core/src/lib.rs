pub mod auth;
pub mod brand;
pub mod browser_cookies;
pub mod model;
pub mod rich_text;
pub mod store;
pub mod theme;
pub mod tools;
pub mod updater;

pub use auth::{
    AccountProfile, AuthMethod, AuthSecrets, BrowserKind, KeychainStore, KEYCHAIN_SERVICE,
};
pub use brand::{
    BrandMarkVariant, BRAND_GRID_SIZE, LOWER_BLADE, OPTICAL_BEAM, OPTICAL_BEAM_MIN_PX, UPPER_BLADE,
};
pub use browser_cookies::{
    aes128_cbc_decrypt_pkcs7, chromium_expires_to_unix_secs,
    extract_native_browser_cookies_netscape, list_browser_profiles, pbkdf2_hmac_sha1_16,
    read_chromium_cookies_db_with_key, read_firefox_cookies_db, strip_chromium_v24_host_hash,
    BrowserProfile, CHROMIUM_AES_CBC_IV, CHROMIUM_MACOS_PBKDF2_ITERATIONS,
    CHROMIUM_MACOS_PBKDF2_SALT,
};
pub use model::{
    sort_download_indices, sort_history_indices, sort_media_indices_by_channel,
    sort_media_indices_by_feed, sort_media_indices_by_local, sort_media_indices_by_playlist_track,
    sort_media_indices_by_search, sort_playlist_indices, sort_subscription_indices,
    AmbientSettings, AppLanguage, AppSettings, Atmosphere, AudioMetrics, ChannelSubscription,
    ChannelVideoSort, Chapter, CommentSort, CustomEqPreset, DownloadKind, DownloadRecord,
    DownloadStatus, DownloadsSort, DspSettings, DynamicIslandDisplayMode, DynamicIslandHoverMode,
    EcoRenderPolicy, EqPreset, FeedSort, HistoryEntry,
    HistorySort, LibrarySortPrefs, LocalLibrarySort, LyricLine, MediaItem, MediaSource,
    PagedComments, PlaybackMode, PlaybackOrderPrefs, Playlist, PlaylistListSort, PlaylistTrackSort,
    RepeatMode, SearchSort, SponsorCategory, SponsorSegment, StreamFormat, SubscriptionSort,
    UserPreferences, VideoComment, VideoDetails, VideoQuality, VisualizerMode,
    EQ_BAND_FREQUENCIES_HZ, EQ_BAND_LABELS,
};
pub use rich_text::{parse_rich_text, RichTextSegment};
pub use store::{
    default_app_data_dir, default_logs_dir, ensure_private_dir, harden_file_permissions,
    MaintenanceReport, WalCheckpointStats, ZefluxStore, INBOX_SEEN_TTL_SECS, MAX_HISTORY_ROWS,
    MAX_INBOX_SEEN_ROWS, MAX_WAVEFORM_CACHE_ROWS, WAVEFORM_CACHE_TTL_SECS,
};
pub use theme::{
    cubic_bezier_optics, hsla_to_rgb_f32, hsla_to_rgba_f32, lerp_palette, lerp_palette_between,
    resolve_palette, SpringParams, ZefluxPalette, OPTICS_ATMOSPHERE_MS, SPRING_ISLAND_COLLAPSE,
    SPRING_ISLAND_CONTENT, SPRING_ISLAND_ELASTIC, SPRING_ISLAND_PEEK, SPRING_ISLAND_REDUCED,
    SPRING_ISLAND_TAB, SPRING_MORPH, SPRING_SNAPPY,
};
pub use tools::{
    bundled_bin_dirs, bundled_bin_dirs_for, is_managed_tool_available, managed_override_bin_dir,
    normalized_tool_filename, resolve_managed_tool, resolve_managed_tool_with_dirs,
};
pub use updater::{
    detect_current_install_mode, detect_install_mode_for_exe, detect_install_mode_for_platform,
    expected_linux_deb_asset_name, expected_release_asset_name, is_newer_version, parse_sha256sums,
    SemVer, Sha256Hasher, UpdateInstallMode, UpdateProgress, UpdateRelease,
};
