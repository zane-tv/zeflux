use crate::app_bar::APP_BAR_H;
use crate::chrome_pane::{ChromePanes, LiveAnchor, LiveSlots};
use crate::dynamic_island::{
    DynamicIslandWindow, IslandCommand, IslandHudIcon, IslandLiveActivity, QueuedLiveActivity,
    ISLAND_CANVAS_H, ISLAND_CANVAS_W,
};
use crate::i18n::{strings, Strings, UiStrings};
use crate::icons::IconKind;
use crate::image_cache::{
    ArtKind, ThumbnailCache, CARD_THUMB_MAX_H, CARD_THUMB_MAX_W, HERO_THUMB_MAX_H,
    HERO_THUMB_MAX_W,
};
use crate::loading::{NoticeKind, StatusNotice};
use crate::macos_window;
use crate::motion::{ease_out_cubic, SpringRgb, SpringValue, SPRING_INERTIA, SPRING_LIQUID};
use crate::pip::PipWindow;
use crate::views::lyrics_stage::LyricsStageState;
use crate::shared_list::SharedList;
use crate::video_picture::{replace_shown_frame, ShownFrame};
use crate::views::lists::ViewLists;
use gpui::{
    AnyWindowHandle, AppContext, Bounds, ClipboardItem, Context, Entity, EntityInputHandler,
    FocusHandle, KeyDownEvent, Pixels, Point, RenderImage, ScrollHandle, Size, UTF16Selection,
    Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowHandle, WindowKind,
    WindowOptions, point, px, size,
};
use parking_lot::RwLock;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use zeflux_core::{
    sort_download_indices, sort_history_indices, sort_media_indices_by_channel,
    sort_media_indices_by_feed, sort_media_indices_by_local, sort_media_indices_by_playlist_track,
    sort_media_indices_by_search, sort_subscription_indices, AccountProfile, AmbientSettings,
    AppLanguage, AppSettings, Atmosphere, AudioMetrics, BrowserKind, ChannelSubscription,
    ChannelVideoSort, Chapter, CommentSort, CustomEqPreset, DownloadKind, DownloadRecord, DownloadStatus, DownloadsSort,
    DspSettings, DynamicIslandDisplayMode, DynamicIslandHoverMode, EcoRenderPolicy, EqPreset,
    FeedSort, HistoryEntry, HistorySort, KeychainStore,
    LibrarySortPrefs, LocalLibrarySort, LyricLine, MediaItem, PagedComments, PlaybackMode,
    PlaybackOrderPrefs, Playlist, PlaylistListSort, PlaylistTrackSort, RepeatMode, SearchSort,
    SponsorCategory, SponsorSegment, StreamFormat, SubscriptionSort, UpdateInstallMode,
    UpdateProgress, UpdateRelease, UserPreferences, VideoComment, VideoDetails, VideoQuality,
    VisualizerMode, ZefluxPalette, ZefluxStore, cubic_bezier_optics, resolve_palette,
    OPTICS_ATMOSPHERE_MS, SPRING_MORPH, SPRING_SNAPPY,
};
use zeflux_gpu::{
    replace_render_image_slot, scene_seed_from_id, LazyShaderEngine, ShaderRenderRequest,
    VectorVizState, SPARK_EMBER_RGB, SPARK_ROSE_RGB, SPARK_VIOLET_RGB,
};
use zeflux_media::{MediaEngine, PlaybackState, PlayerSnapshot};
use zeflux_yt::{
    extract_playlist_id, parse_youtube_url, reveal_in_finder, stream_relay::StreamRelay,
    AuthManager, DeviceCodePollStatus, DeviceCodeSession, DownloadManager, InboxItem,
    OAuthClientConfig, RemotePlaylist, ResolvedPlaylistPage, UpNextPage, UpdateApplyOutcome,
    ZefluxYt,
};

const LOADING_FEED_SENTINEL: FeedState = FeedState::Loading;
pub const MAX_REMOTE_PLAYLIST_CACHE: usize = 12;

/// Cached remote YouTube playlist preview (`<= 16` bounded entries) (#324).
#[derive(Clone, Debug)]
pub struct CachedRemotePlaylist {
    pub playlist_id: String,
    pub title: String,
    pub author: Option<String>,
    pub thumbnail_url: Option<String>,
    pub total_count_text: Option<String>,
    pub items: SharedList<MediaItem>,
    pub continuation: Option<String>,
}

impl From<ResolvedPlaylistPage> for CachedRemotePlaylist {
    fn from(page: ResolvedPlaylistPage) -> Self {
        Self {
            playlist_id: page.playlist_id,
            title: page.title,
            author: page.author,
            thumbnail_url: page.thumbnail_url,
            total_count_text: page.total_count_text,
            items: page.items.into(),
            continuation: page.continuation,
        }
    }
}

/// In-app Auto-Updater UI state machine (#317).
#[derive(Clone, Debug, Default)]
pub enum UpdateUiState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(UpdateRelease),
    Downloading {
        release: UpdateRelease,
        progress: UpdateProgress,
    },
    Verifying(UpdateRelease),
    Installing(UpdateRelease),
    ReadyToRestart(UpdateRelease),
    Error {
        message: String,
        release: Option<UpdateRelease>,
    },
}

impl UpdateUiState {
    pub fn release(&self) -> Option<&UpdateRelease> {
        match self {
            Self::Available(r)
            | Self::Downloading { release: r, .. }
            | Self::Verifying(r)
            | Self::Installing(r)
            | Self::ReadyToRestart(r) => Some(r),
            Self::Error { release, .. } => release.as_ref(),
            Self::Idle | Self::Checking | Self::UpToDate => None,
        }
    }

    pub fn is_transfer_active(&self) -> bool {
        matches!(
            self,
            Self::Downloading { .. }
                | Self::Verifying(_)
                | Self::Installing(_)
                | Self::ReadyToRestart(_)
        )
    }

    pub fn is_modal_locked(&self) -> bool {
        matches!(
            self,
            Self::Verifying(_) | Self::Installing(_) | Self::ReadyToRestart(_)
        )
    }
}

enum UpdateWorkerEvent {
    Progress(UpdateProgress),
    Verifying,
    Finished(Result<PathBuf, String>),
}

enum YtDlpFallbackEvent {
    Progress(UpdateProgress),
    Finished(Result<PathBuf, String>),
}

/// Active top-level navigation route in the desktop shell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ActiveRoute {
    #[default]
    Watch,
    Listen,
    Stage,
    Library,
    Channel(ChannelSubscription),
}

impl ActiveRoute {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Watch => "Watch",
            Self::Listen => "Listen",
            Self::Stage => "Stage",
            Self::Library => "Library",
            Self::Channel(_) => "Channel",
        }
    }
}

/// Scroll container identifier used for instant jump-to-top and Back-to-Top (`↑`) pill gating (#367).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollTarget {
    Watch,
    Listen,
    Channel,
    Library,
    PlaylistSidebar,
    PlaylistTracks,
}

/// Active tab inside the Library view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LibraryTab {
    #[default]
    History,
    Downloads,
    Playlists,
    Subscriptions,
    WatchLater,
    LikedMusic,
    Local,
}

impl LibraryTab {
    pub const ALL: [Self; 7] = [
        Self::History,
        Self::Downloads,
        Self::Playlists,
        Self::Subscriptions,
        Self::WatchLater,
        Self::LikedMusic,
        Self::Local,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::History => "History",
            Self::Downloads => "Downloads",
            Self::Playlists => "Playlists",
            Self::Subscriptions => "Subscriptions",
            Self::WatchLater => "Watch Later",
            Self::LikedMusic => "Liked Music",
            Self::Local => "Local",
        }
    }

    pub fn label_i18n(self, s: &UiStrings) -> &'static str {
        match self {
            Self::History => s.history,
            Self::Downloads => s.downloads,
            Self::Playlists => s.playlists,
            Self::Subscriptions => s.subscriptions,
            Self::WatchLater => s.watch_later,
            Self::LikedMusic => s.liked_music,
            Self::Local => s.local,
        }
    }
}

/// Active tab inside the Floating Settings Modal (`⌘,`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Playback,
    Downloads,
    Accounts,
    Shortcuts,
    About,
}

impl SettingsTab {
    pub const ALL: [Self; 6] = [
        Self::Appearance,
        Self::Playback,
        Self::Downloads,
        Self::Accounts,
        Self::Shortcuts,
        Self::About,
    ];

    pub fn label_i18n(self, s: &UiStrings) -> &'static str {
        match self {
            Self::Appearance => s.tab_appearance,
            Self::Playback => s.tab_playback,
            Self::Downloads => s.tab_downloads,
            Self::Accounts => s.tab_accounts,
            Self::Shortcuts => s.tab_shortcuts,
            Self::About => s.tab_about,
        }
    }
}

/// Verified public GitHub avatar for the creator (`@zane-tv`), warmed into the tiny-avatar LRU (#462).
pub const CREATOR_AVATAR_URL: &str = "https://avatars.githubusercontent.com/u/148574007?v=4";

/// Strict LRU/FIFO caps for long-lived UI metadata caches (#206, #248).
pub const MAX_VIDEO_DETAILS_CACHE: usize = 16;
pub const MAX_CHANNEL_PAGE_CACHE: usize = 12;
pub const MAX_AUTOPLAY_CACHE: usize = 16;
pub const MAX_AUTOPLAY_RECENT_IDS: usize = 40;
const AUTOPLAY_ENABLED_PREF_KEY: &str = "autoplay_enabled";
pub const LIBRARY_SORT_PREFS_KEY: &str = "library_sort_prefs";
pub const PLAYBACK_ORDER_PREFS_KEY: &str = "playback_order_prefs";
pub const RAIL_SUBS_COLLAPSED_PREF_KEY: &str = "rail_subs_collapsed";

/// Identifies which view/pane triggered the root-level frosted glass Sort Popover (#412).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortMenuTarget {
    Watch,
    Listen,
    ChannelClient,
    LibraryHistory,
    LibraryDownloads,
    LibraryPlaylistList,
    LibraryPlaylistTracks,
    LibrarySubscriptions,
    LibraryWatchLater,
    LibraryLikedMusic,
    LibraryLocal,
}

/// Cached video details + paginated Top/Newest comments for a single YouTube `video_id`.
#[derive(Clone, Debug, Default)]
pub struct VideoInfoCacheEntry {
    pub details: Option<VideoDetails>,
    pub comments_top: Vec<VideoComment>,
    pub comments_top_continuation: Option<String>,
    pub comments_newest: Vec<VideoComment>,
    pub comments_newest_continuation: Option<String>,
    pub total_count_text: Option<String>,
    pub sort_top_continuation: Option<String>,
    pub sort_newest_continuation: Option<String>,
    pub create_comment_params: Option<String>,
}

impl VideoInfoCacheEntry {
    pub fn comments_for(&self, sort: CommentSort) -> &[VideoComment] {
        match sort {
            CommentSort::Top => &self.comments_top,
            CommentSort::Newest => &self.comments_newest,
        }
    }

    pub fn next_continuation_for(&self, sort: CommentSort) -> Option<&str> {
        match sort {
            CommentSort::Top => self.comments_top_continuation.as_deref(),
            CommentSort::Newest => self.comments_newest_continuation.as_deref(),
        }
    }

    pub fn initial_continuation_for(&self, sort: CommentSort) -> Option<String> {
        match sort {
            CommentSort::Top => self
                .sort_top_continuation
                .clone()
                .or_else(|| {
                    self.details
                        .as_ref()
                        .and_then(|d| d.top_comments_continuation.clone())
                })
                .or_else(|| {
                    self.details
                        .as_ref()
                        .and_then(|d| d.comments_continuation.clone())
                }),
            CommentSort::Newest => self.sort_newest_continuation.clone().or_else(|| {
                self.details
                    .as_ref()
                    .and_then(|d| d.newest_comments_continuation.clone())
            }),
        }
    }

    pub fn effective_create_comment_params(&self) -> Option<&str> {
        self.create_comment_params.as_deref().or_else(|| {
            self.details
                .as_ref()
                .and_then(|d| d.create_comment_params.as_deref())
        })
    }
}

/// Bounded cached first page for recently opened Editorial Channel pages (#206).
#[derive(Clone, Debug)]
pub struct CachedChannelPage {
    pub items: SharedList<MediaItem>,
    pub continuation: Option<String>,
}

/// Active tab inside the toggleable 340px Right Inspector (6-Tab Expandable Vector Bar #199).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorTab {
    #[default]
    Info,
    Queue,
    Lyrics,
    Chapters,
    Eq,
    Ambient,
}

impl InspectorTab {
    pub const ALL: [Self; 6] = [
        Self::Info,
        Self::Queue,
        Self::Lyrics,
        Self::Chapters,
        Self::Eq,
        Self::Ambient,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Queue => "Queue",
            Self::Lyrics => "Lyrics",
            Self::Chapters => "Chapters",
            Self::Eq => "EQ",
            Self::Ambient => "Ambient",
        }
    }

    pub fn label_i18n(self, s: &UiStrings) -> &'static str {
        match self {
            Self::Info => s.insp_info,
            Self::Queue => s.insp_queue,
            Self::Lyrics => s.insp_lyrics,
            Self::Chapters => s.insp_chapters,
            Self::Eq => s.insp_eq,
            Self::Ambient => s.insp_ambient,
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::Info => IconKind::InfoCircle,
            Self::Queue => IconKind::QueueList,
            Self::Lyrics => IconKind::LyricsLines,
            Self::Chapters => IconKind::ChaptersList,
            Self::Eq => IconKind::Sliders,
            Self::Ambient => IconKind::AmbientWave,
        }
    }
}

/// Asynchronous feed state for real YouTube / YouTube Music discovery views.
#[derive(Clone, Debug)]
pub enum FeedState {
    Loading,
    Loaded(SharedList<MediaItem>),
    Error(String),
}

/// Where a right-click Context Menu was triggered (determines contextual cleanup actions).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextMenuOrigin {
    General,
    Queue(usize),
    History,
    Inbox,
    Playlist(String),
    Capsule,
}

/// Playback details that recorded chrome shows as text or as a highlighted row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TransportMarks {
    second: i64,
    chapter: Option<usize>,
    lyric: Option<usize>,
    sleep_timer: Option<i64>,
    has_video: bool,
    volume: u32,
}

/// Active hover submenu inside the custom GPUI Glass Context Menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextMenuSubmenu {
    Download,
    AddToPlaylist,
}

/// Active upward glass popover open on the Cinema Video Hover HUD (#176).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoHudMenu {
    Speed,
    Quality,
}

/// Brief center optical feedback ripple triggered by direct video clicks or transport hotkeys (#176).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoHudRippleKind {
    Play,
    Pause,
    SeekBack10,
    SeekForward10,
    Fullscreen,
}

/// Ephemeral state for the floating right-click GPUI Glass Context Menu.
#[derive(Clone, Debug)]
pub struct ContextMenuState {
    pub item: MediaItem,
    pub position: Point<Pixels>,
    pub origin: ContextMenuOrigin,
    pub resume_sec: Option<f64>,
    pub submenu: Option<ContextMenuSubmenu>,
    pub selected: usize,
    pub opened_at: Instant,
}

/// Brief toast notification after SponsorBlock automatically skips a segment.
#[derive(Clone, Debug)]
pub struct SponsorToast {
    pub label: String,
    pub skipped_from_sec: f64,
    pub skipped_duration_sec: f64,
    pub created_at: Instant,
}

/// Lightweight cross-window bridge shared between Main Window, Floating PiP Window,
/// and the System-Wide Dynamic Island Overlay.
///
/// Every render of those windows takes a clone, so bulk data is shared by refcount.
#[derive(Clone, Debug)]
pub struct SharedPlaybackState {
    pub current_item: Option<Arc<MediaItem>>,
    pub atmosphere_t: f32,
    pub playback_mode: PlaybackMode,
    pub visualizer_mode: VisualizerMode,
    pub marquee_enabled: bool,
    pub marquee_speed_px_sec: f32,
    pub chapters: Arc<[Chapter]>,
    pub sponsors: Arc<[SponsorSegment]>,
    pub peaks: Arc<[f32]>,
    pub request_focus_stage: bool,
    pub request_prev: bool,
    pub request_next: bool,
    pub request_morph: bool,
    pub request_close_pip: bool,
    // Dynamic Island Mini-Hub & Live Activity state
    pub lyrics: SharedList<LyricLine>,
    pub lyrics_offset_sec: f64,
    pub queue: SharedList<MediaItem>,
    pub queue_index: Option<usize>,
    pub autoplay_suggestions: SharedList<MediaItem>,
    pub autoplay_enabled: bool,
    pub autoplay_loading: bool,
    pub downloads: SharedList<DownloadRecord>,
    pub repeat_mode: RepeatMode,
    pub shuffle_enabled: bool,
    pub aura_rgb: [f32; 3],
    pub vinyl_angle_rad: f32,
    pub app_language: AppLanguage,
    pub reduced_motion: bool,
    pub video_fullscreen_active: bool,
    pub island_enabled: bool,
    pub island_display_mode: DynamicIslandDisplayMode,
    pub island_display_name: Option<String>,
    pub island_hover_mode: DynamicIslandHoverMode,
    pub island_live_activities: bool,
    pub island_live_activity: Option<QueuedLiveActivity>,
    pub island_activity_seq: u64,
    pub island_fft_needed: bool,
    pub request_toggle_island_expand: bool,
    pub island_commands: VecDeque<IslandCommand>,
}

impl Default for SharedPlaybackState {
    fn default() -> Self {
        Self {
            current_item: None,
            atmosphere_t: 0.0,
            playback_mode: PlaybackMode::default(),
            visualizer_mode: VisualizerMode::default(),
            marquee_enabled: true,
            marquee_speed_px_sec: 36.0,
            chapters: Arc::default(),
            sponsors: Arc::default(),
            peaks: Arc::default(),
            request_focus_stage: false,
            request_prev: false,
            request_next: false,
            request_morph: false,
            request_close_pip: false,
            lyrics: SharedList::default(),
            lyrics_offset_sec: 0.0,
            queue: SharedList::default(),
            queue_index: None,
            autoplay_suggestions: SharedList::default(),
            autoplay_enabled: true,
            autoplay_loading: false,
            downloads: SharedList::default(),
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            aura_rgb: [0.16, 0.28, 0.72],
            vinyl_angle_rad: 0.0,
            app_language: AppLanguage::En,
            reduced_motion: false,
            video_fullscreen_active: false,
            island_enabled: true,
            island_display_mode: DynamicIslandDisplayMode::Primary,
            island_display_name: None,
            island_hover_mode: DynamicIslandHoverMode::Balanced,
            island_live_activities: true,
            island_live_activity: None,
            island_activity_seq: 0,
            island_fft_needed: false,
            request_toggle_island_expand: false,
            island_commands: VecDeque::new(),
        }
    }
}

/// Shared application services passed into the UI shell, PiP, and Dynamic Island windows.
pub struct ZefluxServices {
    pub runtime: Arc<Runtime>,
    pub store: Arc<ZefluxStore>,
    pub auth: AuthManager,
    pub yt: ZefluxYt,
    pub media: Arc<MediaEngine>,
    pub downloads: Arc<DownloadManager>,
    pub shader_engine: Arc<LazyShaderEngine>,
    pub thumbnails: Arc<ThumbnailCache>,
    pub shared_bridge: Arc<RwLock<SharedPlaybackState>>,
    pub island_cmd_notify: Arc<tokio::sync::Notify>,
    pub app_start: Instant,
}

impl ZefluxServices {
    pub fn new(runtime: Arc<Runtime>, store: Arc<ZefluxStore>, app_start: Instant) -> Arc<Self> {
        let auth = AuthManager::new(Arc::clone(&store), KeychainStore::new());
        let yt = ZefluxYt::with_auth(auth.clone());
        let media = MediaEngine::new();
        match StreamRelay::start(runtime.handle()) {
            Ok(relay) => media.set_video_redirect(Box::new(move |url| relay.address_of(url))),
            Err(error) => tracing::warn!(%error, "video streams come straight from YouTube"),
        }
        let downloads = Arc::new(DownloadManager::with_runtime(
            Arc::clone(&store),
            runtime.handle().clone(),
        ));
        // Zero-VRAM startup: Metal wgpu shader engine initializes strictly on first Audio Studio render!
        let shader_engine = Arc::new(LazyShaderEngine::new());
        let thumbnails = ThumbnailCache::with_runtime(runtime.handle().clone());
        Arc::new(Self {
            runtime,
            store,
            auth,
            yt,
            media,
            downloads,
            shader_engine,
            thumbnails,
            shared_bridge: Arc::new(RwLock::new(SharedPlaybackState::default())),
            island_cmd_notify: Arc::new(tokio::sync::Notify::new()),
            app_start,
        })
    }
}

/// Root GPUI view entity for the Zeflux desktop application.
pub struct ZefluxAppShell {
    pub services: Arc<ZefluxServices>,
    pub focus_handle: FocusHandle,
    pub search_focus: FocusHandle,
    pub inline_input_focus: FocusHandle,
    pub comment_input_focus: FocusHandle,
    pub input_marked_range: Option<Range<usize>>,
    pub input_select_all: bool,

    // Navigation
    pub route: ActiveRoute,
    pub history_back: Vec<ActiveRoute>,
    pub history_forward: Vec<ActiveRoute>,
    pub library_tab: LibraryTab,
    pub watch_filter: usize,
    pub watch_hero_index: usize,
    pub rail_collapsed: bool,

    // Predictable Tri-Atmosphere ownership (`EditorialLight` / `ObsidianCinema` / `DarkGlass`)
    pub preferred_atmosphere: Atmosphere,
    pub stage_cinema_auto: bool,
    pub atmosphere_t: f32,
    pub atmosphere_target_t: f32,
    pub atmosphere_anim_from: f32,
    pub glass_t: f32,
    pub glass_target_t: f32,
    pub glass_anim_from: f32,
    pub atmosphere_anim_start: Option<Instant>,
    pub pointer_pos: Option<Point<Pixels>>,

    // Precision 120Hz Apple ProMotion Liquid Spring + Film Optics animation state (#158)
    pub rail_width_spring: SpringValue,
    pub inspector_width_spring: SpringValue,
    pub cmd_palette_spring: SpringValue,
    pub modal_spring: SpringValue,
    pub atmo_pill_spring: SpringValue,
    pub stage_mode_spring: SpringValue,
    pub stage_viz_spring: SpringValue,
    pub inspector_tab_spring: SpringValue,
    pub settings_tab_spring: SpringValue,
    pub hero_aura_spring: SpringRgb,
    pub hero_prev_backdrop: Option<Arc<RenderImage>>,
    pub hero_transition_start: Option<Instant>,
    pub hero_transition_dir: f32,
    pub hero_dot_springs: [SpringValue; 5],
    pub stage_morph_spring: SpringValue,
    pub prev_shader_frame_slot: Option<Arc<RenderImage>>,
    pub viz_fade_start: Option<Instant>,
    /// Temporal memory of the vector instruments, stepped on the tick and borrowed while painting.
    pub vector_viz: Rc<RefCell<VectorVizState>>,
    /// `true` while a paused vector instrument is still easing to rest.
    pub vector_viz_settling: bool,
    pub pending_drop_images: Vec<Arc<RenderImage>>,
    pub eq_display_gains: [SpringValue; 10],
    pub preamp_display_spring: SpringValue,
    pub play_press_spring: SpringValue,
    pub route_enter_start: Option<Instant>,
    pub aura_rgb_smooth: [f32; 3],
    pub last_tick_at: Instant,

    // Real live feeds from `zeflux-yt` + Infinite Scroll continuation tokens
    pub watch_feed: FeedState,
    pub watch_continuation: Option<String>,
    pub watch_loading_more: bool,
    pub watch_filter_feeds: [Option<FeedState>; 4],
    pub watch_filter_continuations: [Option<String>; 4],
    pub watch_filter_loading_more: [bool; 4],
    pub watch_filter_generations: [u64; 4],
    pub listen_feed: FeedState,
    pub listen_continuation: Option<String>,
    pub listen_loading_more: bool,
    pub inbox_continuation: Option<String>,
    pub inbox_loading_more: bool,
    pub cmd_continuation: Option<String>,
    pub cmd_loading_more: bool,
    pub channel_feed: FeedState,
    pub channel_continuation: Option<String>,
    pub channel_loading_more: bool,
    pub channel_fetch_seq: u64,
    pub channel_page_cache: HashMap<String, CachedChannelPage>,
    pub channel_page_order: VecDeque<String>,
    pub rail_subs_expanded: bool,
    pub rail_subs_collapsed: bool,

    // Local SQLite data (`zeflux-core::store`)
    pub subscriptions: SharedList<ChannelSubscription>,
    pub playlists: Vec<Playlist>,
    pub selected_playlist_id: Option<String>,
    pub selected_playlist_items: SharedList<MediaItem>,
    pub history: SharedList<HistoryEntry>,
    pub custom_eq_presets: Vec<CustomEqPreset>,
    pub downloads: SharedList<DownloadRecord>,
    pub local_items: SharedList<MediaItem>,

    // Active playback & zero-stale switching state
    pub play_generation: u64,
    pub current_item: Option<MediaItem>,
    pub active_video_stream: Option<StreamFormat>,
    pub active_audio_stream: Option<StreamFormat>,
    pub queue: SharedList<MediaItem>,
    pub queue_index: Option<usize>,
    // Smart Autoplay Up Next (#248)
    pub autoplay_enabled: bool,
    pub autoplay_suggestions: SharedList<MediaItem>,
    pub autoplay_continuation: Option<String>,
    pub autoplay_seed_video_id: Option<String>,
    pub autoplay_prefer_music: bool,
    pub autoplay_loading: bool,
    pub autoplay_loading_more: bool,
    pub autoplay_generation: u64,
    pub autoplay_recent_ids: VecDeque<String>,
    pub autoplay_cache: HashMap<(String, bool), UpNextPage>,
    pub autoplay_cache_order: VecDeque<(String, bool)>,
    pub last_prefetched_video_id: Option<String>,
    pub playback_mode: PlaybackMode,
    pub visualizer_mode: VisualizerMode,
    pub eco_policy: EcoRenderPolicy,
    pub snapshot: PlayerSnapshot,
    pub metrics: AudioMetrics,
    pub cached_peaks: Arc<[f32]>,
    pub lyrics: Vec<LyricLine>,
    pub lyrics_offset_sec: f64,
    /// Springs, playback clock and shaped lines of the Lyrics scene.
    pub lyrics_stage: Rc<RefCell<LyricsStageState>>,
    pub last_auto_scrolled_lyric: Option<usize>,
    pub sponsors: Arc<[SponsorSegment]>,
    pub sponsorblock_enabled: bool,
    pub skipped_sponsor_uuids: HashSet<String>,
    pub sponsor_toast: Option<SponsorToast>,
    pub is_resolving_stream: bool,
    pub playback_error: Option<String>,
    pub playing_offline_file: bool,
    /// Automatic YouTube stream recovery tracker on decode error (max 2 retries with visitorData rotation).
    pub stream_error_retry_video_id: Option<String>,
    pub stream_error_retry_count: u8,
    /// Timestamp when the active track entered continuous `Playing` state (#391).
    pub track_play_started_at: Option<Instant>,
    /// Consecutive premature short-end counter (`>= 2` halts auto-advance circuit breaker, #391).
    pub consecutive_short_ends: u8,
    pub status_notice: Option<StatusNotice>,

    // Multi-Screen Hybrid Sorting state & persisted Library preferences (#412)
    pub library_sorts: LibrarySortPrefs,
    pub watch_sort: FeedSort,
    pub listen_sort: FeedSort,
    pub channel_sort: ChannelVideoSort,
    pub channel_server_sort: ChannelVideoSort,
    pub search_sort: SearchSort,
    pub search_server_sort: SearchSort,
    pub active_sort_popover: Option<(SortMenuTarget, Point<Pixels>)>,

    // Apple / Linear Editorial Loading System state (#414)
    pub radio_loading: bool,
    pub quality_switching: bool,
    pub syncing_library: bool,
    pub channel_sort_loading: bool,
    pub loading_anim_phase: f32,

    // Zero-leak GPUI RenderImage slots
    pub video_frame_slot: Option<Rc<ShownFrame>>,
    pub video_frame_gen: u64,
    pub clear_video_slot_pending: bool,
    pub shader_frame_slot: Option<Arc<RenderImage>>,
    pub last_shader_render: Instant,
    pub shader_start: Instant,
    pub paused_since: Option<Instant>,
    pub last_history_persist: Instant,
    pub saved_peaks_for_id: Option<String>,

    // Inspector (340px, 6 tabs: Info · Queue · Lyrics · Chapters · EQ · Ambient #199)
    pub inspector_open: bool,
    pub inspector_tab: InspectorTab,
    pub video_details_cache: HashMap<String, VideoInfoCacheEntry>,
    pub video_details_order: VecDeque<String>,
    pub video_info_loading_for: Option<String>,
    pub video_info_error: Option<(String, String)>,
    pub video_info_seq: u64,
    pub description_expanded: bool,
    pub comment_sort: CommentSort,
    pub comments_loading: bool,
    pub comments_loading_more: bool,
    pub comments_error: Option<String>,
    pub comments_seq: u64,
    pub expanded_reply_ids: HashSet<String>,
    pub loading_reply_ids: HashSet<String>,
    pub comment_input_active: bool,
    pub comment_input_text: String,
    pub comment_posting: bool,
    pub active_eq_band: Option<usize>,
    pub eq_dragging: bool,
    pub eq_preset_input_open: bool,
    pub eq_preset_name_input: String,
    pub new_playlist_input_open: bool,
    pub new_playlist_name_input: String,
    // YouTube Playlist Import & 1-Click Re-Sync (#324, #367)
    pub playlist_import_bar_open: bool,
    pub playlist_import_input_active: bool,
    pub playlist_import_url_input: String,
    pub playlist_import_busy: bool,
    pub playlist_resync_busy: bool,
    pub selected_remote_playlist_id: Option<String>,
    pub remote_playlist_preview_loading: bool,
    pub remote_playlist_loading_more: bool,
    pub remote_playlist_fetch_generation: u64,
    pub remote_playlist_cache: HashMap<String, CachedRemotePlaylist>,
    pub remote_playlist_cache_order: VecDeque<String>,
    pub local_playlist_continuations: HashMap<String, String>,

    // Modals, Popovers & Interactions
    pub command_palette_open: bool,
    pub cmd_query: String,
    pub cmd_selected: usize,
    pub cmd_search_results: SharedList<MediaItem>,
    pub cmd_searching: bool,
    pub cmd_music_only: bool,
    pub cmd_search_seq: u64,
    pub about_open: bool,
    pub download_menu_item: Option<MediaItem>,
    pub playlist_picker_item: Option<MediaItem>,
    pub context_menu: Option<ContextMenuState>,

    // Chrome hover, Split Dual-Island Playbar physics & scrubber state
    pub window_controls_hovered: bool,
    pub appbar_hovered: bool,
    pub capsule_hovered: bool,
    pub volume_hovered: bool,
    pub volume_dragging: bool,
    pub vinyl_angle_rad: f32,
    pub vinyl_angular_vel: SpringValue,
    pub last_pointer_activity: Instant,
    pub cinema_hud_spring: SpringValue,
    pub scrubber_hover_progress: Option<f32>,
    pub scrubber_dragging: bool,
    // Apple TV+ / IINA On-Video Hover Glass HUD & True Video-Only Fullscreen (#176, #217)
    pub video_hud_opacity: SpringValue,
    pub video_hud_hovered: bool,
    pub video_surface_hovered: bool,
    pub video_hud_dismissed: bool,
    pub last_video_pointer_activity: Instant,
    pub video_hud_menu: Option<VideoHudMenu>,
    pub video_hud_ripple: Option<(VideoHudRippleKind, Instant)>,
    pub video_fullscreen: bool,
    pub video_fullscreen_saw_os_fs: bool,
    pub pending_exit_os_fullscreen: bool,
    pub video_captions_enabled: bool,
    pub video_fill_mode: bool,
    pub repeat_mode: RepeatMode,
    pub shuffle_enabled: bool,
    pub unshuffled_queue: Option<Vec<MediaItem>>,
    pub video_quality_override: Option<VideoQuality>,
    pub playback_speed: f32,
    pub last_video_click: Option<(Instant, bool)>,
    pub pip_window: Option<WindowHandle<PipWindow>>,
    pub dynamic_island_window: Option<WindowHandle<DynamicIslandWindow>>,
    pub main_window_handle: Option<AnyWindowHandle>,
    pub notified_completed_downloads: HashSet<String>,
    pub watch_scroll: ScrollHandle,
    /// Window size of the frame being built; views window their rows against it.
    pub view_size: Size<Pixels>,
    pub lists: ViewLists,
    pub chrome: ChromePanes,
    pub live: LiveSlots,
    pub live_anchor: Entity<LiveAnchor>,
    /// Collects the artwork a recorded pane shows while that pane is being built.
    held_artwork: RefCell<Option<Vec<Arc<RenderImage>>>>,
    shared_chapters: RefCell<Arc<[Chapter]>>,
    /// Transport details the panes print; they are recorded again when one of them flips.
    recorded_marks: TransportMarks,
    pub listen_scroll: ScrollHandle,
    pub cmd_scroll: ScrollHandle,
    pub inspector_scroll: ScrollHandle,
    pub channel_scroll: ScrollHandle,
    pub library_scroll: ScrollHandle,
    pub playlist_sidebar_scroll: ScrollHandle,
    pub playlist_tracks_scroll: ScrollHandle,
    pub back_to_top_visible: bool,

    // Wave 2: AppSettings, Floating Settings Modal, Multi-Account Auth, Smart Inbox, Sync & Marquee
    pub settings: AppSettings,
    pub settings_open: bool,
    pub settings_tab: SettingsTab,
    pub accounts: Vec<AccountProfile>,
    pub active_account: Option<AccountProfile>,
    pub incognito_mode: bool,
    pub account_popover_open: bool,
    pub sign_in_modal_open: bool,
    pub sign_in_busy: bool,
    pub sign_in_error: Option<String>,
    /// Profiles to choose from, once a browser with several of them is picked for sign-in.
    pub browser_profiles: Option<(BrowserKind, Vec<zeflux_core::BrowserProfile>)>,
    pub device_code_session: Option<DeviceCodeSession>,
    pub device_code_status: Option<String>,
    pub inbox_items: SharedList<InboxItem>,
    pub inbox_loading: bool,
    pub watch_later_items: SharedList<MediaItem>,
    pub liked_music_items: SharedList<MediaItem>,
    pub remote_playlists: Vec<RemotePlaylist>,
    pub liked_video_ids: HashSet<String>,
    pub stage_title_hovered: bool,
    pub capsule_title_hovered: bool,
    pub track_marquee_epoch: Instant,
    pub db_size_bytes: u64,
    pub last_remote_progress_report: Instant,

    // In-App Auto-Updater (#317)
    pub update_state: UpdateUiState,
    pub update_modal_open: bool,
    pub update_check_generation: u64,

    // Optional yt-dlp Fallback Installer State (#374)
    pub ytdlp_installed_any: bool,
    pub ytdlp_installed_managed: bool,
    pub ytdlp_install_busy: bool,
    pub ytdlp_install_progress: f32,
    pub ytdlp_install_error: Option<String>,

    // Startup benchmark & 0-FPS idle power gating
    pub first_frame_logged: bool,
    pub pre_mute_volume: f32,
    pub window_is_active: bool,
    pub tick_running: bool,
    pub last_rendered_pos_sec: f64,
    pub last_caret_bucket: u64,
    pub unfocused_since: Option<Instant>,
    pub wgpu_away_since: Option<Instant>,
    pub idle_caches_trimmed: bool,
}

impl ZefluxAppShell {
    pub fn new(services: Arc<ZefluxServices>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        macos_window::configure_frameless_macos_window(window);

        let prefs = services.store.load_preferences().unwrap_or_default();
        let settings = services.store.load_app_settings().unwrap_or_default();
        let autoplay_enabled = services
            .store
            .get_pref_raw::<bool>(AUTOPLAY_ENABLED_PREF_KEY)
            .ok()
            .flatten()
            .unwrap_or(true);
        let library_sorts = services
            .store
            .get_pref_raw::<LibrarySortPrefs>(LIBRARY_SORT_PREFS_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        let playback_order = services
            .store
            .get_pref_raw::<PlaybackOrderPrefs>(PLAYBACK_ORDER_PREFS_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        let rail_subs_collapsed = services
            .store
            .get_pref_raw::<bool>(RAIL_SUBS_COLLAPSED_PREF_KEY)
            .ok()
            .flatten()
            .unwrap_or(false);
        services.auth.set_incognito(settings.incognito_mode);
        services.yt.set_locale_hl(settings.language.code());
        let accounts = services.auth.list_accounts().unwrap_or_default();
        let active_account = services.auth.active_account();
        let incognito_mode = services.auth.is_incognito();
        let db_size_bytes = services.store.db_size_bytes();
        services.media.set_volume(prefs.volume);
        services.media.set_dsp(prefs.dsp.clone());
        services.media.set_ambient(prefs.ambient);

        let subscriptions = services.store.list_subscriptions().unwrap_or_default();
        let playlists = services.store.list_playlists().unwrap_or_default();
        let selected_playlist_id = playlists.first().map(|p| p.id.clone());
        let selected_playlist_items = selected_playlist_id
            .as_deref()
            .and_then(|id| services.store.list_playlist_items(id).ok())
            .unwrap_or_default();
        let history = services.store.list_history(50).unwrap_or_default();
        let custom_eq_presets = services.store.list_custom_eq_presets().unwrap_or_default();
        let downloads = services.downloads.list_jobs();

        let snapshot = services.media.snapshot();
        let metrics = services.media.latest_metrics();
        let focus_handle = cx.focus_handle();
        let search_focus = cx.focus_handle();
        let inline_input_focus = cx.focus_handle();
        let comment_input_focus = cx.focus_handle();
        focus_handle.focus(window);

        let initial_t = prefs.atmosphere.target_t();
        let initial_glass_t = prefs.atmosphere.glass_t();
        let initial_atmo_slot = Self::atmosphere_slot(prefs.atmosphere);
        let initial_viz_slot = Self::viz_slot(prefs.visualizer_mode);
        let initial_rail_w = if prefs.rail_collapsed { 64.0 } else { 224.0 };
        let initial_eq_gains = std::array::from_fn(|i| {
            SpringValue::new(prefs.dsp.gains_db[i], SPRING_LIQUID)
        });
        let initial_preamp = SpringValue::new(prefs.dsp.preamp_db, SPRING_LIQUID);
        let initial_hero_dots = std::array::from_fn(|i| {
            SpringValue::new(if i == 0 { 18.0 } else { 5.0 }, SPRING_LIQUID)
        });
        let now = Instant::now();

        let mut shell = Self {
            services,
            focus_handle,
            search_focus,
            inline_input_focus,
            comment_input_focus,
            input_marked_range: None,
            input_select_all: false,
            route: ActiveRoute::Watch,
            history_back: Vec::new(),
            history_forward: Vec::new(),
            library_tab: LibraryTab::History,
            watch_filter: 0,
            watch_hero_index: 0,
            rail_collapsed: prefs.rail_collapsed,
            preferred_atmosphere: prefs.atmosphere,
            stage_cinema_auto: false,
            atmosphere_t: initial_t,
            atmosphere_target_t: initial_t,
            atmosphere_anim_from: initial_t,
            glass_t: initial_glass_t,
            glass_target_t: initial_glass_t,
            glass_anim_from: initial_glass_t,
            atmosphere_anim_start: None,
            pointer_pos: None,
            rail_width_spring: SpringValue::new(initial_rail_w, SPRING_MORPH),
            inspector_width_spring: SpringValue::new(0.0, SPRING_MORPH),
            cmd_palette_spring: SpringValue::new(0.0, SPRING_SNAPPY),
            modal_spring: SpringValue::new(0.0, SPRING_SNAPPY),
            atmo_pill_spring: SpringValue::new(initial_atmo_slot, SPRING_LIQUID),
            stage_mode_spring: SpringValue::new(0.0, SPRING_LIQUID),
            stage_viz_spring: SpringValue::new(initial_viz_slot, SPRING_LIQUID),
            inspector_tab_spring: SpringValue::new(0.0, SPRING_LIQUID),
            settings_tab_spring: SpringValue::new(0.0, SPRING_LIQUID),
            hero_aura_spring: SpringRgb::new([0.20, 0.24, 0.38], SPRING_INERTIA),
            hero_prev_backdrop: None,
            hero_transition_start: None,
            hero_transition_dir: 1.0,
            hero_dot_springs: initial_hero_dots,
            stage_morph_spring: SpringValue::new(1.0, SPRING_LIQUID),
            prev_shader_frame_slot: None,
            viz_fade_start: None,
            vector_viz: Rc::default(),
            vector_viz_settling: false,
            pending_drop_images: Vec::new(),
            eq_display_gains: initial_eq_gains,
            preamp_display_spring: initial_preamp,
            play_press_spring: SpringValue::new(1.0, SPRING_SNAPPY),
            route_enter_start: Some(now),
            aura_rgb_smooth: [0.16, 0.14, 0.22],
            last_tick_at: now,
            watch_feed: FeedState::Loading,
            watch_continuation: None,
            watch_loading_more: false,
            watch_filter_feeds: [None, None, None, None],
            watch_filter_continuations: [None, None, None, None],
            watch_filter_loading_more: [false; 4],
            watch_filter_generations: [0; 4],
            listen_feed: FeedState::Loading,
            listen_continuation: None,
            listen_loading_more: false,
            inbox_continuation: None,
            inbox_loading_more: false,
            cmd_continuation: None,
            cmd_loading_more: false,
            channel_feed: FeedState::Loading,
            channel_continuation: None,
            channel_loading_more: false,
            channel_fetch_seq: 0,
            channel_page_cache: HashMap::new(),
            channel_page_order: VecDeque::new(),
            rail_subs_expanded: false,
            rail_subs_collapsed,
            subscriptions: subscriptions.into(),
            playlists,
            selected_playlist_id,
            selected_playlist_items: selected_playlist_items.into(),
            history: history.into(),
            custom_eq_presets,
            downloads: downloads.into(),
            local_items: SharedList::default(),
            play_generation: 0,
            current_item: None,
            active_video_stream: None,
            active_audio_stream: None,
            queue: SharedList::default(),
            queue_index: None,
            autoplay_enabled,
            autoplay_suggestions: SharedList::default(),
            autoplay_continuation: None,
            autoplay_seed_video_id: None,
            autoplay_prefer_music: false,
            autoplay_loading: false,
            autoplay_loading_more: false,
            autoplay_generation: 0,
            autoplay_recent_ids: VecDeque::new(),
            autoplay_cache: HashMap::new(),
            autoplay_cache_order: VecDeque::new(),
            last_prefetched_video_id: None,
            playback_mode: PlaybackMode::CinemaVideo,
            visualizer_mode: prefs.visualizer_mode,
            eco_policy: prefs.eco_policy,
            snapshot,
            metrics,
            cached_peaks: Arc::from([]),
            lyrics: Vec::new(),
            lyrics_offset_sec: 0.0,
            lyrics_stage: Rc::default(),
            last_auto_scrolled_lyric: None,
            sponsors: Arc::from([]),
            sponsorblock_enabled: prefs.sponsorblock_enabled,
            skipped_sponsor_uuids: HashSet::new(),
            sponsor_toast: None,
            is_resolving_stream: false,
            playback_error: None,
            playing_offline_file: false,
            stream_error_retry_video_id: None,
            stream_error_retry_count: 0,
            track_play_started_at: None,
            consecutive_short_ends: 0,
            status_notice: None,
            library_sorts,
            watch_sort: FeedSort::Default,
            listen_sort: FeedSort::Default,
            channel_sort: ChannelVideoSort::Latest,
            channel_server_sort: ChannelVideoSort::Latest,
            search_sort: SearchSort::Relevance,
            search_server_sort: SearchSort::Relevance,
            active_sort_popover: None,
            radio_loading: false,
            quality_switching: false,
            syncing_library: false,
            channel_sort_loading: false,
            loading_anim_phase: 0.0,
            video_frame_slot: None,
            video_frame_gen: 0,
            clear_video_slot_pending: false,
            shader_frame_slot: None,
            last_shader_render: now,
            shader_start: now,
            paused_since: Some(now),
            last_history_persist: now,
            saved_peaks_for_id: None,
            inspector_open: false,
            inspector_tab: InspectorTab::Info,
            video_details_cache: HashMap::new(),
            video_details_order: VecDeque::new(),
            video_info_loading_for: None,
            video_info_error: None,
            video_info_seq: 0,
            description_expanded: false,
            comment_sort: CommentSort::Top,
            comments_loading: false,
            comments_loading_more: false,
            comments_error: None,
            comments_seq: 0,
            expanded_reply_ids: HashSet::new(),
            loading_reply_ids: HashSet::new(),
            comment_input_active: false,
            comment_input_text: String::new(),
            comment_posting: false,
            active_eq_band: None,
            eq_dragging: false,
            eq_preset_input_open: false,
            eq_preset_name_input: String::new(),
            new_playlist_input_open: false,
            new_playlist_name_input: String::new(),
            playlist_import_bar_open: false,
            playlist_import_input_active: false,
            playlist_import_url_input: String::new(),
            playlist_import_busy: false,
            playlist_resync_busy: false,
            selected_remote_playlist_id: None,
            remote_playlist_preview_loading: false,
            remote_playlist_loading_more: false,
            remote_playlist_fetch_generation: 0,
            remote_playlist_cache: HashMap::new(),
            remote_playlist_cache_order: VecDeque::new(),
            local_playlist_continuations: HashMap::new(),
            command_palette_open: false,
            cmd_query: String::new(),
            cmd_selected: 0,
            cmd_search_results: SharedList::default(),
            cmd_searching: false,
            cmd_music_only: false,
            cmd_search_seq: 0,
            about_open: false,
            download_menu_item: None,
            playlist_picker_item: None,
            context_menu: None,
            window_controls_hovered: false,
            appbar_hovered: false,
            capsule_hovered: false,
            volume_hovered: false,
            volume_dragging: false,
            vinyl_angle_rad: 0.0,
            vinyl_angular_vel: SpringValue::new(0.0, SPRING_INERTIA),
            last_pointer_activity: now,
            cinema_hud_spring: SpringValue::new(1.0, SPRING_LIQUID),
            scrubber_hover_progress: None,
            scrubber_dragging: false,
            video_hud_opacity: SpringValue::new(0.0, SPRING_LIQUID),
            video_hud_hovered: false,
            video_surface_hovered: false,
            video_hud_dismissed: false,
            last_video_pointer_activity: now,
            video_hud_menu: None,
            video_hud_ripple: None,
            video_fullscreen: false,
            video_fullscreen_saw_os_fs: false,
            pending_exit_os_fullscreen: false,
            video_captions_enabled: false,
            video_fill_mode: false,
            repeat_mode: playback_order.repeat,
            shuffle_enabled: playback_order.shuffle,
            unshuffled_queue: None,
            video_quality_override: None,
            playback_speed: 1.0,
            last_video_click: None,
            pip_window: None,
            dynamic_island_window: None,
            main_window_handle: Some(window.window_handle()),
            notified_completed_downloads: HashSet::new(),
            watch_scroll: ScrollHandle::new(),
            view_size: Size::default(),
            lists: ViewLists::default(),
            chrome: ChromePanes::new(cx),
            live: LiveSlots::default(),
            live_anchor: cx.new(|_| LiveAnchor),
            held_artwork: RefCell::new(None),
            shared_chapters: RefCell::new(Arc::from([])),
            recorded_marks: TransportMarks::default(),
            listen_scroll: ScrollHandle::new(),
            cmd_scroll: ScrollHandle::new(),
            inspector_scroll: ScrollHandle::new(),
            channel_scroll: ScrollHandle::new(),
            library_scroll: ScrollHandle::new(),
            playlist_sidebar_scroll: ScrollHandle::new(),
            playlist_tracks_scroll: ScrollHandle::new(),
            back_to_top_visible: false,
            settings,
            settings_open: false,
            settings_tab: SettingsTab::Appearance,
            accounts,
            active_account,
            incognito_mode,
            account_popover_open: false,
            sign_in_modal_open: false,
            sign_in_busy: false,
            sign_in_error: None,
            browser_profiles: None,
            device_code_session: None,
            device_code_status: None,
            inbox_items: SharedList::default(),
            inbox_loading: false,
            watch_later_items: SharedList::default(),
            liked_music_items: SharedList::default(),
            remote_playlists: Vec::new(),
            liked_video_ids: HashSet::new(),
            stage_title_hovered: false,
            capsule_title_hovered: false,
            track_marquee_epoch: now,
            db_size_bytes,
            last_remote_progress_report: now,
            update_state: UpdateUiState::Idle,
            update_modal_open: false,
            update_check_generation: 0,
            ytdlp_installed_any: false,
            ytdlp_installed_managed: false,
            ytdlp_install_busy: false,
            ytdlp_install_progress: 0.0,
            ytdlp_install_error: None,
            first_frame_logged: false,
            pre_mute_volume: prefs.volume.max(0.5),
            window_is_active: true,
            tick_running: false,
            last_rendered_pos_sec: -1.0,
            last_caret_bucket: 0,
            unfocused_since: None,
            wgpu_away_since: None,
            idle_caches_trimmed: false,
        };

        // Immediately park FFT worker & hidden video gate on Watch Home startup (0% idle FFT CPU, #398, #404)
        shell.sync_media_resource_gates();

        // Pre-seed already-completed downloads so old history does not fire a startup Dynamic Island peek.
        for rec in shell.downloads.iter() {
            if rec.status == DownloadStatus::Completed {
                shell.notified_completed_downloads.insert(rec.id.clone());
            }
        }
        shell.sync_shared_bridge();

        // Zero-CPU event-driven Dynamic Island command bridge: wakes ZefluxAppShell instantly (<1ms)
        // when the user interacts with the notch Mini-Hub even while the main window is paused/hidden.
        {
            let notify = Arc::clone(&shell.services.island_cmd_notify);
            cx.spawn(async move |this, cx| {
                loop {
                    notify.notified().await;
                    let alive = this
                        .update(cx, |shell, cx| {
                            shell.process_island_commands(cx);
                            shell.ensure_tick_loop(cx);
                            cx.notify();
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
            })
            .detach();
        }

        // Launch the system-wide Dynamic Island overlay shortly after first frame so startup latency stays crisp.
        if shell.settings.dynamic_island_enabled {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(90))
                    .await;
                let _ = this.update(cx, |shell, cx| {
                    if shell.settings.dynamic_island_enabled {
                        shell.open_dynamic_island_window(cx);
                    }
                });
            })
            .detach();
        }

        // Zero-CPU event-driven listener with 16ms frame coalescing: absorbs bursts of 20+
        // thumbnails decoding together into 1–2 GPUI repaints instead of 20 full layout passes (#159, #348).
        {
            let thumbs = Arc::clone(&shell.services.thumbnails);
            cx.spawn(async move |this, cx| {
                let mut seen = thumbs.ready_epoch();
                loop {
                    thumbs.wait_for_ready(&mut seen).await;
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                    seen = thumbs.ready_epoch();
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }

        // Sort subscriptions activity-first (unread + recently watched + guide order) & warm avatars
        shell.sort_subscriptions_by_activity();
        shell.prefetch_subscription_avatars(cx);
        // Pin & prefetch thumbnails for SQLite Continue Watching / History cards + active avatar
        shell.prefetch_pinned_thumbnails(cx);

        // Kick off live YouTube Watch + YouTube Music Listen fetches asynchronously
        shell.refresh_watch_feed(cx);
        shell.refresh_listen_feed(cx);
        if shell.active_account.is_some() && !shell.incognito_mode {
            // Fast standalone subscription sync so real circular channel avatars load immediately
            // (and backfill any legacy SQLite subscription rows missing `avatar_url`).
            shell.refresh_account_subscriptions(cx);
            shell.refresh_subscription_inbox(cx);
            shell.refresh_account_library(cx);
        }
        // Background non-blocking startup check for `ffmpeg` & `yt-dlp` runtime tools (#225)
        shell.check_runtime_dependencies_async(cx);
        // Silent 3s delayed startup update check (#317) — skipped during silent QA / CI
        if shell.settings.auto_check_updates
            && std::env::var_os("ZEFLUX_MUTE").is_none()
            && std::env::var_os("CI").is_none()
        {
            shell.schedule_silent_update_check(cx);
        }
        shell.ensure_tick_loop(cx);
        shell
    }

    fn schedule_silent_update_check(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(3))
                .await;
            let _ = this.update(cx, |shell, cx| {
                if shell.settings.auto_check_updates
                    && matches!(shell.update_state, UpdateUiState::Idle)
                {
                    shell.check_for_updates(false, cx);
                }
            });
        })
        .detach();
    }

    fn check_runtime_dependencies_async(&self, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn_blocking(move || {
            let missing = detect_missing_runtime_deps();
            let _ = tx.send(missing);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(missing) = rx.await {
                if missing.is_empty() {
                    return;
                }
                let _ = this.update(cx, |shell, cx| {
                    let msg = missing_deps_install_hint(&missing, shell.settings.language);
                    tracing::warn!(missing = ?missing, "{msg}");
                    shell.set_notice(msg, cx);
                });
            }
        })
        .detach();
    }

    pub fn atmosphere_slot(a: Atmosphere) -> f32 {
        match a {
            Atmosphere::EditorialLight => 0.0,
            Atmosphere::ObsidianCinema => 1.0,
            Atmosphere::DarkGlass => 2.0,
        }
    }

    pub fn viz_slot(mode: VisualizerMode) -> f32 {
        match mode {
            VisualizerMode::Orb => 0.0,
            VisualizerMode::Ridge => 1.0,
            VisualizerMode::Aurora => 2.0,
            VisualizerMode::Pulse => 3.0,
            VisualizerMode::Lyrics => 4.0,
            VisualizerMode::Grille => 5.0,
        }
    }

    pub fn inspector_tab_slot(tab: InspectorTab) -> f32 {
        match tab {
            InspectorTab::Info => 0.0,
            InspectorTab::Queue => 1.0,
            InspectorTab::Lyrics => 2.0,
            InspectorTab::Chapters => 3.0,
            InspectorTab::Eq => 4.0,
            InspectorTab::Ambient => 5.0,
        }
    }

    pub fn settings_tab_slot(tab: SettingsTab) -> f32 {
        match tab {
            SettingsTab::Appearance => 0.0,
            SettingsTab::Playback => 1.0,
            SettingsTab::Downloads => 2.0,
            SettingsTab::Accounts => 3.0,
            SettingsTab::Shortcuts => 4.0,
            SettingsTab::About => 5.0,
        }
    }

    pub fn select_inspector_tab(&mut self, tab: InspectorTab, cx: &mut Context<Self>) {
        self.inspector_tab = tab;
        if tab != InspectorTab::Info {
            self.comment_input_active = false;
        }
        self.inspector_tab_spring
            .set_target(Self::inspector_tab_slot(tab));
        if tab == InspectorTab::Info {
            self.ensure_video_info_loaded(cx);
        } else if tab == InspectorTab::Queue {
            self.ensure_autoplay_loaded(cx);
        }
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    pub fn select_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.settings_tab = tab;
        self.settings_tab_spring
            .set_target(Self::settings_tab_slot(tab));
        if tab == SettingsTab::Downloads {
            self.db_size_bytes = self.services.store.db_size_bytes();
        } else if tab == SettingsTab::About {
            self.services
                .thumbnails
                .request_avatar_load(CREATOR_AVATAR_URL);
        }
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    /// Select a featured Watch Cinema Hero pick with smooth 320ms optical crossfade,
    /// directional parallax settle, spring-animated dot widths, and smooth RGB aura morph (#158).
    pub fn select_watch_hero(
        &mut self,
        next_idx: usize,
        dir: f32,
        prev_backdrop: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) {
        // `prev_backdrop` is borrowed from `ThumbnailCache`, which owns its GPU atlas lifecycle
        // and evicts it via `drain_evicted()`. Simply swap the Arc without dropping from atlas!
        self.hero_prev_backdrop = prev_backdrop;
        self.watch_hero_index = next_idx;
        self.hero_transition_start = Some(Instant::now());
        self.hero_transition_dir = dir;
        for (i, dot) in self.hero_dot_springs.iter_mut().enumerate() {
            dot.set_target(if i == (next_idx % 5) { 18.0 } else { 5.0 });
        }
        if let Some(rgb) = self.current_watch_hero_dominant_rgb() {
            self.hero_aura_spring.set_target(rgb);
        }
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    /// Trigger spring-damped micro-press depression on the centerpiece Play/Pause button (`0.93 -> 1.0`).
    pub fn press_play_button(&mut self, pressed: bool, cx: &mut Context<Self>) {
        self.play_press_spring
            .set_target(if pressed { 0.93 } else { 1.0 });
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    /// Normalize protocol-relative (`//yt3.ggpht.com/...`) or `http://` URLs to `https://`.
    pub fn normalize_https_url(url: Option<&str>) -> Option<String> {
        let trimmed = url?.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.starts_with("//") {
            Some(format!("https:{trimmed}"))
        } else if let Some(rest) = trimmed.strip_prefix("http://") {
            Some(format!("https://{rest}"))
        } else {
            Some(trimmed.to_string())
        }
    }

    /// Sort subscriptions activity-first:
    /// 1) `unread == true` (new uploads / live from YouTube `/guide`),
    /// 2) channels recently watched in local History (by most recent `played_at`),
    /// 3) YouTube activity order (`subscribed_at` descending),
    /// 4) alphabetical tiebreaker.
    pub fn sort_subscriptions_by_activity(&mut self) {
        let mut recent_by_id: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        let mut recent_by_name: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        for h in self.history.iter() {
            if let Some(ref cid) = h.item.channel_id {
                if !cid.is_empty() {
                    recent_by_id
                        .entry(cid.clone())
                        .and_modify(|t| *t = (*t).max(h.played_at))
                        .or_insert(h.played_at);
                }
            }
            let cname = h.item.channel.trim().to_lowercase();
            if !cname.is_empty() {
                recent_by_name
                    .entry(cname)
                    .and_modify(|t| *t = (*t).max(h.played_at))
                    .or_insert(h.played_at);
            }
        }
        for sub in self.subscriptions.iter_mut() {
            sub.avatar_url = Self::normalize_https_url(sub.avatar_url.as_deref());
        }
        self.subscriptions.sort_by(|a, b| {
            let a_recent = recent_by_id
                .get(&a.channel_id)
                .copied()
                .or_else(|| recent_by_name.get(&a.name.trim().to_lowercase()).copied())
                .unwrap_or(0);
            let b_recent = recent_by_id
                .get(&b.channel_id)
                .copied()
                .or_else(|| recent_by_name.get(&b.name.trim().to_lowercase()).copied())
                .unwrap_or(0);
            b.unread
                .cmp(&a.unread)
                .then_with(|| (b_recent > 0).cmp(&(a_recent > 0)))
                .then_with(|| b_recent.cmp(&a_recent))
                .then_with(|| b.subscribed_at.cmp(&a.subscribed_at))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }

    /// Prefetch circular avatars into the isolated `256`-entry tiny-avatar LRU (`~1.9 MB` RAM)
    /// so Rail & Library subscription rows appear immediately without clicking or thrashing (#159, #182).
    pub fn prefetch_subscription_avatars(&mut self, _cx: &mut Context<Self>) {
        let limit = if self.rail_subs_expanded { 128 } else { 16 };
        let urls: Vec<String> = self
            .subscriptions
            .iter()
            .take(limit)
            .filter_map(|s| Self::normalize_https_url(s.avatar_url.as_deref()))
            .collect();
        for url in urls {
            self.services.thumbnails.request_avatar_load(&url);
        }
    }

    /// Resolve the best available circular channel avatar URL for any `MediaItem` (`#165`):
    /// uses `item.channel_avatar_url` first, falling back to a matching local subscription's avatar.
    pub fn channel_avatar_for_item(&self, item: &MediaItem) -> Option<String> {
        Self::channel_avatar_url(item, &self.subscriptions)
    }

    /// Avatar of the item's channel: its own URL, else the one of a matching subscription.
    pub fn channel_avatar_url(
        item: &MediaItem,
        channels: &[ChannelSubscription],
    ) -> Option<String> {
        if let Some(url) = Self::normalize_https_url(item.channel_avatar_url.as_deref()) {
            return Some(url);
        }
        channels
            .iter()
            .find(|s| {
                item.channel_id
                    .as_deref()
                    .is_some_and(|cid| !cid.is_empty() && s.channel_id == cid)
                    || (!item.channel.is_empty() && s.name.eq_ignore_ascii_case(&item.channel))
            })
            .and_then(|s| Self::normalize_https_url(s.avatar_url.as_deref()))
    }

    /// Standalone fast YouTube subscription sync so Rail circular avatars arrive immediately
    /// on startup (and backfill any legacy SQLite rows whose `avatar_url` was `None`) (#159).
    pub fn refresh_account_subscriptions(&mut self, cx: &mut Context<Self>) {
        if self.active_account.is_none() || self.incognito_mode {
            return;
        }
        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let subs = yt.fetch_account_subscriptions().await.unwrap_or_default();
            let _ = tx.send(subs);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(subs) = rx.await {
                if subs.is_empty() {
                    return;
                }
                let _ = this.update(cx, |shell, cx| {
                    for s in subs {
                        let _ = shell.services.store.upsert_subscription(&s);
                    }
                    shell.subscriptions = shell
                        .services
                        .store
                        .list_subscriptions()
                        .unwrap_or_default()
                        .into();
                    shell.sort_subscriptions_by_activity();
                    shell.prefetch_subscription_avatars(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn toggle_rail_subs_expanded(&mut self, cx: &mut Context<Self>) {
        self.rail_subs_expanded = !self.rail_subs_expanded;
        self.prefetch_subscription_avatars(cx);
        cx.notify();
    }

    /// Collapse or expand the sidebar Subscriptions section and persist to SQLite (#448).
    pub fn toggle_rail_subs_collapsed(&mut self, cx: &mut Context<Self>) {
        self.rail_subs_collapsed = !self.rail_subs_collapsed;
        let _ = self
            .services
            .store
            .set_pref_raw(RAIL_SUBS_COLLAPSED_PREF_KEY, &self.rail_subs_collapsed);
        if !self.rail_subs_collapsed {
            self.prefetch_subscription_avatars(cx);
        }
        cx.notify();
    }

    /// Build a deterministic cache key separating each channel's server-ordered pages
    /// (`Latest`, `Popular`, `Oldest`) so revisiting a tab is instant (#412).
    pub fn channel_cache_key(
        channel_id: &str,
        channel_name: &str,
        server_sort: ChannelVideoSort,
    ) -> String {
        let base = if !channel_id.is_empty() {
            channel_id.to_string()
        } else {
            channel_name.to_lowercase()
        };
        if base.is_empty() {
            return String::new();
        }
        let tag = match server_sort {
            ChannelVideoSort::Popular => "popular",
            ChannelVideoSort::Oldest => "oldest",
            _ => "latest",
        };
        format!("{base}:{tag}")
    }

    /// Open a dedicated Editorial Channel Page (`ActiveRoute::Channel`) and fetch its live videos.
    pub fn open_channel(&mut self, mut channel: ChannelSubscription, cx: &mut Context<Self>) {
        channel.avatar_url = Self::normalize_https_url(channel.avatar_url.as_deref());
        if let Some(ref av) = channel.avatar_url {
            self.services.thumbnails.request_avatar_load(av);
        }
        // Clear unread badge on visit
        if let Some(existing) = self
            .subscriptions
            .iter_mut()
            .find(|s| !channel.channel_id.is_empty() && s.channel_id == channel.channel_id)
        {
            existing.unread = false;
        }
        self.channel_sort = ChannelVideoSort::Latest;
        self.channel_server_sort = ChannelVideoSort::Latest;
        self.channel_sort_loading = false;
        self.channel_scroll.set_offset(point(px(0.0), px(0.0)));
        self.navigate(ActiveRoute::Channel(channel.clone()), cx);
        let cache_key = Self::channel_cache_key(
            &channel.channel_id,
            &channel.name,
            ChannelVideoSort::Latest,
        );
        if let Some(cached) = self.channel_page_cache.get(&cache_key).cloned() {
            self.channel_feed = FeedState::Loaded(cached.items);
            self.channel_continuation = cached.continuation;
            self.channel_loading_more = false;
            cx.notify();
            return;
        }
        self.refresh_channel_feed(channel, cx);
    }

    /// Open the Editorial Channel Page for any `MediaItem` (matching subscribed metadata if known).
    pub fn open_channel_for_item(&mut self, item: &MediaItem, cx: &mut Context<Self>) {
        let item_avatar = Self::normalize_https_url(item.channel_avatar_url.as_deref());
        let matched = self.subscriptions.iter().find(|s| {
            item.channel_id
                .as_deref()
                .is_some_and(|cid| !cid.is_empty() && s.channel_id == cid)
                || s.name.eq_ignore_ascii_case(&item.channel)
        });
        let sub = if let Some(existing) = matched {
            let mut s = existing.clone();
            if s.avatar_url.is_none() {
                s.avatar_url = item_avatar;
            }
            s
        } else {
            ChannelSubscription {
                channel_id: item.channel_id.clone().unwrap_or_default(),
                name: item.channel.clone(),
                handle: None,
                avatar_url: item_avatar,
                subscribed_at: 0,
                unread: false,
            }
        };
        self.open_channel(sub, cx);
    }

    /// Fetch the first page of videos for `channel` via `yt.fetch_channel_videos_paged_with_sort(...)`.
    pub fn refresh_channel_feed(&mut self, channel: ChannelSubscription, cx: &mut Context<Self>) {
        self.channel_fetch_seq = self.channel_fetch_seq.wrapping_add(1);
        let seq = self.channel_fetch_seq;
        let server_sort = if self.channel_server_sort.is_server_sort() {
            self.channel_server_sort
        } else {
            ChannelVideoSort::Latest
        };
        self.channel_feed = FeedState::Loading;
        self.channel_continuation = None;
        self.channel_loading_more = false;
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let cid = channel.channel_id.clone();
        let cname = channel.name.clone();
        let cache_key = Self::channel_cache_key(&cid, &cname, server_sort);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt
                .fetch_channel_videos_paged_with_sort(&cid, &cname, server_sort, None)
                .await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.channel_fetch_seq != seq {
                        return;
                    }
                    shell.channel_sort_loading = false;
                    match result {
                        Ok(page) => {
                            let items = SharedList::from(page.items);
                            let urls: Vec<String> = items
                                .iter()
                                .filter_map(Self::effective_thumbnail_url)
                                .take(16)
                                .collect();
                            shell.cache_channel_page(
                                cache_key,
                                CachedChannelPage {
                                    items: items.clone(),
                                    continuation: page.continuation.clone(),
                                },
                            );
                            shell.channel_feed = FeedState::Loaded(items);
                            shell.channel_continuation = page.continuation;
                            for url in urls {
                                shell.ensure_thumbnail(&url, cx);
                            }
                        }
                        Err(err) => {
                            shell.channel_feed = FeedState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Insert a channel page into the strictly bounded (`<= 16`) FIFO cache (#206).
    fn cache_channel_page(&mut self, key: String, page: CachedChannelPage) {
        if key.is_empty() {
            return;
        }
        if !self.channel_page_cache.contains_key(&key) {
            while self.channel_page_cache.len() >= MAX_CHANNEL_PAGE_CACHE {
                let Some(oldest) = self.channel_page_order.pop_front() else {
                    break;
                };
                self.channel_page_cache.remove(&oldest);
            }
            self.channel_page_order.push_back(key.clone());
        }
        self.channel_page_cache.insert(key, page);
    }

    /// Infinite Scroll continuation for the active Editorial Channel Page.
    pub fn load_more_channel_feed(&mut self, cx: &mut Context<Self>) {
        if self.channel_loading_more {
            return;
        }
        let ActiveRoute::Channel(ref ch) = self.route else {
            return;
        };
        let Some(token) = self.channel_continuation.clone() else {
            return;
        };
        let seq = self.channel_fetch_seq;
        let cid = ch.channel_id.clone();
        let cname = ch.name.clone();
        let server_sort = if self.channel_server_sort.is_server_sort() {
            self.channel_server_sort
        } else {
            ChannelVideoSort::Latest
        };
        self.channel_loading_more = true;
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt
                .fetch_channel_videos_paged_with_sort(&cid, &cname, server_sort, Some(&token))
                .await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.channel_fetch_seq != seq {
                        return;
                    }
                    shell.channel_loading_more = false;
                    if let Ok(page) = result {
                        let mut new_urls = Vec::new();
                        if let FeedState::Loaded(ref mut existing) = shell.channel_feed {
                            let mut seen: HashSet<String> =
                                existing.iter().map(|i| i.id.clone()).collect();
                            for item in page.items {
                                if seen.insert(item.id.clone()) {
                                    if let Some(u) = Self::effective_thumbnail_url(&item) {
                                        if new_urls.len() < 12 {
                                            new_urls.push(u);
                                        }
                                    }
                                    existing.push(item);
                                }
                            }
                        }
                        shell.channel_continuation = page.continuation;
                        for u in new_urls {
                            shell.ensure_thumbnail(&u, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // -------------------------------------------------------------------------
    // Multi-Screen Hybrid Sorting Popover, Setters & SQLite Persistence (#412)
    // -------------------------------------------------------------------------

    pub fn toggle_sort_popover(
        &mut self,
        target: SortMenuTarget,
        anchor: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.account_popover_open = false;
        if self.active_sort_popover.is_some_and(|(t, _)| t == target) {
            self.active_sort_popover = None;
        } else {
            self.active_sort_popover = Some((target, anchor));
        }
        cx.notify();
    }

    pub fn close_sort_popover(&mut self, cx: &mut Context<Self>) {
        if self.active_sort_popover.take().is_some() {
            cx.notify();
        }
    }

    pub fn save_library_sorts(&self) {
        let _ = self
            .services
            .store
            .set_pref_raw(LIBRARY_SORT_PREFS_KEY, &self.library_sorts);
    }

    pub fn set_watch_sort(&mut self, sort: FeedSort, cx: &mut Context<Self>) {
        self.watch_sort = sort;
        self.active_sort_popover = None;
        self.watch_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn set_listen_sort(&mut self, sort: FeedSort, cx: &mut Context<Self>) {
        self.listen_sort = sort;
        self.active_sort_popover = None;
        self.listen_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn set_channel_sort(&mut self, sort: ChannelVideoSort, cx: &mut Context<Self>) {
        self.active_sort_popover = None;
        if sort.is_server_sort() {
            self.channel_sort = sort;
            if self.channel_server_sort == sort && matches!(self.channel_feed, FeedState::Loaded(_))
            {
                self.channel_scroll.set_offset(point(px(0.0), px(0.0)));
                cx.notify();
                return;
            }
            self.channel_server_sort = sort;
            self.channel_scroll.set_offset(point(px(0.0), px(0.0)));
            let ActiveRoute::Channel(ch) = self.route.clone() else {
                cx.notify();
                return;
            };
            let cache_key = Self::channel_cache_key(&ch.channel_id, &ch.name, sort);
            if let Some(cached) = self.channel_page_cache.get(&cache_key).cloned() {
                self.channel_feed = FeedState::Loaded(cached.items);
                self.channel_continuation = cached.continuation;
                self.channel_loading_more = false;
                self.channel_sort_loading = false;
                cx.notify();
                return;
            }
            self.channel_sort_loading = true;
            self.refresh_channel_feed(ch, cx);
        } else {
            self.channel_sort = sort;
            self.channel_scroll.set_offset(point(px(0.0), px(0.0)));
            cx.notify();
        }
    }

    pub fn set_search_sort(&mut self, sort: SearchSort, cx: &mut Context<Self>) {
        self.search_sort = sort;
        self.cmd_selected = 0;
        self.cmd_scroll.set_offset(point(px(0.0), px(0.0)));
        let target_server = if sort.is_server_sort() {
            sort
        } else {
            SearchSort::Relevance
        };
        let query = self.cmd_query.trim();
        let has_live_query = query.len() >= 2 && parse_youtube_url(query).is_none();
        if has_live_query
            && (target_server != self.search_server_sort || self.cmd_search_results.is_empty())
        {
            self.trigger_command_search(cx);
        } else {
            cx.notify();
        }
    }

    pub fn set_history_sort(&mut self, sort: HistorySort, cx: &mut Context<Self>) {
        self.library_sorts.history = sort;
        self.save_library_sorts();
        self.active_sort_popover = None;
        self.library_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn set_downloads_sort(&mut self, sort: DownloadsSort, cx: &mut Context<Self>) {
        self.library_sorts.downloads = sort;
        self.save_library_sorts();
        self.active_sort_popover = None;
        self.library_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn set_playlist_list_sort(&mut self, sort: PlaylistListSort, cx: &mut Context<Self>) {
        self.library_sorts.playlist_list = sort;
        self.save_library_sorts();
        self.active_sort_popover = None;
        self.playlist_sidebar_scroll
            .set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn set_playlist_tracks_sort(&mut self, sort: PlaylistTrackSort, cx: &mut Context<Self>) {
        self.library_sorts.playlist_tracks = sort;
        self.save_library_sorts();
        self.active_sort_popover = None;
        self.playlist_tracks_scroll
            .set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn set_subscriptions_sort(&mut self, sort: SubscriptionSort, cx: &mut Context<Self>) {
        self.library_sorts.subscriptions = sort;
        self.save_library_sorts();
        self.active_sort_popover = None;
        self.library_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn set_watch_later_sort(&mut self, sort: FeedSort, cx: &mut Context<Self>) {
        self.library_sorts.watch_later = sort;
        self.save_library_sorts();
        self.active_sort_popover = None;
        self.library_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn set_liked_music_sort(&mut self, sort: FeedSort, cx: &mut Context<Self>) {
        self.library_sorts.liked_music = sort;
        self.save_library_sorts();
        self.active_sort_popover = None;
        self.library_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub fn set_local_library_sort(&mut self, sort: LocalLibrarySort, cx: &mut Context<Self>) {
        self.library_sorts.local = sort;
        self.save_library_sorts();
        self.active_sort_popover = None;
        self.library_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }
    /// guaranteed `mqdefault.jpg` (`320×180` exact 16:9) if an older SQLite row had a blank URL.
    pub fn effective_thumbnail_url(item: &MediaItem) -> Option<String> {
        if let Some(ref url) = item.thumbnail_url {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        item.source
            .youtube_id()
            .map(|vid| format!("https://i.ytimg.com/vi/{vid}/mqdefault.jpg"))
    }

    /// Pin and warm thumbnails for visible Continue Watching cards, current playing track, and
    /// active account avatar so LRU feed/scroll churn can never leave them blank (#126).
    pub fn prefetch_pinned_thumbnails(&mut self, cx: &mut Context<Self>) {
        let mut pinned: Vec<String> = Vec::new();
        for h in self
            .history
            .iter()
            .filter(|h| !h.item.is_music && h.position_sec > 2.0)
            .take(4)
        {
            if let Some(url) = Self::effective_thumbnail_url(&h.item) {
                pinned.push(url);
            }
        }
        if let Some(cur_url) = self
            .current_item
            .as_ref()
            .and_then(Self::effective_thumbnail_url)
        {
            pinned.push(cur_url);
        }
        if let Some(avatar) = self
            .active_account
            .as_ref()
            .and_then(|a| a.avatar_url.clone())
            .filter(|u| !u.trim().is_empty())
        {
            pinned.push(avatar);
        }
        self.services.thumbnails.set_pinned(pinned.clone());
        for url in pinned {
            self.ensure_thumbnail(&url, cx);
        }
        // Also warm additional recent history thumbnails without pinning them
        let extra: Vec<String> = self
            .history
            .iter()
            .take(8)
            .filter_map(|h| Self::effective_thumbnail_url(&h.item))
            .collect();
        for url in extra {
            self.ensure_thumbnail(&url, cx);
        }
    }

    /// Active localized UI strings table (`English` or `Tiếng Việt`).
    pub fn strings(&self) -> Strings {
        strings(self.settings.language)
    }

    /// Whether the Editorial Pause-Glide Marquee should animate right now.
    pub fn should_animate_marquee(&self, hovered: bool) -> bool {
        self.settings.marquee_enabled
            && !hovered
            && self.window_is_active
            && self.route == ActiveRoute::Stage
            && self.eco_policy != EcoRenderPolicy::Suspended0Fps
            && self.current_item.is_some()
    }

    /// Gate real-time FFT (`0.0%` CPU when off-Stage/idle) and hidden VideoToolbox `ffmpeg`
    /// decoding (`~240 MiB` RSS + `~29%` CPU reclaimed 2s after leaving Stage without PiP) (#398, #404, #405).
    pub fn sync_media_resource_gates(&self) {
        let audio_live = self.snapshot.is_playing || self.snapshot.mic_active;
        let on_stage_audio_viz = self.window_is_active
            && self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::AudioStudio
            && self.visualizer_mode != VisualizerMode::Lyrics;
        let pip_audio_viz =
            self.pip_window.is_some() && self.playback_mode == PlaybackMode::AudioStudio;
        let island_audio_viz = self.dynamic_island_window.is_some()
            && self.services.shared_bridge.read().island_fft_needed;
        let fft_needed = (audio_live && (on_stage_audio_viz || pip_audio_viz || island_audio_viz))
            || self.snapshot.mic_active;
        if self.services.media.is_fft_active() != fft_needed {
            self.services.media.set_fft_active(fft_needed);
        }

        let video_visible = self.route == ActiveRoute::Stage || self.pip_window.is_some();
        if self.services.media.is_video_surface_visible() != video_visible {
            self.services.media.set_video_surface_visible(video_visible);
        }
    }

    /// Elapsed seconds on the active track's marquee timeline.
    pub fn marquee_elapsed_sec(&self) -> f32 {
        self.track_marquee_epoch.elapsed().as_secs_f32()
    }

    /// Continuous Tri-Atmosphere interpolated palette (`EditorialLight` / `ObsidianCinema` / `DarkGlass`).
    pub fn palette(&self) -> ZefluxPalette {
        resolve_palette(self.atmosphere_t, self.glass_t)
    }

    /// Sample the decoded dominant ambient RGB of the active Watch Cinema Hero film (if cached).
    pub fn current_watch_hero_dominant_rgb(&self) -> Option<[f32; 3]> {
        if let FeedState::Loaded(ref items) = *self.active_watch_feed() {
            if !items.is_empty() {
                let featured_count = items.len().min(5);
                let idx = self.watch_hero_index % featured_count;
                if let Some(url) = Self::effective_thumbnail_url(&items[idx]) {
                    return self.services.thumbnails.get_dominant_rgb(&url);
                }
            }
        }
        None
    }

    /// Dominant ambient RGB driving the 4-layer Cinematic Lighting & Glass Specular rims:
    /// dynamically tracks the spring-smoothed Watch Cinema Hero film on Watch Home (gliding
    /// smoothly across the 5-Pick Switcher!), and tracks the active playing video/track aura elsewhere.
    pub fn active_lighting_aura_rgb(&self) -> [f32; 3] {
        if self.route == ActiveRoute::Watch && self.watch_filter != 4 {
            return self.hero_aura_spring.value();
        }
        self.aura_rgb_smooth
    }

    /// The authoritative target atmosphere taking user preference & transient Cinema Stage into account.
    ///
    /// - If user explicitly chose `ObsidianCinema` or `DarkGlass`: EVERY route honors that atmosphere!
    /// - If user chose `EditorialLight`: browsing routes (`Watch`/`Listen`/`Library`/`Channel`) stay in
    ///   `EditorialLight`, while Cinema Video Stage temporarily morphs into `ObsidianCinema`
    ///   (when `auto_cinema_on_video` is on).
    pub fn effective_atmosphere(&self) -> Atmosphere {
        match self.preferred_atmosphere {
            Atmosphere::ObsidianCinema => Atmosphere::ObsidianCinema,
            Atmosphere::DarkGlass => Atmosphere::DarkGlass,
            Atmosphere::EditorialLight => {
                if self.settings.auto_cinema_on_video
                    && self.route == ActiveRoute::Stage
                    && self.playback_mode == PlaybackMode::CinemaVideo
                    && self.stage_cinema_auto
                {
                    Atmosphere::ObsidianCinema
                } else {
                    Atmosphere::EditorialLight
                }
            }
        }
    }

    pub fn is_text_input_active(&self) -> bool {
        self.command_palette_open
            || self.eq_preset_input_open
            || self.new_playlist_input_open
            || self.playlist_import_input_active
            || self.comment_input_active
    }

    pub fn is_any_text_focused(&self, window: &Window) -> bool {
        self.is_text_input_active()
            || self.search_focus.is_focused(window)
            || self.inline_input_focus.is_focused(window)
            || self.comment_input_focus.is_focused(window)
    }

    pub fn active_downloads_count(&self) -> usize {
        self.downloads.iter().filter(|d| d.status.is_active()).count()
    }

    /// Smooth `220ms` optical entrance progress (`0.0 -> 1.0`) for view transitions.
    pub fn route_enter_progress(&self) -> f32 {
        let Some(start) = self.route_enter_start else {
            return 1.0;
        };
        let raw = (start.elapsed().as_secs_f32() / 0.22).clamp(0.0, 1.0);
        ease_out_cubic(raw)
    }

    /// Elapsed milliseconds since route entrance (for crisp `< 360ms` staggered card reveals).
    pub fn route_enter_elapsed_ms(&self) -> f32 {
        self.route_enter_start
            .map(|s| s.elapsed().as_secs_f32() * 1000.0)
            .unwrap_or(1000.0)
    }

    /// Smooth blinking caret opacity (`0.0..=1.0`) for focused text inputs.
    pub fn caret_opacity(&self) -> f32 {
        let phase = self.shader_start.elapsed().as_secs_f32() * std::f32::consts::TAU * 1.1;
        if phase.cos() >= -0.15 {
            1.0
        } else {
            0.12
        }
    }

    /// Whether reduced motion / completely suspended animations are active (`Suspended0Fps`) (#414, #427).
    #[inline]
    pub fn is_reduced_motion(&self) -> bool {
        self.eco_policy == EcoRenderPolicy::Suspended0Fps
    }

    /// True while Cinema Video Stage is actively waiting for stream resolution, buffering, OR the
    /// very first decoded video frame (`video_frame_slot.is_none()` even after audio begins playing) (#427).
    pub fn is_stage_video_loading(&self) -> bool {
        compute_stage_video_loading(
            self.route == ActiveRoute::Stage,
            self.playback_mode,
            self.current_item.is_some(),
            self.playback_error.is_some(),
            self.is_resolving_stream,
            self.snapshot.state,
            self.video_frame_slot.is_some(),
        )
    }

    /// Whether the `2px` top-edge luminous progress bar should sweep right now (#414).
    pub fn is_top_progress_active(&self) -> bool {
        self.radio_loading
            || self.quality_switching
            || self.syncing_library
            || self.playlist_import_busy
            || self.playlist_resync_busy
            || self.channel_sort_loading
            || matches!(self.update_state, UpdateUiState::Checking)
            || self.is_resolving_stream
            || self.active_watch_loading_more()
            || self.listen_loading_more
            || self.inbox_loading_more
            || self.channel_loading_more
            || self.cmd_loading_more
            || self.autoplay_loading_more
            || self.comments_loading_more
            || self.remote_playlist_preview_loading
            || self.remote_playlist_loading_more
    }

    /// True ONLY while an animated loading indicator (2px top comet, shimmer skeleton, or Liquid Arc
    /// spinner) is genuinely visible on screen — drops to `false` -> `0 Hz / 0% CPU` the instant
    /// loading completes (#414, #427).
    pub fn has_visible_loading_animation(&self) -> bool {
        self.is_top_progress_active()
            || self.is_stage_video_loading()
            || self.lyrics_stage.borrow().is_searching()
            || (self.current_item.is_some()
                && (self.is_resolving_stream || self.snapshot.state == PlaybackState::Buffering))
            || (self.route == ActiveRoute::Watch
                && ((self.watch_filter != 4
                    && matches!(self.active_watch_feed(), FeedState::Loading))
                    || (self.watch_filter == 4 && self.inbox_loading)))
            || (self.route == ActiveRoute::Listen && matches!(self.listen_feed, FeedState::Loading))
            || (matches!(self.route, ActiveRoute::Channel(_))
                && matches!(self.channel_feed, FeedState::Loading))
            || (self.command_palette_open && self.cmd_searching)
            || (self.inspector_open
                && ((self.inspector_tab == InspectorTab::Info
                    && (self.comments_loading || self.video_info_loading_for.is_some()))
                    || (self.inspector_tab == InspectorTab::Queue && self.autoplay_loading)))
    }

    pub fn set_notice_kind(
        &mut self,
        kind: NoticeKind,
        msg: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.status_notice = Some(StatusNotice::new(kind, msg));
        cx.notify();
    }

    pub fn set_notice(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        let text = redact_urls_for_ui(&msg.into());
        let lower = text.to_lowercase();
        let kind = if lower.contains("failed")
            || lower.contains("error")
            || lower.contains("unable")
            || lower.contains("invalid")
            || lower.contains("rejected")
            || lower.contains("expired")
            || lower.contains("interrupted")
            || lower.contains("unavailable")
            || lower.contains("không hợp lệ")
            || lower.contains("không thể phát")
            || lower.contains("không khả dụng")
            || lower.contains("không tìm thấy luồng")
            || lower.contains("tạm từ chối")
            || lower.contains("hết hạn")
            || lower.contains("gián đoạn")
            || lower.contains("mất kết nối")
            || lower.contains("tạm dừng do")
            || lower.contains("lỗi")
            || lower.contains("paused after")
        {
            NoticeKind::Error
        } else if lower.contains("copied")
            || lower.contains("saved")
            || lower.contains("added")
            || lower.contains("queued")
            || lower.contains("signed in")
            || lower.contains("subscribed")
            || lower.contains("created")
            || lower.contains("posted")
            || lower.contains("cleared")
            || lower.contains("installed")
            || lower.contains("up to date")
            || lower.contains("đã sao chép")
            || lower.contains("đã lưu")
            || lower.contains("đã thêm")
            || lower.contains("đã đăng")
            || lower.contains("liked")
            || lower.contains("quality ·")
            || lower.contains("chất lượng ·")
        {
            NoticeKind::Success
        } else {
            NoticeKind::Info
        };
        self.set_notice_kind(kind, text, cx);
    }

    pub fn save_preferences(&self) {
        let prefs = UserPreferences {
            atmosphere: self.preferred_atmosphere,
            visualizer_mode: self.visualizer_mode,
            eco_policy: self.eco_policy,
            volume: self.snapshot.volume,
            sponsorblock_enabled: self.sponsorblock_enabled,
            rail_collapsed: self.rail_collapsed,
            dsp: self.snapshot.dsp.clone(),
            ambient: self.snapshot.ambient,
        };
        let _ = self.services.store.save_preferences(&prefs);
    }

    // -------------------------------------------------------------------------
    // Navigation, Dual-Atmosphere Optics & Spring Transitions
    // -------------------------------------------------------------------------

    fn sync_atmosphere_target(&mut self, cx: &mut Context<Self>) {
        let eff = self.effective_atmosphere();
        let target_t = eff.target_t();
        let target_glass = eff.glass_t();
        self.atmo_pill_spring.set_target(Self::atmosphere_slot(eff));
        if (self.atmosphere_target_t - target_t).abs() > 0.001
            || (self.glass_target_t - target_glass).abs() > 0.001
        {
            self.atmosphere_target_t = target_t;
            self.atmosphere_anim_from = self.atmosphere_t;
            self.glass_target_t = target_glass;
            self.glass_anim_from = self.glass_t;
            self.atmosphere_anim_start = Some(Instant::now());
            if target_glass <= 0.01 {
                self.pointer_pos = None;
            }
            self.ensure_tick_loop(cx);
            cx.notify();
        }
    }

    pub fn navigate(&mut self, target: ActiveRoute, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.account_popover_open = false;
        self.active_sort_popover = None;
        self.video_hud_menu = None;
        if self.route != target {
            self.history_back.push(self.route.clone());
            if self.history_back.len() > 32 {
                self.history_back.remove(0);
            }
            self.history_forward.clear();
            self.route = target.clone();
            self.route_enter_start = Some(Instant::now());
        }
        if target == ActiveRoute::Watch {
            self.prefetch_pinned_thumbnails(cx);
        }
        if target == ActiveRoute::Stage {
            self.services.thumbnails.trim_idle_caches(28, 64, 3, 2);
            self.services.store.shrink_memory();
        }
        self.sync_media_resource_gates();
        if target == ActiveRoute::Library {
            self.reload_library_data();
            self.prefetch_subscription_avatars(cx);
        }
        if target == ActiveRoute::Listen {
            if let FeedState::Loaded(ref items) = self.listen_feed {
                let urls: Vec<String> = items
                    .iter()
                    .filter_map(Self::effective_thumbnail_url)
                    .take(16)
                    .collect();
                for url in urls {
                    self.ensure_thumbnail(&url, cx);
                }
            }
        }
        if target != ActiveRoute::Stage {
            self.stage_cinema_auto = false;
            if self.video_fullscreen {
                self.video_fullscreen = false;
                self.video_fullscreen_saw_os_fs = false;
                self.pending_exit_os_fullscreen = true;
            }
        }
        self.sync_atmosphere_target(cx);
        cx.notify();
    }

    pub fn navigate_back(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.history_back.pop() {
            self.active_sort_popover = None;
            self.history_forward.push(self.route.clone());
            let reload_ch = match &prev {
                ActiveRoute::Channel(ch) => Some(ch.clone()),
                _ => None,
            };
            self.route = prev.clone();
            self.route_enter_start = Some(Instant::now());
            if prev != ActiveRoute::Stage {
                self.stage_cinema_auto = false;
            }
            if let Some(ch) = reload_ch {
                self.refresh_channel_feed(ch, cx);
            }
            self.sync_media_resource_gates();
            self.sync_atmosphere_target(cx);
            cx.notify();
        }
    }

    pub fn navigate_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.history_forward.pop() {
            self.active_sort_popover = None;
            self.history_back.push(self.route.clone());
            let reload_ch = match &next {
                ActiveRoute::Channel(ch) => Some(ch.clone()),
                _ => None,
            };
            self.route = next.clone();
            self.route_enter_start = Some(Instant::now());
            if next != ActiveRoute::Stage {
                self.stage_cinema_auto = false;
            }
            if let Some(ch) = reload_ch {
                self.refresh_channel_feed(ch, cx);
            }
            self.sync_media_resource_gates();
            self.sync_atmosphere_target(cx);
            cx.notify();
        }
    }

    /// Explicit user atmosphere selection (App Bar switch or `L` hotkey).
    /// Persists immediately and applies cleanly across all routes.
    pub fn set_user_atmosphere(&mut self, target: Atmosphere, cx: &mut Context<Self>) {
        self.preferred_atmosphere = target;
        self.stage_cinema_auto = false;
        self.save_preferences();
        self.sync_atmosphere_target(cx);
        cx.notify();
    }

    pub fn toggle_atmosphere(&mut self, cx: &mut Context<Self>) {
        let next = self.effective_atmosphere().toggle();
        self.set_user_atmosphere(next, cx);
    }

    pub fn toggle_rail(&mut self, cx: &mut Context<Self>) {
        self.rail_collapsed = !self.rail_collapsed;
        self.rail_width_spring
            .set_target(if self.rail_collapsed { 64.0 } else { 224.0 });
        self.save_preferences();
        cx.notify();
    }

    pub fn toggle_inspector(&mut self, cx: &mut Context<Self>) {
        self.inspector_open = !self.inspector_open;
        if !self.inspector_open {
            self.comment_input_active = false;
        }
        self.inspector_width_spring
            .set_target(if self.inspector_open { 340.0 } else { 0.0 });
        if self.inspector_open && self.inspector_tab == InspectorTab::Info {
            self.ensure_video_info_loaded(cx);
        } else if self.inspector_open && self.inspector_tab == InspectorTab::Queue {
            self.ensure_autoplay_loaded(cx);
        }
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    pub fn cycle_eco_policy(&mut self, cx: &mut Context<Self>) {
        self.eco_policy = self.eco_policy.cycle_active();
        self.save_preferences();
        cx.notify();
    }

    pub fn open_download_picker(&mut self, item: MediaItem, cx: &mut Context<Self>) {
        self.download_menu_item = Some(item);
        self.modal_spring.snap(0.0);
        self.modal_spring.set_target(1.0);
        cx.notify();
    }

    pub fn open_playlist_picker(&mut self, item: MediaItem, cx: &mut Context<Self>) {
        self.playlist_picker_item = Some(item);
        self.modal_spring.snap(0.0);
        self.modal_spring.set_target(1.0);
        cx.notify();
    }

    pub fn open_about_modal(&mut self, cx: &mut Context<Self>) {
        self.about_open = true;
        self.settings_open = false;
        self.update_modal_open = false;
        self.sign_in_modal_open = false;
        self.account_popover_open = false;
        self.active_sort_popover = None;
        self.command_palette_open = false;
        self.modal_spring.snap(0.0);
        self.modal_spring.set_target(1.0);
        cx.notify();
    }

    pub fn open_update_modal(&mut self, cx: &mut Context<Self>) {
        if self.update_state.release().is_none() {
            return;
        }
        self.update_modal_open = true;
        self.settings_open = false;
        self.about_open = false;
        self.sign_in_modal_open = false;
        self.account_popover_open = false;
        self.active_sort_popover = None;
        self.command_palette_open = false;
        self.modal_spring.snap(0.0);
        self.modal_spring.set_target(1.0);
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    /// Check GitHub Releases for a newer SHA-256 verified stable version (#317).
    pub fn check_for_updates(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.update_state.is_transfer_active() {
            if manual {
                self.open_update_modal(cx);
            }
            return;
        }
        self.update_check_generation = self.update_check_generation.wrapping_add(1);
        let gen = self.update_check_generation;
        if manual {
            self.update_state = UpdateUiState::Checking;
            self.ensure_tick_loop(cx);
            cx.notify();
        }

        let yt = self.services.yt.clone();
        let current_ver = env!("CARGO_PKG_VERSION").to_string();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.check_for_update(&current_ver).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.update_check_generation != gen
                        || shell.update_state.is_transfer_active()
                    {
                        return;
                    }
                    match result {
                        Ok(Some(release)) => {
                            let is_skipped = shell
                                .settings
                                .skipped_update_version
                                .as_deref()
                                == Some(release.version.as_str());
                            if !manual && is_skipped {
                                shell.update_state = UpdateUiState::Idle;
                            } else {
                                shell.update_state = UpdateUiState::Available(release);
                            }
                        }
                        Ok(None) => {
                            if manual {
                                shell.update_state = UpdateUiState::UpToDate;
                            } else {
                                shell.update_state = UpdateUiState::Idle;
                            }
                        }
                        Err(err) => {
                            if manual {
                                shell.update_state = UpdateUiState::Error {
                                    message: err.to_string(),
                                    release: None,
                                };
                            } else {
                                tracing::debug!(error = %err, "silent startup update check skipped");
                                shell.update_state = UpdateUiState::Idle;
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Download, SHA-256 verify, and stage/apply the available release (#317).
    pub fn start_update_install(&mut self, cx: &mut Context<Self>) {
        if self.update_state.is_transfer_active() {
            return;
        }
        let Some(release) = self.update_state.release().cloned() else {
            return;
        };
        if matches!(release.install_mode, UpdateInstallMode::DevBuild) {
            self.open_external_url(&release.html_url);
            self.update_modal_open = false;
            cx.notify();
            return;
        }

        self.update_state = UpdateUiState::Downloading {
            release: release.clone(),
            progress: UpdateProgress {
                downloaded_bytes: 0,
                total_bytes: release.asset_size_bytes,
                speed_bps: 0.0,
            },
        };
        cx.notify();

        let yt = self.services.yt.clone();
        let rel_worker = release.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<UpdateWorkerEvent>();
        self.services.runtime.spawn(async move {
            let tx_prog = tx.clone();
            let total_expected = rel_worker.asset_size_bytes;
            let res = yt
                .download_and_verify_update(&rel_worker, move |progress| {
                    let _ = tx_prog.send(UpdateWorkerEvent::Progress(progress));
                    if total_expected > 0 && progress.downloaded_bytes >= total_expected {
                        let _ = tx_prog.send(UpdateWorkerEvent::Verifying);
                    }
                })
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(UpdateWorkerEvent::Finished(res));
        });

        cx.spawn(async move |this, cx| {
            while let Some(ev) = rx.recv().await {
                let mut should_quit = false;
                let _ = this.update(cx, |shell, cx| {
                    match ev {
                        UpdateWorkerEvent::Progress(progress) => {
                            shell.update_state = UpdateUiState::Downloading {
                                release: release.clone(),
                                progress,
                            };
                        }
                        UpdateWorkerEvent::Verifying => {
                            shell.update_state = UpdateUiState::Verifying(release.clone());
                        }
                        UpdateWorkerEvent::Finished(Ok(verified_path)) => {
                            shell.update_state = UpdateUiState::Installing(release.clone());
                            cx.notify();
                            match shell
                                .services
                                .yt
                                .stage_and_apply_update(&verified_path, &release)
                            {
                                Ok(UpdateApplyOutcome::RestartRequired) => {
                                    shell.update_state =
                                        UpdateUiState::ReadyToRestart(release.clone());
                                    should_quit = true;
                                }
                                Ok(UpdateApplyOutcome::OpenedInstaller(dest_path)) => {
                                    let _ = reveal_in_finder(&dest_path);
                                    let msg = format!(
                                        "{}: {}",
                                        shell.strings().update_installer_saved,
                                        dest_path.display()
                                    );
                                    shell.update_modal_open = false;
                                    shell.update_state = UpdateUiState::UpToDate;
                                    shell.set_notice(msg, cx);
                                }
                                Ok(UpdateApplyOutcome::OpenReleasePage(url)) => {
                                    shell.open_external_url(&url);
                                    shell.update_modal_open = false;
                                }
                                Err(err) => {
                                    shell.update_state = UpdateUiState::Error {
                                        message: err.to_string(),
                                        release: Some(release.clone()),
                                    };
                                }
                            }
                        }
                        UpdateWorkerEvent::Finished(Err(err)) => {
                            shell.update_state = UpdateUiState::Error {
                                message: err,
                                release: Some(release.clone()),
                            };
                        }
                    }
                    cx.notify();
                });

                if should_quit {
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await;
                    let _ = cx.update(|app| app.quit());
                    break;
                }
            }
        })
        .detach();
    }

    pub fn skip_available_update(&mut self, cx: &mut Context<Self>) {
        if self.update_state.is_transfer_active() {
            return;
        }
        if let Some(rel) = self.update_state.release().cloned() {
            self.settings.skipped_update_version = Some(rel.version);
            self.save_app_settings(cx);
            self.update_modal_open = false;
            self.update_state = UpdateUiState::Idle;
            cx.notify();
        }
    }

    pub fn reset_skipped_update_version(&mut self, cx: &mut Context<Self>) {
        self.settings.skipped_update_version = None;
        self.save_app_settings(cx);
        self.check_for_updates(true, cx);
    }

    pub fn open_settings_modal(&mut self, tab: Option<SettingsTab>, cx: &mut Context<Self>) {
        if let Some(t) = tab {
            self.settings_tab = t;
            self.settings_tab_spring.snap(Self::settings_tab_slot(t));
        } else {
            self.settings_tab_spring
                .snap(Self::settings_tab_slot(self.settings_tab));
        }
        self.db_size_bytes = self.services.store.db_size_bytes();
        if self.settings_tab == SettingsTab::About {
            self.services
                .thumbnails
                .request_avatar_load(CREATOR_AVATAR_URL);
        }
        self.accounts = self.services.auth.list_accounts().unwrap_or_default();
        self.active_account = self.services.auth.active_account();
        self.settings_open = true;
        self.about_open = false;
        self.update_modal_open = false;
        self.sign_in_modal_open = false;
        self.account_popover_open = false;
        self.active_sort_popover = None;
        self.command_palette_open = false;
        self.modal_spring.snap(0.0);
        self.modal_spring.set_target(1.0);
        self.refresh_ytdlp_fallback_status_async(cx);
        cx.notify();
    }

    /// Asynchronously probe optional `yt-dlp` fallback availability (off the UI thread, #374).
    pub fn refresh_ytdlp_fallback_status_async(&self, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn_blocking(move || {
            let status = detect_ytdlp_fallback_status();
            let _ = tx.send(status);
        });
        cx.spawn(async move |this, cx| {
            if let Ok((any, managed)) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.ytdlp_installed_any != any || shell.ytdlp_installed_managed != managed
                    {
                        shell.ytdlp_installed_any = any;
                        shell.ytdlp_installed_managed = managed;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Download, SHA-256 verify, and install the official standalone `yt-dlp` fallback binary
    /// into `<app_data>/bin/` with live progress updates (#374).
    pub fn install_optional_ytdlp_fallback(&mut self, cx: &mut Context<Self>) {
        if self.ytdlp_install_busy {
            return;
        }
        self.ytdlp_install_busy = true;
        self.ytdlp_install_progress = 0.0;
        self.ytdlp_install_error = None;
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<YtDlpFallbackEvent>();
        self.services.runtime.spawn(async move {
            let tx_prog = tx.clone();
            let res = yt
                .install_optional_ytdlp_fallback(move |prog| {
                    let _ = tx_prog.send(YtDlpFallbackEvent::Progress(prog));
                })
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(YtDlpFallbackEvent::Finished(res));
        });

        cx.spawn(async move |this, cx| {
            while let Some(ev) = rx.recv().await {
                let _ = this.update(cx, |shell, cx| match ev {
                    YtDlpFallbackEvent::Progress(prog) => {
                        shell.ytdlp_install_progress = prog.fraction().clamp(0.0, 1.0);
                        cx.notify();
                    }
                    YtDlpFallbackEvent::Finished(Ok(_path)) => {
                        shell.ytdlp_install_busy = false;
                        shell.ytdlp_install_progress = 1.0;
                        shell.ytdlp_installed_any = true;
                        shell.ytdlp_installed_managed = true;
                        shell.ytdlp_install_error = None;
                        let msg = shell.strings().ytdlp_installed_notice.to_string();
                        shell.set_notice(msg, cx);
                        cx.notify();
                    }
                    YtDlpFallbackEvent::Finished(Err(err)) => {
                        shell.ytdlp_install_busy = false;
                        shell.ytdlp_install_error = Some(err);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Remove the optional app-managed `yt-dlp` binary from `<app_data>/bin/` (#374).
    pub fn remove_optional_ytdlp_fallback(&mut self, cx: &mut Context<Self>) {
        if self.ytdlp_install_busy {
            return;
        }
        self.ytdlp_install_error = None;
        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn_blocking(move || {
            let res = yt
                .remove_optional_ytdlp_fallback()
                .map_err(|e| e.to_string());
            let status = detect_ytdlp_fallback_status();
            let _ = tx.send((res, status));
        });
        cx.spawn(async move |this, cx| {
            if let Ok((res, (any, managed))) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.ytdlp_installed_any = any;
                    shell.ytdlp_installed_managed = managed;
                    match res {
                        Ok(()) => {
                            let msg = shell.strings().ytdlp_removed_notice.to_string();
                            shell.set_notice(msg, cx);
                        }
                        Err(err) => {
                            shell.ytdlp_install_error = Some(err);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn open_sign_in_modal(&mut self, cx: &mut Context<Self>) {
        self.sign_in_modal_open = true;
        self.sign_in_error = None;
        self.browser_profiles = None;
        self.account_popover_open = false;
        self.active_sort_popover = None;
        self.settings_open = false;
        self.update_modal_open = false;
        self.about_open = false;
        self.command_palette_open = false;
        self.modal_spring.snap(0.0);
        self.modal_spring.set_target(1.0);
        cx.notify();
    }

    pub fn toggle_account_popover(&mut self, cx: &mut Context<Self>) {
        self.active_sort_popover = None;
        self.account_popover_open = !self.account_popover_open;
        if self.account_popover_open {
            self.accounts = self.services.auth.list_accounts().unwrap_or_default();
            self.active_account = self.services.auth.active_account();
        }
        cx.notify();
    }

    pub fn save_app_settings(&mut self, cx: &mut Context<Self>) {
        let _ = self.services.store.save_app_settings(&self.settings);
        self.services.auth.set_incognito(self.settings.incognito_mode);
        self.incognito_mode = self.settings.incognito_mode;
        self.sync_atmosphere_target(cx);
        self.sync_dynamic_island_window(cx);
        self.sync_shared_bridge();
        cx.notify();
    }

    pub fn set_language(&mut self, lang: AppLanguage, cx: &mut Context<Self>) {
        self.settings.language = lang;
        self.services.yt.set_locale_hl(lang.code());
        // The Info tab shows counts and dates as YouTube wrote them in the previous language.
        self.video_details_cache.clear();
        self.video_details_order.clear();
        if self.inspector_open && self.inspector_tab == InspectorTab::Info {
            self.ensure_video_info_loaded(cx);
        }
        self.save_app_settings(cx);
    }

    pub fn is_account_session_expired(&self) -> bool {
        self.active_account.is_some()
            && !self.incognito_mode
            && self.services.auth.is_session_expired()
    }

    /// 1-click refresh of the active YouTube account session:
    /// - For browser-imported accounts (`Edge`, `Chrome`, `Brave`, `Arc`, `Firefox`): re-extracts
    ///   fresh rotated cookies from the browser and reloads personalized Watch & Listen feeds.
    /// - For manual cookie/OAuth accounts: opens the Sign-In modal so the user can re-paste/re-auth.
    pub fn refresh_active_account_session(&mut self, cx: &mut Context<Self>) {
        if self.sign_in_busy {
            return;
        }
        let Some(acct) = self.active_account.clone() else {
            self.open_sign_in_modal(cx);
            return;
        };
        if !matches!(acct.auth_method, zeflux_core::AuthMethod::BrowserSession(_)) {
            self.open_sign_in_modal(cx);
            return;
        }

        self.sign_in_busy = true;
        self.sign_in_error = None;
        let msg = self.strings().refreshing_session.to_string();
        self.set_notice(msg, cx);
        cx.notify();

        let auth = self.services.auth.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = auth.refresh_active_session_from_browser().await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.sign_in_busy = false;
                    match result {
                        Ok(profile) => {
                            shell.on_account_authenticated(profile, cx);
                        }
                        Err(err) => {
                            shell.sign_in_error = Some(err.to_string());
                            shell.set_notice(err.to_string(), cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn set_video_quality(&mut self, q: VideoQuality, cx: &mut Context<Self>) {
        self.settings.preferred_video_quality = q;
        self.save_app_settings(cx);
    }

    pub fn toggle_sponsorblock_category(&mut self, cat: SponsorCategory, cx: &mut Context<Self>) {
        if let Some(pos) = self
            .settings
            .sponsorblock_categories
            .iter()
            .position(|c| *c == cat)
        {
            self.settings.sponsorblock_categories.remove(pos);
        } else {
            self.settings.sponsorblock_categories.push(cat);
        }
        self.save_app_settings(cx);
    }

    pub fn pick_download_folder(&mut self, audio: bool, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let folder = rfd::FileDialog::new().pick_folder();
            let _ = tx.send(folder);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(path)) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if audio {
                        shell.settings.audio_download_dir = Some(path);
                    } else {
                        shell.settings.video_download_dir = Some(path);
                    }
                    shell.save_app_settings(cx);
                });
            }
        })
        .detach();
    }

    pub fn clear_local_cache(&mut self, cx: &mut Context<Self>) {
        self.services.thumbnails.clear();
        self.services.yt.invalidate_stream_cache();
        self.last_prefetched_video_id = None;
        self.video_details_cache.clear();
        self.video_details_order.clear();
        self.channel_page_cache.clear();
        self.channel_page_order.clear();
        self.autoplay_cache.clear();
        self.autoplay_cache_order.clear();
        self.db_size_bytes = self.services.store.db_size_bytes();
        let msg = if self.settings.language == AppLanguage::Vi {
            "Đã xóa dữ liệu tạm"
        } else {
            "Cache cleared"
        };
        self.set_notice(msg, cx);
    }

    // -------------------------------------------------------------------------
    // Wave 2: Multi-Account Sign-In, Incognito, Smart Inbox, Auto-Radio & Sync
    // -------------------------------------------------------------------------

    /// Import the YouTube login of `browser`, asking for the profile first when it has several.
    pub fn pick_browser(&mut self, browser: BrowserKind, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn_blocking(move || {
            let _ = tx.send(zeflux_core::list_browser_profiles(browser));
        });
        cx.spawn(async move |this, cx| {
            let Ok(mut profiles) = rx.await else {
                return;
            };
            let _ = this.update(cx, |shell, cx| {
                if !shell.sign_in_modal_open {
                    return;
                }
                if profiles.len() > 1 {
                    shell.browser_profiles = Some((browser, profiles));
                    shell.sign_in_error = None;
                    cx.notify();
                } else {
                    shell.browser_profiles = None;
                    let profile = profiles.pop().map(|profile| profile.id);
                    shell.sign_in_from_browser(browser, profile, cx);
                }
            });
        })
        .detach();
    }

    pub fn sign_in_from_browser(
        &mut self,
        browser: BrowserKind,
        profile: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.sign_in_busy {
            return;
        }
        self.sign_in_busy = true;
        self.sign_in_error = None;
        cx.notify();

        let auth = self.services.auth.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = auth.sign_in_from_browser(browser, profile).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.sign_in_busy = false;
                    match result {
                        Ok(profile) => {
                            shell.on_account_authenticated(profile, cx);
                        }
                        Err(err) => {
                            shell.sign_in_error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn sign_in_from_cookies_dialog(&mut self, cx: &mut Context<Self>) {
        if self.sign_in_busy {
            return;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let file = rfd::FileDialog::new()
                .add_filter("Cookies", &["txt"])
                .pick_file();
            let _ = tx.send(file);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(path)) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.sign_in_busy = true;
                    shell.sign_in_error = None;
                    let auth = shell.services.auth.clone();
                    let (tx2, rx2) = tokio::sync::oneshot::channel();
                    shell.services.runtime.spawn(async move {
                        let res = auth.sign_in_from_cookies_file(&path).await;
                        let _ = tx2.send(res);
                    });
                    cx.spawn(async move |this2, cx2| {
                        if let Ok(result) = rx2.await {
                            let _ = this2.update(cx2, |shell, cx| {
                                shell.sign_in_busy = false;
                                match result {
                                    Ok(profile) => shell.on_account_authenticated(profile, cx),
                                    Err(err) => shell.sign_in_error = Some(err.to_string()),
                                }
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 1-click sign-in from Clipboard (`Copy as cURL` bash/cmd, raw `Cookie:` header, or Netscape cookies.txt) (#320).
    pub fn sign_in_from_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.sign_in_busy {
            return;
        }
        let Some(raw) = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .filter(|t| !t.trim().is_empty())
        else {
            self.sign_in_error = Some(self.strings().clipboard_empty_cookie_hint.to_string());
            cx.notify();
            return;
        };

        self.sign_in_busy = true;
        self.sign_in_error = None;
        cx.notify();

        let auth = self.services.auth.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = auth.sign_in_with_cookie_text(&raw).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.sign_in_busy = false;
                    match result {
                        Ok(profile) => shell.on_account_authenticated(profile, cx),
                        Err(err) => shell.sign_in_error = Some(err.to_string()),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn start_device_code_sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(cfg) = OAuthClientConfig::from_env() else {
            self.sign_in_error = Some(
                "Set ZEFLUX_GOOGLE_CLIENT_ID to use Device Code sign-in, or use 1-Click Browser Session above."
                    .to_string(),
            );
            cx.notify();
            return;
        };
        if self.sign_in_busy {
            return;
        }
        self.sign_in_busy = true;
        self.sign_in_error = None;
        self.device_code_status = Some("Requesting code…".to_string());
        cx.notify();

        let auth = self.services.auth.clone();
        let cfg_clone = cfg.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = auth.start_device_code_flow(&cfg_clone).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.sign_in_busy = false;
                    match result {
                        Ok(session) => {
                            let poll_session = session.clone();
                            shell.device_code_session = Some(session);
                            shell.device_code_status = Some("Waiting for approval…".to_string());
                            shell.poll_device_code_loop(cfg, poll_session, cx);
                        }
                        Err(err) => {
                            shell.sign_in_error = Some(err.to_string());
                            shell.device_code_status = None;
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn poll_device_code_loop(
        &self,
        cfg: OAuthClientConfig,
        session: DeviceCodeSession,
        cx: &mut Context<Self>,
    ) {
        let auth = self.services.auth.clone();
        let rt = Arc::clone(&self.services.runtime);
        let interval = session.interval_sec.max(5);

        cx.spawn(async move |this, cx| {
            for _ in 0..36 {
                cx.background_executor()
                    .timer(Duration::from_secs(interval))
                    .await;
                let still_open = this
                    .update(cx, |shell, _| {
                        shell.sign_in_modal_open && shell.device_code_session.is_some()
                    })
                    .unwrap_or(false);
                if !still_open {
                    break;
                }
                let auth_c = auth.clone();
                let cfg_c = cfg.clone();
                let sess_c = session.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                rt.spawn(async move {
                    let res = auth_c.poll_device_code(&cfg_c, &sess_c).await;
                    let _ = tx.send(res);
                });
                if let Ok(Ok(status)) = rx.await {
                    match status {
                        DeviceCodePollStatus::Authorized(profile) => {
                            let _ = this.update(cx, |shell, cx| {
                                shell.device_code_session = None;
                                shell.device_code_status = None;
                                shell.on_account_authenticated(profile, cx);
                                cx.notify();
                            });
                            break;
                        }
                        DeviceCodePollStatus::Expired | DeviceCodePollStatus::AccessDenied => {
                            let _ = this.update(cx, |shell, cx| {
                                shell.device_code_session = None;
                                shell.device_code_status = None;
                                shell.sign_in_error = Some("Authorization expired or denied.".into());
                                cx.notify();
                            });
                            break;
                        }
                        DeviceCodePollStatus::Pending | DeviceCodePollStatus::SlowDown => {}
                    }
                }
            }
        })
        .detach();
    }

    fn on_account_authenticated(&mut self, profile: AccountProfile, cx: &mut Context<Self>) {
        let name = profile.display_name.clone();
        self.accounts = self.services.auth.list_accounts().unwrap_or_default();
        self.active_account = Some(profile);
        self.sign_in_modal_open = false;
        self.sign_in_error = None;
        self.device_code_session = None;
        self.device_code_status = None;
        self.prefetch_pinned_thumbnails(cx);
        let msg = if self.settings.language == AppLanguage::Vi {
            format!("Đã đăng nhập: {name}")
        } else {
            format!("Signed in as {name}")
        };
        self.set_notice(msg, cx);
        // Clear any stale anonymous feeds immediately before refreshing authenticated feeds (#126)
        self.clear_watch_filter_caches();
        self.watch_feed = FeedState::Loading;
        self.watch_continuation = None;
        self.listen_feed = FeedState::Loading;
        self.listen_continuation = None;
        self.inbox_items.clear();
        self.inbox_continuation = None;
        self.watch_later_items.clear();
        self.liked_music_items.clear();
        self.invalidate_auth_scoped_caches(cx);
        if !self.incognito_mode {
            self.refresh_watch_feed(cx);
            if self.watch_filter > 0 && self.watch_filter < 4 {
                self.refresh_watch_filter_feed(self.watch_filter, cx);
            }
            self.refresh_listen_feed(cx);
            self.refresh_account_subscriptions(cx);
            self.refresh_subscription_inbox(cx);
            self.refresh_account_library(cx);
        }
    }

    pub fn switch_account(&mut self, account_id: &str, cx: &mut Context<Self>) {
        if let Ok(Some(profile)) = self.services.auth.switch_account(account_id) {
            let name = profile.display_name.clone();
            self.accounts = self.services.auth.list_accounts().unwrap_or_default();
            self.active_account = Some(profile);
            self.account_popover_open = false;
            self.prefetch_pinned_thumbnails(cx);
            let msg = if self.settings.language == AppLanguage::Vi {
                format!("Đã chuyển sang {name}")
            } else {
                format!("Switched to {name}")
            };
            self.set_notice(msg, cx);
            self.clear_watch_filter_caches();
            self.watch_feed = FeedState::Loading;
            self.watch_continuation = None;
            self.listen_feed = FeedState::Loading;
            self.listen_continuation = None;
            self.inbox_items.clear();
            self.inbox_continuation = None;
            self.watch_later_items.clear();
            self.liked_music_items.clear();
            self.invalidate_auth_scoped_caches(cx);
            if !self.incognito_mode {
                self.refresh_watch_feed(cx);
                if self.watch_filter > 0 && self.watch_filter < 4 {
                    self.refresh_watch_filter_feed(self.watch_filter, cx);
                }
                self.refresh_listen_feed(cx);
                self.refresh_account_subscriptions(cx);
                self.refresh_subscription_inbox(cx);
                self.refresh_account_library(cx);
            }
            cx.notify();
        }
    }

    pub fn sign_out_account(&mut self, account_id: &str, cx: &mut Context<Self>) {
        let _ = self.services.auth.sign_out(account_id);
        self.accounts = self.services.auth.list_accounts().unwrap_or_default();
        self.active_account = self.services.auth.active_account();
        self.account_popover_open = false;
        self.clear_watch_filter_caches();
        self.inbox_items.clear();
        self.inbox_continuation = None;
        self.watch_later_items.clear();
        self.liked_music_items.clear();
        self.remote_playlists.clear();
        self.invalidate_auth_scoped_caches(cx);
        self.prefetch_pinned_thumbnails(cx);
        let msg = if self.settings.language == AppLanguage::Vi {
            "Đã đăng xuất"
        } else {
            "Signed out"
        };
        self.set_notice(msg, cx);
        self.refresh_watch_feed(cx);
        if self.watch_filter > 0 && self.watch_filter < 4 {
            self.refresh_watch_filter_feed(self.watch_filter, cx);
        }
        self.refresh_listen_feed(cx);
        cx.notify();
    }

    pub fn toggle_incognito(&mut self, cx: &mut Context<Self>) {
        let next = !self.incognito_mode;
        self.settings.incognito_mode = next;
        self.save_app_settings(cx);
        self.clear_watch_filter_caches();
        self.watch_feed = FeedState::Loading;
        self.watch_continuation = None;
        self.listen_feed = FeedState::Loading;
        self.listen_continuation = None;
        self.inbox_items.clear();
        self.inbox_continuation = None;
        self.invalidate_auth_scoped_caches(cx);
        let msg = if self.settings.language == AppLanguage::Vi {
            if next {
                "Đã bật chế độ ẩn danh"
            } else {
                "Đã tắt chế độ ẩn danh"
            }
        } else if next {
            "Incognito enabled"
        } else {
            "Incognito disabled"
        };
        self.set_notice(msg, cx);
        self.refresh_watch_feed(cx);
        if self.watch_filter > 0 && self.watch_filter < 4 {
            self.refresh_watch_filter_feed(self.watch_filter, cx);
        }
        self.refresh_listen_feed(cx);
        if !next && self.active_account.is_some() {
            self.refresh_account_subscriptions(cx);
            self.refresh_subscription_inbox(cx);
            self.refresh_account_library(cx);
        }
    }

    pub fn refresh_subscription_inbox(&mut self, cx: &mut Context<Self>) {
        if self.active_account.is_none() || self.incognito_mode {
            self.inbox_items.clear();
            self.inbox_continuation = None;
            self.inbox_loading = false;
            self.inbox_loading_more = false;
            cx.notify();
            return;
        }
        self.inbox_loading = true;
        self.inbox_loading_more = false;
        self.inbox_continuation = None;
        self.ensure_tick_loop(cx);
        cx.notify();
        let yt = self.services.yt.clone();
        let filter_shorts = self.settings.filter_shorts;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_subscription_inbox_paged(filter_shorts, None).await;
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.inbox_loading = false;
                    if let Ok((items, cont)) = result {
                        let urls: Vec<String> = items
                            .iter()
                            .filter_map(|i| i.item.thumbnail_url.clone())
                            .take(14)
                            .collect();
                        let ch_avatars: Vec<String> = items
                            .iter()
                            .filter_map(|i| {
                                Self::normalize_https_url(i.item.channel_avatar_url.as_deref())
                            })
                            .take(14)
                            .collect();
                        shell.inbox_items = items.into();
                        shell.inbox_continuation = cont;
                        for u in urls {
                            shell.ensure_thumbnail(&u, cx);
                        }
                        for av in ch_avatars {
                            shell.services.thumbnails.request_avatar_load(&av);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn load_more_inbox(&mut self, cx: &mut Context<Self>) {
        if self.inbox_loading || self.inbox_loading_more || self.active_account.is_none() || self.incognito_mode {
            return;
        }
        let Some(token) = self.inbox_continuation.clone() else {
            return;
        };
        self.inbox_loading_more = true;
        self.ensure_tick_loop(cx);
        cx.notify();
        let yt = self.services.yt.clone();
        let filter_shorts = self.settings.filter_shorts;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt
                .fetch_subscription_inbox_paged(filter_shorts, Some(&token))
                .await;
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.inbox_loading_more = false;
                    if let Ok((more, next_cont)) = result {
                        let mut existing: HashSet<String> = shell
                            .inbox_items
                            .iter()
                            .map(|e| e.item.id.clone())
                            .collect();
                        let mut new_urls = Vec::new();
                        let mut new_avatars = Vec::new();
                        for entry in more {
                            if existing.insert(entry.item.id.clone()) {
                                if let Some(ref u) = entry.item.thumbnail_url {
                                    if new_urls.len() < 10 {
                                        new_urls.push(u.clone());
                                    }
                                }
                                if let Some(av) =
                                    Self::normalize_https_url(entry.item.channel_avatar_url.as_deref())
                                {
                                    if new_avatars.len() < 10 {
                                        new_avatars.push(av);
                                    }
                                }
                                shell.inbox_items.push(entry);
                            }
                        }
                        shell.inbox_continuation = next_cont;
                        for u in new_urls {
                            shell.ensure_thumbnail(&u, cx);
                        }
                        for av in new_avatars {
                            shell.services.thumbnails.request_avatar_load(&av);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn mark_inbox_item_seen(&mut self, video_id: &str, cx: &mut Context<Self>) {
        let _ = self.services.yt.mark_inbox_seen(video_id);
        for item in self.inbox_items.iter_mut() {
            if item.item.id == video_id {
                item.is_seen = true;
            }
        }
        cx.notify();
    }

    pub fn refresh_account_library(&mut self, cx: &mut Context<Self>) {
        if self.active_account.is_none() || self.incognito_mode {
            return;
        }
        self.syncing_library = true;
        self.ensure_tick_loop(cx);
        cx.notify();
        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let (wl, lm, pls) = tokio::join!(
                yt.fetch_watch_later(),
                yt.fetch_liked_music(),
                yt.fetch_user_playlists()
            );
            let _ = tx.send((
                wl.unwrap_or_default(),
                lm.unwrap_or_default(),
                pls.unwrap_or_default(),
            ));
        });
        cx.spawn(async move |this, cx| {
            let res = rx.await;
            let _ = this.update(cx, |shell, cx| {
                shell.syncing_library = false;
                if let Ok((wl, lm, pls)) = res {
                    let thumb_urls: Vec<String> = wl
                        .iter()
                        .chain(lm.iter())
                        .take(12)
                        .filter_map(|i| i.thumbnail_url.clone())
                        .collect();
                    shell.watch_later_items = wl.into();
                    shell.liked_music_items = lm.into();
                    shell.remote_playlists = pls;
                    for u in thumb_urls {
                        shell.ensure_thumbnail(&u, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn start_radio_for_item(&mut self, item: &MediaItem, cx: &mut Context<Self>) {
        let Some(vid) = item.source.youtube_id().map(ToString::to_string) else {
            return;
        };
        let needs_play = self.current_item.as_ref().map(|c| c.id.as_str()) != Some(item.id.as_str());
        if needs_play {
            let mode = self.mode_for_track_switch(PlaybackMode::AudioStudio);
            self.play_item(item.clone(), mode, true, cx);
        }
        self.radio_loading = true;
        self.ensure_tick_loop(cx);
        cx.notify();
        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_radio_queue(&vid, 15).await;
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            let res = rx.await;
            let _ = this.update(cx, |shell, cx| {
                shell.radio_loading = false;
                if let Ok(Ok(tracks)) = res {
                    let mut added = 0usize;
                    let mut thumbs = Vec::new();
                    for track in tracks {
                        if !shell.queue.iter().any(|q| q.id == track.id) {
                            if let Some(ref u) = track.thumbnail_url {
                                if thumbs.len() < 10 {
                                    thumbs.push(u.clone());
                                }
                            }
                            shell.queue.push(track);
                            added += 1;
                        }
                    }
                    for u in thumbs {
                        shell.ensure_thumbnail(&u, cx);
                    }
                    if added > 0 {
                        shell.set_notice_kind(
                            NoticeKind::Success,
                            format!("Radio queued {added} tracks"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_like_item(&mut self, item: &MediaItem, cx: &mut Context<Self>) {
        let Some(vid) = item.source.youtube_id().map(ToString::to_string) else {
            return;
        };
        let now_liked = if self.liked_video_ids.contains(&vid) {
            self.liked_video_ids.remove(&vid);
            false
        } else {
            self.liked_video_ids.insert(vid.clone());
            true
        };
        let msg = if self.settings.language == AppLanguage::Vi {
            if now_liked { "Đã thích" } else { "Đã bỏ thích" }
        } else if now_liked {
            "Liked"
        } else {
            "Removed like"
        };
        self.set_notice(msg, cx);
        if self.active_account.is_some()
            && !self.incognito_mode
            && self.settings.two_way_sync_likes
        {
            let yt = self.services.yt.clone();
            self.services.runtime.spawn(async move {
                let _ = yt.set_like_status(&vid, now_liked).await;
            });
        }
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // Real Live YouTube & YouTube Music Feeds + Async Thumbnail Fetching
    // -------------------------------------------------------------------------

    /// Active Watch feed state for the currently selected Watch filter (`0..=3`) (#313).
    pub fn active_watch_feed(&self) -> &FeedState {
        let idx = self.watch_filter;
        if idx == 0 || idx >= 4 {
            &self.watch_feed
        } else {
            self.watch_filter_feeds[idx]
                .as_ref()
                .unwrap_or(&LOADING_FEED_SENTINEL)
        }
    }

    pub fn active_watch_continuation(&self) -> Option<&str> {
        let idx = self.watch_filter;
        if idx == 0 {
            self.watch_continuation.as_deref()
        } else if idx < 4 {
            self.watch_filter_continuations[idx].as_deref()
        } else {
            None
        }
    }

    pub fn active_watch_loading_more(&self) -> bool {
        let idx = self.watch_filter;
        if idx == 0 {
            self.watch_loading_more
        } else if idx < 4 {
            self.watch_filter_loading_more[idx]
        } else {
            false
        }
    }

    fn clear_watch_filter_caches(&mut self) {
        self.watch_filter_feeds = [None, None, None, None];
        self.watch_filter_continuations = [None, None, None, None];
        self.watch_filter_loading_more = [false; 4];
        for gen in &mut self.watch_filter_generations {
            *gen = gen.wrapping_add(1);
        }
    }

    fn set_watch_slot_state(&mut self, filter_idx: usize, state: FeedState) {
        if filter_idx == 0 {
            self.watch_feed = state;
        } else if filter_idx < 4 {
            self.watch_filter_feeds[filter_idx] = Some(state);
        }
    }

    fn set_watch_slot_continuation(&mut self, filter_idx: usize, token: Option<String>) {
        if filter_idx == 0 {
            self.watch_continuation = token;
        } else if filter_idx < 4 {
            self.watch_filter_continuations[filter_idx] = token;
        }
    }

    fn set_watch_slot_loading_more(&mut self, filter_idx: usize, loading: bool) {
        if filter_idx == 0 {
            self.watch_loading_more = loading;
        } else if filter_idx < 4 {
            self.watch_filter_loading_more[filter_idx] = loading;
        }
    }

    fn watch_slot_items_snapshot(&self, filter_idx: usize) -> Option<SharedList<MediaItem>> {
        let feed = if filter_idx == 0 {
            Some(&self.watch_feed)
        } else if filter_idx < 4 {
            self.watch_filter_feeds[filter_idx].as_ref()
        } else {
            None
        };
        match feed {
            Some(FeedState::Loaded(items)) if !items.is_empty() => Some(items.clone()),
            _ => None,
        }
    }

    /// Switch active Watch filter tab (`All · Music · Live · Long · Inbox`) with instant
    /// cached switching and live server-backed fetch on first visit (#313).
    /// Re-clicking the active filter smoothly jumps the Watch viewport back to top (#367).
    pub fn select_watch_filter(&mut self, idx: usize, cx: &mut Context<Self>) {
        let same_filter = self.watch_filter == idx;
        self.watch_scroll.set_offset(point(px(0.0), px(0.0)));
        self.back_to_top_visible = false;
        if same_filter {
            cx.notify();
            return;
        }
        self.watch_filter = idx;
        self.watch_hero_index = 0;
        for (i, dot) in self.hero_dot_springs.iter_mut().enumerate() {
            dot.snap(if i == 0 { 18.0 } else { 5.0 });
        }
        if idx == 4 {
            if self.inbox_items.is_empty() && !self.inbox_loading {
                self.refresh_subscription_inbox(cx);
            } else {
                cx.notify();
            }
            return;
        }
        if idx == 0 {
            let needs_fetch = matches!(self.watch_feed, FeedState::Error(_))
                || matches!(&self.watch_feed, FeedState::Loaded(v) if v.is_empty());
            if needs_fetch {
                self.refresh_watch_filter_feed(0, cx);
            } else {
                cx.notify();
            }
            return;
        }
        if idx < 4 {
            let has_cached = matches!(
                self.watch_filter_feeds[idx],
                Some(FeedState::Loaded(ref v)) if !v.is_empty()
            );
            let is_loading = matches!(self.watch_filter_feeds[idx], Some(FeedState::Loading));
            if !has_cached && !is_loading {
                self.refresh_watch_filter_feed(idx, cx);
            } else {
                cx.notify();
            }
        }
    }

    pub fn refresh_watch_feed(&mut self, cx: &mut Context<Self>) {
        self.refresh_watch_filter_feed(0, cx);
    }

    pub fn refresh_watch_filter_feed(&mut self, filter_idx: usize, cx: &mut Context<Self>) {
        if filter_idx >= 4 {
            return;
        }
        let prev_items = self.watch_slot_items_snapshot(filter_idx);
        self.watch_filter_generations[filter_idx] =
            self.watch_filter_generations[filter_idx].wrapping_add(1);
        let gen = self.watch_filter_generations[filter_idx];
        self.set_watch_slot_state(filter_idx, FeedState::Loading);
        self.set_watch_slot_continuation(filter_idx, None);
        self.set_watch_slot_loading_more(filter_idx, false);
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_watch_filter_feed_paged(filter_idx, None).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.watch_filter_generations[filter_idx] != gen {
                        return;
                    }
                    match result {
                        Ok(page) => {
                            let resolved =
                                resolve_watch_page_items(page.items, prev_items);
                            match resolved {
                                Some(items) => {
                                    let hero_urls: Vec<String> = items
                                        .iter()
                                        .take(5)
                                        .filter_map(Self::effective_thumbnail_url)
                                        .collect();
                                    let urls: Vec<String> = items
                                        .iter()
                                        .skip(5)
                                        .filter_map(Self::effective_thumbnail_url)
                                        .take(14)
                                        .collect();
                                    let ch_avatars: Vec<String> = items
                                        .iter()
                                        .take(20)
                                        .filter_map(|i| {
                                            Self::normalize_https_url(
                                                i.channel_avatar_url.as_deref(),
                                            )
                                        })
                                        .collect();
                                    shell.set_watch_slot_state(
                                        filter_idx,
                                        FeedState::Loaded(items),
                                    );
                                    if shell.watch_filter == filter_idx {
                                        shell.watch_hero_index = 0;
                                        for (i, dot) in shell.hero_dot_springs.iter_mut().enumerate()
                                        {
                                            dot.snap(if i == 0 { 18.0 } else { 5.0 });
                                        }
                                    }
                                    shell.set_watch_slot_continuation(
                                        filter_idx,
                                        page.continuation,
                                    );
                                    for hu in hero_urls {
                                        shell.ensure_hero_thumbnail(&hu, cx);
                                    }
                                    for url in urls {
                                        shell.ensure_thumbnail(&url, cx);
                                    }
                                    for av in ch_avatars {
                                        shell.services.thumbnails.request_avatar_load(&av);
                                    }
                                    shell.prefetch_pinned_thumbnails(cx);
                                }
                                None => {
                                    shell.set_watch_slot_state(
                                        filter_idx,
                                        FeedState::Loaded(SharedList::default()),
                                    );
                                    shell.set_watch_slot_continuation(filter_idx, None);
                                }
                            }
                        }
                        Err(err) => {
                            if let Some(existing) = prev_items {
                                shell.set_watch_slot_state(
                                    filter_idx,
                                    FeedState::Loaded(existing),
                                );
                                shell.set_notice(err.to_string(), cx);
                            } else {
                                shell.set_watch_slot_state(
                                    filter_idx,
                                    FeedState::Error(err.to_string()),
                                );
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn load_more_watch_feed(&mut self, cx: &mut Context<Self>) {
        let filter_idx = self.watch_filter;
        if filter_idx >= 4 || self.active_watch_loading_more() {
            return;
        }
        let Some(token) = self.active_watch_continuation().map(str::to_owned) else {
            return;
        };
        let gen = self.watch_filter_generations[filter_idx];
        self.set_watch_slot_loading_more(filter_idx, true);
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt
                .fetch_watch_filter_feed_paged(filter_idx, Some(&token))
                .await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.watch_filter_generations[filter_idx] != gen {
                        return;
                    }
                    shell.set_watch_slot_loading_more(filter_idx, false);
                    if let Ok(page) = result {
                        let mut new_urls = Vec::new();
                        let mut new_avatars = Vec::new();
                        let target_feed = if filter_idx == 0 {
                            Some(&mut shell.watch_feed)
                        } else {
                            shell.watch_filter_feeds[filter_idx].as_mut()
                        };
                        if let Some(FeedState::Loaded(items)) = target_feed {
                            let mut seen: HashSet<String> =
                                items.iter().map(|i| i.id.clone()).collect();
                            for item in page.items {
                                if seen.insert(item.id.clone()) {
                                    if let Some(ref u) = item.thumbnail_url {
                                        if new_urls.len() < 10 {
                                            new_urls.push(u.clone());
                                        }
                                    }
                                    if let Some(av) = Self::normalize_https_url(
                                        item.channel_avatar_url.as_deref(),
                                    ) {
                                        if new_avatars.len() < 10 {
                                            new_avatars.push(av);
                                        }
                                    }
                                    items.push(item);
                                }
                            }
                        }
                        shell.set_watch_slot_continuation(filter_idx, page.continuation);
                        for u in new_urls {
                            shell.ensure_thumbnail(&u, cx);
                        }
                        for av in new_avatars {
                            shell.services.thumbnails.request_avatar_load(&av);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn refresh_listen_feed(&mut self, cx: &mut Context<Self>) {
        self.listen_feed = FeedState::Loading;
        self.listen_continuation = None;
        self.listen_loading_more = false;
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_listen_feed_paged(None).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    match result {
                        Ok(page) => {
                            let items = SharedList::from(page.items);
                            let on_listen = shell.route == ActiveRoute::Listen;
                            let urls: Vec<String> = if on_listen {
                                items
                                    .iter()
                                    .filter_map(|i| i.thumbnail_url.clone())
                                    .take(16)
                                    .collect()
                            } else {
                                Vec::new()
                            };
                            shell.listen_feed = FeedState::Loaded(items);
                            shell.listen_continuation = page.continuation;
                            for url in urls {
                                shell.ensure_thumbnail(&url, cx);
                            }
                            shell.prefetch_pinned_thumbnails(cx);
                        }
                        Err(err) => {
                            shell.listen_feed = FeedState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn load_more_listen_feed(&mut self, cx: &mut Context<Self>) {
        if self.listen_loading_more {
            return;
        }
        let Some(token) = self.listen_continuation.clone() else {
            return;
        };
        self.listen_loading_more = true;
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_listen_feed_paged(Some(&token)).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.listen_loading_more = false;
                    if let Ok(page) = result {
                        let mut new_urls = Vec::new();
                        if let FeedState::Loaded(ref mut items) = shell.listen_feed {
                            let mut seen: HashSet<String> =
                                items.iter().map(|i| i.id.clone()).collect();
                            for item in page.items {
                                if seen.insert(item.id.clone()) {
                                    if let Some(ref u) = item.thumbnail_url {
                                        if new_urls.len() < 10 {
                                            new_urls.push(u.clone());
                                        }
                                    }
                                    items.push(item);
                                }
                            }
                        }
                        shell.listen_continuation = page.continuation;
                        for u in new_urls {
                            shell.ensure_thumbnail(&u, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Resolve the `ScrollHandle` for any scrollable view container (#367).
    pub fn scroll_handle_for(&self, target: ScrollTarget) -> &ScrollHandle {
        match target {
            ScrollTarget::Watch => &self.watch_scroll,
            ScrollTarget::Listen => &self.listen_scroll,
            ScrollTarget::Channel => &self.channel_scroll,
            ScrollTarget::Library => &self.library_scroll,
            ScrollTarget::PlaylistSidebar => &self.playlist_sidebar_scroll,
            ScrollTarget::PlaylistTracks => &self.playlist_tracks_scroll,
        }
    }

    /// Instantly jump a view's scroll container back to top and clear the floating `↑` pill (#367).
    pub fn scroll_to_top(&mut self, target: ScrollTarget, cx: &mut Context<Self>) {
        self.scroll_handle_for(target)
            .set_offset(point(px(0.0), px(0.0)));
        self.back_to_top_visible = false;
        cx.notify();
    }

    /// Notify GPUI strictly when a scroll container crosses the `320px` Back-to-Top threshold,
    /// keeping idle rendering at true `0 FPS` (#367).
    pub fn sync_back_to_top(&mut self, target: ScrollTarget, cx: &mut Context<Self>) {
        let visible = crate::views::is_scrolled_past_top_threshold(self.scroll_handle_for(target));
        if visible != self.back_to_top_visible {
            self.back_to_top_visible = visible;
            cx.notify();
        }
    }

    /// Check scroll proximity on Watch, Listen, Smart Inbox & Search to trigger automatic
    /// Infinite Scroll, and keep the Listen thumbnails on screen warm.
    pub fn check_infinite_scroll(&mut self, cx: &mut Context<Self>) {
        fn near_bottom(handle: &ScrollHandle) -> bool {
            let max_y = f32::from(handle.max_offset().height);
            if max_y <= 20.0 {
                return false;
            }
            let scrolled = -f32::from(handle.offset().y);
            scrolled >= max_y - 280.0
        }

        if self.command_palette_open {
            if near_bottom(&self.cmd_scroll) {
                self.load_more_command_search(cx);
            }
            return;
        }

        match self.route {
            ActiveRoute::Watch if near_bottom(&self.watch_scroll) => {
                if self.watch_filter == 4 {
                    self.load_more_inbox(cx);
                } else {
                    self.load_more_watch_feed(cx);
                }
            }
            ActiveRoute::Listen => {
                if near_bottom(&self.listen_scroll) {
                    self.load_more_listen_feed(cx);
                }
                let scrolled = (-f32::from(self.listen_scroll.offset().y)).max(0.0);
                if let FeedState::Loaded(items) = &self.listen_feed {
                    let first = (scrolled / 60.0) as usize;
                    for url in items
                        .iter()
                        .skip(first)
                        .take(12)
                        .filter_map(Self::effective_thumbnail_url)
                    {
                        self.ensure_thumbnail(&url, cx);
                    }
                }
            }
            ActiveRoute::Channel(_) if near_bottom(&self.channel_scroll) => {
                self.load_more_channel_feed(cx);
            }
            _ => {}
        }
    }

    pub fn ensure_thumbnail(&self, url: &str, cx: &mut Context<Self>) {
        self.ensure_thumbnail_sized(url, CARD_THUMB_MAX_W, CARD_THUMB_MAX_H, cx);
    }

    pub fn ensure_hero_thumbnail(&self, url: &str, cx: &mut Context<Self>) {
        self.ensure_thumbnail_sized(url, HERO_THUMB_MAX_W, HERO_THUMB_MAX_H, cx);
    }

    fn ensure_thumbnail_sized(&self, url: &str, max_w: u32, max_h: u32, _cx: &mut Context<Self>) {
        self.services.thumbnails.request_load(url, max_w, max_h);
    }

    /// Repaint the window for a change that only the scene and other unrecorded elements show.
    pub fn notify_live(&self, cx: &mut Context<Self>) {
        self.live_anchor.update(cx, |_, cx| cx.notify());
    }

    /// Collect every artwork handed out until [`Self::take_held_artwork`] into `list`.
    pub fn start_holding_artwork(&self, mut list: Vec<Arc<RenderImage>>) {
        list.clear();
        *self.held_artwork.borrow_mut() = Some(list);
    }

    pub fn take_held_artwork(&self) -> Vec<Arc<RenderImage>> {
        self.held_artwork.borrow_mut().take().unwrap_or_default()
    }

    fn hold(&self, image: Option<Arc<RenderImage>>) -> Option<Arc<RenderImage>> {
        if let (Some(image), Some(held)) = (&image, self.held_artwork.borrow_mut().as_mut()) {
            held.push(Arc::clone(image));
        }
        image
    }

    pub fn thumbnail_image(&self, url: Option<&str>) -> Option<Arc<RenderImage>> {
        let u = url?;
        self.hold(self.services.thumbnails.get(u))
    }

    /// Keep artwork just outside the viewport loaded without building an element for it.
    pub fn warm_thumbnail(&self, url: Option<&str>) {
        self.thumbnail_image(url);
    }

    pub fn warm_avatar(&self, url: Option<&str>) {
        self.thumbnail_avatar(url);
    }

    pub fn warm_circle(&self, url: Option<&str>) {
        self.thumbnail_circle(url);
    }

    /// Bring the derived data of the lists on screen up to date before their view is built.
    pub fn sync_view_lists(&mut self, window: &Window) {
        let lists = &mut self.lists;
        let sorts = &self.library_sorts;
        let channels = &self.subscriptions;
        let language = self.settings.language;
        match &self.route {
            ActiveRoute::Watch if self.watch_filter == 4 => lists.inbox.sync(
                &self.inbox_items,
                channels,
                language,
                self.watch_sort,
                |entries, sort| {
                    if sort == FeedSort::Default {
                        return (0..entries.len()).collect();
                    }
                    let media: Vec<MediaItem> = entries.iter().map(|e| e.item.clone()).collect();
                    sort_media_indices_by_feed(&media, sort)
                },
                window,
            ),
            ActiveRoute::Watch => {
                let feed = match self.watch_filter {
                    idx @ 1..4 => self.watch_filter_feeds[idx].as_ref(),
                    _ => Some(&self.watch_feed),
                };
                if let Some(FeedState::Loaded(items)) = feed {
                    let sort = self.watch_sort;
                    let order = sort_media_indices_by_feed;
                    lists.watch.sync(items, channels, language, sort, order, window);
                }
            }
            ActiveRoute::Channel(_) => {
                if let FeedState::Loaded(items) = &self.channel_feed {
                    let sort = self.channel_sort;
                    let order = sort_media_indices_by_channel;
                    lists.channel.sync(items, channels, language, sort, order, window);
                }
            }
            ActiveRoute::Library => match self.library_tab {
                LibraryTab::History => {
                    lists.history.sync(&self.history, sorts.history, sort_history_indices);
                }
                LibraryTab::Downloads => {
                    lists.downloads.sync(&self.downloads, sorts.downloads, sort_download_indices);
                }
                LibraryTab::Subscriptions => {
                    let sort = sorts.subscriptions;
                    lists.subscriptions.sync(channels, sort, sort_subscription_indices);
                }
                LibraryTab::WatchLater => {
                    let sort = sorts.watch_later;
                    lists.synced.sync(&self.watch_later_items, sort, sort_media_indices_by_feed);
                }
                LibraryTab::LikedMusic => {
                    let sort = sorts.liked_music;
                    lists.synced.sync(&self.liked_music_items, sort, sort_media_indices_by_feed);
                }
                LibraryTab::Local => {
                    lists.local.sync(&self.local_items, sorts.local, sort_media_indices_by_local);
                }
                LibraryTab::Playlists => {
                    let tracks = match &self.selected_remote_playlist_id {
                        Some(id) => self.remote_playlist_cache.get(id).map(|cached| &cached.items),
                        None => Some(&self.selected_playlist_items),
                    };
                    if let Some(tracks) = tracks {
                        let sort = sorts.playlist_tracks;
                        lists.tracks.sync(tracks, sort, sort_media_indices_by_playlist_track);
                    }
                }
            },
            _ => {}
        }
        if self.command_palette_open {
            let sort = self.search_sort;
            lists.search.sync(&self.cmd_search_results, sort, sort_media_indices_by_search);
        }
    }

    pub fn thumbnail_square(&self, url: Option<&str>) -> Option<Arc<RenderImage>> {
        let u = url?;
        self.hold(self.services.thumbnails.get_square(u))
    }

    pub fn thumbnail_circle(&self, url: Option<&str>) -> Option<Arc<RenderImage>> {
        let u = url?;
        self.hold(self.services.thumbnails.get_circle(u))
    }

    pub fn thumbnail_large_circle(&self, url: Option<&str>) -> Option<Arc<RenderImage>> {
        let u = url?;
        self.hold(self.services.thumbnails.get_large_circle(u))
    }

    /// Square cover art at shelf-tile or full-Stage resolution; `None` while it loads.
    pub fn cover_art(&self, url: Option<&str>, kind: ArtKind) -> Option<Arc<RenderImage>> {
        self.services.thumbnails.get_art(url?, kind).map(|(img, _)| img)
    }

    /// Soft dark wash of the artwork for full-bleed scenes, with its mean colour `[0..1; 3]`.
    pub fn ambient_backdrop(&self, url: Option<&str>) -> Option<(Arc<RenderImage>, [f32; 3])> {
        self.services.thumbnails.get_art(url?, ArtKind::Ambient)
    }

    pub fn thumbnail_avatar(&self, url: Option<&str>) -> Option<Arc<RenderImage>> {
        let u = url?;
        self.hold(self.services.thumbnails.get_avatar_circle(u))
    }

    pub fn thumbnail_hero_backdrop(
        &self,
        url: Option<&str>,
        target_aspect: f32,
    ) -> Option<(Arc<RenderImage>, [f32; 3])> {
        let u = url?;
        let (image, mean_rgb) = self.services.thumbnails.get_hero_backdrop(u, target_aspect)?;
        Some((self.hold(Some(image))?, mean_rgb))
    }

    // -------------------------------------------------------------------------
    // Zero-Stale Playback, Local-First Resolution, SponsorBlock & LRCLIB
    // -------------------------------------------------------------------------

    /// Preserve the user's active playback mode (especially `CinemaVideo`) when switching tracks
    /// during an active session; only fall back to `default_mode` when nothing is playing yet (#449).
    pub fn mode_for_track_switch(&self, default_mode: PlaybackMode) -> PlaybackMode {
        resolve_track_switch_mode(
            self.current_item.is_some(),
            self.playback_mode,
            default_mode,
        )
    }

    pub fn play_item(
        &mut self,
        item: MediaItem,
        preferred_mode: PlaybackMode,
        open_stage: bool,
        cx: &mut Context<Self>,
    ) {
        self.consecutive_short_ends = 0;
        self.stream_error_retry_video_id = None;
        self.stream_error_retry_count = 0;
        self.start_play_item_at(item, preferred_mode, open_stage, None, cx);
    }

    /// Manually retry playback of the active track (invalidates cached stream + `visitorData`
    /// and preserves current playback timestamp when interrupted mid-track).
    pub fn retry_current_track(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.current_item.clone() else {
            return;
        };
        if let Some(vid) = item.source.youtube_id() {
            self.services.yt.invalidate_cached_stream(vid);
        }
        let resume_pos = (self.snapshot.position_sec > 2.0).then_some(self.snapshot.position_sec);
        let mode = self.playback_mode;
        let open_stage = self.route == ActiveRoute::Stage;
        self.playback_error = None;
        self.consecutive_short_ends = 0;
        self.stream_error_retry_video_id = None;
        self.stream_error_retry_count = 0;
        self.start_play_item_at(item, mode, open_stage, resume_pos, cx);
    }

    /// Dismiss the Stage playback error banner.
    pub fn dismiss_playback_error(&mut self, cx: &mut Context<Self>) {
        self.playback_error = None;
        cx.notify();
    }

    fn start_play_item_at(
        &mut self,
        item: MediaItem,
        preferred_mode: PlaybackMode,
        open_stage: bool,
        resume_pos_sec: Option<f64>,
        cx: &mut Context<Self>,
    ) {
        // 1. Immediate zero-stale switch: bump monotonic generation & flush previous audio/video
        self.play_generation = self.play_generation.wrapping_add(1);
        let my_gen = self.play_generation;
        self.track_play_started_at = None;

        self.services.media.prepare_switch();
        self.clear_video_slot_pending = true;
        self.video_frame_gen = 0;

        if let Some(ref thumb) = item.thumbnail_url {
            self.ensure_thumbnail(thumb, cx);
        }

        // Maintain queue cleanly (keeping canonical `unshuffled_queue` in sync when Shuffle is ON)
        if let Some(pos) = self.queue.iter().position(|q| q.id == item.id) {
            self.queue_index = Some(pos);
        } else {
            self.queue.push(item.clone());
            self.queue_index = Some(self.queue.len() - 1);
            if let Some(ref mut orig) = self.unshuffled_queue {
                if !orig.iter().any(|q| q.id == item.id) {
                    orig.push(item.clone());
                }
            }
        }

        self.current_item = Some(item.clone());
        self.active_video_stream = None;
        self.active_audio_stream = None;
        self.description_expanded = false;
        self.comment_sort = CommentSort::Top;
        self.comments_loading = false;
        self.comments_loading_more = false;
        self.comments_error = None;
        self.video_info_error = None;
        self.expanded_reply_ids.clear();
        self.loading_reply_ids.clear();
        self.comment_input_text.clear();
        self.comment_input_active = false;
        self.comment_posting = false;
        self.playback_mode = preferred_mode;
        self.video_hud_menu = None;
        self.video_hud_dismissed = false;
        self.last_video_pointer_activity = Instant::now();
        self.video_quality_override = None;
        self.last_pointer_activity = Instant::now();
        self.video_hud_opacity.snap(0.0);
        self.stage_mode_spring.set_target(match preferred_mode {
            PlaybackMode::CinemaVideo => 0.0,
            PlaybackMode::AudioStudio => 1.0,
        });
        self.playback_error = None;
        self.playing_offline_file = false;
        self.lyrics.clear();
        self.lyrics_offset_sec = 0.0;
        self.last_auto_scrolled_lyric = None;
        self.sponsors = Arc::from([]);
        self.skipped_sponsor_uuids.clear();
        self.sponsor_toast = None;
        self.saved_peaks_for_id = None;
        self.paused_since = None;
        self.idle_caches_trimmed = false;
        self.last_rendered_pos_sec = -1.0;
        self.track_marquee_epoch = Instant::now();
        self.snapshot = self.services.media.snapshot();
        self.snapshot.position_sec = resume_pos_sec
            .filter(|p| p.is_finite() && *p > 0.0)
            .unwrap_or(0.0);

        // Load cached waveform peaks immediately if present in SQLite, else pre-seed once into Arc<[f32]> (#398)
        if let Ok(Some(peaks)) = self.services.store.load_waveform_peaks(&item.id) {
            self.cached_peaks = Arc::from(peaks.clone());
            self.services.media.set_waveform_peaks(peaks);
        } else {
            self.cached_peaks = Arc::from(synthesize_fallback_peaks(&item.id));
        }

        // Record history in SQLite
        let _ = self
            .services
            .store
            .record_history(&item, self.snapshot.position_sec);
        self.history = self.services.store.list_history(50).unwrap_or_default().into();
        self.record_autoplay_played(&item);
        self.push_island_activity(IslandLiveActivity::TrackChanged {
            title: item.title.clone(),
            artist: item.channel.clone(),
            thumbnail_url: item.thumbnail_url.clone(),
        });
        if self.inspector_open && self.inspector_tab == InspectorTab::Info {
            self.ensure_video_info_loaded(cx);
        }
        if self.autoplay_enabled {
            let prefer_music = item.is_music || preferred_mode == PlaybackMode::AudioStudio;
            let vid_opt = item.source.youtube_id().map(ToString::to_string);
            if let Some(vid) = vid_opt {
                let needs_refresh = self.autoplay_seed_video_id.as_deref() != Some(vid.as_str())
                    || self.autoplay_prefer_music != prefer_music
                    || self.autoplay_suggestions.len() < 6;
                if needs_refresh {
                    self.fetch_autoplay_for_seed(vid, prefer_music, false, cx);
                }
            } else {
                self.autoplay_suggestions.clear();
                self.autoplay_continuation = None;
                self.autoplay_seed_video_id = None;
            }
        }

        if open_stage {
            if self.route != ActiveRoute::Stage {
                self.history_back.push(self.route.clone());
                self.history_forward.clear();
                self.route = ActiveRoute::Stage;
                self.route_enter_start = Some(Instant::now());
            }
            if preferred_mode == PlaybackMode::CinemaVideo
                && self.preferred_atmosphere == Atmosphere::EditorialLight
            {
                self.stage_cinema_auto = true;
            }
            self.sync_atmosphere_target(cx);
        }

        // 2. Automatic Local-First Playback: check local file or completed download on disk first
        if let Some(local_path) = item.source.local_path() {
            self.is_resolving_stream = false;
            self.playing_offline_file = true;
            self.services
                .media
                .play_local_file_with_mode(local_path, preferred_mode);
            self.snapshot = self.services.media.snapshot();
            self.playback_mode = self.snapshot.mode;
            self.stage_mode_spring.set_target(match self.playback_mode {
                PlaybackMode::CinemaVideo => 0.0,
                PlaybackMode::AudioStudio => 1.0,
            });
            self.ensure_tick_loop(cx);
            self.fetch_lyrics_async(item, my_gen, cx);
            self.sync_shared_bridge();
            cx.notify();
            return;
        }

        if let Ok(Some(completed)) = self.services.store.find_completed_download(&item.id) {
            if let Some(path) = completed.output_path {
                let effective_mode = if completed.kind.is_audio_only() {
                    PlaybackMode::AudioStudio
                } else {
                    preferred_mode
                };
                self.playback_mode = effective_mode;
                self.stage_mode_spring.set_target(match effective_mode {
                    PlaybackMode::CinemaVideo => 0.0,
                    PlaybackMode::AudioStudio => 1.0,
                });
                self.is_resolving_stream = false;
                self.playing_offline_file = true;
                self.services
                    .media
                    .play_local_file_with_mode(&path, effective_mode);
                self.snapshot = self.services.media.snapshot();
                self.ensure_tick_loop(cx);
                self.set_notice("Playing offline copy", cx);
                self.fetch_lyrics_async(item.clone(), my_gen, cx);
                if let Some(vid) = item.source.youtube_id() {
                    self.fetch_sponsorblock_async(vid.to_string(), my_gen, cx);
                }
                self.sync_shared_bridge();
                cx.notify();
                return;
            }
        }

        // 3. Remote YouTube stream resolution via `zeflux-yt` guarded by `my_gen`
        let Some(video_id) = item.source.youtube_id().map(ToString::to_string) else {
            return;
        };

        self.is_resolving_stream = true;
        self.ensure_tick_loop(cx);
        self.sync_shared_bridge();
        cx.notify();

        let yt = self.services.yt.clone();
        let item_for_lyrics = item.clone();
        let vid_for_sb = video_id.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.resolve_stream(&video_id).await;
            let _ = tx.send(res);
        });

        self.fetch_sponsorblock_async(vid_for_sb, my_gen, cx);
        self.fetch_lyrics_async(item_for_lyrics, my_gen, cx);
        self.prefetch_next_track();

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    // Discard stale resolution if user already clicked another track
                    if shell.play_generation != my_gen {
                        return;
                    }
                    shell.is_resolving_stream = false;
                    match res {
                        Ok(resolved) => {
                            let mut updated = resolved.item.clone();
                            if updated.thumbnail_url.is_none() {
                                updated.thumbnail_url = shell
                                    .current_item
                                    .as_ref()
                                    .and_then(|i| i.thumbnail_url.clone());
                            }
                            if updated.channel_avatar_url.is_none() {
                                updated.channel_avatar_url = shell
                                    .current_item
                                    .as_ref()
                                    .and_then(|i| i.channel_avatar_url.clone());
                            }
                            let audio_url = resolved
                                .audio_stream
                                .as_ref()
                                .map(|s| s.url.clone())
                                .or_else(|| resolved.video_stream.as_ref().map(|s| s.url.clone()));
                            let video_url = resolved.video_stream.as_ref().map(|s| s.url.clone());
                            let dur = (updated.duration_sec > 0.0).then_some(updated.duration_sec);

                            let effective_mode = if video_url.is_some() {
                                shell.playback_mode
                            } else {
                                PlaybackMode::AudioStudio
                            };
                            shell.playback_mode = effective_mode;
                            shell.stage_mode_spring.set_target(match effective_mode {
                                PlaybackMode::CinemaVideo => 0.0,
                                PlaybackMode::AudioStudio => 1.0,
                            });
                            shell.active_video_stream = resolved.video_stream.clone();
                            shell.active_audio_stream = resolved.audio_stream.clone();
                            shell.current_item = Some(updated.clone());
                            if let Some(ref thumb) = updated.thumbnail_url {
                                shell.ensure_thumbnail(thumb, cx);
                            }
                            let _ = shell.services.store.record_history(&updated, 0.0);

                            if let Some(a_url) = audio_url {
                                let video_fps =
                                    resolved.video_stream.as_ref().and_then(|s| s.fps);
                                let start_at = resume_pos_sec
                                    .filter(|p| p.is_finite() && *p > 2.0)
                                    .map(|p| {
                                        if let Some(d) = dur {
                                            p.min((d - 2.0).max(0.0))
                                        } else {
                                            p
                                        }
                                    })
                                    .unwrap_or(0.0);
                                shell.services.media.set_video_fps_hint(video_fps);
                                if start_at > 0.05 {
                                    shell.services.media.play_media_from(
                                        a_url,
                                        video_url,
                                        dur,
                                        start_at,
                                        effective_mode,
                                    );
                                } else {
                                    shell.services.media.play_media_with_duration(
                                        a_url,
                                        video_url,
                                        dur,
                                        effective_mode,
                                    );
                                }
                                shell.snapshot = shell.services.media.snapshot();
                                shell.ensure_tick_loop(cx);
                            } else {
                                shell.playback_error =
                                    Some(shell.strings().err_no_playable_stream.to_string());
                            }
                            // Re-query synced lyrics with exact resolved duration + cached YouTube timed captions (#103)
                            if shell.lyrics.is_empty() {
                                shell.fetch_lyrics_async(updated, my_gen, cx);
                            }
                        }
                        Err(err) => {
                            let raw = redact_urls_for_ui(&err.to_string());
                            tracing::warn!(err = %raw, "YouTube stream resolution failed");
                            shell.playback_error = Some(format_user_playback_error(
                                &raw,
                                shell.settings.language,
                            ));
                        }
                    }
                    shell.sync_shared_bridge();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn fetch_sponsorblock_async(
        &self,
        video_id: String,
        my_gen: u64,
        cx: &mut Context<Self>,
    ) {
        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let segs = yt.fetch_sponsor_segments(&video_id).await;
            let _ = tx.send(segs);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(segs) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.play_generation == my_gen {
                        shell.sponsors = Arc::from(segs);
                        shell.sync_shared_bridge();
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn fetch_lyrics_async(&self, item: MediaItem, my_gen: u64, cx: &mut Context<Self>) {
        self.lyrics_stage.borrow_mut().lookup_started(my_gen);
        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let lines = yt.fetch_lyrics_for_item(&item).await;
            let _ = tx.send(lines);
        });
        cx.spawn(async move |this, cx| {
            let lines = rx.await;
            let _ = this.update(cx, |shell, cx| {
                shell.lyrics_stage.borrow_mut().lookup_finished(my_gen);
                if shell.play_generation == my_gen {
                    if let Ok(lines) = lines {
                        shell.lyrics = lines;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn play_youtube_url(
        &mut self,
        raw_url: &str,
        preferred_mode: PlaybackMode,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(parsed) = parse_youtube_url(raw_url) else {
            return false;
        };
        if let Some(vid) = parsed.video_id {
            let mut item = MediaItem::from_youtube(vid, "Loading…", "YouTube");
            item.is_music = parsed.is_music || preferred_mode == PlaybackMode::AudioStudio;
            let default_mode = if parsed.is_music {
                PlaybackMode::AudioStudio
            } else {
                preferred_mode
            };
            let mode = if preferred_mode == PlaybackMode::AudioStudio {
                PlaybackMode::AudioStudio
            } else {
                self.mode_for_track_switch(default_mode)
            };
            self.play_item(item, mode, true, cx);
            return true;
        }
        if let Some(pl_id) = parsed.playlist_id {
            let pl_url = format!("https://www.youtube.com/playlist?list={pl_id}");
            let yt = self.services.yt.clone();
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.services.runtime.spawn(async move {
                let res = yt.resolve_playlist(&pl_url, 25, parsed.is_music).await;
                let _ = tx.send(res);
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(items)) = rx.await {
                    let _ = this.update(cx, |shell, cx| {
                        if let Some(first) = items.first().cloned() {
                            shell.queue = items.into();
                            shell.queue_index = Some(0);
                            let mode = if preferred_mode == PlaybackMode::AudioStudio {
                                PlaybackMode::AudioStudio
                            } else {
                                shell.mode_for_track_switch(preferred_mode)
                            };
                            shell.play_item(first, mode, true, cx);
                        }
                    });
                }
            })
            .detach();
            return true;
        }
        false
    }

    pub fn open_local_file_dialog(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new()
                .add_filter(
                    "Media",
                    &["mp3", "flac", "wav", "m4a", "ogg", "aac", "mp4", "mkv", "mov"],
                )
                .pick_files();
            let _ = tx.send(files);
        });

        let yt = self.services.yt.clone();
        let rt = Arc::clone(&self.services.runtime);
        cx.spawn(async move |this, cx| {
            let Ok(Some(paths)) = rx.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let (tx2, rx2) = tokio::sync::oneshot::channel();
            rt.spawn(async move {
                let mut probed = Vec::with_capacity(paths.len());
                for p in paths {
                    if let Ok(item) = yt.scan_local_file(&p).await {
                        probed.push(item);
                    }
                }
                let _ = tx2.send(probed);
            });
            if let Ok(items) = rx2.await {
                let _ = this.update(cx, |shell, cx| {
                    for item in &items {
                        if !shell.local_items.iter().any(|l| l.id == item.id) {
                            shell.local_items.push(item.clone());
                        }
                    }
                    if let Some(first) = items.first().cloned() {
                        let default_mode = if first.video_stream.is_some() {
                            PlaybackMode::CinemaVideo
                        } else {
                            PlaybackMode::AudioStudio
                        };
                        let mode = shell.mode_for_track_switch(default_mode);
                        for extra in items.into_iter().skip(1) {
                            shell.enqueue_item(extra, cx);
                        }
                        shell.play_item(first, mode, true, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn scan_local_folder_dialog(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let folder = rfd::FileDialog::new().pick_folder();
            let _ = tx.send(folder);
        });

        let yt = self.services.yt.clone();
        let rt = Arc::clone(&self.services.runtime);
        cx.spawn(async move |this, cx| {
            let Ok(Some(dir)) = rx.await else {
                return;
            };
            let (tx2, rx2) = tokio::sync::oneshot::channel();
            rt.spawn(async move {
                let res = yt.scan_local_directory(&dir, true).await;
                let _ = tx2.send(res);
            });
            if let Ok(Ok(items)) = rx2.await {
                let _ = this.update(cx, |shell, cx| {
                    let count = items.len();
                    for item in items {
                        if !shell.local_items.iter().any(|l| l.id == item.id) {
                            shell.local_items.push(item);
                        }
                    }
                    let msg = if shell.settings.language == AppLanguage::Vi {
                        format!("Đã thêm {count} file từ máy")
                    } else {
                        format!("Added {count} local items")
                    };
                    shell.set_notice(msg, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn enqueue_item(&mut self, item: MediaItem, cx: &mut Context<Self>) {
        if let Some(ref u) = item.thumbnail_url {
            self.ensure_thumbnail(u, cx);
        }
        if !self.queue.iter().any(|q| q.id == item.id) {
            if let Some(ref mut orig) = self.unshuffled_queue {
                if !orig.iter().any(|q| q.id == item.id) {
                    orig.push(item.clone());
                }
            }
            self.queue.push(item);
            let msg = self.strings().added_to_queue;
            self.set_notice(msg, cx);
            if self.current_item.is_some() {
                self.prefetch_next_track();
            }
        }
        cx.notify();
    }

    /// Insert `item` immediately after the currently playing track (or at index 0 when idle).
    pub fn play_next_item(&mut self, item: MediaItem, cx: &mut Context<Self>) {
        if let Some(ref u) = item.thumbnail_url {
            self.ensure_thumbnail(u, cx);
        }
        // Remove existing duplicate first if not currently playing
        if let Some(existing) = self.queue.iter().position(|q| q.id == item.id) {
            if self.queue_index != Some(existing) {
                self.queue.remove(existing);
                if let Some(cur) = self.queue_index {
                    if cur > existing {
                        self.queue_index = Some(cur - 1);
                    }
                }
            } else {
                return;
            }
        }
        let insert_at = self
            .queue_index
            .map(|i| (i + 1).min(self.queue.len()))
            .unwrap_or(0);
        if let Some(ref mut orig) = self.unshuffled_queue {
            orig.retain(|q| q.id != item.id);
            let orig_insert = self
                .current_item
                .as_ref()
                .and_then(|cur| orig.iter().position(|q| q.id == cur.id))
                .map(|i| (i + 1).min(orig.len()))
                .unwrap_or(orig.len());
            orig.insert(orig_insert, item.clone());
        }
        self.queue.insert(insert_at, item);
        if self.current_item.is_some() {
            self.prefetch_next_track();
        }
        let next_msg = if self.settings.language == AppLanguage::Vi {
            "Sẽ phát tiếp theo"
        } else {
            "Playing next"
        };
        self.set_notice(next_msg, cx);
        cx.notify();
    }

    /// Reorder a track in `Up Next` via native drag-and-drop without interrupting active playback.
    pub fn reorder_queue(&mut self, from_idx: usize, mut to_idx: usize, cx: &mut Context<Self>) {
        if from_idx >= self.queue.len() || to_idx > self.queue.len() || from_idx == to_idx {
            cx.notify();
            return;
        }
        let item = self.queue.remove(from_idx);
        if to_idx > from_idx {
            to_idx = to_idx.saturating_sub(1);
        }
        let dest = to_idx.min(self.queue.len());
        self.queue.insert(dest, item);

        // Keep `queue_index` pointing at the exact same currently playing track!
        if let Some(cur) = self.queue_index {
            self.queue_index = Some(if cur == from_idx {
                dest
            } else if from_idx < cur && dest >= cur {
                cur.saturating_sub(1)
            } else if from_idx > cur && dest <= cur {
                cur + 1
            } else {
                cur
            });
        }
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // Right-Click GPUI Glass Context Menu Helpers (#109)
    // -------------------------------------------------------------------------

    pub fn open_context_menu(
        &mut self,
        item: MediaItem,
        position: Point<Pixels>,
        origin: ContextMenuOrigin,
        resume_sec: Option<f64>,
        cx: &mut Context<Self>,
    ) {
        self.account_popover_open = false;
        self.active_sort_popover = None;
        self.context_menu = Some(ContextMenuState {
            item,
            position,
            origin,
            resume_sec,
            submenu: None,
            selected: 0,
            opened_at: Instant::now(),
        });
        cx.notify();
    }

    pub fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    pub fn completed_download_for(&self, item_id: &str) -> Option<DownloadRecord> {
        self.downloads
            .iter()
            .find(|d| {
                d.media_id == item_id
                    && d.status == zeflux_core::DownloadStatus::Completed
                    && d.output_path.as_ref().is_some_and(|p| p.exists())
            })
            .cloned()
    }

    pub fn youtube_watch_url(item: &MediaItem, at_sec: Option<f64>) -> Option<String> {
        let vid = item.source.youtube_id()?;
        if let Some(sec) = at_sec.filter(|&s| s >= 1.0) {
            Some(format!("https://www.youtube.com/watch?v={vid}&t={}s", sec as u64))
        } else {
            Some(format!("https://www.youtube.com/watch?v={vid}"))
        }
    }

    pub fn copy_youtube_url(
        &mut self,
        item: &MediaItem,
        at_sec: Option<f64>,
        cx: &mut Context<Self>,
    ) {
        if let Some(url) = Self::youtube_watch_url(item, at_sec) {
            cx.write_to_clipboard(ClipboardItem::new_string(url));
            self.set_notice(
                if at_sec.is_some() {
                    "Copied link with timestamp"
                } else {
                    "Copied link"
                },
                cx,
            );
        }
    }

    pub fn open_in_browser(&self, item: &MediaItem) {
        if let Some(url) = Self::youtube_watch_url(item, None) {
            let _ = self.open_external_url(&url);
        }
    }

    /// Safely open an external `http://` or `https://` URL in the default browser across
    /// macOS (`/usr/bin/open --`), Linux (`xdg-open`), and Windows (`rundll32`) (#206, #222).
    pub fn open_external_url(&self, raw_url: &str) -> bool {
        let Some(url) = validate_external_http_url(raw_url) else {
            return false;
        };
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("/usr/bin/open")
                .arg("--")
                .arg(url)
                .spawn()
                .is_ok()
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::process::Command::new("rundll32")
                .args(["url.dll,FileProtocolHandler", url])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .is_ok()
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            std::process::Command::new("xdg-open")
                .arg(url)
                .spawn()
                .is_ok()
        }
    }

    /// Copy compact `https://youtu.be/{id}` or `https://youtu.be/{id}?t={sec}` share link (#199).
    pub fn copy_short_youtube_link(&mut self, at_sec: Option<f64>, cx: &mut Context<Self>) {
        let Some(vid) = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string)
        else {
            return;
        };
        let s = self.strings();
        let (url, msg) = if let Some(sec) = at_sec {
            let t = sec.max(0.0).floor() as u64;
            (format!("https://youtu.be/{vid}?t={t}"), s.copied_link_at)
        } else {
            (format!("https://youtu.be/{vid}"), s.copied_link)
        };
        cx.write_to_clipboard(ClipboardItem::new_string(url));
        self.set_notice(msg, cx);
    }

    /// Clickable tag pill action: opens Zeflux search pre-filled with the tag (#199).
    pub fn search_tag(&mut self, tag: String, window: &mut Window, cx: &mut Context<Self>) {
        let cleaned = tag.trim().to_string();
        if cleaned.is_empty() {
            return;
        }
        self.open_command_palette(Some(cleaned), window, cx);
    }

    /// Open the channel page from active `VideoDetails` or current `MediaItem` (#199).
    pub fn open_channel_from_active_info(&mut self, cx: &mut Context<Self>) {
        let active_vid = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string);
        if let Some(vid) = active_vid {
            if let Some(details) = self
                .video_details_cache
                .get(&vid)
                .and_then(|e| e.details.clone())
            {
                let sub = ChannelSubscription {
                    channel_id: details.channel_id.unwrap_or_default(),
                    name: details.channel,
                    handle: None,
                    avatar_url: Self::normalize_https_url(details.channel_avatar_url.as_deref()),
                    subscribed_at: 0,
                    unread: false,
                };
                self.open_channel(sub, cx);
                return;
            }
        }
        if let Some(item) = self.current_item.clone() {
            self.open_channel_for_item(&item, cx);
        }
    }

    // -------------------------------------------------------------------------
    // Inspector `Info` Tab: Bounded Details Cache, Rich Comments & HD Thumbnail (#199)
    // -------------------------------------------------------------------------

    fn invalidate_auth_scoped_caches(&mut self, cx: &mut Context<Self>) {
        self.services.yt.invalidate_stream_cache();
        self.last_prefetched_video_id = None;
        self.video_details_cache.clear();
        self.video_details_order.clear();
        self.channel_page_cache.clear();
        self.channel_page_order.clear();
        self.remote_playlist_cache.clear();
        self.remote_playlist_cache_order.clear();
        self.selected_remote_playlist_id = None;
        self.remote_playlist_preview_loading = false;
        self.remote_playlist_loading_more = false;
        self.remote_playlist_fetch_generation =
            self.remote_playlist_fetch_generation.wrapping_add(1);
        self.comment_input_active = false;
        self.comment_input_text.clear();
        self.comment_posting = false;
        if self.inspector_open && self.inspector_tab == InspectorTab::Info {
            self.ensure_video_info_loaded(cx);
        }
    }

    /// Insert/get a strictly bounded (`<= 32`) `VideoInfoCacheEntry` for `video_id`.
    fn ensure_video_cache_slot(&mut self, video_id: &str) -> &mut VideoInfoCacheEntry {
        if !self.video_details_cache.contains_key(video_id) {
            while self.video_details_cache.len() >= MAX_VIDEO_DETAILS_CACHE {
                let Some(oldest) = self.video_details_order.pop_front() else {
                    break;
                };
                self.video_details_cache.remove(&oldest);
            }
            self.video_details_order.push_back(video_id.to_string());
            self.video_details_cache
                .insert(video_id.to_string(), VideoInfoCacheEntry::default());
        }
        self.video_details_cache
            .entry(video_id.to_string())
            .or_default()
    }

    /// Active cached `VideoInfoCacheEntry` for the currently playing YouTube video, if any.
    pub fn active_video_info(&self) -> Option<&VideoInfoCacheEntry> {
        let vid = self.current_item.as_ref()?.source.youtube_id()?;
        self.video_details_cache.get(vid)
    }

    /// Lazily load `VideoDetails` + initial `Top` comments for the active YouTube track,
    /// reusing the bounded `32`-entry cache across tab switches & guarding against stale responses.
    pub fn ensure_video_info_loaded(&mut self, cx: &mut Context<Self>) {
        let Some(vid) = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string)
        else {
            self.video_info_loading_for = None;
            self.comments_loading = false;
            return;
        };

        if let Some(cached) = self.video_details_cache.get(&vid) {
            if cached.details.is_some() {
                self.video_info_loading_for = None;
                let sort = self.comment_sort;
                if cached.comments_for(sort).is_empty() && !self.comments_loading {
                    if let Some(token) = cached.initial_continuation_for(sort) {
                        self.fetch_comments_for_video(vid, sort, token, false, cx);
                    }
                }
                return;
            }
        }

        if self.video_info_loading_for.as_deref() == Some(vid.as_str()) {
            return;
        }

        self.video_info_seq = self.video_info_seq.wrapping_add(1);
        let seq = self.video_info_seq;
        self.video_info_loading_for = Some(vid.clone());
        self.video_info_error = None;
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let vid_req = vid.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_video_details(&vid_req).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.video_info_seq != seq {
                        return;
                    }
                    if shell.video_info_loading_for.as_deref() == Some(vid.as_str()) {
                        shell.video_info_loading_for = None;
                    }
                    match result {
                        Ok(details) => {
                            if let Some(ref av) = details.channel_avatar_url {
                                shell.services.thumbnails.request_avatar_load(av);
                            }
                            if let Some(ref hd) = details.thumbnail_hd_url {
                                shell.ensure_thumbnail(hd, cx);
                            }
                            let initial_sort = shell.comment_sort;
                            let next_token = {
                                let entry = shell.ensure_video_cache_slot(&vid);
                                if entry.total_count_text.is_none() {
                                    entry.total_count_text = details.comment_count_text.clone();
                                }
                                if entry.sort_top_continuation.is_none() {
                                    entry.sort_top_continuation =
                                        details.top_comments_continuation.clone();
                                }
                                if entry.sort_newest_continuation.is_none() {
                                    entry.sort_newest_continuation =
                                        details.newest_comments_continuation.clone();
                                }
                                if entry.create_comment_params.is_none() {
                                    entry.create_comment_params =
                                        details.create_comment_params.clone();
                                }
                                entry.details = Some(details);
                                entry.initial_continuation_for(initial_sort)
                            };
                            let still_active = shell
                                .current_item
                                .as_ref()
                                .and_then(|i| i.source.youtube_id())
                                == Some(vid.as_str());
                            if still_active {
                                if let Some(token) = next_token {
                                    shell.fetch_comments_for_video(
                                        vid,
                                        initial_sort,
                                        token,
                                        false,
                                        cx,
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            shell.video_info_error = Some((vid, err.to_string()));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Force-refresh active `VideoDetails` + comments (used by Retry button).
    pub fn retry_video_info(&mut self, cx: &mut Context<Self>) {
        if let Some(vid) = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string)
        {
            self.video_details_cache.remove(&vid);
            self.video_details_order.retain(|id| id != &vid);
            self.video_info_loading_for = None;
            self.video_info_error = None;
            self.comments_error = None;
            self.ensure_video_info_loaded(cx);
        }
    }

    fn fetch_comments_for_video(
        &mut self,
        video_id: String,
        sort: CommentSort,
        continuation: String,
        append: bool,
        cx: &mut Context<Self>,
    ) {
        if append {
            if self.comments_loading_more {
                return;
            }
            self.comments_loading_more = true;
        } else {
            self.comments_loading = true;
            self.comments_loading_more = false;
        }
        self.comments_error = None;
        self.comments_seq = self.comments_seq.wrapping_add(1);
        let seq = self.comments_seq;
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_comments_paged(&continuation).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.comments_seq != seq {
                        return;
                    }
                    shell.comments_loading = false;
                    shell.comments_loading_more = false;
                    match result {
                        Ok(page) => {
                            let avatar_urls: Vec<String> = page
                                .items
                                .iter()
                                .filter_map(|c| {
                                    Self::normalize_https_url(c.author_avatar_url.as_deref())
                                })
                                .take(24)
                                .collect();
                            shell.apply_comments_page(&video_id, sort, page, append);
                            for av in avatar_urls {
                                shell.services.thumbnails.request_avatar_load(&av);
                            }
                        }
                        Err(err) => {
                            shell.comments_error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn apply_comments_page(
        &mut self,
        video_id: &str,
        sort: CommentSort,
        page: PagedComments,
        append: bool,
    ) {
        let entry = self.ensure_video_cache_slot(video_id);
        if page.total_count_text.is_some() {
            entry.total_count_text = page.total_count_text;
        }
        if page.sort_top_continuation.is_some() {
            entry.sort_top_continuation = page.sort_top_continuation;
        }
        if page.sort_newest_continuation.is_some() {
            entry.sort_newest_continuation = page.sort_newest_continuation;
        }
        if page.create_comment_params.is_some() {
            entry.create_comment_params = page.create_comment_params;
        }
        let (target_vec, target_cont) = match sort {
            CommentSort::Top => (&mut entry.comments_top, &mut entry.comments_top_continuation),
            CommentSort::Newest => (
                &mut entry.comments_newest,
                &mut entry.comments_newest_continuation,
            ),
        };
        if append {
            let mut seen: HashSet<String> = target_vec.iter().map(|c| c.id.clone()).collect();
            for item in page.items {
                if seen.insert(item.id.clone()) {
                    target_vec.push(item);
                }
            }
        } else {
            *target_vec = page.items;
        }
        *target_cont = page.continuation;
    }

    /// Switch between `Top` and `Newest` YouTube comment sort orders (#199).
    pub fn set_comment_sort(&mut self, sort: CommentSort, cx: &mut Context<Self>) {
        if self.comment_sort == sort {
            return;
        }
        self.comment_sort = sort;
        self.comments_error = None;
        let Some(vid) = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string)
        else {
            cx.notify();
            return;
        };
        let needs_fetch = self.video_details_cache.get(&vid).and_then(|entry| {
            if entry.comments_for(sort).is_empty() {
                entry.initial_continuation_for(sort)
            } else {
                None
            }
        });
        if let Some(token) = needs_fetch {
            self.fetch_comments_for_video(vid, sort, token, false, cx);
        } else {
            cx.notify();
        }
    }

    /// Fetch the next page of comments for the active video & active sort order (#199).
    pub fn load_more_comments(&mut self, cx: &mut Context<Self>) {
        if self.comments_loading || self.comments_loading_more {
            return;
        }
        let Some(vid) = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string)
        else {
            return;
        };
        let sort = self.comment_sort;
        let token = self
            .video_details_cache
            .get(&vid)
            .and_then(|e| e.next_continuation_for(sort))
            .map(ToString::to_string);
        if let Some(tok) = token {
            self.fetch_comments_for_video(vid, sort, tok, true, cx);
        }
    }

    /// Expand/collapse replies on a comment, lazily fetching via `fetch_comment_replies` on first open (#199).
    pub fn toggle_comment_replies(&mut self, comment_id: String, cx: &mut Context<Self>) {
        if self.expanded_reply_ids.remove(&comment_id) {
            cx.notify();
            return;
        }
        self.expanded_reply_ids.insert(comment_id.clone());
        let Some(vid) = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string)
        else {
            cx.notify();
            return;
        };
        let sort = self.comment_sort;
        let fetch_tok = self.video_details_cache.get(&vid).and_then(|entry| {
            entry
                .comments_for(sort)
                .iter()
                .find(|c| c.id == comment_id)
                .and_then(|c| {
                    if c.replies.is_empty() {
                        c.replies_continuation.clone()
                    } else {
                        None
                    }
                })
        });
        if let Some(token) = fetch_tok {
            self.spawn_fetch_replies(vid, sort, comment_id, token, cx);
        } else {
            cx.notify();
        }
    }

    /// Fetch additional replies when a reply thread has a remaining `replies_continuation`.
    pub fn load_more_comment_replies(&mut self, comment_id: String, cx: &mut Context<Self>) {
        let Some(vid) = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string)
        else {
            return;
        };
        let sort = self.comment_sort;
        let fetch_tok = self.video_details_cache.get(&vid).and_then(|entry| {
            entry
                .comments_for(sort)
                .iter()
                .find(|c| c.id == comment_id)
                .and_then(|c| c.replies_continuation.clone())
        });
        if let Some(token) = fetch_tok {
            self.spawn_fetch_replies(vid, sort, comment_id, token, cx);
        }
    }

    fn spawn_fetch_replies(
        &mut self,
        video_id: String,
        sort: CommentSort,
        comment_id: String,
        continuation: String,
        cx: &mut Context<Self>,
    ) {
        if !self.loading_reply_ids.insert(comment_id.clone()) {
            return;
        }
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_comment_replies(&continuation).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.loading_reply_ids.remove(&comment_id);
                    if let Ok(page) = result {
                        let avatar_urls: Vec<String> = page
                            .items
                            .iter()
                            .filter_map(|c| {
                                Self::normalize_https_url(c.author_avatar_url.as_deref())
                            })
                            .take(16)
                            .collect();
                        if let Some(entry) = shell.video_details_cache.get_mut(&video_id) {
                            let list = match sort {
                                CommentSort::Top => &mut entry.comments_top,
                                CommentSort::Newest => &mut entry.comments_newest,
                            };
                            if let Some(parent) = list.iter_mut().find(|c| c.id == comment_id) {
                                let mut seen: HashSet<String> =
                                    parent.replies.iter().map(|r| r.id.clone()).collect();
                                for r in page.items {
                                    if seen.insert(r.id.clone()) {
                                        parent.replies.push(r);
                                    }
                                }
                                parent.replies_continuation = page.continuation;
                            }
                        }
                        for av in avatar_urls {
                            shell.services.thumbnails.request_avatar_load(&av);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Focus inline comment composer with native Vietnamese Telex/VNI IME & suppress global hotkeys.
    pub fn focus_comment_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.comment_input_active = true;
        self.eq_preset_input_open = false;
        self.new_playlist_input_open = false;
        self.input_marked_range = None;
        self.input_select_all = false;
        window.focus(&self.comment_input_focus);
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    pub fn blur_comment_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comment_input_active {
            self.comment_input_active = false;
            self.input_marked_range = None;
            self.input_select_all = false;
            window.focus(&self.focus_handle);
            cx.notify();
        }
    }

    /// Post an authenticated comment via `yt.post_comment(...)` (strictly blocked when signed out/Incognito).
    pub fn submit_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comment_posting || self.active_account.is_none() || self.incognito_mode {
            return;
        }
        let text = self.comment_input_text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(vid) = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string)
        else {
            return;
        };
        let Some(params) = self
            .video_details_cache
            .get(&vid)
            .and_then(|e| e.effective_create_comment_params())
            .map(ToString::to_string)
        else {
            return;
        };

        self.comment_posting = true;
        self.input_marked_range = None;
        self.input_select_all = false;
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.post_comment(&params, &text).await;
            let _ = tx.send(res);
        });

        let focus_main = self.focus_handle.clone();
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.comment_posting = false;
                    match result {
                        Ok(comment) => {
                            if let Some(av) =
                                Self::normalize_https_url(comment.author_avatar_url.as_deref())
                            {
                                shell.services.thumbnails.request_avatar_load(&av);
                            }
                            if let Some(entry) = shell.video_details_cache.get_mut(&vid) {
                                let top_pos = entry
                                    .comments_top
                                    .iter()
                                    .take_while(|c| c.is_pinned)
                                    .count();
                                entry.comments_top.insert(top_pos, comment.clone());
                                entry.comments_newest.insert(0, comment);
                            }
                            shell.comment_input_text.clear();
                            shell.comment_input_active = false;
                            shell.set_notice(shell.strings().comment_posted, cx);
                        }
                        Err(err) => {
                            shell.set_notice(err.to_string(), cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        window.focus(&focus_main);
    }

    /// Save the active video's highest-resolution thumbnail via macOS Save panel (`cx.prompt_for_new_path`)
    /// with graceful fallback to `~/Downloads/{safe_title}-thumbnail.jpg` (#199).
    pub fn save_hd_thumbnail(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.current_item.clone() else {
            return;
        };
        let Some(vid) = item.source.youtube_id().map(ToString::to_string) else {
            return;
        };
        let fallback_url = Self::effective_thumbnail_url(&item);
        let safe_stem = sanitize_filename_stem(&item.title, &vid);
        let suggested = format!("{safe_stem}-thumbnail.jpg");
        let default_dir = default_downloads_dir();
        let prompt_rx = cx.prompt_for_new_path(&default_dir, Some(&suggested));
        let fallback_dest = default_dir.join(&suggested);
        let yt = self.services.yt.clone();

        cx.spawn(async move |this, cx| {
            let chosen = match prompt_rx.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) => return,
                _ => fallback_dest,
            };

            let (tx, rx) = tokio::sync::oneshot::channel();
            let spawn_ok = this
                .update(cx, |shell, _| {
                    let yt_clone = yt.clone();
                    let vid_clone = vid.clone();
                    let fb_clone = fallback_url.clone();
                    let dest_clone = chosen.clone();
                    shell.services.runtime.spawn(async move {
                        let res = yt_clone
                            .download_thumbnail_hd(&vid_clone, fb_clone.as_deref(), &dest_clone)
                            .await;
                        let _ = tx.send(res);
                    });
                })
                .is_ok();
            if !spawn_ok {
                return;
            }

            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| match result {
                    Ok(_) => {
                        shell.set_notice(shell.strings().thumbnail_saved, cx);
                    }
                    Err(err) => {
                        shell.set_notice(err.to_string(), cx);
                    }
                });
            }
        })
        .detach();
    }

    pub fn save_to_watch_later(&mut self, item: &MediaItem, cx: &mut Context<Self>) {
        if self.active_account.is_some() && !self.incognito_mode {
            if let Some(vid) = item.source.youtube_id().map(ToString::to_string) {
                let yt = self.services.yt.clone();
                self.services.runtime.spawn(async move {
                    let _ = yt.add_to_youtube_playlist("WL", &vid).await;
                });
                if !self.watch_later_items.iter().any(|w| w.id == item.id) {
                    self.watch_later_items.insert(0, item.clone());
                }
                let msg = if self.settings.language == AppLanguage::Vi {
                    "Đã lưu vào Xem sau"
                } else {
                    "Saved to Watch Later"
                };
                self.set_notice(msg, cx);
                cx.notify();
                return;
            }
        }
        // Local-first fallback: create or append to local "Watch Later" SQLite playlist
        let pl_id = self
            .playlists
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case("Watch Later"))
            .map(|p| p.id.clone())
            .or_else(|| {
                self.services
                    .store
                    .create_playlist("Watch Later", None)
                    .ok()
                    .map(|p| p.id)
            });
        if let Some(pid) = pl_id {
            let _ = self.services.store.add_to_playlist(&pid, item);
            self.playlists = self.services.store.list_playlists().unwrap_or_default();
            let msg = if self.settings.language == AppLanguage::Vi {
                "Đã lưu vào Xem sau"
            } else {
                "Saved to Watch Later"
            };
            self.set_notice(msg, cx);
        }
        cx.notify();
    }

    pub fn delete_history_entry(&mut self, media_id: &str, cx: &mut Context<Self>) {
        let _ = self.services.store.delete_history_item(media_id);
        self.history.retain(|h| h.item.id != media_id);
        let msg = if self.settings.language == AppLanguage::Vi {
            "Đã xóa khỏi lịch sử"
        } else {
            "Removed from history"
        };
        self.set_notice(msg, cx);
        cx.notify();
    }

    pub fn clear_queue(&mut self, cx: &mut Context<Self>) {
        self.queue.clear();
        self.queue_index = None;
        self.unshuffled_queue = None;
        self.last_prefetched_video_id = None;
        cx.notify();
    }

    pub fn remove_from_queue(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx < self.queue.len() {
            let removed = self.queue.remove(idx);
            if let Some(ref mut orig) = self.unshuffled_queue {
                orig.retain(|q| q.id != removed.id);
            }
            if let Some(cur) = self.queue_index {
                if cur == idx {
                    self.queue_index = None;
                } else if cur > idx {
                    self.queue_index = Some(cur - 1);
                }
            }
            if self.current_item.is_some() {
                self.prefetch_next_track();
            }
            cx.notify();
        }
    }

    fn fresh_shuffle_seed() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e37_79b9_7f4a_7c15)
    }

    pub fn save_playback_order_prefs(&self) {
        let prefs = PlaybackOrderPrefs {
            repeat: self.repeat_mode,
            shuffle: self.shuffle_enabled,
        };
        let _ = self
            .services
            .store
            .set_pref_raw(PLAYBACK_ORDER_PREFS_KEY, &prefs);
    }

    /// Cycle `RepeatMode`: `Off -> All -> One -> Off`, persist to SQLite, and refresh prefetch (#434).
    pub fn cycle_repeat_mode(&mut self, cx: &mut Context<Self>) {
        self.repeat_mode = self.repeat_mode.next();
        self.video_hud_menu = None;
        self.save_playback_order_prefs();
        self.last_prefetched_video_id = None;
        if self.current_item.is_some() {
            self.prefetch_next_track();
        }
        self.note_pointer_activity(cx);
        cx.notify();
    }

    /// Non-destructive Shuffle toggle (`S`):
    /// - Turning ON snapshots canonical queue into `unshuffled_queue`, pins the currently playing track
    ///   at index `0`, and Fisher-Yates shuffles the remaining tracks behind it.
    /// - Turning OFF restores `unshuffled_queue` seamlessly and re-locates the active track without
    ///   interrupting playback (#434).
    pub fn toggle_shuffle(&mut self, cx: &mut Context<Self>) {
        if !self.shuffle_enabled {
            self.shuffle_enabled = true;
            if !self.queue.is_empty() {
                let cur_id = self.current_item.as_ref().map(|i| i.id.clone());
                let seed = Self::fresh_shuffle_seed();
                let original = shuffle_queue_preserving_current(
                    &mut self.queue,
                    &mut self.queue_index,
                    cur_id.as_deref(),
                    seed,
                );
                self.unshuffled_queue = Some(original);
            }
        } else {
            self.shuffle_enabled = false;
            if let Some(original) = self.unshuffled_queue.take() {
                let cur_id = self.current_item.as_ref().map(|i| i.id.clone());
                restore_unshuffled_queue(
                    &mut self.queue,
                    &mut self.queue_index,
                    original,
                    cur_id.as_deref(),
                );
            }
        }
        self.save_playback_order_prefs();
        self.last_prefetched_video_id = None;
        if self.current_item.is_some() {
            self.prefetch_next_track();
        }
        cx.notify();
    }

    /// Wrap to index `0` for `RepeatMode::All`, re-shuffling with a non-repeating head when Shuffle is ON.
    fn wrap_repeat_all_and_play(&mut self, cx: &mut Context<Self>) {
        if self.queue.is_empty() {
            return;
        }
        if self.shuffle_enabled && self.queue.len() > 1 {
            let finished_id = self.current_item.as_ref().map(|i| i.id.clone());
            let seed = Self::fresh_shuffle_seed();
            reshuffle_queue_for_repeat_wrap(&mut self.queue, finished_id.as_deref(), seed);
        }
        if let Some(item) = self.queue.first().cloned() {
            self.queue_index = Some(0);
            let mode = self.playback_mode;
            self.play_item(item, mode, self.route == ActiveRoute::Stage, cx);
        }
    }

    pub fn play_next(&mut self, cx: &mut Context<Self>) {
        // Manual Next ALWAYS advances even when RepeatMode::One is active (#434).
        if let Some(next_idx) = self
            .queue_index
            .filter(|&i| i + 1 < self.queue.len())
            .map(|i| i + 1)
        {
            if let Some(item) = self.queue.get(next_idx).cloned() {
                self.queue_index = Some(next_idx);
                let mode = self.playback_mode;
                self.play_item(item, mode, self.route == ActiveRoute::Stage, cx);
                return;
            }
        }
        // RepeatMode::All wraps cleanly to index 0 (OVERRIDING Autoplay; re-shuffles if Shuffle ON)
        if self.repeat_mode == RepeatMode::All && !self.queue.is_empty() {
            self.wrap_repeat_all_and_play(cx);
            return;
        }
        // RepeatMode::Off / One at end of queue -> Autoplay handoff if enabled, else stop cleanly
        let _ = self.try_autoplay_handoff(cx);
    }

    // -------------------------------------------------------------------------
    // Smart Autoplay Up Next (`Your Queue` + `Autoplay` Section, #248)
    // -------------------------------------------------------------------------

    fn record_autoplay_played(&mut self, item: &MediaItem) {
        self.autoplay_suggestions.retain(|s| {
            s.id != item.id
                && item
                    .source
                    .youtube_id()
                    .is_none_or(|vid| s.source.youtube_id() != Some(vid))
        });
        let key = item
            .source
            .youtube_id()
            .map(ToString::to_string)
            .unwrap_or_else(|| item.id.clone());
        if !key.is_empty() {
            self.autoplay_recent_ids.retain(|k| k != &key);
            while self.autoplay_recent_ids.len() >= MAX_AUTOPLAY_RECENT_IDS {
                self.autoplay_recent_ids.pop_front();
            }
            self.autoplay_recent_ids.push_back(key);
        }
    }

    fn cache_autoplay_page(&mut self, key: (String, bool), page: UpNextPage) {
        if !self.autoplay_cache.contains_key(&key) {
            while self.autoplay_cache.len() >= MAX_AUTOPLAY_CACHE {
                let Some(oldest) = self.autoplay_cache_order.pop_front() else {
                    break;
                };
                self.autoplay_cache.remove(&oldest);
            }
            self.autoplay_cache_order.push_back(key.clone());
        }
        self.autoplay_cache.insert(key, page);
    }

    pub fn toggle_autoplay(&mut self, cx: &mut Context<Self>) {
        self.autoplay_enabled = !self.autoplay_enabled;
        let _ = self
            .services
            .store
            .set_pref_raw(AUTOPLAY_ENABLED_PREF_KEY, &self.autoplay_enabled);
        if self.autoplay_enabled {
            self.ensure_autoplay_loaded(cx);
        }
        self.sync_shared_bridge();
        cx.notify();
    }

    /// Ensure Autoplay suggestions are populated for the active YouTube track when enabled.
    pub fn ensure_autoplay_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.autoplay_enabled {
            return;
        }
        let Some(item) = self.current_item.clone() else {
            return;
        };
        let Some(vid) = item.source.youtube_id().map(ToString::to_string) else {
            return;
        };
        let prefer_music = item.is_music || self.playback_mode == PlaybackMode::AudioStudio;
        if self.autoplay_seed_video_id.as_deref() == Some(vid.as_str())
            && self.autoplay_prefer_music == prefer_music
            && (!self.autoplay_suggestions.is_empty() || self.autoplay_loading)
        {
            return;
        }
        self.fetch_autoplay_for_seed(vid, prefer_music, false, cx);
    }

    /// Refresh Autoplay recommendations for the active track (`force == true` bypasses cache).
    pub fn refresh_autoplay_suggestions(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(item) = self.current_item.clone() else {
            return;
        };
        let Some(vid) = item.source.youtube_id().map(ToString::to_string) else {
            return;
        };
        let prefer_music = item.is_music || self.playback_mode == PlaybackMode::AudioStudio;
        self.fetch_autoplay_for_seed(vid, prefer_music, force, cx);
    }

    fn fetch_autoplay_for_seed(
        &mut self,
        video_id: String,
        prefer_music: bool,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        self.autoplay_seed_video_id = Some(video_id.clone());
        self.autoplay_prefer_music = prefer_music;

        if !force {
            if let Some(cached) = self
                .autoplay_cache
                .get(&(video_id.clone(), prefer_music))
                .cloned()
            {
                let filtered = dedup_autoplay_items(
                    cached.items,
                    self.current_item.as_ref(),
                    &self.queue,
                    &self.autoplay_recent_ids,
                    &[],
                );
                let warm_urls: Vec<String> = filtered
                    .iter()
                    .filter_map(Self::effective_thumbnail_url)
                    .take(10)
                    .collect();
                self.autoplay_suggestions = filtered.into();
                self.autoplay_continuation = cached.continuation;
                self.autoplay_loading = false;
                self.autoplay_loading_more = false;
                for url in warm_urls {
                    self.ensure_thumbnail(&url, cx);
                }
                self.prefetch_next_track();
                self.sync_shared_bridge();
                cx.notify();
                return;
            }
        }

        self.autoplay_generation = self.autoplay_generation.wrapping_add(1);
        let gen_id = self.autoplay_generation;
        self.autoplay_loading = true;
        self.autoplay_loading_more = false;
        self.sync_shared_bridge();
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let vid_req = video_id.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt
                .fetch_up_next_recommendations(&vid_req, prefer_music, None, 20)
                .await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.autoplay_generation != gen_id {
                        return;
                    }
                    shell.autoplay_loading = false;
                    if let Ok(page) = result {
                        shell.cache_autoplay_page((video_id, prefer_music), page.clone());
                        let filtered = dedup_autoplay_items(
                            page.items,
                            shell.current_item.as_ref(),
                            &shell.queue,
                            &shell.autoplay_recent_ids,
                            &[],
                        );
                        let warm_urls: Vec<String> = filtered
                            .iter()
                            .filter_map(Self::effective_thumbnail_url)
                            .take(10)
                            .collect();
                        shell.autoplay_suggestions = filtered.into();
                        shell.autoplay_continuation = page.continuation;
                        for url in warm_urls {
                            shell.ensure_thumbnail(&url, cx);
                        }
                        shell.prefetch_next_track();
                    }
                    shell.sync_shared_bridge();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Infinite-scroll / `Load more` pagination for Autoplay recommendations (#248).
    pub fn load_more_autoplay_suggestions(&mut self, cx: &mut Context<Self>) {
        if !self.autoplay_enabled || self.autoplay_loading || self.autoplay_loading_more {
            return;
        }
        let Some(seed_vid) = self
            .autoplay_seed_video_id
            .clone()
            .or_else(|| {
                self.current_item
                    .as_ref()
                    .and_then(|i| i.source.youtube_id())
                    .map(ToString::to_string)
            })
        else {
            return;
        };
        let prefer_music = self.autoplay_prefer_music;
        // Use explicit continuation token if available; otherwise seed next batch from last suggestion
        let continuation = self.autoplay_continuation.clone().or_else(|| {
            self.autoplay_suggestions
                .last()
                .and_then(|i| i.source.youtube_id())
                .map(|last_vid| format!("seed:{last_vid}"))
        });
        let Some(cont_tok) = continuation else {
            return;
        };

        self.autoplay_loading_more = true;
        let gen_id = self.autoplay_generation;
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt
                .fetch_up_next_recommendations(&seed_vid, prefer_music, Some(&cont_tok), 20)
                .await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.autoplay_generation != gen_id {
                        return;
                    }
                    shell.autoplay_loading_more = false;
                    if let Ok(page) = result {
                        let new_items = dedup_autoplay_items(
                            page.items,
                            shell.current_item.as_ref(),
                            &shell.queue,
                            &shell.autoplay_recent_ids,
                            &shell.autoplay_suggestions,
                        );
                        let warm_urls: Vec<String> = new_items
                            .iter()
                            .filter_map(Self::effective_thumbnail_url)
                            .take(10)
                            .collect();
                        shell.autoplay_suggestions.extend(new_items);
                        shell.autoplay_continuation = page.continuation;
                        for url in warm_urls {
                            shell.ensure_thumbnail(&url, cx);
                        }
                        shell.prefetch_next_track();
                    }
                    shell.sync_shared_bridge();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Background-prefetch the next upcoming YouTube stream (queue next, or Autoplay #1 at end of queue)
    /// so hitting `Next` or transitioning naturally hits the `0.14 ms` warm stream cache (#343).
    pub fn prefetch_next_track(&mut self) {
        if self.repeat_mode == RepeatMode::One {
            return;
        }
        let cur_vid = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id());
        let at_end_of_queue = self
            .queue_index
            .is_some_and(|i| i + 1 >= self.queue.len());
        let next_vid = if at_end_of_queue
            && self.repeat_mode == RepeatMode::All
            && !self.shuffle_enabled
        {
            self.queue
                .first()
                .and_then(|i| i.source.youtube_id())
                .filter(|&vid| Some(vid) != cur_vid)
                .map(ToString::to_string)
        } else {
            resolve_next_prefetch_video_id(
                &self.queue,
                self.queue_index,
                self.autoplay_enabled && self.repeat_mode != RepeatMode::All,
                &self.autoplay_suggestions,
                cur_vid,
            )
        };
        let Some(next_vid) = next_vid else {
            return;
        };
        if self.last_prefetched_video_id.as_deref() == Some(next_vid.as_str()) {
            return;
        }
        self.last_prefetched_video_id = Some(next_vid.clone());
        let yt = self.services.yt.clone();
        self.services.runtime.spawn(async move {
            yt.prefetch_stream(&next_vid, None).await;
        });
    }

    /// Promote a suggested Autoplay track into `Your Queue` via trailing `+` button (#248).
    pub fn promote_autoplay_to_queue(&mut self, idx: usize, cx: &mut Context<Self>) {
        if promote_suggestion_to_queue(&mut self.autoplay_suggestions, &mut self.queue, idx) {
            if let Some(promoted) = self.queue.last().cloned() {
                if let Some(ref mut orig) = self.unshuffled_queue {
                    if !orig.iter().any(|q| q.id == promoted.id) {
                        orig.push(promoted);
                    }
                }
            }
            self.set_notice(self.strings().added_to_queue, cx);
            if self.autoplay_suggestions.len() < 6 {
                self.load_more_autoplay_suggestions(cx);
            }
            if self.current_item.is_some() {
                self.prefetch_next_track();
            }
            cx.notify();
        }
    }

    /// Play a clicked Autoplay suggestion immediately, preserving the active playback mode (#248, #449).
    pub fn play_autoplay_suggestion(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx >= self.autoplay_suggestions.len() {
            return;
        }
        let item = self.autoplay_suggestions.remove(idx);
        let default_mode = if item.is_music || self.autoplay_prefer_music {
            PlaybackMode::AudioStudio
        } else {
            PlaybackMode::CinemaVideo
        };
        let mode = self.mode_for_track_switch(default_mode);
        let open_stage = self.route == ActiveRoute::Stage || mode == PlaybackMode::CinemaVideo;
        self.play_item(item, mode, open_stage, cx);
    }

    /// Seamless end-of-queue Autoplay handoff: pop first suggestion -> push into queue -> play (#248, #449).
    fn try_autoplay_handoff(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((next_item, next_idx)) = pop_next_autoplay_handoff(
            self.autoplay_enabled,
            &mut self.autoplay_suggestions,
            &mut self.queue,
        ) else {
            return false;
        };
        self.queue_index = Some(next_idx);
        let default_mode = if next_item.is_music {
            PlaybackMode::AudioStudio
        } else {
            PlaybackMode::CinemaVideo
        };
        let mode = self.mode_for_track_switch(default_mode);
        self.play_item(next_item, mode, self.route == ActiveRoute::Stage, cx);
        if self.autoplay_suggestions.len() < 6 {
            self.load_more_autoplay_suggestions(cx);
        }
        true
    }

    pub fn play_prev(&mut self, cx: &mut Context<Self>) {
        if self.snapshot.position_sec > 3.0 {
            self.seek_to(0.0, cx);
            return;
        }
        if self.queue.is_empty() {
            return;
        }
        let prev_idx = match self.queue_index {
            Some(i) if i > 0 => i - 1,
            _ => self.queue.len() - 1,
        };
        if let Some(item) = self.queue.get(prev_idx).cloned() {
            self.queue_index = Some(prev_idx);
            let mode = self.playback_mode;
            self.play_item(item, mode, self.route == ActiveRoute::Stage, cx);
        }
    }

    pub fn toggle_play_pause(&mut self, cx: &mut Context<Self>) {
        if self.current_item.is_none() {
            if let FeedState::Loaded(ref items) = *self.active_watch_feed() {
                if let Some(first) = items.first().cloned() {
                    self.play_item(first, PlaybackMode::CinemaVideo, true, cx);
                    return;
                }
            }
        }
        let playing = self.services.media.toggle_play();
        if playing {
            self.paused_since = None;
        } else {
            self.paused_since = Some(Instant::now());
        }
        self.snapshot = self.services.media.snapshot();
        self.last_pointer_activity = Instant::now();
        if self.route == ActiveRoute::Stage && self.playback_mode == PlaybackMode::CinemaVideo {
            self.video_hud_dismissed = false;
            self.last_video_pointer_activity = Instant::now();
            self.video_hud_ripple = Some((
                if playing {
                    VideoHudRippleKind::Play
                } else {
                    VideoHudRippleKind::Pause
                },
                Instant::now(),
            ));
        }
        self.video_hud_opacity
            .set_target(self.target_video_hud_opacity());
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    pub fn morph_playback_mode(&mut self, cx: &mut Context<Self>) {
        let next = self.playback_mode.toggle();
        self.set_playback_mode(next, cx);
        macos_window::trigger_haptic_alignment();
    }

    pub fn set_playback_mode(&mut self, mode: PlaybackMode, cx: &mut Context<Self>) {
        if mode == self.playback_mode {
            return;
        }
        if mode == PlaybackMode::CinemaVideo && !self.snapshot.has_video {
            let msg = if self.settings.language == AppLanguage::Vi {
                "Bài này chỉ có âm thanh"
            } else {
                "Audio only track"
            };
            self.set_notice(msg, cx);
            return;
        }
        if mode != PlaybackMode::CinemaVideo && self.video_fullscreen {
            self.video_fullscreen = false;
            self.video_fullscreen_saw_os_fs = false;
            self.pending_exit_os_fullscreen = true;
        }
        self.playback_mode = mode;
        if self.autoplay_enabled {
            self.ensure_autoplay_loaded(cx);
        }
        self.stage_mode_spring.set_target(match mode {
            PlaybackMode::CinemaVideo => 0.0,
            PlaybackMode::AudioStudio => 1.0,
        });
        self.stage_morph_spring.snap(0.97);
        self.stage_morph_spring.set_target(1.0);
        self.services.media.set_mode(mode);
        if mode == PlaybackMode::CinemaVideo
            && self.route == ActiveRoute::Stage
            && self.preferred_atmosphere == Atmosphere::EditorialLight
        {
            self.stage_cinema_auto = true;
        }
        self.sync_atmosphere_target(cx);
        self.push_island_activity(IslandLiveActivity::ControlHud {
            icon: match mode {
                PlaybackMode::CinemaVideo => IslandHudIcon::ModeVideo,
                PlaybackMode::AudioStudio => IslandHudIcon::ModeAudio,
            },
            label: match mode {
                PlaybackMode::CinemaVideo => self.strings().video.to_string(),
                PlaybackMode::AudioStudio => self.strings().audio.to_string(),
            },
            value_01: None,
            value_text: "M".to_string(),
            muted: false,
        });
        self.sync_shared_bridge();
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    pub fn cycle_visualizer(&mut self, cx: &mut Context<Self>) {
        self.set_visualizer_mode(self.visualizer_mode.next(), cx);
    }

    pub fn set_visualizer_mode(&mut self, mode: VisualizerMode, cx: &mut Context<Self>) {
        if mode != self.visualizer_mode {
            if let Some(old_prev) = self.prev_shader_frame_slot.take() {
                self.pending_drop_images.push(old_prev);
            }
            // Move ownership of outgoing shader texture into `prev_shader_frame_slot` so
            // `update_stage_surfaces` never double-drops it while it is crossfading out (#158, #162).
            if let Some(cur) = self.shader_frame_slot.take() {
                self.prev_shader_frame_slot = Some(cur);
            }
            self.viz_fade_start = Some(Instant::now());
        }
        self.visualizer_mode = mode;
        self.stage_viz_spring.set_target(Self::viz_slot(mode));
        self.sync_media_resource_gates();
        self.save_preferences();
        self.sync_shared_bridge();
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    pub fn seek_to(&mut self, sec: f64, cx: &mut Context<Self>) {
        let dur = self.effective_duration_sec();
        let clamped = if dur > 0.0 {
            sec.clamp(0.0, dur)
        } else {
            sec.max(0.0)
        };
        // Clear stale video frame immediately so seek never freezes on the old scene
        if self.playback_mode == PlaybackMode::CinemaVideo {
            self.clear_video_slot_pending = true;
            self.video_frame_gen = 0;
        }
        self.services.media.seek(clamped);
        self.snapshot = self.services.media.snapshot();
        cx.notify();
    }

    pub fn seek_relative(&mut self, delta_sec: f64, cx: &mut Context<Self>) {
        let target = (self.snapshot.position_sec + delta_sec).max(0.0);
        self.seek_to(target, cx);
        if self.route == ActiveRoute::Stage && self.playback_mode == PlaybackMode::CinemaVideo {
            let kind = if delta_sec < 0.0 {
                VideoHudRippleKind::SeekBack10
            } else {
                VideoHudRippleKind::SeekForward10
            };
            self.trigger_video_ripple(kind, cx);
        }
    }

    // -------------------------------------------------------------------------
    // Apple TV+ / IINA On-Video Hover Glass HUD Controls (#176)
    // -------------------------------------------------------------------------

    pub fn format_speed_label(speed: f32) -> String {
        let rounded = (speed * 100.0).round() as i32;
        match rounded {
            50 => "0.5×".to_string(),
            75 => "0.75×".to_string(),
            100 => "1×".to_string(),
            125 => "1.25×".to_string(),
            150 => "1.5×".to_string(),
            200 => "2×".to_string(),
            _ => format!("{speed:.2}×"),
        }
    }

    pub fn active_quality_badge(&self) -> String {
        if let Some(q) = self.video_quality_override {
            return q.label().to_string();
        }
        if let Some(h) = self
            .current_item
            .as_ref()
            .and_then(|i| i.video_stream.as_ref())
            .and_then(|v| v.height)
        {
            if h >= 2160 {
                return "4K".to_string();
            } else if h >= 1440 {
                return "1440p".to_string();
            } else if h >= 1080 {
                return "1080p".to_string();
            } else if h >= 720 {
                return "720p".to_string();
            } else if h > 0 {
                return format!("{h}p");
            }
        }
        self.strings().quality_auto.to_string()
    }

    pub fn trigger_video_ripple(&mut self, kind: VideoHudRippleKind, cx: &mut Context<Self>) {
        if self.route == ActiveRoute::Stage && self.playback_mode == PlaybackMode::CinemaVideo {
            self.video_hud_ripple = Some((kind, Instant::now()));
            self.ensure_tick_loop(cx);
            cx.notify();
        }
    }

    /// Immediately hide the On-Video Hover Glass HUD and close any open Speed / Quality popovers
    /// whenever the user clicks outside the video player stage (#217).
    pub fn dismiss_video_hud(&mut self, cx: &mut Context<Self>) {
        let changed = self.video_hud_menu.is_some()
            || !self.video_hud_dismissed
            || self.video_hud_hovered
            || self.video_hud_opacity.target > 0.005
            || self.video_hud_opacity.value > 0.005;
        if !changed {
            return;
        }
        self.video_hud_menu = None;
        self.video_hud_hovered = false;
        self.video_hud_dismissed = true;
        self.video_hud_opacity.set_target(0.0);
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    /// Record pointer activity strictly inside the Cinema Video stage (waking the HUD cleanly).
    pub fn note_video_pointer_activity(&mut self, cx: &mut Context<Self>) {
        self.video_hud_dismissed = false;
        self.last_video_pointer_activity = Instant::now();
        self.last_pointer_activity = Instant::now();
        self.cinema_hud_spring
            .set_target(self.target_cinema_hud_opacity());
        self.video_hud_opacity
            .set_target(self.target_video_hud_opacity());
        if self.cinema_hud_spring.is_animating() || self.video_hud_opacity.is_animating() {
            self.ensure_tick_loop(cx);
            cx.notify();
        }
    }

    /// Track pointer enter/leave on the Cinema Video stage so the HUD fades out cleanly on leave (#217).
    pub fn set_video_surface_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.video_surface_hovered == hovered {
            return;
        }
        self.video_surface_hovered = hovered;
        if hovered {
            self.video_hud_dismissed = false;
            self.last_video_pointer_activity = Instant::now();
        } else if self.video_hud_menu.is_none() {
            self.video_hud_hovered = false;
        }
        self.video_hud_opacity
            .set_target(self.target_video_hud_opacity());
        self.ensure_tick_loop(cx);
        cx.notify();
    }

    /// True when dedicated Video-Only Fullscreen mode is actively rendering edge-to-edge video (#217).
    pub fn is_video_fullscreen_active(&self) -> bool {
        self.video_fullscreen
            && self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::CinemaVideo
            && self.current_item.is_some()
    }

    /// Keep `video_fullscreen` synchronized with macOS native fullscreen state:
    /// once OS fullscreen is observed (`saw_os_fs = true`), exiting via macOS system gesture/menu bar
    /// automatically resets `video_fullscreen = false` so app chrome is never stuck hidden (#217).
    pub fn sync_video_fullscreen_with_os(&mut self, os_is_fullscreen: bool) -> bool {
        sync_video_fullscreen_flags(
            &mut self.video_fullscreen,
            &mut self.video_fullscreen_saw_os_fs,
            os_is_fullscreen,
        )
    }

    pub fn enter_video_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.video_fullscreen = true;
        self.video_fullscreen_saw_os_fs = window.is_fullscreen();
        self.pending_exit_os_fullscreen = false;
        self.video_hud_dismissed = false;
        self.last_video_pointer_activity = Instant::now();
        self.video_hud_opacity.set_target(1.0);
        if !window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.trigger_video_ripple(VideoHudRippleKind::Fullscreen, cx);
    }

    pub fn exit_video_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.video_fullscreen = false;
        self.video_fullscreen_saw_os_fs = false;
        self.pending_exit_os_fullscreen = false;
        self.video_hud_menu = None;
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.trigger_video_ripple(VideoHudRippleKind::Fullscreen, cx);
    }

    pub fn toggle_video_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.video_fullscreen {
            self.exit_video_fullscreen(window, cx);
        } else {
            self.enter_video_fullscreen(window, cx);
        }
    }

    /// Direct video canvas interaction (#176, #217):
    /// - Single click: close open Speed/Quality popover without pausing; otherwise toggle Play/Pause + ripple.
    /// - Double click: restore prior playback state if click-1 flipped it, then toggle Video-Only Fullscreen + ripple!
    pub fn handle_video_surface_click(
        &mut self,
        click_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_stage_video_loading() {
            return;
        }
        self.note_video_pointer_activity(cx);
        if self.video_hud_menu.is_some() {
            self.video_hud_menu = None;
            cx.notify();
            return;
        }
        if click_count >= 2 {
            // Undo the click-1 play/pause flip so double-clicking to Fullscreen keeps film state intact
            if let Some((ts, was_playing)) = self.last_video_click.take() {
                if ts.elapsed() < Duration::from_millis(420) && self.snapshot.is_playing != was_playing
                {
                    if was_playing {
                        self.services.media.play();
                        self.paused_since = None;
                    } else {
                        self.services.media.pause();
                        self.paused_since = Some(Instant::now());
                    }
                    self.snapshot = self.services.media.snapshot();
                }
            }
            self.toggle_video_fullscreen(window, cx);
        } else {
            let was_playing = self.snapshot.is_playing;
            self.last_video_click = Some((Instant::now(), was_playing));
            self.toggle_play_pause(cx);
        }
    }

    pub fn toggle_video_hud_menu(&mut self, menu: VideoHudMenu, cx: &mut Context<Self>) {
        self.video_hud_menu = if self.video_hud_menu == Some(menu) {
            None
        } else {
            Some(menu)
        };
        self.note_video_pointer_activity(cx);
        cx.notify();
    }

    pub fn set_playback_speed(&mut self, speed: f32, cx: &mut Context<Self>) {
        let clamped = speed.clamp(0.5, 2.0);
        self.playback_speed = clamped;
        self.services.media.set_playback_speed(clamped);
        self.snapshot = self.services.media.snapshot();
        self.video_hud_menu = None;
        self.set_notice(
            format!(
                "{} {}",
                self.strings().speed_label,
                Self::format_speed_label(clamped)
            ),
            cx,
        );
        self.note_pointer_activity(cx);
        cx.notify();
    }

    /// Re-resolve the active YouTube stream at the chosen `VideoQuality` (or `None` for Auto)
    /// and seamlessly resume at the exact current `position_sec` (#176).
    pub fn switch_video_quality(
        &mut self,
        quality: Option<VideoQuality>,
        cx: &mut Context<Self>,
    ) {
        self.video_hud_menu = None;
        self.video_quality_override = quality;
        if let Some(q) = quality {
            self.settings.preferred_video_quality = q;
            self.save_app_settings(cx);
        }
        let Some(vid) = self
            .current_item
            .as_ref()
            .and_then(|i| i.source.youtube_id())
            .map(ToString::to_string)
        else {
            cx.notify();
            return;
        };

        let my_gen = self.play_generation;
        let resume_pos = self.snapshot.position_sec;
        let was_playing = self.snapshot.is_playing;
        let label = quality
            .map(|q| q.label().to_string())
            .unwrap_or_else(|| self.strings().quality_auto.to_string());
        self.is_resolving_stream = true;
        self.quality_switching = true;
        self.video_hud_menu = None;
        self.video_hud_opacity.snap(0.0);
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = match quality {
                Some(q) => yt.resolve_stream_with_quality(&vid, q).await,
                None => yt.resolve_stream(&vid).await,
            };
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            let rx_res = rx.await;
            let _ = this.update(cx, |shell, cx| {
                if shell.play_generation != my_gen {
                    shell.quality_switching = false;
                    return;
                }
                shell.is_resolving_stream = false;
                shell.quality_switching = false;
                if let Ok(res) = rx_res {
                    match res {
                        Ok(resolved) => {
                            let mut updated = resolved.item.clone();
                            if updated.thumbnail_url.is_none() {
                                updated.thumbnail_url = shell
                                    .current_item
                                    .as_ref()
                                    .and_then(|i| i.thumbnail_url.clone());
                            }
                            if updated.channel_avatar_url.is_none() {
                                updated.channel_avatar_url = shell
                                    .current_item
                                    .as_ref()
                                    .and_then(|i| i.channel_avatar_url.clone());
                            }
                            let audio_url = resolved
                                .audio_stream
                                .as_ref()
                                .map(|s| s.url.clone())
                                .or_else(|| resolved.video_stream.as_ref().map(|s| s.url.clone()));
                            let video_url = resolved.video_stream.as_ref().map(|s| s.url.clone());
                            let dur = (updated.duration_sec > 0.0).then_some(updated.duration_sec);
                            if let Some(a_url) = audio_url {
                                let video_fps =
                                    resolved.video_stream.as_ref().and_then(|s| s.fps);
                                shell.clear_video_slot_pending = true;
                                shell.video_frame_gen = 0;
                                shell.active_video_stream = resolved.video_stream.clone();
                                shell.active_audio_stream = resolved.audio_stream.clone();
                                shell.current_item = Some(updated);
                                shell.services.media.set_video_fps_hint(video_fps);
                                shell.services.media.play_media_from(
                                    a_url,
                                    video_url,
                                    dur,
                                    resume_pos.max(0.0),
                                    shell.playback_mode,
                                );
                                shell.ensure_tick_loop(cx);
                                if !was_playing {
                                    shell.services.media.pause();
                                    shell.paused_since = Some(Instant::now());
                                }
                                shell.snapshot = shell.services.media.snapshot();
                                shell.playback_speed = shell.snapshot.playback_speed;
                                shell.set_notice_kind(
                                    NoticeKind::Success,
                                    format!("{} · {label}", shell.strings().quality_label),
                                    cx,
                                );
                                shell.sync_shared_bridge();
                            }
                        }
                        Err(err) => {
                            let raw = redact_urls_for_ui(&err.to_string());
                            tracing::warn!(err = %raw, "Video quality switch failed");
                            let msg = format_user_playback_error(&raw, shell.settings.language);
                            shell.set_notice_kind(NoticeKind::Error, msg, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_video_captions(&mut self, cx: &mut Context<Self>) {
        self.video_captions_enabled = !self.video_captions_enabled;
        self.video_hud_menu = None;
        self.note_pointer_activity(cx);
        cx.notify();
    }

    pub fn toggle_video_fill_mode(&mut self, cx: &mut Context<Self>) {
        self.video_fill_mode = !self.video_fill_mode;
        self.video_hud_menu = None;
        self.note_pointer_activity(cx);
        cx.notify();
    }

    pub fn toggle_loop_track(&mut self, cx: &mut Context<Self>) {
        self.cycle_repeat_mode(cx);
    }

    pub fn set_volume(&mut self, vol: f32, cx: &mut Context<Self>) {
        let clamped = vol.clamp(0.0, 1.0);
        if clamped > 0.01 {
            self.pre_mute_volume = clamped;
        }
        self.services.media.set_volume(clamped);
        self.snapshot = self.services.media.snapshot();
        self.save_preferences();
        let pct = (clamped * 100.0).round() as u32;
        let muted = clamped <= 0.01;
        self.push_island_activity(IslandLiveActivity::ControlHud {
            icon: if muted {
                IslandHudIcon::Muted
            } else {
                IslandHudIcon::Volume
            },
            label: if muted {
                "Muted".to_string()
            } else {
                "Volume".to_string()
            },
            value_01: Some(clamped),
            value_text: format!("{pct}%"),
            muted,
        });
        cx.notify();
    }

    pub fn toggle_mute_volume(&mut self, cx: &mut Context<Self>) {
        if self.snapshot.volume > 0.01 {
            self.pre_mute_volume = self.snapshot.volume;
            self.set_volume(0.0, cx);
        } else {
            let restore = self.pre_mute_volume.clamp(0.2, 1.0);
            self.set_volume(restore, cx);
        }
    }

    pub fn toggle_mic(&mut self, cx: &mut Context<Self>) {
        let active = self.services.media.toggle_mic();
        self.snapshot = self.services.media.snapshot();
        if active {
            self.paused_since = None;
            let msg = if self.settings.language == AppLanguage::Vi {
                "Đang bật thu âm từ Micro"
            } else {
                "Mic input active"
            };
            self.set_notice(msg, cx);
        }
        cx.notify();
    }

    pub fn undo_sponsor_skip(&mut self, cx: &mut Context<Self>) {
        if let Some(toast) = self.sponsor_toast.take() {
            self.seek_to(toast.skipped_from_sec, cx);
        }
    }

    pub fn effective_duration_sec(&self) -> f64 {
        if self.snapshot.duration_sec > 0.0 {
            self.snapshot.duration_sec
        } else {
            self.current_item
                .as_ref()
                .map(|i| i.duration_sec)
                .unwrap_or(0.0)
        }
    }

    /// Chapters of the current item behind a refcount, for the paint closures that outlive a borrow.
    pub fn current_chapters(&self) -> Arc<[Chapter]> {
        let current = self
            .current_item
            .as_ref()
            .map_or(&[][..], |item| item.chapters.as_slice());
        let mut shared = self.shared_chapters.borrow_mut();
        if shared[..] != *current {
            *shared = current.into();
        }
        Arc::clone(&shared)
    }

    /// Zero-allocation per-frame waveform peak handle (`Arc<[f32]>` clone = 1 atomic inc, #398).
    pub fn effective_peaks(&self) -> Arc<[f32]> {
        Arc::clone(&self.cached_peaks)
    }

    pub fn active_lyric_index(&self) -> Option<usize> {
        if self.lyrics.is_empty() {
            return None;
        }
        let pos = (self.snapshot.position_sec + self.lyrics_offset_sec).max(0.0);
        let mut active = None;
        for (idx, line) in self.lyrics.iter().enumerate() {
            if line.time_sec <= pos + 0.12 {
                active = Some(idx);
            } else {
                break;
            }
        }
        active
    }

    pub fn adjust_lyrics_offset(&mut self, delta_sec: f64, cx: &mut Context<Self>) {
        self.lyrics_offset_sec = ((self.lyrics_offset_sec + delta_sec) * 10.0).round() / 10.0;
        self.lyrics_offset_sec = self.lyrics_offset_sec.clamp(-15.0, 15.0);
        cx.notify();
    }

    pub fn reset_lyrics_offset(&mut self, cx: &mut Context<Self>) {
        self.lyrics_offset_sec = 0.0;
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // Pro 10-Band EQ, DSP & Procedural Ambient Controls
    // -------------------------------------------------------------------------

    pub fn apply_dsp(&mut self, dsp: DspSettings, cx: &mut Context<Self>) {
        self.services.media.set_dsp(dsp);
        self.snapshot = self.services.media.snapshot();
        self.save_preferences();
        cx.notify();
    }

    pub fn set_eq_band(&mut self, band_idx: usize, gain_db: f32, cx: &mut Context<Self>) {
        let mut dsp = self.snapshot.dsp.clone();
        dsp.set_band_gain(band_idx, gain_db);
        dsp.custom_preset_name = None;
        if band_idx < 10 {
            // Instant 1:1 tracking on manual drag (zero lag)
            self.eq_display_gains[band_idx].snap(dsp.gains_db[band_idx]);
        }
        self.apply_dsp(dsp, cx);
    }

    pub fn set_eq_preamp(&mut self, preamp_db: f32, cx: &mut Context<Self>) {
        let mut dsp = self.snapshot.dsp.clone();
        dsp.set_preamp_db(preamp_db);
        self.preamp_display_spring.snap(dsp.preamp_db);
        self.apply_dsp(dsp, cx);
    }

    pub fn toggle_eq_bypass(&mut self, cx: &mut Context<Self>) {
        let mut dsp = self.snapshot.dsp.clone();
        dsp.bypass = !dsp.bypass;
        self.apply_dsp(dsp, cx);
    }

    pub fn apply_eq_preset(&mut self, preset: EqPreset, cx: &mut Context<Self>) {
        let mut dsp = self.snapshot.dsp.clone();
        dsp.apply_preset(preset);
        dsp.custom_preset_name = None;
        for (i, spring) in self.eq_display_gains.iter_mut().enumerate() {
            spring.set_target(dsp.gains_db[i]);
        }
        self.preamp_display_spring.set_target(dsp.preamp_db);
        self.apply_dsp(dsp, cx);
        self.push_island_activity(IslandLiveActivity::ControlHud {
            icon: IslandHudIcon::EqPreset,
            label: format!("EQ · {}", preset.label()),
            value_01: None,
            value_text: "DSP".to_string(),
            muted: false,
        });
        self.ensure_tick_loop(cx);
    }

    pub fn apply_custom_eq_preset(&mut self, preset: &CustomEqPreset, cx: &mut Context<Self>) {
        let mut dsp = self.snapshot.dsp.clone();
        dsp.apply_custom_preset(preset);
        for (i, spring) in self.eq_display_gains.iter_mut().enumerate() {
            spring.set_target(dsp.gains_db[i]);
        }
        self.preamp_display_spring.set_target(dsp.preamp_db);
        self.apply_dsp(dsp, cx);
        self.push_island_activity(IslandLiveActivity::ControlHud {
            icon: IslandHudIcon::EqPreset,
            label: format!("EQ · {}", preset.name),
            value_01: None,
            value_text: "DSP".to_string(),
            muted: false,
        });
        self.ensure_tick_loop(cx);
    }

    pub fn reset_eq(&mut self, cx: &mut Context<Self>) {
        let mut dsp = self.snapshot.dsp.clone();
        dsp.apply_preset(EqPreset::Flat);
        dsp.preamp_db = 0.0;
        dsp.bypass = false;
        dsp.custom_preset_name = None;
        for spring in &mut self.eq_display_gains {
            spring.set_target(0.0);
        }
        self.preamp_display_spring.set_target(0.0);
        self.apply_dsp(dsp, cx);
        self.ensure_tick_loop(cx);
    }

    pub fn save_current_custom_eq_preset(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.eq_preset_name_input.trim().to_string();
        if name.is_empty() {
            return;
        }
        let dsp = &self.snapshot.dsp;
        if let Ok(saved) =
            self.services
                .store
                .save_custom_eq_preset(&name, dsp.preamp_db, dsp.gains_db)
        {
            self.custom_eq_presets = self
                .services
                .store
                .list_custom_eq_presets()
                .unwrap_or_default();
            let mut next_dsp = self.snapshot.dsp.clone();
            next_dsp.apply_custom_preset(&saved);
            self.apply_dsp(next_dsp, cx);
            self.eq_preset_name_input.clear();
            self.eq_preset_input_open = false;
            self.input_marked_range = None;
            window.focus(&self.focus_handle);
            self.set_notice(format!("Saved preset \"{name}\""), cx);
        }
    }

    pub fn delete_custom_eq_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        if self
            .services
            .store
            .delete_custom_eq_preset(name)
            .unwrap_or(false)
        {
            self.custom_eq_presets = self
                .services
                .store
                .list_custom_eq_presets()
                .unwrap_or_default();
            cx.notify();
        }
    }

    pub fn apply_ambient(&mut self, ambient: AmbientSettings, cx: &mut Context<Self>) {
        self.services.media.set_ambient(ambient);
        self.snapshot = self.services.media.snapshot();
        self.save_preferences();
        let detail = if ambient.is_active() {
            let mut active = Vec::new();
            if ambient.vinyl_level > 0.01 {
                active.push("Vinyl");
            }
            if ambient.rain_level > 0.01 {
                active.push("Rain");
            }
            if ambient.brown_noise_level > 0.01 {
                active.push("Brown");
            }
            if active.is_empty() {
                "Active".to_string()
            } else {
                active.join(" · ")
            }
        } else {
            "Off".to_string()
        };
        self.push_island_activity(IslandLiveActivity::SleepOrAmbient {
            label: "Ambient".to_string(),
            detail,
        });
        cx.notify();
    }

    pub fn set_sleep_timer(&mut self, mins: Option<u32>, cx: &mut Context<Self>) {
        self.services.media.set_sleep_timer(mins);
        self.snapshot = self.services.media.snapshot();
        self.save_preferences();
        self.push_island_activity(IslandLiveActivity::SleepOrAmbient {
            label: "Sleep Timer".to_string(),
            detail: match mins {
                Some(m) => format!("{m}m"),
                None => "Off".to_string(),
            },
        });
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // Dual-Mode Smart Downloads, Subscriptions & Playlists (SQLite)
    // -------------------------------------------------------------------------

    pub fn start_download(&mut self, item: &MediaItem, kind: DownloadKind, cx: &mut Context<Self>) {
        let custom_dir = Some(self.settings.effective_download_dir(kind));
        let cookies_txt = if !self.incognito_mode {
            self.services
                .auth
                .active_secrets()
                .and_then(|s| s.netscape_cookies_txt)
        } else {
            None
        };
        match self
            .services
            .downloads
            .enqueue_with_options(item, kind, custom_dir, cookies_txt)
        {
            Ok(_) => {
                self.downloads = self.services.downloads.list_jobs().into();
                self.download_menu_item = None;
                self.set_notice(format!("Downloading {}", kind.label()), cx);
                if let Some(latest) = self.downloads.first() {
                    self.push_island_activity(IslandLiveActivity::DownloadUpdate {
                        download_id: latest.id.clone(),
                        title: item.title.clone(),
                        progress_01: 0.02,
                        completed: false,
                    });
                }
                self.sync_shared_bridge();
            }
            Err(err) => {
                self.set_notice(format!("Download error: {err}"), cx);
            }
        }
        cx.notify();
    }

    pub fn cancel_download(&mut self, job_id: &str, cx: &mut Context<Self>) {
        self.services.downloads.cancel(job_id);
        self.downloads = self.services.downloads.list_jobs().into();
        cx.notify();
    }

    pub fn delete_download(&mut self, job_id: &str, cx: &mut Context<Self>) {
        let _ = self.services.downloads.delete_job(job_id, false);
        self.downloads = self.services.downloads.list_jobs().into();
        cx.notify();
    }

    pub fn reveal_download(&self, path: &PathBuf) {
        let _ = reveal_in_finder(path);
    }

    pub fn play_completed_download(&mut self, rec: &DownloadRecord, cx: &mut Context<Self>) {
        let Some(ref path) = rec.output_path else {
            return;
        };
        let mut item = MediaItem::from_local_file(path.clone(), &rec.title, &rec.channel);
        item.thumbnail_url = rec.thumbnail_url.clone();
        item.is_music = rec.kind.is_audio_only();
        let default_mode = if rec.kind.is_audio_only() {
            PlaybackMode::AudioStudio
        } else {
            PlaybackMode::CinemaVideo
        };
        let mode = self.mode_for_track_switch(default_mode);
        self.play_item(item, mode, true, cx);
    }

    pub fn toggle_subscription_for_item(&mut self, item: &MediaItem, cx: &mut Context<Self>) {
        let channel_id = item
            .channel_id
            .clone()
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| format!("ch:{}", item.channel.to_lowercase()));
        let subscribed = self
            .services
            .store
            .is_subscribed(&channel_id)
            .unwrap_or(false);
        let now_subbed = !subscribed;
        if subscribed {
            let _ = self.services.store.remove_subscription(&channel_id);
            self.set_notice(format!("Unsubscribed from {}", item.channel), cx);
        } else {
            let sub = ChannelSubscription {
                channel_id: channel_id.clone(),
                name: item.channel.clone(),
                handle: None,
                avatar_url: item
                    .channel_avatar_url
                    .clone()
                    .or_else(|| item.thumbnail_url.clone()),
                subscribed_at: chrono::Utc::now().timestamp(),
                unread: false,
            };
            let _ = self.services.store.upsert_subscription(&sub);
            self.set_notice(format!("Subscribed to {}", item.channel), cx);
        }
        if self.active_account.is_some()
            && !self.incognito_mode
            && self.settings.two_way_sync_likes
            && channel_id.starts_with("UC")
        {
            let yt = self.services.yt.clone();
            let cid = channel_id;
            self.services.runtime.spawn(async move {
                let _ = yt.set_subscription(&cid, now_subbed).await;
            });
        }
        self.subscriptions = self.services.store.list_subscriptions().unwrap_or_default().into();
        self.sort_subscriptions_by_activity();
        cx.notify();
    }

    pub fn toggle_subscription_channel(
        &mut self,
        channel: &ChannelSubscription,
        cx: &mut Context<Self>,
    ) {
        let channel_id = if !channel.channel_id.is_empty() {
            channel.channel_id.clone()
        } else {
            format!("ch:{}", channel.name.to_lowercase())
        };
        let subscribed = self
            .services
            .store
            .is_subscribed(&channel_id)
            .unwrap_or(false);
        let now_subbed = !subscribed;
        if subscribed {
            let _ = self.services.store.remove_subscription(&channel_id);
            self.set_notice(format!("Unsubscribed from {}", channel.name), cx);
        } else {
            let mut sub = channel.clone();
            sub.channel_id = channel_id.clone();
            sub.subscribed_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let _ = self.services.store.upsert_subscription(&sub);
            self.set_notice(format!("Subscribed to {}", channel.name), cx);
        }
        if self.active_account.is_some()
            && !self.incognito_mode
            && self.settings.two_way_sync_likes
            && channel_id.starts_with("UC")
        {
            let yt = self.services.yt.clone();
            let cid_sync = channel_id.clone();
            self.services.runtime.spawn(async move {
                let _ = yt.set_subscription(&cid_sync, now_subbed).await;
            });
        }
        self.subscriptions = self.services.store.list_subscriptions().unwrap_or_default().into();
        self.sort_subscriptions_by_activity();
        cx.notify();
    }

    pub fn is_item_channel_subscribed(&self, item: &MediaItem) -> bool {
        let cid = item
            .channel_id
            .clone()
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| format!("ch:{}", item.channel.to_lowercase()));
        self.subscriptions.iter().any(|s| s.channel_id == cid)
    }

    pub fn remove_subscription(&mut self, channel_id: &str, cx: &mut Context<Self>) {
        let _ = self.services.store.remove_subscription(channel_id);
        self.subscriptions = self.services.store.list_subscriptions().unwrap_or_default().into();
        self.sort_subscriptions_by_activity();
        cx.notify();
    }

    pub fn create_playlist_from_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_playlist_name_input.trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Ok(pl) = self.services.store.create_playlist(&name, None) {
            self.playlists = self.services.store.list_playlists().unwrap_or_default();
            self.selected_playlist_id = Some(pl.id.clone());
            self.selected_playlist_items.clear();
            self.new_playlist_name_input.clear();
            self.new_playlist_input_open = false;
            self.input_marked_range = None;
            window.focus(&self.focus_handle);
            self.set_notice(format!("Created \"{name}\""), cx);
        }
        cx.notify();
    }

    pub fn select_playlist(&mut self, playlist_id: String, cx: &mut Context<Self>) {
        self.selected_remote_playlist_id = None;
        self.remote_playlist_preview_loading = false;
        self.playlist_tracks_scroll
            .set_offset(point(px(0.0), px(0.0)));
        self.back_to_top_visible = false;
        self.selected_playlist_items = self
            .services
            .store
            .list_playlist_items(&playlist_id)
            .unwrap_or_default()
            .into();
        self.selected_playlist_id = Some(playlist_id);
        let thumbs: Vec<String> = self
            .selected_playlist_items
            .iter()
            .take(14)
            .filter_map(Self::effective_thumbnail_url)
            .collect();
        for u in thumbs {
            self.ensure_thumbnail(&u, cx);
        }
        cx.notify();
    }

    fn insert_remote_playlist_cache(&mut self, entry: CachedRemotePlaylist) {
        let key = entry.playlist_id.clone();
        if !self.remote_playlist_cache.contains_key(&key) {
            while self.remote_playlist_cache.len() >= MAX_REMOTE_PLAYLIST_CACHE {
                let Some(oldest) = self.remote_playlist_cache_order.pop_front() else {
                    break;
                };
                self.remote_playlist_cache.remove(&oldest);
            }
            self.remote_playlist_cache_order.push_back(key.clone());
        }
        self.remote_playlist_cache.insert(key, entry);
    }

    /// Toggle the collapsible YouTube Playlist Import URL bar in `Library -> Playlists` (#367).
    pub fn toggle_playlist_import_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.playlist_import_bar_open = !self.playlist_import_bar_open;
        self.input_marked_range = None;
        self.input_select_all = false;
        if self.playlist_import_bar_open {
            self.playlist_import_input_active = true;
            self.new_playlist_input_open = false;
            self.eq_preset_input_open = false;
            self.comment_input_active = false;
            window.focus(&self.inline_input_focus);
        } else {
            self.playlist_import_input_active = false;
            window.focus(&self.focus_handle);
        }
        cx.notify();
    }

    pub fn focus_playlist_import_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.playlist_import_bar_open = true;
        self.playlist_import_input_active = true;
        self.new_playlist_input_open = false;
        self.eq_preset_input_open = false;
        self.comment_input_active = false;
        self.input_marked_range = None;
        self.input_select_all = false;
        window.focus(&self.inline_input_focus);
        cx.notify();
    }

    /// 1-Click Paste YouTube / YT Music Playlist URL from Clipboard and immediately import (#324).
    pub fn paste_and_import_youtube_playlist(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .filter(|t| !t.trim().is_empty())
        else {
            let msg = self.strings().invalid_playlist_url.to_string();
            self.set_notice(msg, cx);
            return;
        };
        self.playlist_import_url_input = text.trim().chars().take(300).collect();
        self.import_youtube_playlist_from_input(window, cx);
    }

    /// Fetch up to 200 tracks from a YouTube / YT Music playlist URL or ID and upsert locally (#324).
    pub fn import_youtube_playlist_from_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.playlist_import_busy {
            return;
        }
        let raw = self.playlist_import_url_input.trim().to_string();
        let Some(pid) = extract_playlist_id(&raw) else {
            let msg = self.strings().invalid_playlist_url.to_string();
            self.set_notice(msg, cx);
            return;
        };

        self.playlist_import_busy = true;
        self.playlist_import_input_active = false;
        self.input_marked_range = None;
        window.focus(&self.focus_handle);
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let source_url = format!("https://www.youtube.com/playlist?list={pid}");
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_youtube_playlist_page(&raw, None, 200).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.playlist_import_busy = false;
                    match result {
                        Ok(page) => {
                            let title = if page.title.trim().is_empty() {
                                format!("YouTube Playlist {}", page.playlist_id)
                            } else {
                                page.title.clone()
                            };
                            let cont = page.continuation.clone();
                            let cover_thumb = page.thumbnail_url.clone().or_else(|| {
                                page.items
                                    .first()
                                    .and_then(|i| i.thumbnail_url.clone())
                            });
                            match shell.services.store.upsert_imported_playlist(
                                &title,
                                &page.playlist_id,
                                Some(&source_url),
                                cover_thumb.as_deref(),
                                &page.items,
                            ) {
                                Ok((pl, added)) => {
                                    if let Some(tok) = cont {
                                        shell.local_playlist_continuations.insert(pl.id.clone(), tok);
                                    } else {
                                        shell.local_playlist_continuations.remove(&pl.id);
                                    }
                                    shell.insert_remote_playlist_cache(CachedRemotePlaylist::from(page));
                                    shell.playlists = shell
                                        .services
                                        .store
                                        .list_playlists()
                                        .unwrap_or_default();
                                    shell.playlist_import_url_input.clear();
                                    shell.playlist_import_bar_open = false;
                                    if let Some(ref cover) = cover_thumb {
                                        shell.ensure_thumbnail(cover, cx);
                                    }
                                    let s = shell.strings();
                                    let msg = if added > 0 {
                                        format!("{} — +{added} {}", pl.name, s.new_tracks_added)
                                    } else {
                                        format!("{} — {}", pl.name, s.playlist_up_to_date)
                                    };
                                    shell.select_playlist(pl.id, cx);
                                    shell.set_notice(msg, cx);
                                }
                                Err(err) => {
                                    shell.set_notice(format!("Import failed: {err}"), cx);
                                }
                            }
                        }
                        Err(err) => {
                            shell.set_notice(format!("Import failed: {err}"), cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Select & preview a signed-in user's YouTube Playlist (200 tracks/page, cached) (#324).
    pub fn select_remote_playlist(&mut self, remote_id: String, cx: &mut Context<Self>) {
        self.selected_remote_playlist_id = Some(remote_id.clone());
        self.playlist_tracks_scroll
            .set_offset(point(px(0.0), px(0.0)));
        self.back_to_top_visible = false;
        if let Some(cached) = self.remote_playlist_cache.get(&remote_id).cloned() {
            self.remote_playlist_preview_loading = false;
            let thumbs: Vec<String> = cached
                .items
                .iter()
                .take(14)
                .filter_map(Self::effective_thumbnail_url)
                .collect();
            for u in thumbs {
                self.ensure_thumbnail(&u, cx);
            }
            cx.notify();
            return;
        }

        self.remote_playlist_fetch_generation =
            self.remote_playlist_fetch_generation.wrapping_add(1);
        let gen = self.remote_playlist_fetch_generation;
        self.remote_playlist_preview_loading = true;
        self.remote_playlist_loading_more = false;
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let req_id = remote_id.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_youtube_playlist_page(&req_id, None, 200).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.remote_playlist_fetch_generation != gen {
                        return;
                    }
                    shell.remote_playlist_preview_loading = false;
                    match result {
                        Ok(page) => {
                            let thumbs: Vec<String> = page
                                .items
                                .iter()
                                .take(14)
                                .filter_map(Self::effective_thumbnail_url)
                                .collect();
                            let cover = page.thumbnail_url.clone();
                            let mut cached = CachedRemotePlaylist::from(page);
                            if cached.playlist_id.is_empty() {
                                cached.playlist_id = remote_id.clone();
                            }
                            shell.insert_remote_playlist_cache(cached);
                            if let Some(u) = cover {
                                shell.ensure_thumbnail(&u, cx);
                            }
                            for u in thumbs {
                                shell.ensure_thumbnail(&u, cx);
                            }
                        }
                        Err(err) => {
                            shell.set_notice(format!("Playlist load error: {err}"), cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Save the currently previewed YouTube playlist locally (or re-sync if already saved) (#324).
    pub fn save_remote_playlist_to_app(&mut self, remote_id: &str, cx: &mut Context<Self>) {
        let Some(cached) = self.remote_playlist_cache.get(remote_id).cloned() else {
            return;
        };
        let source_url = format!("https://www.youtube.com/playlist?list={}", cached.playlist_id);
        let cover_thumb = cached
            .thumbnail_url
            .clone()
            .or_else(|| cached.items.first().and_then(|i| i.thumbnail_url.clone()));
        match self.services.store.upsert_imported_playlist(
            &cached.title,
            &cached.playlist_id,
            Some(&source_url),
            cover_thumb.as_deref(),
            &cached.items,
        ) {
            Ok((pl, added)) => {
                if let Some(tok) = cached.continuation {
                    self.local_playlist_continuations.insert(pl.id.clone(), tok);
                }
                self.playlists = self.services.store.list_playlists().unwrap_or_default();
                let s = self.strings();
                let msg = if added > 0 {
                    format!("{} — +{added} {}", s.playlist_saved_notice, s.new_tracks_added)
                } else {
                    format!("{} — {}", pl.name, s.playlist_up_to_date)
                };
                self.select_playlist(pl.id, cx);
                self.set_notice(msg, cx);
            }
            Err(err) => {
                self.set_notice(format!("Save failed: {err}"), cx);
            }
        }
    }

    /// 1-Click Re-Sync an imported local playlist against YouTube, appending only new tracks (#324).
    pub fn resync_imported_playlist(&mut self, local_playlist_id: &str, cx: &mut Context<Self>) {
        if self.playlist_resync_busy {
            return;
        }
        let Some(pl) = self
            .playlists
            .iter()
            .find(|p| p.id == local_playlist_id)
            .cloned()
        else {
            return;
        };
        let Some(source_id) = pl.source_playlist_id.clone() else {
            return;
        };

        self.playlist_resync_busy = true;
        self.ensure_tick_loop(cx);
        cx.notify();

        let yt = self.services.yt.clone();
        let pl_name = pl.name.clone();
        let pl_id = pl.id.clone();
        let source_url = pl
            .source_url
            .clone()
            .unwrap_or_else(|| format!("https://www.youtube.com/playlist?list={source_id}"));
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt.fetch_youtube_playlist_page(&source_id, None, 200).await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.playlist_resync_busy = false;
                    match result {
                        Ok(page) => {
                            let cont = page.continuation.clone();
                            let cover_thumb = page.thumbnail_url.clone().or_else(|| {
                                page.items.first().and_then(|i| i.thumbnail_url.clone())
                            });
                            match shell.services.store.upsert_imported_playlist(
                                &pl_name,
                                &page.playlist_id,
                                Some(&source_url),
                                cover_thumb.as_deref(),
                                &page.items,
                            ) {
                                Ok((updated_pl, added)) => {
                                    if let Some(tok) = cont {
                                        shell
                                            .local_playlist_continuations
                                            .insert(updated_pl.id.clone(), tok);
                                    } else {
                                        shell.local_playlist_continuations.remove(&updated_pl.id);
                                    }
                                    shell.insert_remote_playlist_cache(CachedRemotePlaylist::from(page));
                                    shell.playlists = shell
                                        .services
                                        .store
                                        .list_playlists()
                                        .unwrap_or_default();
                                    if shell.selected_playlist_id.as_deref() == Some(pl_id.as_str())
                                    {
                                        shell.selected_playlist_items = shell
                                            .services
                                            .store
                                            .list_playlist_items(&pl_id)
                                            .unwrap_or_default()
                                            .into();
                                    }
                                    let s = shell.strings();
                                    let msg = if added > 0 {
                                        format!("+{added} {}", s.new_tracks_added)
                                    } else {
                                        s.playlist_up_to_date.to_string()
                                    };
                                    shell.set_notice(msg, cx);
                                }
                                Err(err) => {
                                    shell.set_notice(format!("Re-sync failed: {err}"), cx);
                                }
                            }
                        }
                        Err(err) => {
                            shell.set_notice(format!("Re-sync failed: {err}"), cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Paginate next 200 tracks for either a previewed remote YouTube playlist OR an imported local playlist (#324).
    pub fn load_more_active_playlist(&mut self, cx: &mut Context<Self>) {
        if self.remote_playlist_loading_more {
            return;
        }
        if let Some(remote_id) = self.selected_remote_playlist_id.clone() {
            let Some(token) = self
                .remote_playlist_cache
                .get(&remote_id)
                .and_then(|c| c.continuation.clone())
            else {
                return;
            };
            self.remote_playlist_loading_more = true;
            let gen = self.remote_playlist_fetch_generation;
            self.ensure_tick_loop(cx);
            cx.notify();

            let yt = self.services.yt.clone();
            let req_id = remote_id.clone();
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.services.runtime.spawn(async move {
                let res = yt
                    .fetch_youtube_playlist_page(&req_id, Some(&token), 200)
                    .await;
                let _ = tx.send(res);
            });

            cx.spawn(async move |this, cx| {
                if let Ok(result) = rx.await {
                    let _ = this.update(cx, |shell, cx| {
                        if shell.remote_playlist_fetch_generation != gen {
                            return;
                        }
                        shell.remote_playlist_loading_more = false;
                        if let Ok(page) = result {
                            let mut new_thumbs = Vec::new();
                            if let Some(cached) = shell.remote_playlist_cache.get_mut(&remote_id) {
                                let mut seen: HashSet<String> =
                                    cached.items.iter().map(|i| i.id.clone()).collect();
                                for item in page.items {
                                    if seen.insert(item.id.clone()) {
                                        if let Some(u) = Self::effective_thumbnail_url(&item) {
                                            if new_thumbs.len() < 12 {
                                                new_thumbs.push(u);
                                            }
                                        }
                                        cached.items.push(item);
                                    }
                                }
                                cached.continuation = page.continuation;
                            }
                            for u in new_thumbs {
                                shell.ensure_thumbnail(&u, cx);
                            }
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
            return;
        }

        if let Some(local_id) = self.selected_playlist_id.clone() {
            let Some(token) = self.local_playlist_continuations.get(&local_id).cloned() else {
                return;
            };
            let Some(source_id) = self
                .playlists
                .iter()
                .find(|p| p.id == local_id)
                .and_then(|p| p.source_playlist_id.clone())
            else {
                return;
            };
            self.remote_playlist_loading_more = true;
            self.ensure_tick_loop(cx);
            cx.notify();

            let yt = self.services.yt.clone();
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.services.runtime.spawn(async move {
                let res = yt
                    .fetch_youtube_playlist_page(&source_id, Some(&token), 200)
                    .await;
                let _ = tx.send(res);
            });

            cx.spawn(async move |this, cx| {
                if let Ok(result) = rx.await {
                    let _ = this.update(cx, |shell, cx| {
                        shell.remote_playlist_loading_more = false;
                        if let Ok(page) = result {
                            match shell
                                .services
                                .store
                                .append_playlist_items_dedup(&local_id, &page.items)
                            {
                                Ok(added) => {
                                    if let Some(next_tok) = page.continuation {
                                        shell
                                            .local_playlist_continuations
                                            .insert(local_id.clone(), next_tok);
                                    } else {
                                        shell.local_playlist_continuations.remove(&local_id);
                                    }
                                    shell.playlists = shell
                                        .services
                                        .store
                                        .list_playlists()
                                        .unwrap_or_default();
                                    if shell.selected_playlist_id.as_deref()
                                        == Some(local_id.as_str())
                                    {
                                        shell.selected_playlist_items = shell
                                            .services
                                            .store
                                            .list_playlist_items(&local_id)
                                            .unwrap_or_default()
                                            .into();
                                    }
                                    if added > 0 {
                                        let msg = format!(
                                            "+{added} {}",
                                            shell.strings().new_tracks_added
                                        );
                                        shell.set_notice(msg, cx);
                                    }
                                }
                                Err(err) => {
                                    shell.set_notice(format!("Load more failed: {err}"), cx);
                                }
                            }
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    /// Play all tracks in a playlist immediately (non-destructively honoring Shuffle) (#324, #434).
    pub fn play_playlist_tracks(
        &mut self,
        mut items: Vec<MediaItem>,
        shuffle: bool,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            return;
        }
        let canonical = items.clone();
        if shuffle {
            self.shuffle_enabled = true;
            self.save_playback_order_prefs();
            if items.len() > 1 {
                let seed = Self::fresh_shuffle_seed();
                shuffle_tracks_with_seed(&mut items, seed);
            }
            self.unshuffled_queue = Some(canonical);
        } else if self.shuffle_enabled {
            if items.len() > 1 {
                let seed = Self::fresh_shuffle_seed();
                shuffle_tracks_with_seed(&mut items[1..], seed);
            }
            self.unshuffled_queue = Some(canonical);
        } else {
            self.unshuffled_queue = None;
        }
        let first = items[0].clone();
        let default_mode = if first.is_music {
            PlaybackMode::AudioStudio
        } else {
            PlaybackMode::CinemaVideo
        };
        let mode = self.mode_for_track_switch(default_mode);
        self.queue = items.into();
        self.queue_index = Some(0);
        self.play_item(first, mode, true, cx);
    }

    /// Append deduplicated playlist tracks into `Your Queue` (#324, #434).
    pub fn enqueue_playlist_tracks(&mut self, items: &[MediaItem], cx: &mut Context<Self>) {
        if items.is_empty() {
            return;
        }
        let mut seen: HashSet<String> = self.queue.iter().map(|q| q.id.clone()).collect();
        let mut added = 0usize;
        for item in items {
            if seen.insert(item.id.clone()) {
                if let Some(ref mut orig) = self.unshuffled_queue {
                    if !orig.iter().any(|q| q.id == item.id) {
                        orig.push(item.clone());
                    }
                }
                self.queue.push(item.clone());
                added += 1;
            }
        }
        let msg = format!("{} (+{added})", self.strings().added_to_queue);
        self.set_notice(msg, cx);
        if self.current_item.is_some() {
            self.prefetch_next_track();
        }
        cx.notify();
    }

    /// Queue all loaded tracks in a playlist for offline download via `DownloadManager` (#324).
    pub fn download_playlist_tracks(&mut self, items: &[MediaItem], cx: &mut Context<Self>) {
        if items.is_empty() {
            return;
        }
        let cookies_txt = if !self.incognito_mode {
            self.services
                .auth
                .active_secrets()
                .and_then(|s| s.netscape_cookies_txt)
        } else {
            None
        };
        let mut queued = 0usize;
        for item in items {
            let kind = if item.is_music {
                DownloadKind::AudioM4a
            } else {
                self.settings.default_download_kind
            };
            let custom_dir = Some(self.settings.effective_download_dir(kind));
            if self
                .services
                .downloads
                .enqueue_with_options(item, kind, custom_dir, cookies_txt.clone())
                .is_ok()
            {
                queued += 1;
            }
        }
        self.downloads = self.services.downloads.list_jobs().into();
        let msg = format!("{} ({queued})", self.strings().playlist_queued_downloads);
        self.set_notice(msg, cx);
        cx.notify();
    }

    pub fn add_item_to_playlist(
        &mut self,
        playlist_id: &str,
        item: &MediaItem,
        cx: &mut Context<Self>,
    ) {
        if self
            .services
            .store
            .add_to_playlist(playlist_id, item)
            .is_ok()
        {
            self.playlists = self.services.store.list_playlists().unwrap_or_default();
            if self.selected_playlist_id.as_deref() == Some(playlist_id) {
                self.selected_playlist_items = self
                    .services
                    .store
                    .list_playlist_items(playlist_id)
                    .unwrap_or_default()
                    .into();
            }
            self.playlist_picker_item = None;
            self.set_notice("Saved to playlist", cx);
        }
        cx.notify();
    }

    pub fn save_queue_as_playlist(&mut self, cx: &mut Context<Self>) {
        if self.queue.is_empty() {
            return;
        }
        let name = format!("Queue {}", chrono::Local::now().format("%b %d %H:%M"));
        if let Ok(pl) = self.services.store.create_playlist(&name, None) {
            for item in self.queue.iter() {
                let _ = self.services.store.add_to_playlist(&pl.id, item);
            }
            self.playlists = self.services.store.list_playlists().unwrap_or_default();
            self.set_notice(format!("Saved \"{name}\""), cx);
        }
        cx.notify();
    }

    pub fn delete_playlist(&mut self, playlist_id: &str, cx: &mut Context<Self>) {
        let _ = self.services.store.delete_playlist(playlist_id);
        self.playlists = self.services.store.list_playlists().unwrap_or_default();
        if self.selected_playlist_id.as_deref() == Some(playlist_id) {
            self.selected_playlist_id = self.playlists.first().map(|p| p.id.clone());
            self.selected_playlist_items = self
                .selected_playlist_id
                .as_deref()
                .and_then(|id| self.services.store.list_playlist_items(id).ok())
                .unwrap_or_default()
                .into();
        }
        cx.notify();
    }

    pub fn remove_item_from_playlist(
        &mut self,
        playlist_id: &str,
        item_id: &str,
        cx: &mut Context<Self>,
    ) {
        let _ = self.services.store.remove_from_playlist(playlist_id, item_id);
        self.playlists = self.services.store.list_playlists().unwrap_or_default();
        self.selected_playlist_items = self
            .services
            .store
            .list_playlist_items(playlist_id)
            .unwrap_or_default()
            .into();
        cx.notify();
    }

    pub fn reload_library_data(&mut self) {
        self.subscriptions = self.services.store.list_subscriptions().unwrap_or_default().into();
        self.history = self.services.store.list_history(50).unwrap_or_default().into();
        self.sort_subscriptions_by_activity();
        self.playlists = self.services.store.list_playlists().unwrap_or_default();
        if let Some(ref pid) = self.selected_playlist_id {
            self.selected_playlist_items = self
                .services
                .store
                .list_playlist_items(pid)
                .unwrap_or_default()
                .into();
        }
        self.downloads = self.services.downloads.list_jobs().into();
    }

    // -------------------------------------------------------------------------
    // Floating Always-on-Top Native PiP Window (`P`)
    // -------------------------------------------------------------------------

    pub fn toggle_pip_window(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.pip_window.take() {
            let _ = handle.update(cx, |_, window, _| {
                window.remove_window();
            });
            self.sync_media_resource_gates();
            cx.notify();
            return;
        }

        self.sync_shared_bridge();
        let services = Arc::clone(&self.services);
        // Room for a 16:9 picture between the title and the controls, or for these alone.
        let height = if self.playback_mode == PlaybackMode::CinemaVideo { 280.0 } else { 216.0 };
        let bounds = Bounds::centered(None, size(px(360.0), px(height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: true,
            is_resizable: true,
            is_minimizable: false,
            window_min_size: Some(size(px(280.0), px(136.0))),
            ..Default::default()
        };

        if let Ok(handle) = cx.open_window(options, |window, cx| {
            macos_window::configure_floating_pip_window(window);
            cx.new(|cx| PipWindow::new(services, window, cx))
        }) {
            self.pip_window = Some(handle);
            self.sync_media_resource_gates();
        }
        cx.notify();
    }

    pub fn sync_shared_bridge(&self) {
        let mut b = self.services.shared_bridge.write();
        if b.current_item.as_deref() != self.current_item.as_ref() {
            b.current_item = self.current_item.clone().map(Arc::new);
            b.chapters = self
                .current_item
                .as_ref()
                .map(|i| Arc::from(i.chapters.as_slice()))
                .unwrap_or_default();
        }
        b.atmosphere_t = self.atmosphere_t;
        b.playback_mode = self.playback_mode;
        b.visualizer_mode = self.visualizer_mode;
        b.marquee_enabled = self.settings.marquee_enabled;
        b.marquee_speed_px_sec = self.settings.marquee_speed_px_sec;
        b.sponsors = Arc::clone(&self.sponsors);
        b.peaks = self.effective_peaks();
        b.lyrics.publish(&self.lyrics);
        b.lyrics_offset_sec = self.lyrics_offset_sec;
        b.queue = self.queue.clone();
        b.queue_index = self.queue_index;
        b.autoplay_suggestions = self.autoplay_suggestions.clone();
        b.autoplay_enabled = self.autoplay_enabled;
        b.autoplay_loading = self.autoplay_loading;
        b.downloads = self.downloads.clone();
        b.repeat_mode = self.repeat_mode;
        b.shuffle_enabled = self.shuffle_enabled;
        b.aura_rgb = self.active_lighting_aura_rgb();
        b.vinyl_angle_rad = self.vinyl_angle_rad;
        b.app_language = self.settings.language;
        b.reduced_motion = self.is_reduced_motion();
        b.video_fullscreen_active = self.is_video_fullscreen_active();
        b.island_enabled = self.settings.dynamic_island_enabled;
        b.island_display_mode = self.settings.dynamic_island_display;
        b.island_display_name = self.settings.dynamic_island_display_name.clone();
        b.island_hover_mode = self.settings.dynamic_island_hover_mode;
        b.island_live_activities = self.settings.dynamic_island_live_activities;
    }

    // -------------------------------------------------------------------------
    // System-Wide Dynamic Island Overlay Lifecycle & Command Dispatch
    // -------------------------------------------------------------------------

    pub fn push_island_activity(&self, activity: IslandLiveActivity) {
        if !self.settings.dynamic_island_enabled || !self.settings.dynamic_island_live_activities {
            return;
        }
        let mut b = self.services.shared_bridge.write();
        b.island_activity_seq = b.island_activity_seq.wrapping_add(1).max(1);
        b.island_live_activity = Some(QueuedLiveActivity {
            seq: b.island_activity_seq,
            activity,
            created_at: Instant::now(),
        });
    }

    pub fn open_dynamic_island_window(&mut self, cx: &mut Context<Self>) {
        if self.dynamic_island_window.is_some() {
            return;
        }
        self.sync_shared_bridge();
        let services = Arc::clone(&self.services);

        // Compute top-center bounds for Windows/Linux fallback; on macOS, `position_dynamic_island_window`
        // aligns the NSWindow flush with the physical notch / menu bar edge of the target NSScreen.
        let top_bounds = if let Some(disp) = cx.primary_display() {
            let db = disp.bounds();
            let x = (f32::from(db.size.width) - ISLAND_CANVAS_W) * 0.5;
            Bounds::new(
                point(px(x.max(0.0)), px(0.0)),
                size(px(ISLAND_CANVAS_W), px(ISLAND_CANVAS_H)),
            )
        } else {
            Bounds::new(
                point(px(450.0), px(0.0)),
                size(px(ISLAND_CANVAS_W), px(ISLAND_CANVAS_H)),
            )
        };

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(top_bounds)),
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            window_decorations: Some(WindowDecorations::Client),
            ..Default::default()
        };

        if let Ok(handle) = cx.open_window(options, |window, cx| {
            cx.new(|cx| DynamicIslandWindow::new(services, window, cx))
        }) {
            self.dynamic_island_window = Some(handle);
            self.sync_media_resource_gates();
        }
        cx.notify();
    }

    pub fn close_dynamic_island_window(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.dynamic_island_window.take() {
            let _ = handle.update(cx, |_, window, _| {
                window.remove_window();
            });
            self.services.shared_bridge.write().island_fft_needed = false;
            self.sync_media_resource_gates();
        }
        cx.notify();
    }

    pub fn sync_dynamic_island_window(&mut self, cx: &mut Context<Self>) {
        if self.settings.dynamic_island_enabled {
            if self.dynamic_island_window.is_none() {
                self.open_dynamic_island_window(cx);
            }
        } else if self.dynamic_island_window.is_some() {
            self.close_dynamic_island_window(cx);
        }
    }

    pub fn toggle_dynamic_island(&mut self, cx: &mut Context<Self>) {
        self.settings.dynamic_island_enabled = !self.settings.dynamic_island_enabled;
        self.save_app_settings(cx);
    }

    pub fn set_dynamic_island_display(
        &mut self,
        mode: DynamicIslandDisplayMode,
        display_name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.settings.dynamic_island_display = mode;
        self.settings.dynamic_island_display_name = match mode {
            DynamicIslandDisplayMode::Specific => display_name,
            DynamicIslandDisplayMode::Primary | DynamicIslandDisplayMode::FollowCursor => None,
        };
        self.save_app_settings(cx);
    }

    pub fn cycle_dynamic_island_display(&mut self, cx: &mut Context<Self>) {
        let displays = macos_window::list_connected_displays();
        if displays.len() <= 1 {
            let next = match self.settings.dynamic_island_display {
                DynamicIslandDisplayMode::Primary => DynamicIslandDisplayMode::FollowCursor,
                _ => DynamicIslandDisplayMode::Primary,
            };
            self.set_dynamic_island_display(next, None, cx);
            return;
        }
        // Cycle: Display[0] -> Display[1] -> ... -> FollowCursor -> Display[0]
        match self.settings.dynamic_island_display {
            DynamicIslandDisplayMode::Primary => {
                let target = displays.get(1).unwrap_or(&displays[0]);
                self.set_dynamic_island_display(
                    DynamicIslandDisplayMode::Specific,
                    Some(target.id_name.clone()),
                    cx,
                );
            }
            DynamicIslandDisplayMode::Specific => {
                let cur_idx = self
                    .settings
                    .dynamic_island_display_name
                    .as_deref()
                    .and_then(|name| displays.iter().position(|d| d.id_name == name));
                if let Some(idx) = cur_idx {
                    if idx + 1 < displays.len() {
                        let next = &displays[idx + 1];
                        self.set_dynamic_island_display(
                            DynamicIslandDisplayMode::Specific,
                            Some(next.id_name.clone()),
                            cx,
                        );
                    } else {
                        self.set_dynamic_island_display(
                            DynamicIslandDisplayMode::FollowCursor,
                            None,
                            cx,
                        );
                    }
                } else {
                    self.set_dynamic_island_display(
                        DynamicIslandDisplayMode::Specific,
                        Some(displays[0].id_name.clone()),
                        cx,
                    );
                }
            }
            DynamicIslandDisplayMode::FollowCursor => {
                self.set_dynamic_island_display(
                    DynamicIslandDisplayMode::Specific,
                    Some(displays[0].id_name.clone()),
                    cx,
                );
            }
        }
    }

    pub fn restore_main_window(&self, cx: &mut Context<Self>) {
        let Some(win_handle) = self.main_window_handle else {
            return;
        };
        // Spawn onto the next executor tick so `ZefluxAppShell` is not borrowed AND works
        // even when the main window is hidden via `orderOut(None)` (CVDisplayLink paused).
        cx.spawn(async move |_, cx| {
            let _ = cx.update(|cx| {
                cx.activate(true);
                let _ = win_handle.update(cx, |_, window, _| {
                    macos_window::show_main_window(window);
                });
            });
        })
        .detach();
    }

    pub fn handle_main_window_close_button(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.dynamic_island_enabled && self.settings.dynamic_island_close_to_background {
            macos_window::hide_main_window(window);
        } else {
            self.close_dynamic_island_window(cx);
            window.remove_window();
            cx.quit();
        }
    }

    pub fn open_dropped_local_paths(
        &mut self,
        paths: Vec<PathBuf>,
        enqueue_only: bool,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let yt = self.services.yt.clone();
        let rt = Arc::clone(&self.services.runtime);
        cx.spawn(async move |this, cx| {
            let (tx, rx) = tokio::sync::oneshot::channel();
            rt.spawn(async move {
                let mut probed = Vec::new();
                for p in paths {
                    if p.is_dir() {
                        if let Ok(dir_items) = yt.scan_local_directory(&p, true).await {
                            probed.extend(dir_items);
                        }
                    } else if let Ok(item) = yt.scan_local_file(&p).await {
                        probed.push(item);
                    }
                }
                let _ = tx.send(probed);
            });
            if let Ok(items) = rx.await {
                if items.is_empty() {
                    return;
                }
                let _ = this.update(cx, |shell, cx| {
                    for item in &items {
                        if !shell.local_items.iter().any(|l| l.id == item.id) {
                            shell.local_items.push(item.clone());
                        }
                    }
                    if enqueue_only {
                        for item in items {
                            shell.enqueue_item(item, cx);
                        }
                    } else if let Some(first) = items.first().cloned() {
                        let default_mode = if first.video_stream.is_some() {
                            PlaybackMode::CinemaVideo
                        } else {
                            PlaybackMode::AudioStudio
                        };
                        let mode = shell.mode_for_track_switch(default_mode);
                        for extra in items.into_iter().skip(1) {
                            shell.enqueue_item(extra, cx);
                        }
                        shell.play_item(first, mode, true, cx);
                    }
                    shell.sync_shared_bridge();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn pick_local_files_from_island(&mut self, enqueue_only: bool, cx: &mut Context<Self>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new()
                .add_filter(
                    "Media",
                    &["mp3", "flac", "wav", "m4a", "ogg", "aac", "opus", "mp4", "mkv", "mov", "webm"],
                )
                .pick_files();
            let _ = tx.send(files);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(paths)) = rx.await {
                if !paths.is_empty() {
                    let _ = this.update(cx, |shell, cx| {
                        shell.open_dropped_local_paths(paths, enqueue_only, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub fn open_dropped_youtube_url(
        &mut self,
        url: String,
        enqueue_only: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(parsed) = parse_youtube_url(&url) else {
            return;
        };

        if !enqueue_only {
            let preferred = if parsed.is_music || self.playback_mode == PlaybackMode::AudioStudio {
                PlaybackMode::AudioStudio
            } else {
                PlaybackMode::CinemaVideo
            };
            self.play_youtube_url(&url, preferred, cx);
            return;
        }

        // Enqueue a single video and backfill its real title/channel/thumbnail asynchronously.
        if let Some(vid) = parsed.video_id {
            let placeholder_title = if self.settings.language == AppLanguage::Vi {
                "Đang tải thông tin bài…"
            } else {
                "Loading track…"
            };
            let mut item = MediaItem::from_youtube(vid.clone(), placeholder_title, "YouTube");
            item.is_music = parsed.is_music;
            item.thumbnail_url = Some(format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"));
            self.enqueue_item(item, cx);
            self.push_island_activity(IslandLiveActivity::SleepOrAmbient {
                label: self.strings().added_to_queue.to_string(),
                detail: "YouTube".to_string(),
            });
            self.sync_shared_bridge();

            let yt = self.services.yt.clone();
            let rt = Arc::clone(&self.services.runtime);
            let vid_lookup = vid.clone();
            cx.spawn(async move |this, cx| {
                let (tx, rx) = tokio::sync::oneshot::channel();
                rt.spawn(async move {
                    let res = yt.fetch_video_details(&vid_lookup).await;
                    let _ = tx.send(res);
                });
                if let Ok(Ok(details)) = rx.await {
                    let _ = this.update(cx, |shell, cx| {
                        let apply_meta = |q: &mut MediaItem| {
                            if !details.title.trim().is_empty() {
                                q.title = details.title.clone();
                            }
                            if !details.channel.trim().is_empty() {
                                q.channel = details.channel.clone();
                            }
                            if let Some(ref thumb) = details.thumbnail_hd_url {
                                q.thumbnail_url = Some(thumb.clone());
                            }
                        };
                        for q in shell.queue.iter_mut() {
                            if q.id == vid {
                                apply_meta(q);
                            }
                        }
                        if let Some(ref mut orig) = shell.unshuffled_queue {
                            for q in orig.iter_mut() {
                                if q.id == vid {
                                    apply_meta(q);
                                }
                            }
                        }
                        if let Some(ref thumb) = details.thumbnail_hd_url {
                            shell.ensure_thumbnail(thumb, cx);
                        }
                        shell.sync_shared_bridge();
                        cx.notify();
                    });
                }
            })
            .detach();
            return;
        }

        // Enqueue an entire YouTube / YouTube Music playlist without interrupting current playback.
        if let Some(pl_id) = parsed.playlist_id {
            let pl_url = format!("https://www.youtube.com/playlist?list={pl_id}");
            let yt = self.services.yt.clone();
            let rt = Arc::clone(&self.services.runtime);
            let is_music = parsed.is_music;
            cx.spawn(async move |this, cx| {
                let (tx, rx) = tokio::sync::oneshot::channel();
                rt.spawn(async move {
                    let res = yt.resolve_playlist(&pl_url, 25, is_music).await;
                    let _ = tx.send(res);
                });
                if let Ok(Ok(items)) = rx.await {
                    if items.is_empty() {
                        return;
                    }
                    let count = items.len();
                    let _ = this.update(cx, |shell, cx| {
                        for item in items {
                            shell.enqueue_item(item, cx);
                        }
                        let detail = if shell.settings.language == AppLanguage::Vi {
                            format!("+{count} bài")
                        } else {
                            format!("+{count} tracks")
                        };
                        shell.push_island_activity(IslandLiveActivity::SleepOrAmbient {
                            label: shell.strings().added_to_queue.to_string(),
                            detail,
                        });
                        shell.sync_shared_bridge();
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    pub fn process_island_commands(&mut self, cx: &mut Context<Self>) -> bool {
        let commands: Vec<IslandCommand> = {
            let mut b = self.services.shared_bridge.write();
            b.island_commands.drain(..).collect()
        };
        if commands.is_empty() {
            return false;
        }
        for cmd in commands {
            match cmd {
                IslandCommand::TogglePlayPause => self.toggle_play_pause(cx),
                IslandCommand::Prev => self.play_prev(cx),
                IslandCommand::Next => self.play_next(cx),
                IslandCommand::Seek(sec) => self.seek_to(sec, cx),
                IslandCommand::SetVolume(vol) => self.set_volume(vol, cx),
                IslandCommand::ToggleMute => self.toggle_mute_volume(cx),
                IslandCommand::MorphPlaybackMode => self.morph_playback_mode(cx),
                IslandCommand::TogglePip => self.toggle_pip_window(cx),
                IslandCommand::FocusMainWindow { open_stage } => {
                    if open_stage && self.current_item.is_some() {
                        self.navigate(ActiveRoute::Stage, cx);
                    }
                    self.restore_main_window(cx);
                }
                IslandCommand::PlayQueueIndex(idx) => {
                    if let Some(item) = self.queue.get(idx).cloned() {
                        self.queue_index = Some(idx);
                        let default_mode = if item.is_music {
                            PlaybackMode::AudioStudio
                        } else {
                            PlaybackMode::CinemaVideo
                        };
                        let mode = self.mode_for_track_switch(default_mode);
                        self.play_item(item, mode, true, cx);
                    }
                }
                IslandCommand::PlayAutoplayIndex(idx) => {
                    self.play_autoplay_suggestion(idx, cx);
                }
                IslandCommand::ToggleAutoplay => self.toggle_autoplay(cx),
                IslandCommand::EnsureAutoplayLoaded => self.ensure_autoplay_loaded(cx),
                IslandCommand::CycleDisplay => self.cycle_dynamic_island_display(cx),
                IslandCommand::ToggleShuffle => self.toggle_shuffle(cx),
                IslandCommand::CycleRepeat => self.cycle_repeat_mode(cx),
                IslandCommand::SetAmbient(amb) => self.apply_ambient(amb, cx),
                IslandCommand::SetSleepTimer(mins) => self.set_sleep_timer(mins, cx),
                IslandCommand::AdjustLyricsOffset(delta) => self.adjust_lyrics_offset(delta, cx),
                IslandCommand::UndoSponsorSkip => self.undo_sponsor_skip(cx),
                IslandCommand::CancelDownload(id) => self.cancel_download(&id, cx),
                IslandCommand::PlayDownload(id) => {
                    if let Some(rec) = self.downloads.iter().find(|d| d.id == id).cloned() {
                        self.play_completed_download(&rec, cx);
                    }
                }
                IslandCommand::RevealDownload(id) => {
                    if let Some(path) = self
                        .downloads
                        .iter()
                        .find(|d| d.id == id)
                        .and_then(|d| d.output_path.as_ref())
                    {
                        self.reveal_download(path);
                    }
                }
                IslandCommand::DropExternalPaths { paths, enqueue_only } => {
                    self.open_dropped_local_paths(paths, enqueue_only, cx);
                }
                IslandCommand::DropUrl { url, enqueue_only } => {
                    self.open_dropped_youtube_url(url, enqueue_only, cx);
                }
                IslandCommand::PickLocalFiles { enqueue_only } => {
                    self.pick_local_files_from_island(enqueue_only, cx);
                }
            }
        }
        self.sync_shared_bridge();
        true
    }

    // -------------------------------------------------------------------------
    // Search Focus, Command Palette Live Search & Keyboard/IME Input Handling
    // -------------------------------------------------------------------------

    pub fn open_command_palette(
        &mut self,
        prefill: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.command_palette_open = true;
        self.about_open = false;
        self.active_sort_popover = None;
        self.download_menu_item = None;
        self.playlist_picker_item = None;
        self.eq_preset_input_open = false;
        self.new_playlist_input_open = false;
        self.playlist_import_bar_open = false;
        self.playlist_import_input_active = false;
        self.comment_input_active = false;
        self.input_marked_range = None;
        // What was typed or pasted last is there to look at, and the next input replaces it.
        self.input_select_all = prefill.is_none() && !self.cmd_query.is_empty();
        self.cmd_selected = 0;
        self.cmd_palette_spring.snap(0.0);
        self.cmd_palette_spring.set_target(1.0);
        if let Some(q) = prefill {
            self.cmd_query = q;
            self.search_sort = SearchSort::Relevance;
            self.search_server_sort = SearchSort::Relevance;
            self.trigger_command_search(cx);
        } else if self.cmd_query.trim().is_empty() {
            self.search_sort = SearchSort::Relevance;
            self.search_server_sort = SearchSort::Relevance;
        }
        window.focus(&self.search_focus);
        cx.notify();
    }

    pub fn open_eq_preset_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.eq_preset_input_open = !self.eq_preset_input_open;
        self.input_marked_range = None;
        self.input_select_all = false;
        if self.eq_preset_input_open {
            self.new_playlist_input_open = false;
            self.playlist_import_input_active = false;
            self.comment_input_active = false;
            window.focus(&self.inline_input_focus);
        } else {
            window.focus(&self.focus_handle);
        }
        cx.notify();
    }

    pub fn open_new_playlist_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_playlist_input_open = !self.new_playlist_input_open;
        self.input_marked_range = None;
        self.input_select_all = false;
        if self.new_playlist_input_open {
            self.eq_preset_input_open = false;
            self.playlist_import_bar_open = false;
            self.playlist_import_input_active = false;
            self.comment_input_active = false;
            window.focus(&self.inline_input_focus);
        } else {
            window.focus(&self.focus_handle);
        }
        cx.notify();
    }

    pub fn trigger_command_search(&mut self, cx: &mut Context<Self>) {
        let query = self.cmd_query.trim().to_string();
        self.cmd_search_seq = self.cmd_search_seq.wrapping_add(1);
        let seq = self.cmd_search_seq;

        if query.len() < 2 || parse_youtube_url(&query).is_some() {
            self.cmd_searching = false;
            self.cmd_loading_more = false;
            self.cmd_continuation = None;
            self.cmd_search_results.clear();
            if query.is_empty() {
                self.search_sort = SearchSort::Relevance;
                self.search_server_sort = SearchSort::Relevance;
            }
            cx.notify();
            return;
        }

        let target_server_sort = if self.search_sort.is_server_sort() {
            self.search_sort
        } else {
            SearchSort::Relevance
        };
        self.cmd_searching = true;
        self.cmd_loading_more = false;
        self.cmd_continuation = None;
        let music_only = self.cmd_music_only;
        let yt = self.services.yt.clone();
        let rt = Arc::clone(&self.services.runtime);
        self.ensure_tick_loop(cx);
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;

            let still_current = this
                .update(cx, |shell, _| shell.cmd_search_seq == seq)
                .unwrap_or(false);
            if !still_current {
                return;
            }

            let (tx, rx) = tokio::sync::oneshot::channel();
            rt.spawn(async move {
                let res = yt
                    .search_paged_with_sort(&query, music_only, target_server_sort, None)
                    .await;
                let _ = tx.send(res);
            });

            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.cmd_search_seq != seq {
                        return;
                    }
                    shell.cmd_searching = false;
                    if let Ok(page) = result {
                        let urls: Vec<String> = page
                            .items
                            .iter()
                            .filter_map(|i| i.thumbnail_url.clone())
                            .take(12)
                            .collect();
                        shell.search_server_sort = target_server_sort;
                        shell.cmd_search_results = page.items.into();
                        shell.cmd_continuation = page.continuation;
                        for u in urls {
                            shell.ensure_thumbnail(&u, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn load_more_command_search(&mut self, cx: &mut Context<Self>) {
        if self.cmd_searching || self.cmd_loading_more {
            return;
        }
        let Some(token) = self.cmd_continuation.clone() else {
            return;
        };
        let query = self.cmd_query.trim().to_string();
        if query.len() < 2 {
            return;
        }
        self.cmd_loading_more = true;
        self.ensure_tick_loop(cx);
        cx.notify();
        let seq = self.cmd_search_seq;
        let music_only = self.cmd_music_only;
        let server_sort = self.search_server_sort;
        let yt = self.services.yt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.services.runtime.spawn(async move {
            let res = yt
                .search_paged_with_sort(&query, music_only, server_sort, Some(&token))
                .await;
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    if shell.cmd_search_seq != seq {
                        return;
                    }
                    shell.cmd_loading_more = false;
                    if let Ok(page) = result {
                        let mut seen: HashSet<String> = shell
                            .cmd_search_results
                            .iter()
                            .map(|i| i.id.clone())
                            .collect();
                        let mut urls = Vec::new();
                        for item in page.items {
                            if seen.insert(item.id.clone()) {
                                if let Some(ref u) = item.thumbnail_url {
                                    if urls.len() < 8 {
                                        urls.push(u.clone());
                                    }
                                }
                                shell.cmd_search_results.push(item);
                            }
                        }
                        shell.cmd_continuation = page.continuation;
                        for u in urls {
                            shell.ensure_thumbnail(&u, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn dismiss_modals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_palette_open = false;
        self.about_open = false;
        self.settings_open = false;
        if !self.update_state.is_modal_locked() {
            self.update_modal_open = false;
        }
        self.sign_in_modal_open = false;
        self.account_popover_open = false;
        self.active_sort_popover = None;
        self.context_menu = None;
        self.video_hud_menu = None;
        self.download_menu_item = None;
        self.playlist_picker_item = None;
        self.eq_preset_input_open = false;
        self.new_playlist_input_open = false;
        self.playlist_import_bar_open = false;
        self.playlist_import_input_active = false;
        self.comment_input_active = false;
        self.input_marked_range = None;
        self.input_select_all = false;
        self.cmd_palette_spring.set_target(0.0);
        self.modal_spring.set_target(0.0);
        window.focus(&self.focus_handle);
        cx.notify();
    }

    fn active_input_text(&self) -> Option<&str> {
        if self.command_palette_open {
            Some(self.cmd_query.as_str())
        } else if self.eq_preset_input_open {
            Some(self.eq_preset_name_input.as_str())
        } else if self.new_playlist_input_open {
            Some(self.new_playlist_name_input.as_str())
        } else if self.playlist_import_input_active {
            Some(self.playlist_import_url_input.as_str())
        } else if self.comment_input_active {
            Some(self.comment_input_text.as_str())
        } else {
            None
        }
    }

    fn active_input_mut(&mut self) -> Option<(&mut String, usize, bool)> {
        if self.command_palette_open {
            Some((&mut self.cmd_query, 240, true))
        } else if self.eq_preset_input_open {
            Some((&mut self.eq_preset_name_input, 32, false))
        } else if self.new_playlist_input_open {
            Some((&mut self.new_playlist_name_input, 40, false))
        } else if self.playlist_import_input_active {
            Some((&mut self.playlist_import_url_input, 300, false))
        } else if self.comment_input_active {
            Some((&mut self.comment_input_text, 1000, false))
        } else {
            None
        }
    }

    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Keyboard navigation (↑ / ↓ / Enter / Esc) when custom GPUI Glass Context Menu is open
        if self.context_menu.is_some() {
            let key = event.keystroke.key.as_str();
            match key {
                "escape" => {
                    self.close_context_menu(cx);
                    cx.stop_propagation();
                    return;
                }
                "up" => {
                    let total = crate::context_menu::context_menu_row_count(self);
                    if let Some(ref mut cm) = self.context_menu {
                        if total > 0 {
                            cm.selected = if cm.selected == 0 {
                                total - 1
                            } else {
                                cm.selected - 1
                            };
                            cm.submenu = None;
                        }
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "down" => {
                    let total = crate::context_menu::context_menu_row_count(self);
                    if let Some(ref mut cm) = self.context_menu {
                        if total > 0 {
                            cm.selected = (cm.selected + 1) % total;
                            cm.submenu = None;
                        }
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "enter" => {
                    crate::context_menu::execute_selected_context_action(self, window, cx);
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }

        if !self.is_text_input_active() {
            return;
        }
        let ks = &event.keystroke;
        let key = ks.key.as_str();

        if key == "escape" {
            self.dismiss_modals(window, cx);
            cx.stop_propagation();
            return;
        }
        if ks.modifiers.platform && key == "k" {
            if self.command_palette_open {
                self.dismiss_modals(window, cx);
            } else {
                self.open_command_palette(None, window, cx);
            }
            cx.stop_propagation();
            return;
        }

        // Cmd/Ctrl+A select all
        if (ks.modifiers.platform || ks.modifiers.control) && key == "a" {
            self.input_select_all = true;
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Cmd/Ctrl+V paste (supports pasting YouTube URLs directly on macOS/Windows/Linux!)
        if (ks.modifiers.platform || ks.modifiers.control) && key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                let cleaned = text.replace(['\r', '\n'], " ");
                let trimmed = cleaned.trim();
                let had_select_all = self.input_select_all;
                let is_search = if let Some((buf, max_len, is_cmd)) = self.active_input_mut() {
                    if had_select_all {
                        buf.clear();
                    }
                    for ch in trimmed.chars() {
                        if buf.chars().count() < max_len {
                            buf.push(ch);
                        }
                    }
                    is_cmd
                } else {
                    false
                };
                self.input_select_all = false;
                self.input_marked_range = None;
                if is_search {
                    self.cmd_selected = 0;
                    self.trigger_command_search(cx);
                }
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Cmd/Ctrl+Backspace clear entire input
        if (ks.modifiers.platform || ks.modifiers.control) && key == "backspace" {
            let is_search = if let Some((buf, _, is_cmd)) = self.active_input_mut() {
                buf.clear();
                is_cmd
            } else {
                false
            };
            self.input_marked_range = None;
            self.input_select_all = false;
            if is_search {
                self.cmd_search_results.clear();
                self.cmd_selected = 0;
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Control keys (Backspace, Delete, Enter, Up, Down)
        match key {
            "backspace" | "delete" => {
                let had_select_all = self.input_select_all;
                let is_search = if let Some((buf, _, is_cmd)) = self.active_input_mut() {
                    if had_select_all {
                        buf.clear();
                    } else {
                        buf.pop();
                    }
                    is_cmd
                } else {
                    false
                };
                self.input_select_all = false;
                self.input_marked_range = None;
                if is_search {
                    self.cmd_selected = 0;
                    self.trigger_command_search(cx);
                }
                cx.stop_propagation();
                cx.notify();
            }
            "up" if self.command_palette_open => {
                self.cmd_selected = self.cmd_selected.saturating_sub(1);
                cx.stop_propagation();
                cx.notify();
            }
            "down" if self.command_palette_open => {
                let max_idx = if !self.cmd_search_results.is_empty() {
                    self.cmd_search_results.len().saturating_sub(1)
                } else {
                    8
                };
                self.cmd_selected = (self.cmd_selected + 1).min(max_idx);
                cx.stop_propagation();
                cx.notify();
            }
            "enter" => {
                if self.command_palette_open {
                    self.execute_command_palette_selection(window, cx);
                } else if self.eq_preset_input_open {
                    self.save_current_custom_eq_preset(window, cx);
                } else if self.new_playlist_input_open {
                    self.create_playlist_from_input(window, cx);
                } else if self.playlist_import_input_active {
                    self.import_youtube_playlist_from_input(window, cx);
                } else if self.comment_input_active {
                    self.submit_comment(window, cx);
                }
                cx.stop_propagation();
            }
            _ => {
                // Printable keys are delivered through native macOS `EntityInputHandler`
                // (`replace_text_in_range` / `replace_and_mark_text_in_range`) for full IME support.
                // Fallback only if neither focus handle is currently focused on non-IME paths.
                let ime_focused = self.search_focus.is_focused(window)
                    || self.inline_input_focus.is_focused(window)
                    || self.comment_input_focus.is_focused(window);
                if !ime_focused && !ks.modifiers.platform && !ks.modifiers.control {
                    if let Some(ref ch) = ks.key_char {
                        if !ch.chars().all(|c| c.is_control()) {
                            let had_select_all = self.input_select_all;
                            let is_search =
                                if let Some((buf, max_len, is_cmd)) = self.active_input_mut() {
                                    if had_select_all {
                                        buf.clear();
                                    }
                                    if buf.chars().count() < max_len {
                                        buf.push_str(ch);
                                    }
                                    is_cmd
                                } else {
                                    false
                                };
                            self.input_select_all = false;
                            if is_search {
                                self.cmd_selected = 0;
                                self.trigger_command_search(cx);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                }
            }
        }
    }

    pub fn execute_command_palette_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.cmd_query.trim().to_string();
        if parse_youtube_url(&query).is_some() {
            let mode = if self.cmd_selected == 1 {
                PlaybackMode::AudioStudio
            } else {
                self.mode_for_track_switch(PlaybackMode::CinemaVideo)
            };
            self.dismiss_modals(window, cx);
            self.play_youtube_url(&query, mode, cx);
            return;
        }

        if !self.cmd_search_results.is_empty() {
            let order = sort_media_indices_by_search(&self.cmd_search_results, self.search_sort);
            let idx = self.cmd_selected.min(order.len() - 1);
            if let Some(item) = order
                .get(idx)
                .and_then(|&orig_idx| self.cmd_search_results.get(orig_idx))
                .cloned()
            {
                let default_mode = if item.is_music || self.cmd_music_only {
                    PlaybackMode::AudioStudio
                } else {
                    PlaybackMode::CinemaVideo
                };
                let mode = self.mode_for_track_switch(default_mode);
                self.dismiss_modals(window, cx);
                self.play_item(item, mode, true, cx);
                return;
            }
        }

        // If user typed a search query and hit Enter before results arrived, search immediately
        if !query.is_empty() {
            self.trigger_command_search(cx);
            return;
        }

        // Quick action execution when query is empty
        let idx = self.cmd_selected;
        self.dismiss_modals(window, cx);
        match idx {
            0 => self.morph_playback_mode(cx),
            1 => self.cycle_visualizer(cx),
            2 => {
                self.set_visualizer_mode(VisualizerMode::Pulse, cx);
                if self.current_item.is_some() {
                    self.set_playback_mode(PlaybackMode::AudioStudio, cx);
                    self.navigate(ActiveRoute::Stage, cx);
                }
            }
            3 => self.toggle_atmosphere(cx),
            4 => self.open_local_file_dialog(cx),
            5 => self.toggle_mic(cx),
            6 => self.toggle_pip_window(cx),
            7 => self.toggle_inspector(cx),
            _ => self.open_settings_modal(None, cx),
        }
    }

    // -------------------------------------------------------------------------
    // Real-Time 120Hz Spring + Video + Audio Tick Loop with True 0 FPS Idle Gating
    // -------------------------------------------------------------------------

    /// Returns `true` only when there is live motion, playback, active async work, or visible
    /// marquee/orb animation. When `false`, the timer exits completely (`0` wakeups, `0%` GPU).
    pub fn needs_live_tick(&self) -> bool {
        self.has_active_ui_animations()
            || self.vector_viz_settling
            || (self.has_visible_loading_animation() && !self.is_reduced_motion())
            || self
                .context_menu
                .as_ref()
                .is_some_and(|m| m.opened_at.elapsed() < Duration::from_millis(160))
            || self.snapshot.is_playing
            || self.snapshot.mic_active
            || self.is_resolving_stream
            || self.active_downloads_count() > 0
            || self.is_text_input_active()
            || self.sponsor_toast.is_some()
            || self.status_notice.is_some()
            || self.pip_window.is_some()
            || (self.current_item.is_some() && self.snapshot.state == PlaybackState::Buffering)
            || (self.settings.marquee_enabled
                && self.window_is_active
                && self.route == ActiveRoute::Stage
                && self.eco_policy != EcoRenderPolicy::Suspended0Fps
                && self.snapshot.is_playing
                && !self.stage_title_hovered
                && self
                    .current_item
                    .as_ref()
                    .is_some_and(|i| i.title.chars().count() > 26))
    }

    /// Wake the background animation/playback tick loop on demand (no-op if already running).
    pub fn ensure_tick_loop(&mut self, cx: &mut Context<Self>) {
        if self.tick_running || !self.needs_live_tick() {
            return;
        }
        self.tick_running = true;
        self.last_tick_at = Instant::now();

        cx.spawn(async move |this, cx| {
            loop {
                let next_interval = this
                    .update(cx, |shell, _| {
                        if !shell.needs_live_tick() {
                            shell.tick_running = false;
                            None
                        } else {
                            Some(shell.desired_tick_interval_ms())
                        }
                    })
                    .unwrap_or(None);

                let Some(interval_ms) = next_interval else {
                    break;
                };

                cx.background_executor()
                    .timer(Duration::from_millis(interval_ms))
                    .await;

                let alive = this
                    .update(cx, |shell, cx| {
                        shell.on_tick(cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn target_cinema_hud_opacity(&self) -> f32 {
        let cinema_whisper = self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::CinemaVideo
            && self.snapshot.is_playing
            && !self.capsule_hovered
            && !self.appbar_hovered
            && !self.video_hud_hovered
            && self.video_hud_menu.is_none()
            && !self.scrubber_dragging
            && !self.volume_dragging
            && self.context_menu.is_none()
            && self.last_pointer_activity.elapsed() >= Duration::from_secs(3);
        if cinema_whisper {
            0.24
        } else {
            1.0
        }
    }

    /// Target opacity (`1.0` visible / `0.0` crystal-clear film) for the Apple TV+ / IINA
    /// On-Video Hover Glass HUD controls (`2.5s` stillness auto-fade, instant hide on outside click,
    /// and clean fade-out on pointer leave) (#176, #217).
    pub fn target_video_hud_opacity(&self) -> f32 {
        compute_video_hud_target_opacity(VideoHudOpacityInputs {
            on_cinema_stage: self.route == ActiveRoute::Stage
                && self.playback_mode == PlaybackMode::CinemaVideo,
            dismissed: self.video_hud_dismissed,
            menu_open: self.video_hud_menu.is_some(),
            hud_hovered: self.video_hud_hovered,
            scrubber_dragging: self.scrubber_dragging,
            surface_hovered: self.video_surface_hovered,
            video_fullscreen: self.video_fullscreen,
            is_playing: self.snapshot.is_playing,
            is_loading: self.is_stage_video_loading(),
            pointer_recent: self.last_video_pointer_activity.elapsed()
                < Duration::from_millis(2500),
        })
    }

    pub fn note_pointer_activity(&mut self, cx: &mut Context<Self>) {
        self.last_pointer_activity = Instant::now();
        self.cinema_hud_spring
            .set_target(self.target_cinema_hud_opacity());
        self.video_hud_opacity
            .set_target(self.target_video_hud_opacity());
        if self.cinema_hud_spring.is_animating() || self.video_hud_opacity.is_animating() {
            self.ensure_tick_loop(cx);
            cx.notify();
        }
    }

    pub fn note_pointer_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.last_pointer_activity = Instant::now();
        let (mut notify, mut glow_moved) = (false, false);
        self.cinema_hud_spring
            .set_target(self.target_cinema_hud_opacity());
        self.video_hud_opacity
            .set_target(self.target_video_hud_opacity());
        if self.cinema_hud_spring.is_animating() || self.video_hud_opacity.is_animating() {
            self.ensure_tick_loop(cx);
            notify = true;
        }
        let allow_glow = self.glass_t > 0.01
            && self.settings.cinematic_lighting
            && !matches!(
                self.eco_policy,
                EcoRenderPolicy::Eco30Fps | EcoRenderPolicy::Suspended0Fps
            );
        if allow_glow {
            let moved = self
                .pointer_pos
                .map(|prev| {
                    let dx = f32::from(pos.x) - f32::from(prev.x);
                    let dy = f32::from(pos.y) - f32::from(prev.y);
                    dx * dx + dy * dy >= 9.0
                })
                .unwrap_or(true);
            if moved {
                self.pointer_pos = Some(pos);
                glow_moved = true;
            }
        } else if self.pointer_pos.is_some() {
            self.pointer_pos = None;
            glow_moved = true;
        }
        if notify {
            cx.notify();
        } else if glow_moved {
            self.notify_live(cx);
        }
    }

    /// Width of the page between the rail and the inspector.
    pub fn content_width(&self) -> f32 {
        let inspector_w = if self.is_inspector_shown() {
            self.inspector_width_spring.value
        } else {
            0.0
        };
        (f32::from(self.view_size.width) - self.rail_width_spring.value - inspector_w).max(320.0)
    }

    pub fn is_inspector_shown(&self) -> bool {
        self.inspector_open || self.inspector_width_spring.value > 1.0
    }

    fn has_active_ui_animations(&self) -> bool {
        self.atmosphere_anim_start.is_some()
            || self.rail_width_spring.is_animating()
            || self.inspector_width_spring.is_animating()
            || self.cmd_palette_spring.is_animating()
            || self.modal_spring.is_animating()
            || self.atmo_pill_spring.is_animating()
            || self.stage_mode_spring.is_animating()
            || self.stage_viz_spring.is_animating()
            || self.inspector_tab_spring.is_animating()
            || self.settings_tab_spring.is_animating()
            || self.hero_aura_spring.is_animating()
            || self.hero_transition_start.is_some()
            || self.hero_dot_springs.iter().any(|s| s.is_animating())
            || self.stage_morph_spring.is_animating()
            || self.viz_fade_start.is_some()
            || self.eq_display_gains.iter().any(|s| s.is_animating())
            || self.preamp_display_spring.is_animating()
            || self.play_press_spring.is_animating()
            || self.lyrics_stage.borrow().is_animating()
            || self.route_enter_start.is_some()
            || self.vinyl_angular_vel.is_animating()
            || self.cinema_hud_spring.is_animating()
            || (self.cinema_hud_spring.value - self.target_cinema_hud_opacity()).abs() > 0.005
            || self.video_hud_opacity.is_animating()
            || (self.video_hud_opacity.value - self.target_video_hud_opacity()).abs() > 0.005
            || self.video_hud_ripple.is_some()
    }

    fn desired_tick_interval_ms(&self) -> u64 {
        let audio_live = self.snapshot.is_playing || self.snapshot.mic_active;
        let on_stage_wgpu_shader = self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::AudioStudio
            && self.visualizer_mode.uses_wgpu_shader()
            && audio_live;
        let on_stage_vector = self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::AudioStudio
            && self.visualizer_mode.is_vector_instrument()
            && (audio_live || self.vector_viz_settling);
        let on_stage_lyrics =
            self.is_lyrics_scene_live() && self.lyrics_stage.borrow().is_on_screen();
        let on_stage_video = self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::CinemaVideo
            && (self.snapshot.is_playing
                || (self.current_item.is_some()
                    && self.snapshot.state == PlaybackState::Buffering));
        let pip_live = self.pip_window.is_some() && audio_live;
        let on_stage_active = on_stage_wgpu_shader
            || on_stage_vector
            || on_stage_lyrics
            || on_stage_video
            || (pip_live && self.route == ActiveRoute::Stage);
        let marquee_active = self.settings.marquee_enabled
            && self.route == ActiveRoute::Stage
            && self.eco_policy != EcoRenderPolicy::Suspended0Fps
            && self.snapshot.is_playing
            && !self.stage_title_hovered
            && self
                .current_item
                .as_ref()
                .is_some_and(|i| i.title.chars().count() > 26);

        let loading_tick_ms = compute_loading_tick_interval_ms(
            self.has_visible_loading_animation(),
            self.window_is_active,
            self.eco_policy,
        );
        let interval = compute_adaptive_tick_interval_ms(
            self.has_active_ui_animations(),
            self.window_is_active || pip_live || on_stage_video || on_stage_lyrics,
            on_stage_active,
            audio_live,
            marquee_active,
            self.is_text_input_active(),
            self.active_downloads_count() > 0 || self.is_resolving_stream,
            self.eco_policy,
        );
        // This loop also answers the buttons of the PiP window, so it keeps up with that window's
        // 30 Hz even on pages that repaint less often.
        let interval = if pip_live { interval.min(33) } else { interval };
        // Cinema Video Stage polls at 8ms (120Hz phase-lock when focused, 16ms when unfocused
        // split-screen) so 24/25/30fps frames land on the exact next VSync without 16ms beat judder;
        // `on_tick` only repaints when `frame.generation` advances (#428).
        // Editorial Loading Animations run at 60Hz (16ms focused) / 30Hz (33ms unfocused or Eco30Fps)
        // strictly while visible — dropping to 0Hz/0% CPU the instant loading settles (#414, #427, #437).
        if on_stage_video && !self.has_active_ui_animations() {
            if self.window_is_active {
                interval.min(8)
            } else {
                16
            }
        } else if let Some(load_ms) =
            loading_tick_ms.filter(|_| !on_stage_wgpu_shader && !self.has_active_ui_animations())
        {
            load_ms
        } else if (on_stage_vector || on_stage_lyrics) && !self.has_active_ui_animations() {
            interval.max(if self.window_is_active { 16 } else { 33 })
        } else {
            interval
        }
    }

    /// `true` while the Lyrics scene shows a running synced track, so the word fill has to advance
    /// every frame. An unfocused window counts: lyrics are often kept open beside other work.
    fn is_lyrics_scene_live(&self) -> bool {
        self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::AudioStudio
            && self.visualizer_mode == VisualizerMode::Lyrics
            && self.snapshot.is_playing
            && !self.lyrics.is_empty()
    }

    fn on_tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick_at).as_secs_f32().clamp(0.001, 0.05);
        self.last_tick_at = now;
        // `live` changes show only in elements built every frame; `dirty` ones also reach the panes.
        let (mut dirty, mut live) = (false, false);

        // 1. Advance 520ms cubic-bezier Tri-Atmosphere optical morph (atmosphere_t + glass_t)
        if let Some(start) = self.atmosphere_anim_start {
            let elapsed = start.elapsed().as_secs_f32() * 1000.0;
            let raw = (elapsed / OPTICS_ATMOSPHERE_MS as f32).clamp(0.0, 1.0);
            let eased = cubic_bezier_optics(raw);
            let target = self.atmosphere_target_t;
            let g_target = self.glass_target_t;
            self.atmosphere_t =
                self.atmosphere_anim_from + (target - self.atmosphere_anim_from) * eased;
            self.glass_t = self.glass_anim_from + (g_target - self.glass_anim_from) * eased;
            if raw >= 1.0 {
                self.atmosphere_t = target;
                self.glass_t = g_target;
                self.atmosphere_anim_start = None;
            }
            dirty = true;
        }

        // 2. Advance 120Hz Apple ProMotion Liquid Spring physics across all 5 animation groups (#158)
        if self.rail_width_spring.step(dt) {
            dirty = true;
        }
        if self.inspector_width_spring.step(dt) {
            dirty = true;
        }
        if self.cmd_palette_spring.step(dt) {
            dirty = true;
        }
        if self.modal_spring.step(dt) {
            dirty = true;
        }
        if self.atmo_pill_spring.step(dt) {
            dirty = true;
        }
        if self.stage_mode_spring.step(dt) {
            dirty = true;
        }
        if self.stage_viz_spring.step(dt) {
            dirty = true;
        }
        if self.inspector_tab_spring.step(dt) {
            dirty = true;
        }
        if self.settings_tab_spring.step(dt) {
            dirty = true;
        }
        if let Some(hero_rgb) = self.current_watch_hero_dominant_rgb() {
            self.hero_aura_spring.set_target(hero_rgb);
        }
        if self.hero_aura_spring.step(dt) {
            dirty = true;
        }
        for dot in &mut self.hero_dot_springs {
            if dot.step(dt) {
                dirty = true;
            }
        }
        if let Some(start) = self.hero_transition_start {
            if start.elapsed() >= Duration::from_millis(320) {
                self.hero_transition_start = None;
            }
            dirty = true;
        }
        if self.stage_morph_spring.step(dt) {
            dirty = true;
        }
        if let Some(start) = self.viz_fade_start {
            if start.elapsed() >= Duration::from_millis(260) {
                self.viz_fade_start = None;
            }
            dirty = true;
        }
        for eq_s in &mut self.eq_display_gains {
            if eq_s.step(dt) {
                dirty = true;
            }
        }
        if self.preamp_display_spring.step(dt) {
            dirty = true;
        }
        if self.play_press_spring.step(dt) {
            dirty = true;
        }
        // Inspector Lyrics auto-scroll
        if let Some(active_idx) = self.active_lyric_index() {
            if self.inspector_open
                && self.inspector_tab == InspectorTab::Lyrics
                && self.last_auto_scrolled_lyric != Some(active_idx)
            {
                self.last_auto_scrolled_lyric = Some(active_idx);
                let target_y = (active_idx as f32 * 38.0 - 150.0).max(0.0);
                self.inspector_scroll
                    .set_offset(point(px(0.0), px(-target_y)));
            }
        }
        if self.lyrics_stage.borrow().is_animating() {
            live = true;
        }
        if let Some(start) = self.route_enter_start {
            if start.elapsed() >= Duration::from_millis(360) {
                self.route_enter_start = None;
            }
            dirty = true;
        }

        // Editorial Loading Animations (`60 Hz` focused / `30 Hz` unfocused split-screen strictly while
        // loading is visible; drops immediately to `0 Hz / 0% CPU` once settled) (#414, #427, #437).
        if self.has_visible_loading_animation() && !self.is_reduced_motion() {
            self.loading_anim_phase = (self.loading_anim_phase + dt * 1.12).rem_euclid(1.0);
            dirty = true;
        }

        // Focused blinking caret flips every 500ms; Stage marquee ticks only on Stage (#398)
        if self.is_text_input_active() {
            let bucket = (self.shader_start.elapsed().as_millis() / 500) as u64;
            if bucket != self.last_caret_bucket {
                self.last_caret_bucket = bucket;
                dirty = true;
            }
        }
        if self.settings.marquee_enabled
            && self.window_is_active
            && self.route == ActiveRoute::Stage
            && self.snapshot.is_playing
            && !self.stage_title_hovered
            && self.eco_policy != EcoRenderPolicy::Suspended0Fps
            && self
                .current_item
                .as_ref()
                .is_some_and(|i| i.title.chars().count() > 26)
        {
            live = true;
        }

        // 3. Refresh player snapshot, live FFT metrics & Cinema Video frame availability
        let prev_playing = self.snapshot.is_playing;
        let prev_state = self.snapshot.state;
        self.snapshot = self.services.media.snapshot();
        self.playback_speed = self.snapshot.playback_speed;
        self.sync_media_resource_gates();
        self.metrics = self.services.media.latest_metrics();

        let audio_live = self.snapshot.is_playing || self.snapshot.mic_active;
        let on_stage_viz = self.window_is_active
            && self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::AudioStudio
            && self.visualizer_mode != VisualizerMode::Lyrics
            && audio_live;
        // The PiP window repaints itself; this one only follows while it shows a scene too.
        let pip_live = self.pip_window.is_some() && self.route == ActiveRoute::Stage && audio_live;

        // Vector instruments keep peaks, history and wavefronts between frames. Once paused they
        // ease to rest and stop requesting repaints; until then `on_stage_viz` asks for them.
        let vector_changing = self.window_is_active
            && self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::AudioStudio
            && self.visualizer_mode.is_vector_instrument()
            && self.vector_viz.borrow_mut().step(
                self.visualizer_mode,
                &self.metrics,
                dt,
                audio_live,
            );
        self.vector_viz_settling = vector_changing && !audio_live;
        if self.vector_viz_settling || self.is_lyrics_scene_live() {
            live = true;
        }

        // Smooth Ambient Cinema Aura EMA (video aura in Cinema Video, subtle harmonic tint per track otherwise)
        let target_aura =
            if self.route == ActiveRoute::Stage && self.playback_mode == PlaybackMode::CinemaVideo {
                self.services.media.ambient_aura_rgb()
            } else if let Some(item) = self.current_item.as_ref() {
                let hash = item
                    .id
                    .bytes()
                    .fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
                const ACOUSTIC_AURAS: [[f32; 3]; 5] = [
                    [0.24, 0.34, 0.72], // electric indigo
                    [0.72, 0.28, 0.16], // warm ember
                    [0.54, 0.24, 0.56], // twilight orchid
                    [0.16, 0.52, 0.48], // deep teal aurora
                    [0.64, 0.36, 0.22], // amber bronze
                ];
                ACOUSTIC_AURAS[(hash as usize) % ACOUSTIC_AURAS.len()]
            } else {
                [0.20, 0.24, 0.34]
            };
        let aura_alpha = (dt * 5.0).clamp(0.03, 0.30);
        for (smooth, target) in self.aura_rgb_smooth.iter_mut().zip(target_aura.iter()) {
            *smooth += (*target - *smooth) * aura_alpha;
        }
        // Poll live Cinema Video frame generation even when unfocused (split-screen playback),
        // repainting strictly when `frame.generation` advances (#428).
        if self.route == ActiveRoute::Stage && self.playback_mode == PlaybackMode::CinemaVideo {
            if let Some(frame) = self.services.media.latest_video_frame() {
                if frame.generation != self.video_frame_gen {
                    live = true;
                }
            }
        }

        // Smooth spinning Vinyl Disc inertial spring (~14s/rev playing, smooth coast to 0 on pause).
        // Steady-state rotation forces repaints strictly on the Stage; off-Stage browse refreshes
        // cleanly with the throttled 4Hz transport cadence (#398, #405).
        let target_omega = if self.snapshot.is_playing {
            std::f32::consts::TAU / 14.0
        } else {
            0.0
        };
        self.vinyl_angular_vel.set_target(target_omega);
        let vinyl_spring_moving = self.vinyl_angular_vel.step(dt);
        if vinyl_spring_moving {
            live = true;
        }
        if self.vinyl_angular_vel.value > 0.001 {
            self.vinyl_angle_rad = (self.vinyl_angle_rad + self.vinyl_angular_vel.value * dt)
                .rem_euclid(std::f32::consts::TAU);
            if on_stage_viz || pip_live {
                live = true;
            }
        }

        // Cinema Auto-Fade Whisper Mode (120Hz critically-damped spring between 1.0 <-> 0.24)
        self.cinema_hud_spring
            .set_target(self.target_cinema_hud_opacity());
        if self.cinema_hud_spring.step(dt) {
            dirty = true;
        }

        // Apple TV+ / IINA On-Video Hover Glass HUD Auto-Fade (1.0 <-> 0.0 after 2.5s stillness)
        self.video_hud_opacity
            .set_target(self.target_video_hud_opacity());
        if self.video_hud_opacity.step(dt) {
            dirty = true;
        }
        if let Some((_, ts)) = self.video_hud_ripple {
            if ts.elapsed() >= Duration::from_millis(420) {
                self.video_hud_ripple = None;
            }
            dirty = true;
        }

        if self.snapshot.is_playing || self.snapshot.mic_active {
            self.paused_since = None;
            if on_stage_viz || pip_live {
                live = true;
            }
        } else if prev_playing && !self.snapshot.is_playing {
            self.paused_since = Some(Instant::now());
            dirty = true;
        }

        // Track continuous playback duration so genuine plays clear retry/circuit-breaker state (#391)
        if self.snapshot.state == PlaybackState::Playing && self.snapshot.is_playing {
            let started = *self.track_play_started_at.get_or_insert_with(Instant::now);
            if started.elapsed() >= Duration::from_secs(3) {
                self.consecutive_short_ends = 0;
                self.stream_error_retry_video_id = None;
                self.stream_error_retry_count = 0;
            }
        }

        // Strict dirty gating (#398, #405): unfocused windows repaint ONLY on state transitions;
        // active off-Stage browse routes repaint at the 4 Hz of their tick. The audio clock moves in
        // whole buffers, so a 250 ms tick can see it advance a little less than that.
        if self.snapshot.state != prev_state || self.snapshot.is_playing != prev_playing {
            dirty = true;
        }
        if self.window_is_active
            && (self.snapshot.position_sec - self.last_rendered_pos_sec).abs() >= 0.2
        {
            live = true;
        }

        // 4. SponsorBlock auto-skip (honoring selected categories in AppSettings)
        if self.sponsorblock_enabled && self.snapshot.is_playing && !self.sponsors.is_empty() {
            let pos = self.snapshot.position_sec;
            if let Some(seg) = self
                .sponsors
                .iter()
                .find(|s| {
                    pos >= s.start_sec
                        && pos < s.end_sec - 0.5
                        && !self.skipped_sponsor_uuids.contains(&s.uuid)
                        && (self.settings.sponsorblock_categories.is_empty()
                            || self.settings.sponsorblock_categories.contains(&s.category))
                })
                .cloned()
            {
                self.skipped_sponsor_uuids.insert(seg.uuid.clone());
                self.services.media.seek(seg.end_sec);
                macos_window::trigger_haptic_alignment();
                self.sponsor_toast = Some(SponsorToast {
                    label: seg.category.label().to_string(),
                    skipped_from_sec: seg.start_sec,
                    skipped_duration_sec: (seg.end_sec - seg.start_sec).max(0.0),
                    created_at: Instant::now(),
                });
                self.push_island_activity(IslandLiveActivity::SponsorSkipped {
                    label: seg.category.label().to_string(),
                    skipped_duration_sec: (seg.end_sec - seg.start_sec).max(0.0),
                });
                dirty = true;
            }
        }

        if let Some(ref toast) = self.sponsor_toast {
            if toast.created_at.elapsed() >= Duration::from_secs(4) {
                self.sponsor_toast = None;
                dirty = true;
            }
        }
        if let Some(ref notice) = self.status_notice {
            if notice.created_at.elapsed() >= Duration::from_secs(3) {
                self.status_notice = None;
                dirty = true;
            }
        }

        // 4b. Surface media decode errors cleanly + automatic YouTube stream recovery (up to 2
        //     cache + visitorData rotations, preserving mid-track position). NEVER auto-advance!
        const MAX_STREAM_ERROR_AUTO_RETRIES: u8 = 2;
        if !self.is_resolving_stream
            && prev_state != PlaybackState::Error
            && self.snapshot.state == PlaybackState::Error
        {
            let resume_pos =
                (self.snapshot.position_sec > 2.0).then_some(self.snapshot.position_sec);
            let retry_target = self.current_item.as_ref().and_then(|item| {
                let vid = item.source.youtube_id()?.to_string();
                let used = if self.stream_error_retry_video_id.as_deref() == Some(vid.as_str()) {
                    self.stream_error_retry_count
                } else {
                    0
                };
                if used < MAX_STREAM_ERROR_AUTO_RETRIES {
                    Some((item.clone(), vid, used + 1))
                } else {
                    None
                }
            });
            if let Some((item, vid, attempt)) = retry_target {
                let safe_err = self
                    .snapshot
                    .error
                    .as_deref()
                    .map(redact_urls_for_ui)
                    .unwrap_or_default();
                tracing::warn!(
                    video_id = %vid,
                    attempt,
                    resume_pos = ?resume_pos,
                    err = %safe_err,
                    "Media decode errored; invalidating cached stream & visitorData and retrying"
                );
                self.stream_error_retry_video_id = Some(vid.clone());
                self.stream_error_retry_count = attempt;
                self.services.yt.invalidate_cached_stream(&vid);
                let mode = self.playback_mode;
                let open_stage = self.route == ActiveRoute::Stage;
                self.start_play_item_at(item, mode, open_stage, resume_pos, cx);
                dirty = true;
            } else {
                let raw_err = self
                    .snapshot
                    .error
                    .as_deref()
                    .map(redact_urls_for_ui)
                    .filter(|m| !m.trim().is_empty())
                    .unwrap_or_else(|| "Unable to play this stream.".to_string());
                tracing::warn!(err = %raw_err, "Media playback stopped with error");
                let friendly = format_user_playback_error(&raw_err, self.settings.language);
                self.playback_error = Some(friendly.clone());
                self.set_notice_kind(NoticeKind::Error, friendly, cx);
                dirty = true;
            }
        }

        // 5. Loop active track cleanly OR auto-advance queue / Smart Autoplay ONLY on a genuine
        //    Playing -> Ended transition with short-end circuit breaker (#248, #391).
        let elapsed_playing_sec = self
            .track_play_started_at
            .map(|t| t.elapsed().as_secs_f64());
        match evaluate_auto_advance_on_end(
            self.is_resolving_stream,
            prev_state,
            self.snapshot.state,
            self.playback_error.is_some(),
            self.effective_duration_sec(),
            elapsed_playing_sec,
            &mut self.consecutive_short_ends,
        ) {
            AutoAdvanceDecision::Ignore => {}
            AutoAdvanceDecision::HaltShortEndCircuitBreaker => {
                let msg = self.strings().err_playback_short_end_paused.to_string();
                tracing::warn!(
                    consecutive_short_ends = self.consecutive_short_ends,
                    "Playback paused after repeated premature stream endings"
                );
                self.playback_error = Some(msg.clone());
                self.set_notice_kind(NoticeKind::Error, msg, cx);
                dirty = true;
            }
            AutoAdvanceDecision::Advance => {
                let saved_short_ends = self.consecutive_short_ends;
                match resolve_track_end_action(
                    self.repeat_mode,
                    self.shuffle_enabled,
                    self.queue.len(),
                    self.queue_index,
                    self.autoplay_enabled,
                ) {
                    TrackEndAction::LoopCurrent => {
                        self.track_play_started_at = None;
                        self.seek_to(0.0, cx);
                        self.services.media.play();
                        self.paused_since = None;
                        self.snapshot = self.services.media.snapshot();
                        dirty = true;
                    }
                    TrackEndAction::PlayQueueIndex(next_idx) => {
                        if let Some(item) = self.queue.get(next_idx).cloned() {
                            self.queue_index = Some(next_idx);
                            let mode = self.playback_mode;
                            self.play_item(item, mode, self.route == ActiveRoute::Stage, cx);
                            self.consecutive_short_ends = saved_short_ends;
                            dirty = true;
                        }
                    }
                    TrackEndAction::WrapRepeatAll { .. } => {
                        self.wrap_repeat_all_and_play(cx);
                        self.consecutive_short_ends = saved_short_ends;
                        dirty = true;
                    }
                    TrackEndAction::TryAutoplay => {
                        if self.try_autoplay_handoff(cx) {
                            self.consecutive_short_ends = saved_short_ends;
                            dirty = true;
                        }
                    }
                    TrackEndAction::Stop => {}
                }
            }
        }

        // 6. Persist waveform peaks & resume timestamp to SQLite periodically
        if let Some(ref item) = self.current_item {
            if self.saved_peaks_for_id.as_deref() != Some(&item.id) {
                let live_peaks = self.services.media.waveform_peaks();
                if !live_peaks.is_empty() {
                    self.cached_peaks = Arc::from(live_peaks.clone());
                    let _ = self.services.store.save_waveform_peaks(&item.id, &live_peaks);
                    self.saved_peaks_for_id = Some(item.id.clone());
                    dirty = true;
                }
            }
            if self.snapshot.is_playing
                && self.last_history_persist.elapsed() >= Duration::from_secs(5)
            {
                let _ = self
                    .services
                    .store
                    .update_playback_position(&item.id, self.snapshot.position_sec);
                self.last_history_persist = Instant::now();
            }
            // Periodic cross-device watch progress sync (strictly no-op when Incognito / signed out / disabled)
            if self.snapshot.is_playing
                && self.active_account.is_some()
                && !self.incognito_mode
                && self.settings.two_way_sync_history
                && self.last_remote_progress_report.elapsed() >= Duration::from_secs(20)
            {
                if let Some(vid) = item.source.youtube_id().map(ToString::to_string) {
                    let pos = self.snapshot.position_sec;
                    let dur = self.effective_duration_sec();
                    let yt = self.services.yt.clone();
                    self.services.runtime.spawn(async move {
                        let _ = yt.report_playback_progress(&vid, pos, dur).await;
                    });
                    self.last_remote_progress_report = Instant::now();
                }
            }
        }

        // 7. Refresh live downloads progress & notify Dynamic Island on newly completed downloads
        let changed_downloads = {
            let jobs = self.services.downloads.jobs_handle();
            let jobs = jobs.read();
            (*jobs != *self.downloads).then(|| jobs.clone())
        };
        if let Some(latest_downloads) = changed_downloads {
            for rec in &latest_downloads {
                if rec.status == DownloadStatus::Completed
                    && self.notified_completed_downloads.insert(rec.id.clone())
                {
                    self.push_island_activity(IslandLiveActivity::DownloadUpdate {
                        download_id: rec.id.clone(),
                        title: rec.title.clone(),
                        progress_01: 1.0,
                        completed: true,
                    });
                }
            }
            self.downloads = latest_downloads.into();
            dirty = true;
        }

        // 8. Handle requests from Floating PiP & System-Wide Dynamic Island windows
        if self.process_island_commands(cx) {
            dirty = true;
        }
        let (focus_stage, do_prev, do_next, do_morph, close_pip) = {
            let mut b = self.services.shared_bridge.write();
            let res = (
                std::mem::take(&mut b.request_focus_stage),
                std::mem::take(&mut b.request_prev),
                std::mem::take(&mut b.request_next),
                std::mem::take(&mut b.request_morph),
                std::mem::take(&mut b.request_close_pip),
            );
            b.atmosphere_t = self.atmosphere_t;
            b.playback_mode = self.playback_mode;
            b.visualizer_mode = self.visualizer_mode;
            b.vinyl_angle_rad = self.vinyl_angle_rad;
            b.aura_rgb = self.active_lighting_aura_rgb();
            b.video_fullscreen_active = self.is_video_fullscreen_active();
            b.lyrics.publish(&self.lyrics);
            b.lyrics_offset_sec = self.lyrics_offset_sec;
            b.queue = self.queue.clone();
            b.queue_index = self.queue_index;
            b.downloads = self.downloads.clone();
            b.repeat_mode = self.repeat_mode;
            b.shuffle_enabled = self.shuffle_enabled;
            res
        };
        if focus_stage {
            self.navigate(ActiveRoute::Stage, cx);
            self.restore_main_window(cx);
            dirty = true;
        }
        if do_prev {
            self.play_prev(cx);
            dirty = true;
        }
        if do_next {
            self.play_next(cx);
            dirty = true;
        }
        if do_morph {
            self.morph_playback_mode(cx);
            dirty = true;
        }
        if close_pip {
            self.pip_window = None;
            dirty = true;
        }

        // 9. Release offscreen GPU shader targets immediately when away from wgpu shaders,
        //    and tear down the full wgpu Device/Queue after 15s away or when unfocused (#402, #405)
        let needs_wgpu_stage = (self.window_is_active || self.pip_window.is_some())
            && self.route == ActiveRoute::Stage
            && self.playback_mode == PlaybackMode::AudioStudio
            && self.visualizer_mode.uses_wgpu_shader();
        if needs_wgpu_stage {
            self.wgpu_away_since = None;
        } else {
            self.services.shader_engine.release_targets();
            let away_since = *self.wgpu_away_since.get_or_insert_with(Instant::now);
            if !self.window_is_active || away_since.elapsed() >= Duration::from_secs(15) {
                self.services.shader_engine.release_device();
            }
        }

        // 10. Wire all 4 idle memory trim hooks after 20s unfocused or paused (#400, #402, #403, #405)
        let idle_long_enough = self
            .unfocused_since
            .is_some_and(|t| t.elapsed() >= Duration::from_secs(20))
            || self
                .paused_since
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(20));
        if idle_long_enough && !self.idle_caches_trimmed {
            self.idle_caches_trimmed = true;
            self.services.thumbnails.trim_idle_caches(20, 48, 2, 0);
            self.services.yt.trim_idle_caches();
            self.services.store.shrink_memory();
            if !needs_wgpu_stage {
                self.services.shader_engine.release_device();
            }
            dirty = true;
        }

        if live {
            let marks = self.transport_marks();
            if marks != self.recorded_marks {
                self.recorded_marks = marks;
                dirty = true;
            }
        }
        if dirty || live {
            self.last_rendered_pos_sec = self.snapshot.position_sec;
        }
        if dirty {
            cx.notify();
        } else if live {
            self.notify_live(cx);
        }
    }

    fn transport_marks(&self) -> TransportMarks {
        let pos = self.snapshot.position_sec;
        TransportMarks {
            second: pos as i64,
            chapter: self.current_item.as_ref().and_then(|item| {
                item.chapters.iter().position(|c| pos >= c.start_sec && pos < c.end_sec)
            }),
            lyric: self.active_lyric_index(),
            sleep_timer: self.snapshot.sleep_timer_remaining_sec.map(|sec| sec as i64),
            has_video: self.snapshot.has_video,
            volume: self.snapshot.volume.to_bits(),
        }
    }

    /// Synchronize the live video or lazy wgpu Metal shader `RenderImage` during render,
    /// dropping evicted thumbnail tiles and previous video/shader/crossfade tiles via `window.drop_image`
    /// for strictly bounded Metal VRAM (`0 MB` wgpu VRAM on Watch/Listen startup & shaderless scenes).
    pub fn update_stage_surfaces(&mut self, window: &mut Window) {
        // 1. Track window focus, gate FFT/video resources, sync Video Fullscreen & Hero aura (#217, #405)
        let was_active = self.window_is_active;
        self.window_is_active = window.is_window_active();
        if was_active && !self.window_is_active {
            self.unfocused_since = Some(Instant::now());
        } else if !was_active && self.window_is_active {
            self.unfocused_since = None;
            self.idle_caches_trimmed = false;
        }
        self.sync_media_resource_gates();
        if self.pending_exit_os_fullscreen {
            self.pending_exit_os_fullscreen = false;
            if window.is_fullscreen() {
                window.toggle_fullscreen();
            }
        }
        self.sync_video_fullscreen_with_os(window.is_fullscreen());
        if self.route == ActiveRoute::Watch && self.watch_filter != 4 {
            if let Some(hero_rgb) = self.current_watch_hero_dominant_rgb() {
                self.hero_aura_spring.set_target(hero_rgb);
            }
        }

        // 2. Drop LRU-evicted thumbnails & retired crossfade images out of GPUI's Metal atlas. One
        //    that a crossfade, drag ghost or other window still holds stays queued until it lets go,
        //    so its tile is neither pulled from under it nor leaked (#182).
        self.pending_drop_images
            .extend(self.services.thumbnails.drain_evicted());
        self.pending_drop_images.retain(|image| {
            let held = Arc::strong_count(image) > 1;
            if !held {
                let _ = window.drop_image(Arc::clone(image));
            }
            held
        });
        if self.hero_transition_start.is_none() && self.hero_prev_backdrop.is_some() {
            // Borrowed from `ThumbnailCache`; release Arc without dropping from atlas
            self.hero_prev_backdrop = None;
        }
        if self.viz_fade_start.is_none() && self.prev_shader_frame_slot.is_some() {
            replace_render_image_slot(window, &mut self.prev_shader_frame_slot, None);
        }

        if self.clear_video_slot_pending {
            self.clear_video_slot_pending = false;
            replace_shown_frame(window, &mut self.video_frame_slot, None);
        }

        if self.route != ActiveRoute::Stage {
            // Release cached shader RenderImage + wgpu offscreen textures whenever away from Stage
            if self.shader_frame_slot.is_some() {
                replace_render_image_slot(window, &mut self.shader_frame_slot, None);
            }
            if self.prev_shader_frame_slot.is_some() {
                replace_render_image_slot(window, &mut self.prev_shader_frame_slot, None);
            }
            self.services.shader_engine.release_targets();
            return;
        }

        if self.playback_mode == PlaybackMode::CinemaVideo {
            if self.shader_frame_slot.is_some() {
                replace_render_image_slot(window, &mut self.shader_frame_slot, None);
                self.services.shader_engine.release_targets();
            }
            if self.prev_shader_frame_slot.is_some() {
                replace_render_image_slot(window, &mut self.prev_shader_frame_slot, None);
            }
            if let Some(frame) = self.services.media.latest_video_frame() {
                if frame.generation != self.video_frame_gen || self.video_frame_slot.is_none() {
                    self.video_frame_gen = frame.generation;
                    replace_shown_frame(window, &mut self.video_frame_slot, Some(frame));
                }
            }
            return;
        }

        // Shaderless scenes (#162): 0 MB wgpu VRAM, drop any cached shader texture!
        if !self.visualizer_mode.uses_wgpu_shader() {
            if self.shader_frame_slot.is_some() {
                replace_render_image_slot(window, &mut self.shader_frame_slot, None);
            }
            self.services.shader_engine.release_targets();
            return;
        }

        // Audio Studio Mode: render lazy wgpu/Metal WGSL shader respecting EcoRenderPolicy & focus
        let idle_paused = !self.snapshot.is_playing
            && !self.snapshot.mic_active
            && self
                .paused_since
                .map(|t| t.elapsed() >= Duration::from_secs(5))
                .unwrap_or(false)
            && self.atmosphere_anim_start.is_none()
            && self.shader_frame_slot.is_some();

        let effective_policy = if idle_paused {
            self.services.shader_engine.release_targets();
            EcoRenderPolicy::Suspended0Fps
        } else if !self.window_is_active {
            EcoRenderPolicy::Eco30Fps
        } else {
            self.eco_policy
        };

        let Some(min_interval) = effective_policy.frame_interval_ms() else {
            return;
        };

        let needs_initial = self.shader_frame_slot.is_none();
        if !needs_initial
            && self.last_shader_render.elapsed() < Duration::from_millis(min_interval)
        {
            return;
        }

        // The frame fills the whole stage, so any other proportions would stretch it. The engine
        // bounds its size.
        let vp = window.viewport_size();
        let stage_w = (f32::from(vp.width)
            - self.rail_width_spring.value
            - self.inspector_width_spring.value)
            .max(320.0) as u32;
        let stage_h = (f32::from(vp.height) - APP_BAR_H).max(220.0) as u32;

        let dt = self
            .last_shader_render
            .elapsed()
            .as_secs_f32()
            .clamp(0.004, 0.1);
        self.last_shader_render = Instant::now();

        let seed = self
            .current_item
            .as_ref()
            .map(|i| scene_seed_from_id(&i.id))
            .unwrap_or(0.42);
        let dur = self.effective_duration_sec();
        let progress = if dur > 0.0 {
            (self.snapshot.position_sec / dur).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };

        let req = ShaderRenderRequest {
            mode: self.visualizer_mode,
            logical_width: stage_w,
            logical_height: stage_h,
            dpi_scale: window.scale_factor(),
            eco_policy: effective_policy,
            time_sec: self.shader_start.elapsed().as_secs_f32(),
            delta_time: dt,
            atmosphere_t: self.atmosphere_t,
            morph_t: 1.0,
            is_playing: self.snapshot.is_playing || self.snapshot.mic_active,
            playback_progress: progress,
            scene_seed: seed,
            track_palette: [SPARK_VIOLET_RGB, SPARK_EMBER_RGB, SPARK_ROSE_RGB],
            metrics: self.metrics,
        };

        // While sound drives the scene its frames come from the background renderer. The first frame
        // of a scene and every still one are rendered in place, so what stays up is always exact.
        let engine = &self.services.shader_engine;
        let next_img = if req.is_playing && self.window_is_active && !needs_initial {
            engine.stream_image(req)
        } else {
            engine.render_image(&req)
        };
        if let Some(next_img) = next_img {
            replace_render_image_slot(window, &mut self.shader_frame_slot, Some(next_img));
        }
    }
}

// -------------------------------------------------------------------------
// Native macOS `EntityInputHandler` (Full Latin + Vietnamese Telex/VNI IME)
// -------------------------------------------------------------------------

fn utf16_offset_to_utf8(s: &str, utf16_offset: usize) -> usize {
    let mut u8_pos = 0;
    let mut u16_pos = 0;
    for ch in s.chars() {
        if u16_pos >= utf16_offset {
            break;
        }
        u16_pos += ch.len_utf16();
        u8_pos += ch.len_utf8();
    }
    u8_pos
}

fn utf8_offset_to_utf16(s: &str, utf8_offset: usize) -> usize {
    let clamped = utf8_offset.min(s.len());
    let mut u16_pos = 0;
    for (idx, ch) in s.char_indices() {
        if idx >= clamped {
            break;
        }
        u16_pos += ch.len_utf16();
    }
    u16_pos
}

impl EntityInputHandler for ZefluxAppShell {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.active_input_text()?;
        let start = utf16_offset_to_utf8(text, range_utf16.start);
        let end = utf16_offset_to_utf8(text, range_utf16.end).max(start);
        actual_range.replace(utf8_offset_to_utf16(text, start)..utf8_offset_to_utf16(text, end));
        Some(text[start..end].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let text = self.active_input_text()?;
        let end = utf8_offset_to_utf16(text, text.len());
        let range = if self.input_select_all {
            0..end
        } else {
            end..end
        };
        Some(UTF16Selection {
            range,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let text = self.active_input_text()?;
        let r = self.input_marked_range.as_ref()?;
        Some(utf8_offset_to_utf16(text, r.start)..utf8_offset_to_utf16(text, r.end))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.input_marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let marked = self.input_marked_range.take();
        let select_all = std::mem::take(&mut self.input_select_all);
        let is_search = if let Some((buf, max_len, is_cmd)) = self.active_input_mut() {
            let range = if let Some(r16) = range_utf16 {
                let s = utf16_offset_to_utf8(buf, r16.start);
                let e = utf16_offset_to_utf8(buf, r16.end).max(s);
                s..e
            } else if let Some(m) = marked {
                m.start.min(buf.len())..m.end.min(buf.len())
            } else if select_all {
                0..buf.len()
            } else {
                buf.len()..buf.len()
            };
            let cleaned = new_text.replace(['\r', '\n'], "");
            let candidate = format!("{}{}{}", &buf[..range.start], cleaned, &buf[range.end..]);
            if candidate.chars().count() <= max_len {
                *buf = candidate;
            }
            is_cmd
        } else {
            false
        };

        if is_search {
            self.cmd_selected = 0;
            self.trigger_command_search(cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev_marked = self.input_marked_range.clone();
        let select_all = std::mem::take(&mut self.input_select_all);
        let (new_marked, is_search) =
            if let Some((buf, max_len, is_cmd)) = self.active_input_mut() {
                let range = if let Some(r16) = range_utf16 {
                    let s = utf16_offset_to_utf8(buf, r16.start);
                    let e = utf16_offset_to_utf8(buf, r16.end).max(s);
                    s..e
                } else if let Some(m) = prev_marked {
                    m.start.min(buf.len())..m.end.min(buf.len())
                } else if select_all {
                    0..buf.len()
                } else {
                    buf.len()..buf.len()
                };
                let cleaned = new_text.replace(['\r', '\n'], "");
                let candidate = format!("{}{}{}", &buf[..range.start], cleaned, &buf[range.end..]);
                let marked = if candidate.chars().count() <= max_len {
                    let start = range.start;
                    let end = start + cleaned.len();
                    *buf = candidate;
                    (!cleaned.is_empty()).then_some(start..end)
                } else {
                    None
                };
                (marked, is_cmd)
            } else {
                (None, false)
            };

        self.input_marked_range = new_marked;
        if is_search {
            self.cmd_selected = 0;
            self.trigger_command_search(cx);
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let text = self.active_input_text()?;
        Some(utf8_offset_to_utf16(text, text.len()))
    }
}

/// Validate that an external URL uses strict `http://` or `https://` scheme with no control chars
/// or whitespace, preventing macOS `open` flag injection or `file://`/`javascript:` abuse (#206).
pub fn validate_external_http_url(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.starts_with('-') {
        return None;
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.starts_with('.') {
        return None;
    }
    Some(trimmed)
}

/// Produce a clean, filesystem-safe filename stem for saving HD thumbnails (#199).
pub fn sanitize_filename_stem(title: &str, fallback_id: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in title.trim().chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
        if out.chars().count() >= 56 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        fallback_id.to_string()
    } else {
        trimmed
    }
}

fn default_downloads_dir() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    if let Some(h) = home {
        let dl = PathBuf::from(&h).join("Downloads");
        if dl.is_dir() {
            return dl;
        }
        return PathBuf::from(h);
    }
    std::env::temp_dir()
}

/// Pure inputs for computing On-Video Hover Glass HUD target opacity (`0.0` or `1.0`) (#217).
#[derive(Clone, Copy, Debug)]
pub struct VideoHudOpacityInputs {
    pub on_cinema_stage: bool,
    pub dismissed: bool,
    pub menu_open: bool,
    pub hud_hovered: bool,
    pub scrubber_dragging: bool,
    pub surface_hovered: bool,
    pub video_fullscreen: bool,
    pub is_playing: bool,
    pub is_loading: bool,
    pub pointer_recent: bool,
}

/// Pure tick-interval selector for visible loading animations (`16ms` focused / `33ms` unfocused
/// or `Eco30Fps` / `None` when settled or `Suspended0Fps` -> `0 Hz / 0% CPU`) (#427, #437).
pub fn compute_loading_tick_interval_ms(
    has_visible_loading: bool,
    window_is_active: bool,
    eco_policy: EcoRenderPolicy,
) -> Option<u64> {
    if !has_visible_loading || eco_policy == EcoRenderPolicy::Suspended0Fps {
        return None;
    }
    if window_is_active && eco_policy != EcoRenderPolicy::Eco30Fps {
        Some(16)
    } else {
        Some(33)
    }
}

/// Pure check for whether the Cinema Video Stage is actively loading (resolving, buffering, or
/// still waiting for the first decoded video frame even after audio has started playing) (#427).
pub fn compute_stage_video_loading(
    on_stage: bool,
    playback_mode: PlaybackMode,
    has_current_item: bool,
    has_playback_error: bool,
    is_resolving_stream: bool,
    playback_state: PlaybackState,
    has_video_frame: bool,
) -> bool {
    on_stage
        && playback_mode == PlaybackMode::CinemaVideo
        && has_current_item
        && !has_playback_error
        && (is_resolving_stream
            || playback_state == PlaybackState::Buffering
            || !has_video_frame)
}

/// Pure, deterministic HUD visibility rules (#217, #427):
/// - Outside Cinema Stage OR while Stage video is actively loading -> always `0.0` (never covers spinner!).
/// - Explicitly dismissed by clicking outside (with no popover open) -> immediately `0.0` (even paused).
/// - Popover open / HUD hovered / scrubbing -> always `1.0`.
/// - Pointer left video stage (windowed mode) -> `0.0` so controls fade out cleanly instead of lingering.
/// - Inside video stage or Video-Only Fullscreen -> visible when paused or within 2.5s of motion.
pub fn compute_video_hud_target_opacity(i: VideoHudOpacityInputs) -> f32 {
    if !i.on_cinema_stage || i.is_loading {
        return 0.0;
    }
    if i.dismissed && !i.menu_open {
        return 0.0;
    }
    if i.menu_open || i.hud_hovered || i.scrubber_dragging {
        return 1.0;
    }
    if !i.surface_hovered && !i.video_fullscreen {
        return 0.0;
    }
    if !i.is_playing || i.pointer_recent {
        1.0
    } else {
        0.0
    }
}

/// Pure OS-fullscreen synchronization guard for Video-Only Fullscreen (#217).
/// Returns `true` when it detects the user exited OS fullscreen via system gesture/menu bar
/// and automatically resets `video_fullscreen = false`.
pub fn sync_video_fullscreen_flags(
    video_fullscreen: &mut bool,
    saw_os_fs: &mut bool,
    os_is_fullscreen: bool,
) -> bool {
    if !*video_fullscreen {
        *saw_os_fs = false;
        return false;
    }
    if os_is_fullscreen {
        *saw_os_fs = true;
        return false;
    }
    if *saw_os_fs {
        *video_fullscreen = false;
        *saw_os_fs = false;
        return true;
    }
    false
}

/// Pick the next upcoming YouTube video ID to prefetch in the background (#343):
/// `queue[queue_index + 1]` first, else `autoplay_suggestions[0]` when at end of queue and Autoplay is ON.
pub fn resolve_next_prefetch_video_id(
    queue: &[MediaItem],
    queue_index: Option<usize>,
    autoplay_enabled: bool,
    autoplay_suggestions: &[MediaItem],
    current_video_id: Option<&str>,
) -> Option<String> {
    if let Some(idx) = queue_index {
        if let Some(next_item) = queue.get(idx + 1) {
            if let Some(vid) = next_item.source.youtube_id() {
                if current_video_id != Some(vid) {
                    return Some(vid.to_string());
                }
            }
        }
    }
    if autoplay_enabled {
        for item in autoplay_suggestions {
            if let Some(vid) = item.source.youtube_id() {
                if current_video_id != Some(vid) {
                    return Some(vid.to_string());
                }
            }
        }
    }
    None
}

/// Pre-compute deterministic 96-bar aesthetic waveform fallback once per track switch (0 per-frame trig, #398).
fn synthesize_fallback_peaks(item_id: &str) -> Vec<f32> {
    let seed = scene_seed_from_id(item_id);
    (0..96)
        .map(|i| {
            let x = i as f32 / 96.0;
            let env = (x * std::f32::consts::PI).sin().powf(0.45);
            let w1 = (x * 19.0 + seed * 12.0).sin() * 0.28;
            let w2 = (x * 43.0 + seed * 27.0).cos() * 0.18;
            let w3 = (x * 89.0 + seed * 7.0).sin() * 0.11;
            (0.24 + (0.48 + w1 + w2 + w3) * env).clamp(0.10, 0.96)
        })
        .collect()
}

/// Adaptive UI tick cadence (#348, #398, #405):
/// - `8ms` (`120Hz`) whenever springs/ripples/route transitions are active OR on active Stage WGSL shader
///   (respecting `EcoRenderPolicy` down to `16ms`/`33ms`).
/// - `250ms` (`4Hz`) when playing audio off-Stage on browse routes (`Watch`/`Listen`/`Library`/`Channel`)
///   with all springs settled (cuts off-Stage audio CPU from `33.3%` by ~8–10×!).
/// - `500ms` (`2Hz`) when playing audio in an unfocused/background window (`~0%` UI CPU while `cpal` plays);
///   `0 Hz` / parked via `needs_live_tick()` when paused & settled.
#[allow(clippy::too_many_arguments)]
pub fn compute_adaptive_tick_interval_ms(
    has_active_animations: bool,
    window_is_active: bool,
    on_stage_active: bool,
    is_audio_playing: bool,
    marquee_active: bool,
    text_input_active: bool,
    background_jobs_active: bool,
    eco_policy: EcoRenderPolicy,
) -> u64 {
    if has_active_animations {
        return if eco_policy == EcoRenderPolicy::Full120Fps {
            8
        } else {
            16
        };
    }
    if !window_is_active {
        return if is_audio_playing { 500 } else { 250 };
    }
    if on_stage_active {
        return eco_policy.frame_interval_ms().unwrap_or(33).max(8);
    }
    if marquee_active {
        return 42;
    }
    if is_audio_playing {
        return 250;
    }
    if text_input_active {
        return 120;
    }
    if background_jobs_active {
        return 120;
    }
    250
}

/// Pure Fisher-Yates track shuffle using xorshift64 (zero extra deps, zero panics) (#324).
pub fn shuffle_tracks_with_seed<T>(items: &mut [T], seed: u64) {
    let mut state = if seed == 0 {
        0x9e37_79b9_7f4a_7c15
    } else {
        seed
    };
    for i in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state as usize) % (i + 1);
        items.swap(i, j);
    }
}

/// Non-destructively snapshot `queue`, pin the active track at index `0`, and Fisher-Yates shuffle
/// the remaining tracks behind it so `Up Next` previews the live shuffled order (#434).
pub fn shuffle_queue_preserving_current(
    queue: &mut Vec<MediaItem>,
    queue_index: &mut Option<usize>,
    current_id: Option<&str>,
    seed: u64,
) -> Vec<MediaItem> {
    let original = queue.clone();
    if queue.is_empty() {
        return original;
    }
    let active_pos = (*queue_index)
        .filter(|&i| i < queue.len())
        .or_else(|| current_id.and_then(|cid| queue.iter().position(|it| it.id == cid)));
    if let Some(pos) = active_pos {
        let active = queue.remove(pos);
        if queue.len() > 1 {
            shuffle_tracks_with_seed(queue, seed);
        }
        queue.insert(0, active);
        *queue_index = Some(0);
    } else if queue.len() > 1 {
        shuffle_tracks_with_seed(queue, seed);
    }
    original
}

/// Restore `unshuffled` order seamlessly and re-locate the active track without interrupting playback (#434).
pub fn restore_unshuffled_queue(
    queue: &mut Vec<MediaItem>,
    queue_index: &mut Option<usize>,
    unshuffled: Vec<MediaItem>,
    current_id: Option<&str>,
) {
    *queue = unshuffled;
    *queue_index = current_id.and_then(|cid| queue.iter().position(|it| it.id == cid));
}

/// Re-shuffle `queue` when wrapping around under `RepeatMode::All + Shuffle`, guaranteeing
/// `queue[0].id != last_finished_id` whenever `queue.len() > 1` has another distinct track (#434).
pub fn reshuffle_queue_for_repeat_wrap(
    queue: &mut [MediaItem],
    last_finished_id: Option<&str>,
    seed: u64,
) {
    if queue.len() <= 1 {
        return;
    }
    shuffle_tracks_with_seed(queue, seed);
    if let Some(finished_id) = last_finished_id {
        if queue[0].id == finished_id {
            if let Some(alt_idx) = queue.iter().enumerate().skip(1).find_map(|(i, item)| {
                (item.id != finished_id).then_some(i)
            }) {
                queue.swap(0, alt_idx);
            }
        }
    }
}

/// Pure end-of-track playback transition matching Spotify / Apple Music semantics (#434).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackEndAction {
    LoopCurrent,
    PlayQueueIndex(usize),
    WrapRepeatAll { reshuffle: bool },
    TryAutoplay,
    Stop,
}

/// Determine the exact end-of-track transition for `(repeat, shuffle, queue, autoplay)` (#434):
/// - `RepeatMode::One`: loop current track from `0.0`.
/// - Mid-queue (`queue_index + 1 < queue_len`): advance to `queue_index + 1`.
/// - End of queue + `RepeatMode::All`: wrap to index `0` (OVERRIDING Autoplay; re-shuffles if Shuffle ON).
/// - End of queue + `RepeatMode::Off`: hand off to Autoplay if enabled, otherwise stop cleanly (no wrap).
pub fn resolve_track_end_action(
    repeat: RepeatMode,
    shuffle_enabled: bool,
    queue_len: usize,
    queue_index: Option<usize>,
    autoplay_enabled: bool,
) -> TrackEndAction {
    if repeat == RepeatMode::One {
        return TrackEndAction::LoopCurrent;
    }
    if let Some(next_idx) = queue_index.filter(|&i| i + 1 < queue_len).map(|i| i + 1) {
        return TrackEndAction::PlayQueueIndex(next_idx);
    }
    if repeat == RepeatMode::All && queue_len > 0 {
        return TrackEndAction::WrapRepeatAll {
            reshuffle: shuffle_enabled && queue_len > 1,
        };
    }
    if autoplay_enabled {
        TrackEndAction::TryAutoplay
    } else {
        TrackEndAction::Stop
    }
}

/// Strip raw signed `http://` / `https://` URLs (such as `googlevideo.com` URLs containing the
/// user's public IP) from any error or toast text before displaying it in the UI.
pub fn redact_urls_for_ui(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(256));
    let mut rest = raw;
    while let Some(pos) = rest.find("https://").or_else(|| rest.find("http://")) {
        out.push_str(&rest[..pos]);
        let after_scheme = &rest[pos..];
        let scheme_len = if after_scheme.starts_with("https://") {
            8
        } else {
            7
        };
        let bytes = after_scheme.as_bytes();
        let mut end = scheme_len;
        while end < bytes.len() {
            let b = bytes[end];
            if b.is_ascii_whitespace() || matches!(b, b'\'' | b'"' | b')' | b']' | b'>') {
                break;
            }
            if b == b':' && (end + 1 == bytes.len() || bytes[end + 1].is_ascii_whitespace()) {
                break;
            }
            end += 1;
        }
        out.push_str("[link]");
        rest = &after_scheme[end..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// Map low-level `ffmpeg` / InnerTube playback errors into crisp, natural localized UI copy
/// (zero raw URLs, zero IP addresses, zero `exit 1` technical dumps).
pub fn format_user_playback_error(raw: &str, lang: AppLanguage) -> String {
    let s = crate::i18n::strings(lang);
    let lower = raw.to_ascii_lowercase();
    if lower.contains("403") || lower.contains("forbidden") || lower.contains("access denied") {
        s.err_playback_rejected.to_string()
    } else if lower.contains("410") || lower.contains("404") || lower.contains("expired") {
        s.err_playback_expired.to_string()
    } else if lower.contains("login_required")
        || lower.contains("private")
        || lower.contains("age")
        || lower.contains("unplayable")
        || lower.contains("unavailable")
        || lower.contains("members-only")
    {
        s.err_playback_unavailable.to_string()
    } else if lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("connection")
        || lower.contains("network")
        || lower.contains("dns")
        || lower.contains("resolve host")
        || lower.contains("broken pipe")
        || lower.contains("reset by peer")
    {
        s.err_playback_network.to_string()
    } else if lower.contains("interrupted mid-playback") {
        s.err_playback_interrupted.to_string()
    } else if lower.contains("no playable stream") {
        s.err_no_playable_stream.to_string()
    } else {
        s.err_playback_generic.to_string()
    }
}

/// Pure guard ensuring an empty page-1 response never overwrites previously loaded Watch items (#313).
pub fn resolve_watch_page_items(
    fetched: Vec<MediaItem>,
    previous: Option<SharedList<MediaItem>>,
) -> Option<SharedList<MediaItem>> {
    if !fetched.is_empty() {
        Some(fetched.into())
    } else {
        previous.filter(|v| !v.is_empty())
    }
}

/// Outcome of the `just_ended` auto-advance guard and short-end circuit breaker (#391).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoAdvanceDecision {
    /// Not a genuine `Playing -> Ended` transition (or resolving/errored): do not advance.
    Ignore,
    /// Safe to loop active track or advance to the next queued / Autoplay item.
    Advance,
    /// `>= 2` consecutive suspiciously short ends (`< 2.0s` on `> 3.0s` tracks): halt skipping.
    HaltShortEndCircuitBreaker,
}

/// Bulletproof guard preventing continuous rapid track skipping on failed or truncated streams (#391).
pub fn evaluate_auto_advance_on_end(
    is_resolving_stream: bool,
    prev_state: PlaybackState,
    cur_state: PlaybackState,
    has_playback_error: bool,
    effective_duration_sec: f64,
    elapsed_playing_sec: Option<f64>,
    consecutive_short_ends: &mut u8,
) -> AutoAdvanceDecision {
    if is_resolving_stream
        || has_playback_error
        || prev_state != PlaybackState::Playing
        || cur_state != PlaybackState::Ended
    {
        return AutoAdvanceDecision::Ignore;
    }
    let is_suspicious_short_end = effective_duration_sec > 3.0
        && elapsed_playing_sec.is_none_or(|elapsed| elapsed < 2.0);
    if is_suspicious_short_end {
        *consecutive_short_ends = consecutive_short_ends.saturating_add(1);
        if *consecutive_short_ends >= 2 {
            return AutoAdvanceDecision::HaltShortEndCircuitBreaker;
        }
    } else {
        *consecutive_short_ends = 0;
    }
    AutoAdvanceDecision::Advance
}

/// Non-blocking startup dependency check returning missing required tools (`ffmpeg` only) (#225, #285, #374).
/// Zeflux runs on a 99% Native Rust YouTube engine, so missing `yt-dlp` NEVER warns at startup.
/// Delegates directly to `zeflux_core::is_managed_tool_available` so bundled app-container binaries
/// (`Zeflux.app/Contents/Resources/bin/`, Windows `bin/`, Linux `/usr/lib/zeflux/bin/`) and
/// app-data overrides are discovered seamlessly without false startup warnings.
pub fn detect_missing_runtime_deps() -> Vec<&'static str> {
    let mut missing = Vec::new();
    if !zeflux_core::is_managed_tool_available("ffmpeg") {
        missing.push("ffmpeg");
    }
    missing
}

/// Probe optional `yt-dlp` fallback availability: returns `(installed_anywhere, installed_in_app_data)` (#374).
pub fn detect_ytdlp_fallback_status() -> (bool, bool) {
    let managed = zeflux_core::managed_override_bin_dir()
        .map(|d| d.join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" }))
        .is_some_and(|p| p.is_file());
    let any = managed || zeflux_core::is_managed_tool_available("yt-dlp");
    (any, managed)
}

/// Format a crisp, localized OS-specific install notice for missing `ffmpeg` (#225, #374).
pub fn missing_deps_install_hint(missing: &[&str], lang: AppLanguage) -> String {
    let s = strings(lang);
    let list = missing.join(" & ");
    let cmd = if cfg!(target_os = "macos") {
        "brew install ffmpeg"
    } else if cfg!(target_os = "windows") {
        "winget install Gyan.FFmpeg"
    } else {
        "sudo apt install ffmpeg"
    };
    format!("{} {list} · {} {cmd}", s.missing_deps_prefix, s.missing_deps_install)
}

/// Format Queue / Autoplay row subtitle cleanly — strictly omitting `· 0:00` when duration is unknown (#248).
pub fn format_queue_subtitle(channel: &str, duration_sec: f64) -> String {
    let ch = channel.trim();
    if duration_sec.is_finite() && duration_sec > 0.5 {
        let dur = zeflux_core::model::format_duration(duration_sec);
        if ch.is_empty() {
            dur
        } else {
            format!("{ch} · {dur}")
        }
    } else {
        ch.to_string()
    }
}

/// Pure helper: preserve the user's active playback mode (especially `CinemaVideo`) when
/// switching tracks during an active session; only fall back to `default_mode` when idle (#449).
pub fn resolve_track_switch_mode(
    has_current: bool,
    current_mode: PlaybackMode,
    default_mode: PlaybackMode,
) -> PlaybackMode {
    if has_current {
        current_mode
    } else {
        default_mode
    }
}

/// Deduplicate incoming Autoplay recommendations against current track, user queue,
/// recently played history, and already-listed suggestions (#248).
pub fn dedup_autoplay_items(
    incoming: Vec<MediaItem>,
    current: Option<&MediaItem>,
    queue: &[MediaItem],
    recent_ids: &VecDeque<String>,
    existing_suggestions: &[MediaItem],
) -> Vec<MediaItem> {
    let mut blocked: HashSet<String> = HashSet::new();
    let mut add_item_keys = |item: &MediaItem| {
        if !item.id.is_empty() {
            blocked.insert(item.id.clone());
        }
        if let Some(vid) = item.source.youtube_id() {
            blocked.insert(vid.to_string());
        }
    };
    if let Some(cur) = current {
        add_item_keys(cur);
    }
    for q in queue {
        add_item_keys(q);
    }
    for ex in existing_suggestions {
        add_item_keys(ex);
    }
    for rid in recent_ids {
        blocked.insert(rid.clone());
    }

    let mut out = Vec::with_capacity(incoming.len());
    for item in incoming {
        let vid = item.source.youtube_id().map(ToString::to_string);
        if (!item.id.is_empty() && blocked.contains(&item.id))
            || vid.as_deref().is_some_and(|v| blocked.contains(v))
        {
            continue;
        }
        if !item.id.is_empty() {
            blocked.insert(item.id.clone());
        }
        if let Some(v) = vid {
            blocked.insert(v);
        }
        out.push(item);
    }
    out
}

/// Pure helper for promoting an Autoplay suggestion into `Your Queue` via `+` (#248).
pub fn promote_suggestion_to_queue(
    suggestions: &mut Vec<MediaItem>,
    queue: &mut Vec<MediaItem>,
    idx: usize,
) -> bool {
    if idx >= suggestions.len() {
        return false;
    }
    let item = suggestions.remove(idx);
    if !queue.iter().any(|q| q.id == item.id) {
        queue.push(item);
    }
    true
}

/// Pure helper for end-of-queue Autoplay handoff: pops the top suggestion and pushes it onto `queue` (#248).
pub fn pop_next_autoplay_handoff(
    autoplay_enabled: bool,
    suggestions: &mut Vec<MediaItem>,
    queue: &mut Vec<MediaItem>,
) -> Option<(MediaItem, usize)> {
    if !autoplay_enabled || suggestions.is_empty() {
        return None;
    }
    let next = suggestions.remove(0);
    if let Some(existing_pos) = queue.iter().position(|q| q.id == next.id) {
        Some((next, existing_pos))
    } else {
        queue.push(next.clone());
        Some((next, queue.len() - 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_yt_item(vid: &str, title: &str, dur: f64, is_music: bool) -> MediaItem {
        MediaItem {
            id: format!("yt:{vid}"),
            title: title.to_string(),
            channel: "Test Artist".to_string(),
            channel_id: None,
            channel_avatar_url: None,
            duration_sec: dur,
            thumbnail_url: None,
            view_count: None,
            published_text: None,
            source: zeflux_core::MediaSource::YouTube(vid.to_string()),
            is_live: false,
            is_music,
            audio_stream: None,
            video_stream: None,
            chapters: Vec::new(),
        }
    }

    #[test]
    fn format_queue_subtitle_hides_zero_duration_and_shows_valid_duration() {
        assert_eq!(format_queue_subtitle("Lofi Radio", 0.0), "Lofi Radio");
        assert_eq!(format_queue_subtitle("Lofi Radio", 0.4), "Lofi Radio");
        assert_eq!(format_queue_subtitle("Lofi Radio", f64::NAN), "Lofi Radio");
        assert_eq!(
            format_queue_subtitle("Rick Astley", 213.0),
            "Rick Astley · 3:33"
        );
    }

    #[test]
    fn autoplay_dedup_excludes_queue_current_and_recent_tracks() {
        let cur = test_yt_item("vidCur11111", "Current", 200.0, true);
        let q1 = test_yt_item("vidQue22222", "Queued", 180.0, true);
        let mut recent = VecDeque::new();
        recent.push_back("vidRec33333".to_string());
        let existing = vec![test_yt_item("vidExi44444", "Existing", 190.0, true)];

        let incoming = vec![
            cur.clone(),
            q1.clone(),
            test_yt_item("vidRec33333", "Recent", 170.0, true),
            test_yt_item("vidExi44444", "Existing", 190.0, true),
            test_yt_item("vidNew55555", "Fresh 1", 210.0, true),
            test_yt_item("vidNew55555", "Fresh 1 Dup", 210.0, true),
            test_yt_item("vidNew66666", "Fresh 2", 240.0, true),
        ];

        let filtered = dedup_autoplay_items(incoming, Some(&cur), &[q1], &recent, &existing);
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].id, "yt:vidNew55555");
        assert_eq!(filtered[1].id, "yt:vidNew66666");
    }

    #[test]
    fn autoplay_promote_to_queue_and_end_of_queue_handoff() {
        let mut queue = vec![test_yt_item("vidCur11111", "Current", 200.0, false)];
        let mut suggestions = vec![
            test_yt_item("vidSug11111", "Next Auto", 204.0, false),
            test_yt_item("vidSug22222", "Promoted", 195.0, false),
        ];

        // Promote index 1 via `+` button -> moves into `queue` and removes from `suggestions`
        assert!(promote_suggestion_to_queue(&mut suggestions, &mut queue, 1));
        assert_eq!(queue.len(), 2);
        assert_eq!(queue[1].id, "yt:vidSug22222");
        assert_eq!(suggestions.len(), 1);

        // End-of-queue Autoplay handoff when enabled pops remaining top suggestion into `queue`
        let handed = pop_next_autoplay_handoff(true, &mut suggestions, &mut queue);
        assert!(handed.is_some());
        if let Some((item, idx)) = handed {
            assert_eq!(item.id, "yt:vidSug11111");
            assert_eq!(idx, 2);
        }
        assert!(suggestions.is_empty());
        assert_eq!(queue.len(), 3);
    }

    #[test]
    fn autoplay_disabled_does_not_handoff_at_end_of_queue() {
        let mut queue = vec![test_yt_item("vidCur11111", "Current", 200.0, true)];
        let mut suggestions = vec![test_yt_item("vidSug11111", "Next Auto", 204.0, true)];
        assert!(pop_next_autoplay_handoff(false, &mut suggestions, &mut queue).is_none());
        assert_eq!(suggestions.len(), 1);
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn external_url_validation_allows_http_https_and_rejects_unsafe_schemes() {
        assert_eq!(
            validate_external_http_url("https://youtu.be/dQw4w9WgXcQ?t=42"),
            Some("https://youtu.be/dQw4w9WgXcQ?t=42")
        );
        assert_eq!(
            validate_external_http_url("http://example.com/path"),
            Some("http://example.com/path")
        );
        assert!(validate_external_http_url("file:///etc/passwd").is_none());
        assert!(validate_external_http_url("javascript:alert(1)").is_none());
        assert!(validate_external_http_url("-a Calculator").is_none());
        assert!(validate_external_http_url("https://example.com/foo bar").is_none());
        assert!(validate_external_http_url("https://").is_none());
    }

    #[test]
    fn sanitize_filename_stem_produces_clean_unicode_safe_names() {
        assert_eq!(
            sanitize_filename_stem("Rick Astley: Never Gonna Give You Up / 4K!", "dQw4w9WgXcQ"),
            "Rick-Astley-Never-Gonna-Give-You-Up-4K"
        );
        assert_eq!(sanitize_filename_stem("///...", "abc123"), "abc123");
    }

    #[test]
    fn video_hud_opacity_dismiss_and_hover_leave_logic() {
        let base = VideoHudOpacityInputs {
            on_cinema_stage: true,
            dismissed: false,
            menu_open: false,
            hud_hovered: false,
            scrubber_dragging: false,
            surface_hovered: true,
            video_fullscreen: false,
            is_playing: true,
            is_loading: false,
            pointer_recent: true,
        };
        // Active hover + recent motion shows HUD
        assert_eq!(compute_video_hud_target_opacity(base), 1.0);
        // Clicking outside sets dismissed=true -> immediately hides EVEN when paused!
        assert_eq!(
            compute_video_hud_target_opacity(VideoHudOpacityInputs {
                dismissed: true,
                is_playing: false,
                ..base
            }),
            0.0
        );
        // Pointer leaves video stage with no open menu -> cleanly fades to 0.0
        assert_eq!(
            compute_video_hud_target_opacity(VideoHudOpacityInputs {
                surface_hovered: false,
                is_playing: false,
                ..base
            }),
            0.0
        );
        // Open Speed/Quality menu keeps HUD visible even if pointer leaves video canvas
        assert_eq!(
            compute_video_hud_target_opacity(VideoHudOpacityInputs {
                surface_hovered: false,
                menu_open: true,
                ..base
            }),
            1.0
        );
        // In Video-Only Fullscreen: visible on motion, auto-fades to 0.0 after 2.5s stillness
        assert_eq!(
            compute_video_hud_target_opacity(VideoHudOpacityInputs {
                surface_hovered: false,
                video_fullscreen: true,
                pointer_recent: true,
                ..base
            }),
            1.0
        );
        // While video is loading (resolving, buffering, or waiting for frame 0), HUD MUST stay 0.0
        // even when hovered, paused, or menu_open — never overlapping the centered Liquid Arc Ring (#427).
        assert_eq!(
            compute_video_hud_target_opacity(VideoHudOpacityInputs {
                is_loading: true,
                is_playing: false,
                surface_hovered: true,
                hud_hovered: true,
                menu_open: true,
                pointer_recent: true,
                ..base
            }),
            0.0
        );
    }

    #[test]
    fn stage_video_loading_keeps_spinner_alive_until_first_frame_and_parks_idle_after() {
        // Audio already Playing, resolving finished, BUT video_frame_slot is still None -> MUST be loading!
        let loading_pre_frame0 = compute_stage_video_loading(
            true,
            PlaybackMode::CinemaVideo,
            true,
            false,
            false,
            PlaybackState::Playing,
            false,
        );
        assert!(loading_pre_frame0);
        assert_eq!(
            compute_video_hud_target_opacity(VideoHudOpacityInputs {
                on_cinema_stage: true,
                dismissed: false,
                menu_open: false,
                hud_hovered: true,
                scrubber_dragging: false,
                surface_hovered: true,
                video_fullscreen: false,
                is_playing: true,
                is_loading: loading_pre_frame0,
                pointer_recent: true,
            }),
            0.0
        );

        // Once first video frame lands (has_video_frame=true) and not buffering/resolving -> flips false (0 FPS idle preserved!)
        let settled_playing = compute_stage_video_loading(
            true,
            PlaybackMode::CinemaVideo,
            true,
            false,
            false,
            PlaybackState::Playing,
            true,
        );
        assert!(!settled_playing);
        let settled_paused = compute_stage_video_loading(
            true,
            PlaybackMode::CinemaVideo,
            true,
            false,
            false,
            PlaybackState::Paused,
            true,
        );
        assert!(!settled_paused);
        // Playback error clears loading backdrop so error state isn't stuck spinning
        assert!(!compute_stage_video_loading(
            true,
            PlaybackMode::CinemaVideo,
            true,
            true,
            false,
            PlaybackState::Error,
            false,
        ));
        // AudioStudio never counts as Cinema Video Stage loading
        assert!(!compute_stage_video_loading(
            true,
            PlaybackMode::AudioStudio,
            true,
            false,
            false,
            PlaybackState::Playing,
            false,
        ));
    }

    #[test]
    fn video_fullscreen_os_sync_prevents_stuck_chrome_state() {
        let mut video_fs = true;
        let mut saw_os_fs = false;
        // Frame 1: macOS fullscreen animation hasn't completed yet (os_is_fullscreen=false) -> stay true!
        assert!(!sync_video_fullscreen_flags(&mut video_fs, &mut saw_os_fs, false));
        assert!(video_fs);
        assert!(!saw_os_fs);
        // Frame 2: macOS enters native fullscreen -> latch saw_os_fs=true
        assert!(!sync_video_fullscreen_flags(&mut video_fs, &mut saw_os_fs, true));
        assert!(video_fs);
        assert!(saw_os_fs);
        // Frame 3: user exits fullscreen via system gesture/menu bar -> auto-restores app chrome!
        assert!(sync_video_fullscreen_flags(&mut video_fs, &mut saw_os_fs, false));
        assert!(!video_fs);
        assert!(!saw_os_fs);
    }

    #[test]
    fn missing_deps_hint_includes_os_install_command_and_never_flags_ytdlp() {
        let en = missing_deps_install_hint(&["ffmpeg"], AppLanguage::En);
        let vi = missing_deps_install_hint(&["ffmpeg"], AppLanguage::Vi);
        assert!(en.contains("ffmpeg") && !en.contains("yt-dlp"));
        assert!(vi.contains("Thiếu") && vi.contains("ffmpeg"));
        let detected = detect_missing_runtime_deps();
        assert!(!detected.contains(&"yt-dlp"));
    }

    #[test]
    fn autoplay_toggle_persists_in_store_with_default_true() {
        let Ok(store) = zeflux_core::ZefluxStore::open_in_memory() else {
            return;
        };
        let initial = store
            .get_pref_raw::<bool>(AUTOPLAY_ENABLED_PREF_KEY)
            .ok()
            .flatten()
            .unwrap_or(true);
        assert!(initial);
        assert!(store.set_pref_raw(AUTOPLAY_ENABLED_PREF_KEY, &false).is_ok());
        let saved = store
            .get_pref_raw::<bool>(AUTOPLAY_ENABLED_PREF_KEY)
            .ok()
            .flatten()
            .unwrap_or(true);
        assert!(!saved);
        assert!(store.set_pref_raw(AUTOPLAY_ENABLED_PREF_KEY, &true).is_ok());
        assert_eq!(
            store
                .get_pref_raw::<bool>(AUTOPLAY_ENABLED_PREF_KEY)
                .ok()
                .flatten(),
            Some(true)
        );
    }

    #[test]
    fn watch_filter_empty_page_never_overwrites_loaded_items() {
        let prev = vec![test_yt_item("abc12345678", "Existing Video", 180.0, false)];
        let prev = SharedList::from(prev);
        let kept = resolve_watch_page_items(Vec::new(), Some(prev.clone()));
        assert_eq!(kept.as_ref().map(|v| v.len()), Some(1));
        assert_eq!(
            kept.as_ref().and_then(|v| v.first()).map(|i| i.id.as_str()),
            Some("yt:abc12345678")
        );
        // Truly empty with no previous items resolves to None (renders localized empty state)
        assert!(resolve_watch_page_items(Vec::new(), None).is_none());
        // Fresh non-empty page replaces previous cleanly
        let fresh = vec![test_yt_item("xyz98765432", "Fresh Video", 240.0, false)];
        let updated = resolve_watch_page_items(fresh, Some(prev));
        assert_eq!(
            updated.as_ref().and_then(|v| v.first()).map(|i| i.id.as_str()),
            Some("yt:xyz98765432")
        );
    }

    #[test]
    fn update_ui_state_accessors_and_progress_formatting() {
        let release = UpdateRelease {
            version: "0.5.0".to_string(),
            tag_name: "v0.5.0".to_string(),
            release_notes: "## Highlights\n- Faster playback".to_string(),
            html_url: "https://github.com/zane-tv/zeflux/releases/tag/v0.5.0".to_string(),
            asset_name: "Zeflux-0.5.0-macos-arm64.dmg".to_string(),
            asset_url: "https://github.com/zane-tv/zeflux/releases/download/v0.5.0/Zeflux-0.5.0-macos-arm64.dmg".to_string(),
            asset_size_bytes: 84 * 1024 * 1024,
            expected_sha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_string(),
            published_at: "2026-12-07T17:00:00Z".to_string(),
            install_mode: UpdateInstallMode::DevBuild,
        };
        assert!(UpdateUiState::Idle.release().is_none());
        let avail = UpdateUiState::Available(release.clone());
        assert_eq!(avail.release().map(|r| r.version.as_str()), Some("0.5.0"));
        assert!(!avail.is_transfer_active());

        let progress = UpdateProgress {
            downloaded_bytes: 42 * 1024 * 1024,
            total_bytes: 84 * 1024 * 1024,
            speed_bps: 12.0 * 1024.0 * 1024.0,
        };
        let dl = UpdateUiState::Downloading {
            release,
            progress,
        };
        assert!(dl.is_transfer_active());
        assert!(!dl.is_modal_locked());
        let line = crate::update_modal::format_update_progress_line(&progress);
        assert!(line.contains("50%") && line.contains("MB/s"));
        assert_eq!(
            crate::update_modal::short_sha256_prefix("abcdef0123456789"),
            "abcdef012345"
        );
    }

    #[test]
    fn shuffle_tracks_preserves_all_items_and_reorders_deterministically() {
        let mut tracks = vec![
            test_yt_item("vid00000001", "One", 120.0, true),
            test_yt_item("vid00000002", "Two", 140.0, true),
            test_yt_item("vid00000003", "Three", 160.0, true),
            test_yt_item("vid00000004", "Four", 180.0, true),
            test_yt_item("vid00000005", "Five", 200.0, true),
        ];
        shuffle_tracks_with_seed(&mut tracks, 42);
        assert_eq!(tracks.len(), 5);
        let ids: HashSet<&str> = tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.len(), 5);
        assert!(ids.contains("yt:vid00000001"));
        assert!(ids.contains("yt:vid00000005"));
    }

    #[test]
    fn adaptive_tick_cadence_runs_120hz_on_stage_and_24hz_on_settled_browse() {
        // Active springs -> full 120Hz (8ms)
        assert_eq!(
            compute_adaptive_tick_interval_ms(
                true,
                true,
                false,
                false,
                false,
                false,
                false,
                EcoRenderPolicy::Full120Fps,
            ),
            8
        );
        // Active Stage visualizer/video -> full 120Hz (8ms)
        assert_eq!(
            compute_adaptive_tick_interval_ms(
                false,
                true,
                true,
                true,
                false,
                false,
                false,
                EcoRenderPolicy::Full120Fps,
            ),
            8
        );
        // Settled browse route while audio plays in background -> 4Hz (250ms) (#398, #405)
        assert_eq!(
            compute_adaptive_tick_interval_ms(
                false,
                true,
                false,
                true,
                false,
                false,
                false,
                EcoRenderPolicy::Full120Fps,
            ),
            250
        );
        // Active Stage marquee without full visualizer -> ~24Hz (42ms)
        assert_eq!(
            compute_adaptive_tick_interval_ms(
                false,
                true,
                false,
                true,
                true,
                false,
                false,
                EcoRenderPolicy::Full120Fps,
            ),
            42
        );
        // Unfocused window while playing -> 2Hz (500ms) (#398, #405)
        assert_eq!(
            compute_adaptive_tick_interval_ms(
                false,
                false,
                true,
                true,
                false,
                false,
                false,
                EcoRenderPolicy::Full120Fps,
            ),
            500
        );
    }

    #[test]
    fn next_track_prefetch_selects_queue_next_then_autoplay_first() {
        let q = vec![
            test_yt_item("cur00000001", "Current", 180.0, true),
            test_yt_item("que00000002", "Queued Next", 200.0, true),
        ];
        let auto = vec![test_yt_item("aut00000003", "Autoplay #1", 210.0, true)];

        // Mid-queue -> prefers next queued track
        assert_eq!(
            resolve_next_prefetch_video_id(&q, Some(0), true, &auto, Some("cur00000001")),
            Some("que00000002".to_string())
        );
        // End of queue with Autoplay ON -> prefetches first Autoplay suggestion
        assert_eq!(
            resolve_next_prefetch_video_id(&q, Some(1), true, &auto, Some("que00000002")),
            Some("aut00000003".to_string())
        );
        // End of queue with Autoplay OFF -> None
        assert_eq!(
            resolve_next_prefetch_video_id(&q, Some(1), false, &auto, Some("que00000002")),
            None
        );
    }

    #[test]
    fn auto_advance_guard_blocks_non_playing_and_trips_short_end_circuit_breaker() {
        let mut short_ends = 0u8;

        // 1. Stopped / Buffering / Paused / Error / Ended -> Ended MUST be ignored (never skip!)
        for bad_prev in [
            PlaybackState::Stopped,
            PlaybackState::Buffering,
            PlaybackState::Paused,
            PlaybackState::Error,
            PlaybackState::Ended,
        ] {
            assert_eq!(
                evaluate_auto_advance_on_end(
                    false,
                    bad_prev,
                    PlaybackState::Ended,
                    false,
                    180.0,
                    Some(0.2),
                    &mut short_ends,
                ),
                AutoAdvanceDecision::Ignore
            );
        }
        assert_eq!(short_ends, 0);

        // 2. Playing -> Error or active resolution or existing playback_error MUST be ignored
        assert_eq!(
            evaluate_auto_advance_on_end(
                false,
                PlaybackState::Playing,
                PlaybackState::Error,
                false,
                180.0,
                Some(5.0),
                &mut short_ends,
            ),
            AutoAdvanceDecision::Ignore
        );
        assert_eq!(
            evaluate_auto_advance_on_end(
                true,
                PlaybackState::Playing,
                PlaybackState::Ended,
                false,
                180.0,
                Some(5.0),
                &mut short_ends,
            ),
            AutoAdvanceDecision::Ignore
        );
        assert_eq!(
            evaluate_auto_advance_on_end(
                false,
                PlaybackState::Playing,
                PlaybackState::Ended,
                true,
                180.0,
                Some(5.0),
                &mut short_ends,
            ),
            AutoAdvanceDecision::Ignore
        );

        // 3. Normal full track (> 3s duration, >= 2s played) advances cleanly and keeps counter at 0
        assert_eq!(
            evaluate_auto_advance_on_end(
                false,
                PlaybackState::Playing,
                PlaybackState::Ended,
                false,
                210.0,
                Some(209.5),
                &mut short_ends,
            ),
            AutoAdvanceDecision::Advance
        );
        assert_eq!(short_ends, 0);

        // 4. Genuine short clip (<= 3s duration) advances cleanly without tripping circuit breaker
        assert_eq!(
            evaluate_auto_advance_on_end(
                false,
                PlaybackState::Playing,
                PlaybackState::Ended,
                false,
                2.0,
                Some(1.5),
                &mut short_ends,
            ),
            AutoAdvanceDecision::Advance
        );
        assert_eq!(short_ends, 0);

        // 5. Short-end circuit breaker: 1st premature <2s end on >3s track increments to 1,
        //    2nd consecutive premature end trips HaltShortEndCircuitBreaker!
        assert_eq!(
            evaluate_auto_advance_on_end(
                false,
                PlaybackState::Playing,
                PlaybackState::Ended,
                false,
                180.0,
                Some(0.4),
                &mut short_ends,
            ),
            AutoAdvanceDecision::Advance
        );
        assert_eq!(short_ends, 1);
        assert_eq!(
            evaluate_auto_advance_on_end(
                false,
                PlaybackState::Playing,
                PlaybackState::Ended,
                false,
                200.0,
                Some(0.3),
                &mut short_ends,
            ),
            AutoAdvanceDecision::HaltShortEndCircuitBreaker
        );
        assert_eq!(short_ends, 2);
    }

    #[test]
    fn channel_cache_key_separates_server_sort_tabs() {
        let latest = ZefluxAppShell::channel_cache_key("UC123", "Alpha", ChannelVideoSort::Latest);
        let popular =
            ZefluxAppShell::channel_cache_key("UC123", "Alpha", ChannelVideoSort::Popular);
        let oldest = ZefluxAppShell::channel_cache_key("UC123", "Alpha", ChannelVideoSort::Oldest);
        assert_ne!(latest, popular);
        assert_ne!(latest, oldest);
        assert_ne!(popular, oldest);
        assert_eq!(latest, "UC123:latest");
        assert_eq!(popular, "UC123:popular");
        assert_eq!(oldest, "UC123:oldest");
        // Empty channel_id falls back cleanly to lowercase channel name
        assert_eq!(
            ZefluxAppShell::channel_cache_key("", "LoFi Girl", ChannelVideoSort::Popular),
            "lofi girl:popular"
        );
    }

    #[test]
    fn library_sort_prefs_roundtrip_via_sqlite_store() {
        let store = ZefluxStore::open_in_memory().expect("in-memory store");
        let prefs = LibrarySortPrefs {
            history: HistorySort::MostPlayed,
            downloads: DownloadsSort::Kind,
            playlist_list: PlaylistListSort::TrackCountDesc,
            playlist_tracks: PlaylistTrackSort::DurationDesc,
            subscriptions: SubscriptionSort::NameAsc,
            watch_later: FeedSort::ViewsDesc,
            liked_music: FeedSort::TitleAsc,
            local: LocalLibrarySort::ArtistAsc,
        };
        store
            .set_pref_raw(LIBRARY_SORT_PREFS_KEY, &prefs)
            .expect("save prefs");
        let loaded: LibrarySortPrefs = store
            .get_pref_raw(LIBRARY_SORT_PREFS_KEY)
            .expect("load prefs")
            .expect("prefs present");
        assert_eq!(loaded, prefs);
    }

    #[test]
    fn playback_order_prefs_roundtrip_via_sqlite_store() {
        let store = ZefluxStore::open_in_memory().expect("in-memory store");
        let prefs = PlaybackOrderPrefs {
            repeat: RepeatMode::All,
            shuffle: true,
        };
        store
            .set_pref_raw(PLAYBACK_ORDER_PREFS_KEY, &prefs)
            .expect("save playback order prefs");
        let loaded: PlaybackOrderPrefs = store
            .get_pref_raw(PLAYBACK_ORDER_PREFS_KEY)
            .expect("load playback order prefs")
            .expect("playback order prefs present");
        assert_eq!(loaded, prefs);
    }

    #[test]
    fn repeat_mode_end_of_track_rules_cover_off_all_and_one() {
        // RepeatMode::One always loops current track even mid-queue or with Autoplay ON
        assert_eq!(
            resolve_track_end_action(RepeatMode::One, false, 3, Some(0), true),
            TrackEndAction::LoopCurrent
        );
        // Mid-queue advances to next track under Off or All
        assert_eq!(
            resolve_track_end_action(RepeatMode::Off, false, 3, Some(0), true),
            TrackEndAction::PlayQueueIndex(1)
        );
        assert_eq!(
            resolve_track_end_action(RepeatMode::All, true, 3, Some(1), true),
            TrackEndAction::PlayQueueIndex(2)
        );
        // End of queue under RepeatMode::All OVERRIDES Autoplay and wraps (reshuffling iff Shuffle ON)
        assert_eq!(
            resolve_track_end_action(RepeatMode::All, false, 3, Some(2), true),
            TrackEndAction::WrapRepeatAll { reshuffle: false }
        );
        assert_eq!(
            resolve_track_end_action(RepeatMode::All, true, 3, Some(2), true),
            TrackEndAction::WrapRepeatAll { reshuffle: true }
        );
        // End of queue under RepeatMode::Off hands off to Autoplay if enabled, else STOPS cleanly (no wrap!)
        assert_eq!(
            resolve_track_end_action(RepeatMode::Off, false, 3, Some(2), true),
            TrackEndAction::TryAutoplay
        );
        assert_eq!(
            resolve_track_end_action(RepeatMode::Off, false, 3, Some(2), false),
            TrackEndAction::Stop
        );
    }

    #[test]
    fn non_destructive_shuffle_pins_current_and_restores_exact_order() {
        let mut queue = vec![
            test_yt_item("aaa00000001", "Track 1", 180.0, true),
            test_yt_item("bbb00000002", "Track 2", 190.0, true),
            test_yt_item("ccc00000003", "Track 3", 200.0, true),
            test_yt_item("ddd00000004", "Track 4", 210.0, true),
            test_yt_item("eee00000005", "Track 5", 220.0, true),
        ];
        let original_ids: Vec<String> = queue.iter().map(|i| i.id.clone()).collect();
        let mut q_idx = Some(2); // Track 3 currently playing

        // Turn Shuffle ON -> Track 3 pinned at index 0, remaining 4 shuffled behind it
        let snapshot =
            shuffle_queue_preserving_current(&mut queue, &mut q_idx, Some("yt:ccc00000003"), 42);
        assert_eq!(q_idx, Some(0));
        assert_eq!(queue[0].id, "yt:ccc00000003");
        assert_eq!(queue.len(), 5);
        assert_eq!(
            snapshot.iter().map(|i| i.id.clone()).collect::<Vec<_>>(),
            original_ids
        );

        // Turn Shuffle OFF -> restores exact canonical order and locates Track 3 at index 2!
        restore_unshuffled_queue(&mut queue, &mut q_idx, snapshot, Some("yt:ccc00000003"));
        assert_eq!(queue.iter().map(|i| i.id.clone()).collect::<Vec<_>>(), original_ids);
        assert_eq!(q_idx, Some(2));
    }

    #[test]
    fn repeat_all_shuffle_wrap_never_repeats_just_finished_track_at_index_zero() {
        let base = vec![
            test_yt_item("trk00000001", "One", 180.0, true),
            test_yt_item("trk00000002", "Two", 180.0, true),
            test_yt_item("trk00000003", "Three", 180.0, true),
        ];
        for seed in 1u64..=32 {
            let mut q = base.clone();
            reshuffle_queue_for_repeat_wrap(&mut q, Some("yt:trk00000003"), seed);
            assert_ne!(
                q[0].id, "yt:trk00000003",
                "seed {seed} repeated just-finished track at index 0"
            );
            assert_eq!(q.len(), 3);
        }
    }

    #[test]
    fn loading_animation_ticks_even_when_unfocused_and_parks_at_zero_when_settled() {
        let stage_loading = compute_stage_video_loading(
            true,
            PlaybackMode::CinemaVideo,
            true,
            false,
            false,
            PlaybackState::Playing,
            false,
        );
        assert!(stage_loading);
        // Focused -> 60Hz (16ms); unfocused split-screen -> 30Hz (33ms, NEVER frozen!)
        assert_eq!(
            compute_loading_tick_interval_ms(stage_loading, true, EcoRenderPolicy::Full120Fps),
            Some(16)
        );
        assert_eq!(
            compute_loading_tick_interval_ms(stage_loading, false, EcoRenderPolicy::Full120Fps),
            Some(33)
        );
        assert_eq!(
            compute_loading_tick_interval_ms(stage_loading, true, EcoRenderPolicy::Eco30Fps),
            Some(33)
        );
        assert_eq!(
            compute_loading_tick_interval_ms(stage_loading, true, EcoRenderPolicy::Suspended0Fps),
            None
        );
        // Settled (no loading visible) -> None (0Hz / 0% CPU preserved!)
        assert_eq!(
            compute_loading_tick_interval_ms(false, true, EcoRenderPolicy::Full120Fps),
            None
        );
        assert_eq!(
            compute_loading_tick_interval_ms(false, false, EcoRenderPolicy::Full120Fps),
            None
        );
    }

    #[test]
    fn rail_subs_collapsed_pref_defaults_false_and_roundtrips_via_sqlite() {
        let store = ZefluxStore::open_in_memory().expect("in-memory store");
        let default_val = store
            .get_pref_raw::<bool>(RAIL_SUBS_COLLAPSED_PREF_KEY)
            .expect("load default rail_subs_collapsed")
            .unwrap_or(false);
        assert!(!default_val);

        store
            .set_pref_raw(RAIL_SUBS_COLLAPSED_PREF_KEY, &true)
            .expect("save collapsed = true");
        assert_eq!(
            store
                .get_pref_raw::<bool>(RAIL_SUBS_COLLAPSED_PREF_KEY)
                .expect("reload collapsed = true"),
            Some(true)
        );

        store
            .set_pref_raw(RAIL_SUBS_COLLAPSED_PREF_KEY, &false)
            .expect("save collapsed = false");
        assert_eq!(
            store
                .get_pref_raw::<bool>(RAIL_SUBS_COLLAPSED_PREF_KEY)
                .expect("reload collapsed = false"),
            Some(false)
        );
    }

    #[test]
    fn mode_for_track_switch_preserves_cinema_video_across_music_tracks() {
        // Active CinemaVideo session MUST stay CinemaVideo even when switching to music tracks
        assert_eq!(
            resolve_track_switch_mode(true, PlaybackMode::CinemaVideo, PlaybackMode::AudioStudio),
            PlaybackMode::CinemaVideo
        );
        assert_eq!(
            resolve_track_switch_mode(true, PlaybackMode::CinemaVideo, PlaybackMode::CinemaVideo),
            PlaybackMode::CinemaVideo
        );
        // Active AudioStudio session stays AudioStudio when switching tracks
        assert_eq!(
            resolve_track_switch_mode(true, PlaybackMode::AudioStudio, PlaybackMode::CinemaVideo),
            PlaybackMode::AudioStudio
        );
        // Fresh session (`current_item.is_none()`) uses the caller's default_mode
        assert_eq!(
            resolve_track_switch_mode(false, PlaybackMode::CinemaVideo, PlaybackMode::AudioStudio),
            PlaybackMode::AudioStudio
        );
        assert_eq!(
            resolve_track_switch_mode(false, PlaybackMode::AudioStudio, PlaybackMode::CinemaVideo),
            PlaybackMode::CinemaVideo
        );
    }

    #[test]
    fn settings_tab_about_slot_and_all_six_tabs_cover_indices_zero_through_five() {
        assert_eq!(SettingsTab::ALL.len(), 6);
        assert_eq!(SettingsTab::ALL[5], SettingsTab::About);
        assert_eq!(ZefluxAppShell::settings_tab_slot(SettingsTab::About), 5.0);
        let en = crate::i18n::strings(zeflux_core::AppLanguage::En);
        let vi = crate::i18n::strings(zeflux_core::AppLanguage::Vi);
        for (idx, tab) in SettingsTab::ALL.into_iter().enumerate() {
            assert_eq!(ZefluxAppShell::settings_tab_slot(tab), idx as f32);
            assert!(!tab.label_i18n(&en).is_empty());
            assert!(!tab.label_i18n(&vi).is_empty());
        }
        assert_eq!(SettingsTab::About.label_i18n(&en), "About");
        assert_eq!(SettingsTab::About.label_i18n(&vi), "Giới thiệu");
    }

    #[test]
    fn playback_error_formatting_redacts_urls_and_localizes_cleanly() {
        let raw_403 = "Audio stream decode failed (exit 1): https://rr1---sn-8qj-nbo6r.googlevideo.com/videoplayback?expire=1797860702&ip=14.169.41.5&itag=251: Server returned 403 Forbidden (access denied)";
        let redacted = redact_urls_for_ui(raw_403);
        assert!(!redacted.contains("googlevideo.com"));
        assert!(!redacted.contains("14.169.41.5"));
        assert!(redacted.contains("403 Forbidden"));

        let vi_403 = format_user_playback_error(raw_403, zeflux_core::AppLanguage::Vi);
        let en_403 = format_user_playback_error(raw_403, zeflux_core::AppLanguage::En);
        assert!(!vi_403.contains("googlevideo.com"));
        assert!(!vi_403.contains("exit 1"));
        assert!(vi_403.contains("Thử lại"));
        assert!(en_403.contains("Retry"));

        let vi_net = format_user_playback_error(
            "Connection reset by peer",
            zeflux_core::AppLanguage::Vi,
        );
        assert!(vi_net.contains("mạng"));

        let vi_unavail = format_user_playback_error(
            "InnerTube /player playabilityStatus=LOGIN_REQUIRED: Sign in",
            zeflux_core::AppLanguage::Vi,
        );
        assert!(vi_unavail.contains("đăng nhập"));

        let vi_mid = format_user_playback_error(
            "Audio stream interrupted mid-playback (exit 1): End of file",
            zeflux_core::AppLanguage::Vi,
        );
        assert!(vi_mid.contains("gián đoạn"));
    }
}
