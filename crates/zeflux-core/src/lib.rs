pub mod auth;
pub mod brand;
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
pub use model::{
    AmbientSettings, AppLanguage, AppSettings, Atmosphere, AudioMetrics, ChannelSubscription,
    Chapter, CommentSort, CustomEqPreset, DownloadKind, DownloadRecord, DownloadStatus,
    DspSettings, EcoRenderPolicy, EqPreset, HistoryEntry, LyricLine, MediaItem, MediaSource,
    PagedComments, PlaybackMode, Playlist, SponsorCategory, SponsorSegment, StreamFormat,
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
    resolve_palette, SpringParams, ZefluxPalette, OPTICS_ATMOSPHERE_MS, SPRING_MORPH,
    SPRING_SNAPPY,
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
