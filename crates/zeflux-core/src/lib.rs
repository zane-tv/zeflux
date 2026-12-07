pub mod auth;
pub mod brand;
pub mod model;
pub mod store;
pub mod theme;

pub use auth::{
    AccountProfile, AuthMethod, AuthSecrets, BrowserKind, KeychainStore, KEYCHAIN_SERVICE,
};
pub use brand::{
    BrandMarkVariant, BRAND_GRID_SIZE, LOWER_BLADE, OPTICAL_BEAM, OPTICAL_BEAM_MIN_PX, UPPER_BLADE,
};
pub use model::{
    AmbientSettings, AppLanguage, AppSettings, Atmosphere, AudioMetrics, ChannelSubscription,
    Chapter, CustomEqPreset, DownloadKind, DownloadRecord, DownloadStatus, DspSettings,
    EcoRenderPolicy, EqPreset, HistoryEntry, LyricLine, MediaItem, MediaSource, PlaybackMode,
    Playlist, SponsorCategory, SponsorSegment, StreamFormat, UserPreferences, VideoQuality,
    VisualizerMode, EQ_BAND_FREQUENCIES_HZ, EQ_BAND_LABELS,
};
pub use store::ZefluxStore;
pub use theme::{
    cubic_bezier_optics, hsla_to_rgb_f32, hsla_to_rgba_f32, lerp_palette, lerp_palette_between,
    resolve_palette, SpringParams, ZefluxPalette, OPTICS_ATMOSPHERE_MS, SPRING_MORPH,
    SPRING_SNAPPY,
};
