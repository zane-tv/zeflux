use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// Standard 10-band parametric EQ center frequencies in Hz.
pub const EQ_BAND_FREQUENCIES_HZ: [f32; 10] = [
    32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

/// Compact labels for the 10 EQ frequency bands.
pub const EQ_BAND_LABELS: [&str; 10] = [
    "32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];

/// Origin of a playable media item.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MediaSource {
    YouTube(String),
    LocalFile(PathBuf),
}

impl MediaSource {
    pub fn youtube_id(&self) -> Option<&str> {
        match self {
            Self::YouTube(id) => Some(id.as_str()),
            Self::LocalFile(_) => None,
        }
    }

    pub fn local_path(&self) -> Option<&Path> {
        match self {
            Self::YouTube(_) => None,
            Self::LocalFile(path) => Some(path.as_path()),
        }
    }

    pub fn is_youtube(&self) -> bool {
        matches!(self, Self::YouTube(_))
    }

    pub fn is_local(&self) -> bool {
        matches!(self, Self::LocalFile(_))
    }

    /// Deterministic identifier suitable for database keys and caches.
    pub fn stable_id(&self) -> String {
        match self {
            Self::YouTube(id) => format!("yt:{id}"),
            Self::LocalFile(path) => format!("file:{}", path.to_string_lossy()),
        }
    }
}

/// Resolved audio or video stream metadata.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StreamFormat {
    pub url: String,
    pub itag: Option<u32>,
    pub container: String,
    pub codec: String,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f32>,
    pub is_audio_only: bool,
    pub is_video_only: bool,
}

impl StreamFormat {
    /// Concise telemetry badge label (e.g. `OPUS 160K`, `4K60`, `1080P`, `FLAC`).
    pub fn badge_label(&self) -> String {
        if self.is_audio_only || self.height.is_none() {
            let codec = self
                .codec
                .split('.')
                .next()
                .unwrap_or(&self.codec)
                .to_ascii_uppercase();
            let base = if codec.is_empty() {
                self.container.to_ascii_uppercase()
            } else {
                codec
            };
            if let Some(kbps) = self.bitrate_kbps.filter(|&k| k > 0) {
                format!("{base} {kbps}K")
            } else if !base.is_empty() {
                base
            } else {
                "AUDIO".to_string()
            }
        } else {
            let h = self.height.unwrap_or(0);
            let res = if h >= 2160 {
                "4K".to_string()
            } else if h >= 1440 {
                "1440P".to_string()
            } else {
                format!("{h}P")
            };
            if let Some(fps) = self.fps.filter(|&f| f.is_finite() && (48.0..=240.0).contains(&f)) {
                format!("{res}{}", fps.round() as u32)
            } else {
                res
            }
        }
    }
}

/// A chapter marker inside a video or audio track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub start_sec: f64,
    pub end_sec: f64,
}

/// SponsorBlock segment classification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SponsorCategory {
    #[default]
    Sponsor,
    Intro,
    Outro,
    SelfPromo,
    Interaction,
    MusicOfftopic,
    Preview,
    Filler,
    Other,
}

impl SponsorCategory {
    pub fn from_api_str(raw: &str) -> Self {
        match raw {
            "sponsor" => Self::Sponsor,
            "intro" => Self::Intro,
            "outro" => Self::Outro,
            "selfpromo" => Self::SelfPromo,
            "interaction" => Self::Interaction,
            "music_offtopic" => Self::MusicOfftopic,
            "preview" => Self::Preview,
            "filler" => Self::Filler,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sponsor => "Sponsor",
            Self::Intro => "Intro",
            Self::Outro => "Outro",
            Self::SelfPromo => "Self Promo",
            Self::Interaction => "Reminder",
            Self::MusicOfftopic => "Non-Music",
            Self::Preview => "Preview",
            Self::Filler => "Filler",
            Self::Other => "Segment",
        }
    }
}

/// A skippable SponsorBlock segment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SponsorSegment {
    pub uuid: String,
    pub category: SponsorCategory,
    pub start_sec: f64,
    pub end_sec: f64,
}

/// A timestamped synced lyric line (LRC).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_sec: f64,
    pub text: String,
}

/// Comment sort order for YouTube video comments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommentSort {
    #[default]
    Top,
    Newest,
}

impl CommentSort {
    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Newest => "Newest",
        }
    }
}

/// A single YouTube comment or reply displayed in the Inspector Info tab.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoComment {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub author_avatar_url: Option<String>,
    #[serde(default)]
    pub author_channel_id: Option<String>,
    #[serde(default)]
    pub is_channel_owner: bool,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub is_hearted: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub published_text: String,
    #[serde(default)]
    pub like_count_text: String,
    #[serde(default)]
    pub reply_count: u32,
    #[serde(default)]
    pub replies_continuation: Option<String>,
    #[serde(default)]
    pub replies: Vec<VideoComment>,
}

/// Paginated YouTube comments response with sort continuations and composer params.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PagedComments {
    #[serde(default)]
    pub items: Vec<VideoComment>,
    #[serde(default)]
    pub continuation: Option<String>,
    #[serde(default)]
    pub total_count_text: Option<String>,
    #[serde(default)]
    pub sort_top_continuation: Option<String>,
    #[serde(default)]
    pub sort_newest_continuation: Option<String>,
    #[serde(default)]
    pub create_comment_params: Option<String>,
}

/// Rich video details, metadata, tags, and comment entry tokens for the Inspector Info tab.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoDetails {
    #[serde(default)]
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub channel_avatar_url: Option<String>,
    #[serde(default)]
    pub subscriber_count_text: Option<String>,
    #[serde(default)]
    pub view_count_text: Option<String>,
    #[serde(default)]
    pub like_count_text: Option<String>,
    #[serde(default)]
    pub publish_date_text: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub thumbnail_hd_url: Option<String>,
    #[serde(default)]
    pub comments_continuation: Option<String>,
    #[serde(default)]
    pub top_comments_continuation: Option<String>,
    #[serde(default)]
    pub newest_comments_continuation: Option<String>,
    #[serde(default)]
    pub comment_count_text: Option<String>,
    #[serde(default)]
    pub create_comment_params: Option<String>,
}

/// Core domain record representing a video or audio track from YouTube or local storage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: String,
    pub source: MediaSource,
    pub title: String,
    pub channel: String,
    pub channel_id: Option<String>,
    #[serde(default)]
    pub channel_avatar_url: Option<String>,
    pub duration_sec: f64,
    pub thumbnail_url: Option<String>,
    pub view_count: Option<u64>,
    pub published_text: Option<String>,
    pub is_music: bool,
    pub is_live: bool,
    pub chapters: Vec<Chapter>,
    pub audio_stream: Option<StreamFormat>,
    pub video_stream: Option<StreamFormat>,
}

impl MediaItem {
    pub fn from_youtube(
        video_id: impl Into<String>,
        title: impl Into<String>,
        channel: impl Into<String>,
    ) -> Self {
        let vid = video_id.into();
        Self {
            id: vid.clone(),
            source: MediaSource::YouTube(vid),
            title: title.into(),
            channel: channel.into(),
            channel_id: None,
            channel_avatar_url: None,
            duration_sec: 0.0,
            thumbnail_url: None,
            view_count: None,
            published_text: None,
            is_music: false,
            is_live: false,
            chapters: Vec::new(),
            audio_stream: None,
            video_stream: None,
        }
    }

    pub fn from_local_file(
        path: PathBuf,
        title: impl Into<String>,
        artist: impl Into<String>,
    ) -> Self {
        let source = MediaSource::LocalFile(path);
        let id = source.stable_id();
        Self {
            id,
            source,
            title: title.into(),
            channel: artist.into(),
            channel_id: None,
            channel_avatar_url: None,
            duration_sec: 0.0,
            thumbnail_url: None,
            view_count: None,
            published_text: None,
            is_music: true,
            is_live: false,
            chapters: Vec::new(),
            audio_stream: None,
            video_stream: None,
        }
    }
}

/// Format a duration in seconds as `MM:SS` or `H:MM:SS`.
pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "0:00".to_string();
    }
    let total = seconds.min(359_999_999.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// User-owned local playlist metadata (optionally linked to a YouTube playlist for re-sync).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub item_count: usize,
    #[serde(default)]
    pub source_playlist_id: Option<String>,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub source_thumbnail_url: Option<String>,
    #[serde(default)]
    pub last_synced_at: Option<u64>,
}

/// Local-first YouTube channel subscription.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSubscription {
    pub channel_id: String,
    pub name: String,
    pub handle: Option<String>,
    pub avatar_url: Option<String>,
    pub subscribed_at: i64,
    pub unread: bool,
}

/// Recorded watch/listen history item with resume timestamp.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub item: MediaItem,
    pub position_sec: f64,
    pub played_at: i64,
    pub play_count: u32,
}

/// Stage presentation mode: video stage or audio-only studio visualizer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlaybackMode {
    #[default]
    CinemaVideo,
    AudioStudio,
}

impl PlaybackMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::CinemaVideo => Self::AudioStudio,
            Self::AudioStudio => Self::CinemaVideo,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::CinemaVideo => "Video",
            Self::AudioStudio => "Audio",
        }
    }
}

/// Active Audio Studio visualizer scene.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VisualizerMode {
    #[default]
    Orb,
    /// Takes over the retired `Silk` slot, so preferences saved as `"Silk"` open here.
    #[serde(alias = "Silk")]
    Ridge,
    #[serde(alias = "Contour")]
    Aurora,
    Pulse,
    Lyrics,
    Grille,
}

impl VisualizerMode {
    pub const ALL: [Self; 6] = [
        Self::Orb,
        Self::Ridge,
        Self::Aurora,
        Self::Pulse,
        Self::Lyrics,
        Self::Grille,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::Orb => Self::Ridge,
            Self::Ridge => Self::Aurora,
            Self::Aurora => Self::Pulse,
            Self::Pulse => Self::Lyrics,
            Self::Lyrics => Self::Grille,
            Self::Grille => Self::Orb,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Orb => "Orb",
            Self::Ridge => "Ridge",
            Self::Aurora => "Aurora",
            Self::Pulse => "Pulse",
            Self::Lyrics => "Lyrics",
            Self::Grille => "Grille",
        }
    }

    /// Returns `true` for offscreen `wgpu`/Metal shader modes, and `false` for modes drawn purely
    /// with GPUI primitives (vector instruments and the artwork-lit `Lyrics` scene).
    pub fn uses_wgpu_shader(self) -> bool {
        matches!(self, Self::Orb | Self::Aurora)
    }

    /// Returns `true` for the audio-reactive pure-vector instruments.
    pub fn is_vector_instrument(self) -> bool {
        matches!(self, Self::Pulse | Self::Ridge | Self::Grille)
    }
}

/// Tri-Atmosphere theme state (`Editorial Light` · `Obsidian Cinema` · `Dark Glass`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Atmosphere {
    #[default]
    EditorialLight,
    ObsidianCinema,
    DarkGlass,
}

impl Atmosphere {
    pub const ALL: [Self; 3] = [Self::EditorialLight, Self::ObsidianCinema, Self::DarkGlass];

    pub fn is_dark(self) -> bool {
        matches!(self, Self::ObsidianCinema | Self::DarkGlass)
    }

    pub fn is_glass(self) -> bool {
        matches!(self, Self::DarkGlass)
    }

    pub fn target_t(self) -> f32 {
        match self {
            Self::EditorialLight => 0.0,
            Self::ObsidianCinema | Self::DarkGlass => 1.0,
        }
    }

    pub fn glass_t(self) -> f32 {
        match self {
            Self::DarkGlass => 1.0,
            Self::EditorialLight | Self::ObsidianCinema => 0.0,
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::EditorialLight => Self::ObsidianCinema,
            Self::ObsidianCinema => Self::DarkGlass,
            Self::DarkGlass => Self::EditorialLight,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EditorialLight => "Editorial",
            Self::ObsidianCinema => "Cinema",
            Self::DarkGlass => "Dark Glass",
        }
    }
}

/// Adaptive GPU render frame budget and dynamic shader resolution scaling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EcoRenderPolicy {
    #[default]
    Full120Fps,
    Balanced60Fps,
    Eco30Fps,
    Suspended0Fps,
}

impl EcoRenderPolicy {
    pub fn target_fps(self) -> u32 {
        match self {
            Self::Full120Fps => 120,
            Self::Balanced60Fps => 60,
            Self::Eco30Fps => 30,
            Self::Suspended0Fps => 0,
        }
    }

    pub fn resolution_scale(self) -> f32 {
        match self {
            Self::Full120Fps => 0.75,
            Self::Balanced60Fps => 0.65,
            Self::Eco30Fps => 0.50,
            Self::Suspended0Fps => 0.0,
        }
    }

    pub fn frame_interval_ms(self) -> Option<u64> {
        match self {
            Self::Full120Fps => Some(8),
            Self::Balanced60Fps => Some(16),
            Self::Eco30Fps => Some(33),
            Self::Suspended0Fps => None,
        }
    }

    pub fn cycle_active(self) -> Self {
        match self {
            Self::Full120Fps => Self::Balanced60Fps,
            Self::Balanced60Fps => Self::Eco30Fps,
            Self::Eco30Fps | Self::Suspended0Fps => Self::Full120Fps,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Full120Fps => "120Hz",
            Self::Balanced60Fps => "60Hz",
            Self::Eco30Fps => "30Hz",
            Self::Suspended0Fps => "0Hz",
        }
    }
}

/// Built-in 10-band EQ curve presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EqPreset {
    #[default]
    Flat,
    Studio,
    Warm,
    Bass,
    Vocal,
    Cinema,
    Custom,
}

impl EqPreset {
    pub const BUILTINS: [Self; 6] = [
        Self::Flat,
        Self::Studio,
        Self::Warm,
        Self::Bass,
        Self::Vocal,
        Self::Cinema,
    ];

    pub fn gains_db(self) -> [f32; 10] {
        match self {
            Self::Flat | Self::Custom => [0.0; 10],
            Self::Studio => [0.5, 1.0, 0.5, 0.0, -0.5, 0.0, 0.5, 1.0, 1.5, 1.0],
            Self::Warm => [2.5, 2.0, 1.5, 0.5, 0.0, -0.5, -1.0, -1.0, -1.5, -2.0],
            Self::Bass => [6.0, 5.0, 3.5, 1.5, 0.0, -0.5, 0.0, 0.5, 1.0, 0.5],
            Self::Vocal => [-2.0, -1.5, -0.5, 1.0, 2.5, 3.5, 3.0, 1.5, 0.5, 0.0],
            Self::Cinema => [4.0, 3.0, 1.0, -0.5, 0.0, 1.5, 2.0, 1.5, 2.0, 2.5],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Flat => "Flat",
            Self::Studio => "Studio",
            Self::Warm => "Warm",
            Self::Bass => "Bass",
            Self::Vocal => "Vocal",
            Self::Cinema => "Cinema",
            Self::Custom => "Custom",
        }
    }
}

/// User-saved custom 10-band EQ preset with independent pre-amp gain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomEqPreset {
    pub name: String,
    #[serde(default)]
    pub preamp_db: f32,
    pub gains_db: [f32; 10],
    #[serde(default)]
    pub updated_at: i64,
}

/// Real-time audio DSP parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DspSettings {
    #[serde(default)]
    pub preset: EqPreset,
    #[serde(default)]
    pub preamp_db: f32,
    #[serde(default)]
    pub gains_db: [f32; 10],
    #[serde(default)]
    pub bypass: bool,
    #[serde(default)]
    pub custom_preset_name: Option<String>,
    #[serde(default = "default_true")]
    pub lufs_normalize: bool,
    #[serde(default = "default_target_lufs")]
    pub target_lufs: f32,
    #[serde(default = "default_spatial_width")]
    pub spatial_width: f32,
    #[serde(default)]
    pub crossfade_sec: f32,
}

fn default_true() -> bool {
    true
}

fn default_target_lufs() -> f32 {
    -14.0
}

fn default_spatial_width() -> f32 {
    1.0
}

impl Default for DspSettings {
    fn default() -> Self {
        Self {
            preset: EqPreset::Flat,
            preamp_db: 0.0,
            gains_db: EqPreset::Flat.gains_db(),
            bypass: false,
            custom_preset_name: None,
            lufs_normalize: true,
            target_lufs: -14.0,
            spatial_width: 1.0,
            crossfade_sec: 0.0,
        }
    }
}

impl DspSettings {
    pub fn apply_preset(&mut self, preset: EqPreset) {
        self.preset = preset;
        if preset != EqPreset::Custom {
            self.gains_db = preset.gains_db();
            self.preamp_db = 0.0;
            self.custom_preset_name = None;
        }
    }

    pub fn apply_custom_preset(&mut self, preset: &CustomEqPreset) {
        self.preset = EqPreset::Custom;
        self.preamp_db = sanitize_eq_db(preset.preamp_db);
        for (dst, &src) in self.gains_db.iter_mut().zip(preset.gains_db.iter()) {
            *dst = sanitize_eq_db(src);
        }
        self.custom_preset_name = Some(preset.name.clone());
    }

    pub fn set_preamp_db(&mut self, db: f32) {
        self.preamp_db = sanitize_eq_db(db);
    }

    pub fn set_band_gain(&mut self, band_idx: usize, gain_db: f32) {
        if let Some(slot) = self.gains_db.get_mut(band_idx) {
            *slot = sanitize_eq_db(gain_db);
            self.preset = EqPreset::Custom;
            self.custom_preset_name = None;
        }
    }
}

fn sanitize_eq_db(db: f32) -> f32 {
    if db.is_finite() {
        db.clamp(-12.0, 12.0)
    } else {
        0.0
    }
}

/// Target format & destination mode for Dual-Mode Smart Downloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DownloadKind {
    AudioM4a,
    AudioOpus,
    AudioMp3,
    Video720p,
    Video1080p,
    Video4k,
}

impl DownloadKind {
    pub const ALL: [Self; 6] = [
        Self::AudioM4a,
        Self::AudioOpus,
        Self::AudioMp3,
        Self::Video720p,
        Self::Video1080p,
        Self::Video4k,
    ];

    pub fn is_audio_only(self) -> bool {
        matches!(self, Self::AudioM4a | Self::AudioOpus | Self::AudioMp3)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::AudioM4a => "Audio M4A",
            Self::AudioOpus => "Audio Opus",
            Self::AudioMp3 => "Audio MP3",
            Self::Video720p => "Video 720p",
            Self::Video1080p => "Video 1080p",
            Self::Video4k => "Video 4K",
        }
    }

    /// Default output directory: `~/Music/Zeflux` for audio, `~/Movies/Zeflux` (macOS) or
    /// `~/Videos/Zeflux` (Linux/Windows) for video.
    pub fn default_dir(self) -> PathBuf {
        if self.is_audio_only() {
            dirs::audio_dir()
                .or_else(|| dirs::home_dir().map(|h| h.join("Music")))
                .unwrap_or_else(|| PathBuf::from("Music"))
                .join("Zeflux")
        } else {
            let fallback_name = if cfg!(target_os = "macos") {
                "Movies"
            } else {
                "Videos"
            };
            dirs::video_dir()
                .or_else(|| dirs::home_dir().map(|h| h.join(fallback_name)))
                .unwrap_or_else(|| PathBuf::from(fallback_name))
                .join("Zeflux")
        }
    }

    pub fn max_video_height(self) -> Option<u32> {
        match self {
            Self::Video720p => Some(720),
            Self::Video1080p => Some(1080),
            Self::Video4k => Some(2160),
            Self::AudioM4a | Self::AudioOpus | Self::AudioMp3 => None,
        }
    }

    pub fn audio_format_arg(self) -> Option<&'static str> {
        match self {
            Self::AudioM4a => Some("m4a"),
            Self::AudioOpus => Some("opus"),
            Self::AudioMp3 => Some("mp3"),
            Self::Video720p | Self::Video1080p | Self::Video4k => None,
        }
    }
}

/// Lifecycle state of a smart download job.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    #[default]
    Queued,
    Downloading,
    PostProcessing,
    Completed,
    Failed(String),
    Cancelled,
}

impl DownloadStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Queued | Self::Downloading | Self::PostProcessing)
    }

    pub fn is_terminal(&self) -> bool {
        !self.is_active()
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Downloading => "Downloading",
            Self::PostProcessing => "Processing",
            Self::Completed => "Completed",
            Self::Failed(_) => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

/// Persisted record for a queued, active, or completed offline download.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub id: String,
    pub media_id: String,
    pub title: String,
    pub channel: String,
    pub thumbnail_url: Option<String>,
    pub kind: DownloadKind,
    pub status: DownloadStatus,
    pub progress_pct: f32,
    pub speed_text: Option<String>,
    pub eta_text: Option<String>,
    pub output_path: Option<PathBuf>,
    pub file_size_bytes: Option<u64>,
    pub created_at: i64,
}

/// Procedural ambient soundscape mixer & sleep timer configuration.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientSettings {
    pub vinyl_level: f32,
    pub rain_level: f32,
    pub brown_noise_level: f32,
    pub sleep_timer_mins: Option<u32>,
}

impl Default for AmbientSettings {
    fn default() -> Self {
        Self {
            vinyl_level: 0.0,
            rain_level: 0.0,
            brown_noise_level: 0.0,
            sleep_timer_mins: None,
        }
    }
}

impl AmbientSettings {
    pub fn is_active(&self) -> bool {
        self.vinyl_level > 0.001
            || self.rain_level > 0.001
            || self.brown_noise_level > 0.001
            || self.sleep_timer_mins.is_some()
    }
}

/// Real-time FFT acoustic snapshot shared lock-free between audio DSP, GPU shaders, and UI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioMetrics {
    pub sub_bass: f32,
    pub bass: f32,
    pub low_mid: f32,
    pub mid: f32,
    pub vocal: f32,
    pub treble: f32,
    pub rms: f32,
    pub beat_pulse: f32,
    pub flux: f32,
    pub centroid: f32,
    pub bands: [f32; 64],
}

impl Default for AudioMetrics {
    fn default() -> Self {
        Self {
            sub_bass: 0.0,
            bass: 0.0,
            low_mid: 0.0,
            mid: 0.0,
            vocal: 0.0,
            treble: 0.0,
            rms: 0.0,
            beat_pulse: 0.0,
            flux: 0.0,
            centroid: 0.0,
            bands: [0.0; 64],
        }
    }
}

#[derive(Serialize)]
struct AudioMetricsSerialize<'a> {
    sub_bass: f32,
    bass: f32,
    low_mid: f32,
    mid: f32,
    vocal: f32,
    treble: f32,
    rms: f32,
    beat_pulse: f32,
    flux: f32,
    centroid: f32,
    bands: &'a [f32],
}

#[derive(Deserialize)]
struct AudioMetricsDeserialize {
    sub_bass: f32,
    bass: f32,
    low_mid: f32,
    mid: f32,
    vocal: f32,
    treble: f32,
    rms: f32,
    beat_pulse: f32,
    flux: f32,
    centroid: f32,
    bands: Vec<f32>,
}

impl Serialize for AudioMetrics {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let proxy = AudioMetricsSerialize {
            sub_bass: self.sub_bass,
            bass: self.bass,
            low_mid: self.low_mid,
            mid: self.mid,
            vocal: self.vocal,
            treble: self.treble,
            rms: self.rms,
            beat_pulse: self.beat_pulse,
            flux: self.flux,
            centroid: self.centroid,
            bands: &self.bands,
        };
        proxy.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AudioMetrics {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let proxy = AudioMetricsDeserialize::deserialize(deserializer)?;
        let mut bands = [0.0f32; 64];
        for (dst, src) in bands.iter_mut().zip(proxy.bands) {
            *dst = src;
        }
        Ok(Self {
            sub_bass: proxy.sub_bass,
            bass: proxy.bass,
            low_mid: proxy.low_mid,
            mid: proxy.mid,
            vocal: proxy.vocal,
            treble: proxy.treble,
            rms: proxy.rms,
            beat_pulse: proxy.beat_pulse,
            flux: proxy.flux,
            centroid: proxy.centroid,
            bands,
        })
    }
}

/// UI display language for live switching between English and Vietnamese.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppLanguage {
    Vi,
    #[default]
    En,
}

impl AppLanguage {
    pub const ALL: [Self; 2] = [Self::En, Self::Vi];

    pub fn label(self) -> &'static str {
        match self {
            Self::Vi => "Tiếng Việt",
            Self::En => "English",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Vi => "vi",
            Self::En => "en",
        }
    }
}

/// Preferred video resolution ceiling for Cinema Video playback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VideoQuality {
    #[default]
    Auto1080p,
    Max4k,
    Hd720p,
}

impl VideoQuality {
    pub const ALL: [Self; 3] = [Self::Hd720p, Self::Auto1080p, Self::Max4k];

    pub fn max_height(self) -> u32 {
        match self {
            Self::Hd720p => 720,
            Self::Auto1080p => 1080,
            Self::Max4k => 2160,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hd720p => "720p",
            Self::Auto1080p => "1080p",
            Self::Max4k => "4K",
        }
    }
}

/// Persisted desktop application preferences (core playback/theme state).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserPreferences {
    pub atmosphere: Atmosphere,
    pub visualizer_mode: VisualizerMode,
    pub eco_policy: EcoRenderPolicy,
    pub volume: f32,
    pub sponsorblock_enabled: bool,
    pub rail_collapsed: bool,
    pub dsp: DspSettings,
    pub ambient: AmbientSettings,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            atmosphere: Atmosphere::EditorialLight,
            visualizer_mode: VisualizerMode::Orb,
            eco_policy: EcoRenderPolicy::Full120Fps,
            volume: 0.85,
            sponsorblock_enabled: true,
            rail_collapsed: false,
            dsp: DspSettings::default(),
            ambient: AmbientSettings::default(),
        }
    }
}

/// Target display selection for the system-wide Dynamic Island overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DynamicIslandDisplayMode {
    /// Anchor to the primary display (prefers the built-in MacBook notch display when primary).
    #[default]
    Primary,
    /// Follow the display currently containing the pointer cursor.
    FollowCursor,
    /// Anchor to a specific connected display matched by `AppSettings::dynamic_island_display_name`.
    Specific,
}

/// Hover expansion trigger sensitivity for the Dynamic Island.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DynamicIslandHoverMode {
    /// Expand after a brief 120ms dwell.
    Fast,
    /// Expand after a balanced 200ms dwell to avoid accidental Menu Bar triggers.
    #[default]
    Balanced,
    /// Expand after a calm 320ms dwell.
    Relaxed,
    /// Never auto-expand on hover; expand only on click, shortcut, or drag-over.
    ClickOnly,
}

impl DynamicIslandHoverMode {
    pub const ALL: [Self; 4] = [Self::Fast, Self::Balanced, Self::Relaxed, Self::ClickOnly];

    /// Returns the hover dwell delay in milliseconds, or `None` for click-only mode.
    pub fn dwell_ms(self) -> Option<u64> {
        match self {
            Self::Fast => Some(120),
            Self::Balanced => Some(200),
            Self::Relaxed => Some(320),
            Self::ClickOnly => None,
        }
    }
}

/// Extended Wave 2 settings for the Floating Settings Modal (`⌘,`), Marquee,
/// Smart Subscription Inbox, Downloads, Two-Way Account Sync, and Dynamic Island.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub language: AppLanguage,
    #[serde(default)]
    pub preferred_video_quality: VideoQuality,
    #[serde(default = "default_true")]
    pub marquee_enabled: bool,
    #[serde(default = "default_marquee_speed")]
    pub marquee_speed_px_sec: f32,
    #[serde(default = "default_true")]
    pub auto_cinema_on_video: bool,
    #[serde(default = "default_sponsorblock_categories")]
    pub sponsorblock_categories: Vec<SponsorCategory>,
    #[serde(default = "default_video_morph_grace_sec")]
    pub video_morph_grace_sec: u32,
    #[serde(default)]
    pub audio_download_dir: Option<PathBuf>,
    #[serde(default)]
    pub video_download_dir: Option<PathBuf>,
    #[serde(default = "default_download_kind")]
    pub default_download_kind: DownloadKind,
    #[serde(default = "default_max_concurrent_downloads")]
    pub max_concurrent_downloads: u8,
    #[serde(default = "default_true")]
    pub two_way_sync_history: bool,
    #[serde(default = "default_true")]
    pub two_way_sync_likes: bool,
    #[serde(default)]
    pub incognito_mode: bool,
    #[serde(default = "default_true")]
    pub filter_shorts: bool,
    #[serde(default = "default_true")]
    pub cinematic_lighting: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub skipped_update_version: Option<String>,
    #[serde(default = "default_true")]
    pub dynamic_island_enabled: bool,
    #[serde(default)]
    pub dynamic_island_display: DynamicIslandDisplayMode,
    #[serde(default)]
    pub dynamic_island_display_name: Option<String>,
    #[serde(default)]
    pub dynamic_island_hover_mode: DynamicIslandHoverMode,
    #[serde(default = "default_true")]
    pub dynamic_island_live_activities: bool,
    #[serde(default = "default_true")]
    pub dynamic_island_close_to_background: bool,
}

fn default_marquee_speed() -> f32 {
    36.0
}

fn default_sponsorblock_categories() -> Vec<SponsorCategory> {
    vec![
        SponsorCategory::Sponsor,
        SponsorCategory::Intro,
        SponsorCategory::Outro,
        SponsorCategory::SelfPromo,
    ]
}

fn default_video_morph_grace_sec() -> u32 {
    5
}

fn default_download_kind() -> DownloadKind {
    DownloadKind::AudioM4a
}

fn default_max_concurrent_downloads() -> u8 {
    3
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: AppLanguage::En,
            preferred_video_quality: VideoQuality::Auto1080p,
            marquee_enabled: true,
            marquee_speed_px_sec: default_marquee_speed(),
            auto_cinema_on_video: true,
            sponsorblock_categories: default_sponsorblock_categories(),
            video_morph_grace_sec: default_video_morph_grace_sec(),
            audio_download_dir: None,
            video_download_dir: None,
            default_download_kind: default_download_kind(),
            max_concurrent_downloads: default_max_concurrent_downloads(),
            two_way_sync_history: true,
            two_way_sync_likes: true,
            incognito_mode: false,
            filter_shorts: true,
            cinematic_lighting: true,
            auto_check_updates: true,
            skipped_update_version: None,
            dynamic_island_enabled: true,
            dynamic_island_display: DynamicIslandDisplayMode::Primary,
            dynamic_island_display_name: None,
            dynamic_island_hover_mode: DynamicIslandHoverMode::Balanced,
            dynamic_island_live_activities: true,
            dynamic_island_close_to_background: true,
        }
    }
}

impl AppSettings {
    /// Returns `max_concurrent_downloads` clamped to the supported `1..=4` range.
    pub fn clamped_max_concurrent_downloads(&self) -> u8 {
        self.max_concurrent_downloads.clamp(1, 4)
    }

    /// Resolves effective download output directory for the requested `DownloadKind`.
    pub fn effective_download_dir(&self, kind: DownloadKind) -> PathBuf {
        if kind.is_audio_only() {
            self.audio_download_dir
                .clone()
                .unwrap_or_else(|| kind.default_dir())
        } else {
            self.video_download_dir
                .clone()
                .unwrap_or_else(|| kind.default_dir())
        }
    }
}

// =============================================================================
// Multi-Screen Hybrid Sorting Models & Deterministic Helpers
// =============================================================================

/// Client-side sort order for feed lists (`Watch`, `Listen`, `Watch Later`, `Liked Music`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FeedSort {
    #[default]
    Default,
    ViewsDesc,
    DurationDesc,
    DurationAsc,
    TitleAsc,
}

impl FeedSort {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::ViewsDesc,
        Self::DurationDesc,
        Self::DurationAsc,
        Self::TitleAsc,
    ];
}

/// Hybrid sort order for Channel video listings (server-backed chips + client-side sorts).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChannelVideoSort {
    #[default]
    Latest,
    Popular,
    Oldest,
    DurationDesc,
    DurationAsc,
    TitleAsc,
}

impl ChannelVideoSort {
    pub const ALL: [Self; 6] = [
        Self::Latest,
        Self::Popular,
        Self::Oldest,
        Self::DurationDesc,
        Self::DurationAsc,
        Self::TitleAsc,
    ];

    /// Returns `true` when this sort maps to a YouTube server-side channel tab ordering.
    pub fn is_server_sort(self) -> bool {
        matches!(self, Self::Latest | Self::Popular | Self::Oldest)
    }
}

/// Hybrid sort order for Command Bar (`⌘K`) YouTube search results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchSort {
    #[default]
    Relevance,
    UploadDate,
    ViewCount,
    DurationDesc,
    DurationAsc,
}

impl SearchSort {
    pub const ALL: [Self; 5] = [
        Self::Relevance,
        Self::UploadDate,
        Self::ViewCount,
        Self::DurationDesc,
        Self::DurationAsc,
    ];

    /// Returns `true` when this sort maps to a YouTube server-side search parameter.
    pub fn is_server_sort(self) -> bool {
        matches!(self, Self::Relevance | Self::UploadDate | Self::ViewCount)
    }
}

/// Sort order for `Library -> History`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HistorySort {
    #[default]
    Recent,
    MostPlayed,
    DurationDesc,
    TitleAsc,
}

impl HistorySort {
    pub const ALL: [Self; 4] = [
        Self::Recent,
        Self::MostPlayed,
        Self::DurationDesc,
        Self::TitleAsc,
    ];
}

/// Sort order for `Library -> Downloads`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DownloadsSort {
    #[default]
    Newest,
    TitleAsc,
    Kind,
}

impl DownloadsSort {
    pub const ALL: [Self; 3] = [Self::Newest, Self::TitleAsc, Self::Kind];
}

/// Sort order for the left playlist sidebar in `Library -> Playlists`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlaylistListSort {
    #[default]
    Default,
    NameAsc,
    TrackCountDesc,
}

impl PlaylistListSort {
    pub const ALL: [Self; 3] = [Self::Default, Self::NameAsc, Self::TrackCountDesc];
}

/// Sort order for tracks inside the selected playlist detail pane (`Library -> Playlists`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlaylistTrackSort {
    #[default]
    Default,
    TitleAsc,
    ArtistAsc,
    DurationDesc,
    DurationAsc,
    ViewsDesc,
}

impl PlaylistTrackSort {
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::TitleAsc,
        Self::ArtistAsc,
        Self::DurationDesc,
        Self::DurationAsc,
        Self::ViewsDesc,
    ];
}

/// Sort order for `Library -> Subscriptions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubscriptionSort {
    #[default]
    Activity,
    NameAsc,
    RecentlyAdded,
}

impl SubscriptionSort {
    pub const ALL: [Self; 3] = [Self::Activity, Self::NameAsc, Self::RecentlyAdded];
}

/// Sort order for `Library -> Local`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LocalLibrarySort {
    #[default]
    TitleAsc,
    ArtistAsc,
    DurationDesc,
    DurationAsc,
}

impl LocalLibrarySort {
    pub const ALL: [Self; 4] = [
        Self::TitleAsc,
        Self::ArtistAsc,
        Self::DurationDesc,
        Self::DurationAsc,
    ];
}

/// Persisted independent per-tab / per-pane sort selections for the Library workspace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LibrarySortPrefs {
    #[serde(default)]
    pub history: HistorySort,
    #[serde(default)]
    pub downloads: DownloadsSort,
    #[serde(default)]
    pub playlist_list: PlaylistListSort,
    #[serde(default)]
    pub playlist_tracks: PlaylistTrackSort,
    #[serde(default)]
    pub subscriptions: SubscriptionSort,
    #[serde(default)]
    pub watch_later: FeedSort,
    #[serde(default)]
    pub liked_music: FeedSort,
    #[serde(default)]
    pub local: LocalLibrarySort,
}

/// Queue and track repeat mode (`Off` -> `All` -> `One` -> `Off`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::All, Self::One];

    /// Cycles repeat mode: `Off -> All -> One -> Off`.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    /// Returns `true` when either `All` or `One` repeat is active.
    pub fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }
}

/// Persisted playback ordering preferences (`repeat` mode and `shuffle` toggle).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlaybackOrderPrefs {
    #[serde(default)]
    pub repeat: RepeatMode,
    #[serde(default)]
    pub shuffle: bool,
}

/// Length of the common prefix of `a` and `b` in whole characters.
fn shared_prefix_len(a: &str, b: &str) -> usize {
    const WORD: usize = 8;
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let words = x
        .as_chunks::<WORD>()
        .0
        .iter()
        .zip(y.as_chunks::<WORD>().0)
        .take_while(|(x, y)| x == y)
        .count()
        * WORD;
    let mut len = words
        + x[words..]
            .iter()
            .zip(&y[words..])
            .take_while(|(x, y)| x == y)
            .count();
    // Equal leading bytes place the character boundaries of both strings alike.
    while !a.is_char_boundary(len) {
        len -= 1;
    }
    len
}

fn cmp_str_ci(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim(), b.trim());
    // Identical text stays identical in lower case, so mapping starts where they differ.
    let start = shared_prefix_len(a, b);
    a[start..]
        .chars()
        .flat_map(char::to_lowercase)
        .cmp(b[start..].chars().flat_map(char::to_lowercase))
}

/// Number of recent orders remembered per thread.
const RECENT_ORDERS: usize = 8;

/// An order returned by `sorted_indices` for the named list and sort mode.
struct RecentOrder {
    list: &'static str,
    sort: u8,
    order: Vec<u32>,
}

thread_local! {
    /// Newest order last.
    static RECENT: RefCell<Vec<RecentOrder>> = const { RefCell::new(Vec::new()) };
}

/// Indices `0..len` ordered by `cmp`, equal items keeping their original position.
///
/// Views sort on every rendered frame although the list rarely changed, so earlier orders are
/// tried first. `cmp` with the index as tie-break is a strict total order: a permutation whose
/// neighbours all ascend is the one sorted order, no matter what happened to the list since.
fn sorted_indices(
    list: &'static str,
    sort: u8,
    len: usize,
    cmp: impl Fn(usize, usize) -> Ordering,
) -> Vec<usize> {
    if len < 2 {
        return (0..len).collect();
    }
    let still_sorted = |order: &[u32]| {
        order.len() == len
            && order.windows(2).all(|pair| {
                cmp(pair[0] as usize, pair[1] as usize)
                    .then(pair[0].cmp(&pair[1]))
                    .is_lt()
            })
    };
    RECENT.with_borrow_mut(|recent| {
        let known = recent
            .iter()
            .rposition(|r| r.list == list && r.sort == sort && still_sorted(&r.order));
        let latest = match known {
            Some(at) => recent.remove(at),
            None => {
                if recent.len() >= RECENT_ORDERS {
                    recent.remove(0);
                }
                let mut order: Vec<u32> = (0..len as u32).collect();
                order.sort_by(|&i, &j| cmp(i as usize, j as usize));
                RecentOrder { list, sort, order }
            }
        };
        let indices = latest.order.iter().map(|&i| i as usize).collect();
        recent.push(latest);
        indices
    })
}

fn sanitized_duration(seconds: f64) -> f64 {
    if seconds.is_finite() && seconds > 0.0 {
        seconds
    } else {
        0.0
    }
}

fn cmp_duration_desc(a: f64, b: f64) -> Ordering {
    sanitized_duration(b).total_cmp(&sanitized_duration(a))
}

/// Ascending duration comparison that places valid positive durations first (`short -> long`)
/// while sinking unknown (`0.0` / non-finite) durations cleanly to the bottom.
fn cmp_duration_asc(a: f64, b: f64) -> Ordering {
    let da = sanitized_duration(a);
    let db = sanitized_duration(b);
    match (da > 0.0, db > 0.0) {
        (true, true) => da.total_cmp(&db),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => Ordering::Equal,
    }
}

fn download_kind_rank(kind: DownloadKind) -> u8 {
    match kind {
        DownloadKind::AudioM4a => 0,
        DownloadKind::AudioOpus => 1,
        DownloadKind::AudioMp3 => 2,
        DownloadKind::Video720p => 3,
        DownloadKind::Video1080p => 4,
        DownloadKind::Video4k => 5,
    }
}

/// Returns non-destructive sorted indices into `items` for `FeedSort`.
/// `FeedSort::Default` preserves exact original order.
pub fn sort_media_indices_by_feed(items: &[MediaItem], sort: FeedSort) -> Vec<usize> {
    if sort == FeedSort::Default {
        return (0..items.len()).collect();
    }
    sorted_indices("feed", sort as u8, items.len(), |i, j| {
        let a = &items[i];
        let b = &items[j];
        match sort {
            FeedSort::Default => Ordering::Equal,
            FeedSort::ViewsDesc => b.view_count.cmp(&a.view_count),
            FeedSort::DurationDesc => cmp_duration_desc(a.duration_sec, b.duration_sec),
            FeedSort::DurationAsc => cmp_duration_asc(a.duration_sec, b.duration_sec),
            FeedSort::TitleAsc => cmp_str_ci(&a.title, &b.title),
        }
    })
}

/// Returns non-destructive sorted indices into `items` for `ChannelVideoSort`.
/// Server-ordered modes (`Latest`, `Popular`, `Oldest`) preserve exact server order.
pub fn sort_media_indices_by_channel(items: &[MediaItem], sort: ChannelVideoSort) -> Vec<usize> {
    match sort {
        ChannelVideoSort::Latest | ChannelVideoSort::Popular | ChannelVideoSort::Oldest => {
            (0..items.len()).collect()
        }
        ChannelVideoSort::DurationDesc => sort_media_indices_by_feed(items, FeedSort::DurationDesc),
        ChannelVideoSort::DurationAsc => sort_media_indices_by_feed(items, FeedSort::DurationAsc),
        ChannelVideoSort::TitleAsc => sort_media_indices_by_feed(items, FeedSort::TitleAsc),
    }
}

/// Returns non-destructive sorted indices into `items` for `SearchSort`.
/// Server-ordered modes (`Relevance`, `UploadDate`, `ViewCount`) preserve exact server order.
pub fn sort_media_indices_by_search(items: &[MediaItem], sort: SearchSort) -> Vec<usize> {
    match sort {
        SearchSort::Relevance | SearchSort::UploadDate | SearchSort::ViewCount => {
            (0..items.len()).collect()
        }
        SearchSort::DurationDesc => sort_media_indices_by_feed(items, FeedSort::DurationDesc),
        SearchSort::DurationAsc => sort_media_indices_by_feed(items, FeedSort::DurationAsc),
    }
}

/// Returns non-destructive sorted indices into `items` for `PlaylistTrackSort`.
/// `PlaylistTrackSort::Default` preserves exact playlist track order.
pub fn sort_media_indices_by_playlist_track(
    items: &[MediaItem],
    sort: PlaylistTrackSort,
) -> Vec<usize> {
    if sort == PlaylistTrackSort::Default {
        return (0..items.len()).collect();
    }
    sorted_indices("tracks", sort as u8, items.len(), |i, j| {
        let a = &items[i];
        let b = &items[j];
        match sort {
            PlaylistTrackSort::Default => Ordering::Equal,
            PlaylistTrackSort::TitleAsc => cmp_str_ci(&a.title, &b.title),
            PlaylistTrackSort::ArtistAsc => {
                cmp_str_ci(&a.channel, &b.channel).then_with(|| cmp_str_ci(&a.title, &b.title))
            }
            PlaylistTrackSort::DurationDesc => cmp_duration_desc(a.duration_sec, b.duration_sec),
            PlaylistTrackSort::DurationAsc => cmp_duration_asc(a.duration_sec, b.duration_sec),
            PlaylistTrackSort::ViewsDesc => b.view_count.cmp(&a.view_count),
        }
    })
}

/// Returns non-destructive sorted indices into `items` for `LocalLibrarySort`.
pub fn sort_media_indices_by_local(items: &[MediaItem], sort: LocalLibrarySort) -> Vec<usize> {
    sorted_indices("local", sort as u8, items.len(), |i, j| {
        let a = &items[i];
        let b = &items[j];
        match sort {
            LocalLibrarySort::TitleAsc => cmp_str_ci(&a.title, &b.title),
            LocalLibrarySort::ArtistAsc => {
                cmp_str_ci(&a.channel, &b.channel).then_with(|| cmp_str_ci(&a.title, &b.title))
            }
            LocalLibrarySort::DurationDesc => cmp_duration_desc(a.duration_sec, b.duration_sec),
            LocalLibrarySort::DurationAsc => cmp_duration_asc(a.duration_sec, b.duration_sec),
        }
    })
}

/// Returns non-destructive sorted indices into `playlists` for `PlaylistListSort`.
/// `PlaylistListSort::Default` preserves exact original order.
pub fn sort_playlist_indices(playlists: &[Playlist], sort: PlaylistListSort) -> Vec<usize> {
    if sort == PlaylistListSort::Default {
        return (0..playlists.len()).collect();
    }
    sorted_indices("playlists", sort as u8, playlists.len(), |i, j| {
        let a = &playlists[i];
        let b = &playlists[j];
        match sort {
            PlaylistListSort::Default => Ordering::Equal,
            PlaylistListSort::NameAsc => cmp_str_ci(&a.name, &b.name),
            PlaylistListSort::TrackCountDesc => {
                b.item_count.cmp(&a.item_count).then_with(|| cmp_str_ci(&a.name, &b.name))
            }
        }
    })
}

/// Returns non-destructive sorted indices into `entries` for `HistorySort`.
pub fn sort_history_indices(entries: &[HistoryEntry], sort: HistorySort) -> Vec<usize> {
    sorted_indices("history", sort as u8, entries.len(), |i, j| {
        let a = &entries[i];
        let b = &entries[j];
        match sort {
            HistorySort::Recent => b.played_at.cmp(&a.played_at),
            HistorySort::MostPlayed => b
                .play_count
                .cmp(&a.play_count)
                .then_with(|| b.played_at.cmp(&a.played_at)),
            HistorySort::DurationDesc => cmp_duration_desc(a.item.duration_sec, b.item.duration_sec),
            HistorySort::TitleAsc => cmp_str_ci(&a.item.title, &b.item.title),
        }
    })
}

/// Returns non-destructive sorted indices into `jobs` (`&[DownloadRecord]`) for `DownloadsSort`.
pub fn sort_download_indices(jobs: &[DownloadRecord], sort: DownloadsSort) -> Vec<usize> {
    sorted_indices("downloads", sort as u8, jobs.len(), |i, j| {
        let a = &jobs[i];
        let b = &jobs[j];
        match sort {
            DownloadsSort::Newest => b.created_at.cmp(&a.created_at),
            DownloadsSort::TitleAsc => cmp_str_ci(&a.title, &b.title),
            DownloadsSort::Kind => download_kind_rank(a.kind)
                .cmp(&download_kind_rank(b.kind))
                .then_with(|| b.created_at.cmp(&a.created_at)),
        }
    })
}

/// Returns non-destructive sorted indices into `subs` for `SubscriptionSort`.
pub fn sort_subscription_indices(
    subs: &[ChannelSubscription],
    sort: SubscriptionSort,
) -> Vec<usize> {
    sorted_indices("subscriptions", sort as u8, subs.len(), |i, j| {
        let a = &subs[i];
        let b = &subs[j];
        match sort {
            SubscriptionSort::Activity => b
                .unread
                .cmp(&a.unread)
                .then_with(|| b.subscribed_at.cmp(&a.subscribed_at))
                .then_with(|| cmp_str_ci(&a.name, &b.name)),
            SubscriptionSort::NameAsc => cmp_str_ci(&a.name, &b.name),
            SubscriptionSort::RecentlyAdded => b
                .subscribed_at
                .cmp(&a.subscribed_at)
                .then_with(|| cmp_str_ci(&a.name, &b.name)),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_formatting_handles_minutes_and_hours() {
        assert_eq!(format_duration(0.0), "0:00");
        assert_eq!(format_duration(-5.0), "0:00");
        assert_eq!(format_duration(65.9), "1:05");
        assert_eq!(format_duration(3661.0), "1:01:01");
    }

    #[test]
    fn stream_format_badges() {
        let opus = StreamFormat {
            codec: "opus".into(),
            bitrate_kbps: Some(160),
            is_audio_only: true,
            ..Default::default()
        };
        assert_eq!(opus.badge_label(), "OPUS 160K");

        let video_4k = StreamFormat {
            height: Some(2160),
            fps: Some(60.0),
            ..Default::default()
        };
        assert_eq!(video_4k.badge_label(), "4K60");
    }

    #[test]
    fn audio_metrics_json_roundtrip() {
        let mut m = AudioMetrics {
            sub_bass: 0.82,
            vocal: 0.64,
            beat_pulse: 0.91,
            ..Default::default()
        };
        m.bands[0] = 0.5;
        m.bands[63] = 0.25;
        let json = serde_json::to_string(&m).unwrap();
        let parsed: AudioMetrics = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, m);
    }

    #[test]
    fn dsp_clamps_gain_and_marks_custom() {
        let mut dsp = DspSettings::default();
        dsp.apply_preset(EqPreset::Studio);
        assert_eq!(dsp.preset, EqPreset::Studio);
        assert_eq!(dsp.preamp_db, 0.0);
        assert!(!dsp.bypass);
        dsp.set_band_gain(0, 20.0);
        assert_eq!(dsp.gains_db[0], 12.0);
        assert_eq!(dsp.preset, EqPreset::Custom);
        dsp.set_band_gain(1, -25.0);
        assert_eq!(dsp.gains_db[1], -12.0);
        dsp.set_preamp_db(18.0);
        assert_eq!(dsp.preamp_db, 12.0);
        dsp.set_preamp_db(-18.0);
        assert_eq!(dsp.preamp_db, -12.0);
    }

    #[test]
    fn dsp_deserializes_legacy_json_without_pro_eq_fields() {
        let legacy = r#"{"preset":"Warm","gains_db":[2.5,2.0,1.5,0.5,0.0,-0.5,-1.0,-1.0,-1.5,-2.0],"lufs_normalize":true,"target_lufs":-14.0,"spatial_width":1.0,"crossfade_sec":2.0}"#;
        let parsed: DspSettings = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.preset, EqPreset::Warm);
        assert_eq!(parsed.preamp_db, 0.0);
        assert!(!parsed.bypass);
        assert_eq!(parsed.custom_preset_name, None);
        assert_eq!(parsed.crossfade_sec, 2.0);
    }

    #[test]
    fn download_kind_directories_and_flags() {
        assert!(DownloadKind::AudioM4a.is_audio_only());
        assert!(DownloadKind::AudioOpus.is_audio_only());
        assert!(DownloadKind::AudioMp3.is_audio_only());
        assert!(!DownloadKind::Video720p.is_audio_only());
        assert!(!DownloadKind::Video1080p.is_audio_only());
        assert!(!DownloadKind::Video4k.is_audio_only());

        let audio_dir = DownloadKind::AudioOpus.default_dir();
        assert_eq!(audio_dir.file_name().and_then(|s| s.to_str()), Some("Zeflux"));
        #[cfg(target_os = "macos")]
        assert!(audio_dir.ends_with("Music/Zeflux"), "got {}", audio_dir.display());

        let video_dir = DownloadKind::Video1080p.default_dir();
        assert_eq!(video_dir.file_name().and_then(|s| s.to_str()), Some("Zeflux"));
        assert_ne!(audio_dir, video_dir);
        #[cfg(target_os = "macos")]
        assert!(video_dir.ends_with("Movies/Zeflux"), "got {}", video_dir.display());
    }

    #[test]
    fn app_settings_defaults_and_empty_json_deserialization() {
        let def = AppSettings::default();
        assert_eq!(def.language, AppLanguage::En);
        assert_eq!(def.language.code(), "en");
        assert_eq!(AppLanguage::Vi.code(), "vi");
        assert_eq!(def.preferred_video_quality, VideoQuality::Auto1080p);
        assert_eq!(def.preferred_video_quality.max_height(), 1080);
        assert_eq!(VideoQuality::Max4k.max_height(), 2160);
        assert_eq!(VideoQuality::Hd720p.max_height(), 720);
        assert!(def.marquee_enabled);
        assert_eq!(def.marquee_speed_px_sec, 36.0);
        assert!(def.auto_cinema_on_video);
        assert_eq!(def.sponsorblock_categories.len(), 4);
        assert_eq!(def.video_morph_grace_sec, 5);
        assert_eq!(def.default_download_kind, DownloadKind::AudioM4a);
        assert_eq!(def.max_concurrent_downloads, 3);
        assert!(def.two_way_sync_history);
        assert!(def.two_way_sync_likes);
        assert!(!def.incognito_mode);
        assert!(def.filter_shorts);
        assert!(def.cinematic_lighting);
        assert!(def.auto_check_updates);
        assert_eq!(def.skipped_update_version, None);

        let parsed: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, def);

        let mut clamped = def;
        clamped.max_concurrent_downloads = 99;
        assert_eq!(clamped.clamped_max_concurrent_downloads(), 4);
        clamped.max_concurrent_downloads = 0;
        assert_eq!(clamped.clamped_max_concurrent_downloads(), 1);
    }

    #[test]
    fn tri_atmosphere_cycle_flags_and_targets() {
        assert_eq!(
            Atmosphere::ALL,
            [
                Atmosphere::EditorialLight,
                Atmosphere::ObsidianCinema,
                Atmosphere::DarkGlass,
            ]
        );
        assert_eq!(Atmosphere::EditorialLight.toggle(), Atmosphere::ObsidianCinema);
        assert_eq!(Atmosphere::ObsidianCinema.toggle(), Atmosphere::DarkGlass);
        assert_eq!(Atmosphere::DarkGlass.toggle(), Atmosphere::EditorialLight);

        assert!(!Atmosphere::EditorialLight.is_dark());
        assert!(!Atmosphere::EditorialLight.is_glass());
        assert_eq!(Atmosphere::EditorialLight.target_t(), 0.0);
        assert_eq!(Atmosphere::EditorialLight.glass_t(), 0.0);

        assert!(Atmosphere::ObsidianCinema.is_dark());
        assert!(!Atmosphere::ObsidianCinema.is_glass());
        assert_eq!(Atmosphere::ObsidianCinema.target_t(), 1.0);
        assert_eq!(Atmosphere::ObsidianCinema.glass_t(), 0.0);

        assert!(Atmosphere::DarkGlass.is_dark());
        assert!(Atmosphere::DarkGlass.is_glass());
        assert_eq!(Atmosphere::DarkGlass.target_t(), 1.0);
        assert_eq!(Atmosphere::DarkGlass.glass_t(), 1.0);
        assert_eq!(Atmosphere::DarkGlass.label(), "Dark Glass");
    }

    #[test]
    fn visualizer_mode_cycle_covers_all_modes_and_legacy_names_still_load() {
        let mut mode = VisualizerMode::default();
        for expected in VisualizerMode::ALL {
            assert_eq!(mode, expected, "cycle order must match the selector order");
            assert!(
                !(mode.uses_wgpu_shader() && mode.is_vector_instrument()),
                "{mode:?} cannot be both a shader and a vector instrument"
            );
            mode = mode.next();
        }
        assert_eq!(mode, VisualizerMode::default());

        // Preferences written while `Silk` existed must keep every other setting intact.
        let mut saved = serde_json::to_value(UserPreferences {
            volume: 0.31,
            ..Default::default()
        })
        .unwrap();
        saved["visualizer_mode"] = "Silk".into();
        let restored: UserPreferences = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.visualizer_mode, VisualizerMode::Ridge);
        assert_eq!(restored.volume, 0.31);
        let serialized = serde_json::to_string(&VisualizerMode::Aurora).unwrap();
        assert_eq!(serialized, "\"Aurora\"");
        let pulse_json = serde_json::to_string(&VisualizerMode::Pulse).unwrap();
        assert_eq!(pulse_json, "\"Pulse\"");
        let from_pulse: VisualizerMode = serde_json::from_str(&pulse_json).unwrap();
        assert_eq!(from_pulse, VisualizerMode::Pulse);
        let from_legacy: VisualizerMode = serde_json::from_str("\"Contour\"").unwrap();
        assert_eq!(from_legacy, VisualizerMode::Aurora);
        let from_new: VisualizerMode = serde_json::from_str("\"Aurora\"").unwrap();
        assert_eq!(from_new, VisualizerMode::Aurora);
    }

    #[test]
    fn media_item_deserializes_legacy_json_without_channel_avatar_url() {
        let legacy = r#"{"id":"abc","source":{"YouTube":"abc"},"title":"Test","channel":"Ch","channel_id":null,"duration_sec":120.0,"thumbnail_url":null,"view_count":null,"published_text":null,"is_music":false,"is_live":false,"chapters":[],"audio_stream":null,"video_stream":null}"#;
        let parsed: MediaItem = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.channel_avatar_url, None);

        let mut item = MediaItem::from_youtube("abc", "Test", "Ch");
        assert_eq!(item.channel_avatar_url, None);
        item.channel_avatar_url = Some("https://yt3.ggpht.com/avatar.jpg".into());
        let rt: MediaItem = serde_json::from_str(&serde_json::to_string(&item).unwrap()).unwrap();
        assert_eq!(
            rt.channel_avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/avatar.jpg")
        );
    }

    #[test]
    fn video_details_and_comments_serde_roundtrip() {
        assert_eq!(CommentSort::default(), CommentSort::Top);
        assert_eq!(CommentSort::Top.label(), "Top");
        assert_eq!(CommentSort::Newest.label(), "Newest");

        let reply = VideoComment {
            id: "c-reply-1".into(),
            author: "Listener".into(),
            text: "Đoạn 02:14 quá đỉnh!".into(),
            published_text: "2 hours ago".into(),
            like_count_text: "12".into(),
            ..Default::default()
        };
        let comment = VideoComment {
            id: "c-1".into(),
            author: "Artist Official".into(),
            author_avatar_url: Some("https://yt3.ggpht.com/a.jpg".into()),
            author_channel_id: Some("UC123".into()),
            is_channel_owner: true,
            is_pinned: true,
            is_hearted: true,
            text: "Cảm ơn mọi người!".into(),
            published_text: "1 day ago".into(),
            like_count_text: "1.4K".into(),
            reply_count: 1,
            replies_continuation: Some("cont-replies".into()),
            replies: vec![reply],
        };
        let paged = PagedComments {
            items: vec![comment],
            continuation: Some("cont-next".into()),
            total_count_text: Some("2,340".into()),
            sort_top_continuation: Some("cont-top".into()),
            sort_newest_continuation: Some("cont-newest".into()),
            create_comment_params: Some("params-xyz".into()),
        };
        let paged_rt: PagedComments =
            serde_json::from_str(&serde_json::to_string(&paged).unwrap()).unwrap();
        assert_eq!(paged_rt, paged);
        assert_eq!(
            serde_json::from_str::<PagedComments>("{}").unwrap(),
            PagedComments::default()
        );

        let details = VideoDetails {
            video_id: "dQw4w9WgXcQ".into(),
            title: "Sample Video".into(),
            channel: "Sample Channel".into(),
            channel_id: Some("UC123".into()),
            channel_avatar_url: Some("https://yt3.ggpht.com/ch.jpg".into()),
            subscriber_count_text: Some("1.2M subscribers".into()),
            view_count_text: Some("10M views".into()),
            like_count_text: Some("250K".into()),
            publish_date_text: Some("Jan 1, 2026".into()),
            description: "0:00 Intro\nhttps://example.com".into(),
            tags: vec!["music".into(), "live".into()],
            thumbnail_hd_url: Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg".into()),
            comments_continuation: Some("cont-c".into()),
            top_comments_continuation: Some("cont-top".into()),
            newest_comments_continuation: Some("cont-new".into()),
            comment_count_text: Some("2,340".into()),
            create_comment_params: Some("params-xyz".into()),
        };
        let details_rt: VideoDetails =
            serde_json::from_str(&serde_json::to_string(&details).unwrap()).unwrap();
        assert_eq!(details_rt, details);
        assert_eq!(
            serde_json::from_str::<VideoDetails>("{}").unwrap(),
            VideoDetails::default()
        );
    }

    #[test]
    fn playlist_deserializes_legacy_json_without_source_fields() {
        let legacy = r#"{"id":"pl-1","name":"Favorites","description":null,"created_at":1700000000,"updated_at":1700000001,"item_count":3}"#;
        let parsed: Playlist = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.id, "pl-1");
        assert_eq!(parsed.name, "Favorites");
        assert_eq!(parsed.item_count, 3);
        assert_eq!(parsed.source_playlist_id, None);
        assert_eq!(parsed.source_url, None);
        assert_eq!(parsed.source_thumbnail_url, None);
        assert_eq!(parsed.last_synced_at, None);
    }

    #[test]
    fn library_sort_prefs_defaults_and_empty_json_fallback() {
        let from_empty: LibrarySortPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(from_empty, LibrarySortPrefs::default());
        assert_eq!(from_empty.history, HistorySort::Recent);
        assert_eq!(from_empty.downloads, DownloadsSort::Newest);
        assert_eq!(from_empty.playlist_list, PlaylistListSort::Default);
        assert_eq!(from_empty.playlist_tracks, PlaylistTrackSort::Default);
        assert_eq!(from_empty.subscriptions, SubscriptionSort::Activity);
        assert_eq!(from_empty.watch_later, FeedSort::Default);
        assert_eq!(from_empty.liked_music, FeedSort::Default);
        assert_eq!(from_empty.local, LocalLibrarySort::TitleAsc);

        assert!(ChannelVideoSort::Latest.is_server_sort());
        assert!(ChannelVideoSort::Popular.is_server_sort());
        assert!(ChannelVideoSort::Oldest.is_server_sort());
        assert!(!ChannelVideoSort::DurationDesc.is_server_sort());
        assert!(!ChannelVideoSort::DurationAsc.is_server_sort());
        assert!(!ChannelVideoSort::TitleAsc.is_server_sort());

        assert!(SearchSort::Relevance.is_server_sort());
        assert!(SearchSort::UploadDate.is_server_sort());
        assert!(SearchSort::ViewCount.is_server_sort());
        assert!(!SearchSort::DurationDesc.is_server_sort());
        assert!(!SearchSort::DurationAsc.is_server_sort());

        let custom = LibrarySortPrefs {
            history: HistorySort::MostPlayed,
            downloads: DownloadsSort::Kind,
            playlist_list: PlaylistListSort::TrackCountDesc,
            playlist_tracks: PlaylistTrackSort::ArtistAsc,
            subscriptions: SubscriptionSort::NameAsc,
            watch_later: FeedSort::DurationAsc,
            liked_music: FeedSort::ViewsDesc,
            local: LocalLibrarySort::DurationDesc,
        };
        let rt: LibrarySortPrefs =
            serde_json::from_str(&serde_json::to_string(&custom).unwrap()).unwrap();
        assert_eq!(rt, custom);
    }

    #[test]
    fn hybrid_sort_helpers_are_deterministic_case_insensitive_and_non_destructive() {
        let mut a = MediaItem::from_youtube("id_a", "zebra Song", "Beta Artist");
        a.duration_sec = 0.0; // unknown/live sinks to bottom for both DurationDesc & DurationAsc
        a.view_count = None;

        let mut b = MediaItem::from_youtube("id_b", "Alpha Track", "alpha Artist");
        b.duration_sec = 240.0;
        b.view_count = Some(500);

        let mut c = MediaItem::from_youtube("id_c", "đêm nhạc", "Alpha Artist");
        c.duration_sec = 95.0;
        c.view_count = Some(25_000);

        let mut d = MediaItem::from_youtube("id_d", "beta track", "Gamma");
        d.duration_sec = 240.0;
        d.view_count = Some(500);

        let items = vec![a, b, c, d];

        // FeedSort
        assert_eq!(
            sort_media_indices_by_feed(&items, FeedSort::Default),
            vec![0, 1, 2, 3]
        );
        assert_eq!(
            sort_media_indices_by_feed(&items, FeedSort::ViewsDesc),
            vec![2, 1, 3, 0]
        );
        assert_eq!(
            sort_media_indices_by_feed(&items, FeedSort::DurationDesc),
            vec![1, 3, 2, 0]
        );
        assert_eq!(
            sort_media_indices_by_feed(&items, FeedSort::DurationAsc),
            vec![2, 1, 3, 0]
        );
        assert_eq!(
            sort_media_indices_by_feed(&items, FeedSort::TitleAsc),
            vec![1, 3, 0, 2]
        );

        // ChannelVideoSort & SearchSort
        assert_eq!(
            sort_media_indices_by_channel(&items, ChannelVideoSort::Popular),
            vec![0, 1, 2, 3]
        );
        assert_eq!(
            sort_media_indices_by_channel(&items, ChannelVideoSort::DurationAsc),
            vec![2, 1, 3, 0]
        );
        assert_eq!(
            sort_media_indices_by_search(&items, SearchSort::UploadDate),
            vec![0, 1, 2, 3]
        );
        assert_eq!(
            sort_media_indices_by_search(&items, SearchSort::DurationDesc),
            vec![1, 3, 2, 0]
        );

        // PlaylistTrackSort
        assert_eq!(
            sort_media_indices_by_playlist_track(&items, PlaylistTrackSort::Default),
            vec![0, 1, 2, 3]
        );
        assert_eq!(
            sort_media_indices_by_playlist_track(&items, PlaylistTrackSort::ArtistAsc),
            vec![1, 2, 0, 3]
        );
        assert_eq!(
            sort_media_indices_by_playlist_track(&items, PlaylistTrackSort::ViewsDesc),
            vec![2, 1, 3, 0]
        );

        // LocalLibrarySort
        assert_eq!(
            sort_media_indices_by_local(&items, LocalLibrarySort::TitleAsc),
            vec![1, 3, 0, 2]
        );
        assert_eq!(
            sort_media_indices_by_local(&items, LocalLibrarySort::ArtistAsc),
            vec![1, 2, 0, 3]
        );
        assert_eq!(
            sort_media_indices_by_local(&items, LocalLibrarySort::DurationDesc),
            vec![1, 3, 2, 0]
        );
        assert_eq!(
            sort_media_indices_by_local(&items, LocalLibrarySort::DurationAsc),
            vec![2, 1, 3, 0]
        );

        // PlaylistListSort
        let playlists = vec![
            Playlist {
                id: "p1".into(),
                name: "Chill".into(),
                description: None,
                created_at: 1,
                updated_at: 2,
                item_count: 5,
                source_playlist_id: None,
                source_url: None,
                source_thumbnail_url: None,
                last_synced_at: None,
            },
            Playlist {
                id: "p2".into(),
                name: "ambient".into(),
                description: None,
                created_at: 1,
                updated_at: 3,
                item_count: 18,
                source_playlist_id: None,
                source_url: None,
                source_thumbnail_url: None,
                last_synced_at: None,
            },
            Playlist {
                id: "p3".into(),
                name: "Beats".into(),
                description: None,
                created_at: 1,
                updated_at: 1,
                item_count: 18,
                source_playlist_id: None,
                source_url: None,
                source_thumbnail_url: None,
                last_synced_at: None,
            },
        ];
        assert_eq!(
            sort_playlist_indices(&playlists, PlaylistListSort::Default),
            vec![0, 1, 2]
        );
        assert_eq!(
            sort_playlist_indices(&playlists, PlaylistListSort::NameAsc),
            vec![1, 2, 0]
        );
        assert_eq!(
            sort_playlist_indices(&playlists, PlaylistListSort::TrackCountDesc),
            vec![1, 2, 0]
        );

        // HistorySort
        let history = vec![
            HistoryEntry {
                item: items[0].clone(),
                position_sec: 0.0,
                played_at: 100,
                play_count: 5,
            },
            HistoryEntry {
                item: items[1].clone(),
                position_sec: 12.0,
                played_at: 300,
                play_count: 1,
            },
            HistoryEntry {
                item: items[2].clone(),
                position_sec: 45.0,
                played_at: 200,
                play_count: 5,
            },
        ];
        assert_eq!(
            sort_history_indices(&history, HistorySort::Recent),
            vec![1, 2, 0]
        );
        assert_eq!(
            sort_history_indices(&history, HistorySort::MostPlayed),
            vec![2, 0, 1]
        );
        assert_eq!(
            sort_history_indices(&history, HistorySort::DurationDesc),
            vec![1, 2, 0]
        );
        assert_eq!(
            sort_history_indices(&history, HistorySort::TitleAsc),
            vec![1, 0, 2]
        );

        // DownloadsSort
        let downloads = vec![
            DownloadRecord {
                id: "d1".into(),
                media_id: "m1".into(),
                title: "zeta".into(),
                channel: "C".into(),
                thumbnail_url: None,
                kind: DownloadKind::Video1080p,
                status: DownloadStatus::Completed,
                progress_pct: 100.0,
                speed_text: None,
                eta_text: None,
                output_path: None,
                file_size_bytes: None,
                created_at: 100,
            },
            DownloadRecord {
                id: "d2".into(),
                media_id: "m2".into(),
                title: "Alpha".into(),
                channel: "C".into(),
                thumbnail_url: None,
                kind: DownloadKind::AudioM4a,
                status: DownloadStatus::Completed,
                progress_pct: 100.0,
                speed_text: None,
                eta_text: None,
                output_path: None,
                file_size_bytes: None,
                created_at: 300,
            },
            DownloadRecord {
                id: "d3".into(),
                media_id: "m3".into(),
                title: "beta".into(),
                channel: "C".into(),
                thumbnail_url: None,
                kind: DownloadKind::AudioOpus,
                status: DownloadStatus::Queued,
                progress_pct: 0.0,
                speed_text: None,
                eta_text: None,
                output_path: None,
                file_size_bytes: None,
                created_at: 200,
            },
        ];
        assert_eq!(
            sort_download_indices(&downloads, DownloadsSort::Newest),
            vec![1, 2, 0]
        );
        assert_eq!(
            sort_download_indices(&downloads, DownloadsSort::TitleAsc),
            vec![1, 2, 0]
        );
        assert_eq!(
            sort_download_indices(&downloads, DownloadsSort::Kind),
            vec![1, 2, 0]
        );

        // SubscriptionSort
        let subs = vec![
            ChannelSubscription {
                channel_id: "c1".into(),
                name: "Zeta".into(),
                handle: None,
                avatar_url: None,
                subscribed_at: 500,
                unread: false,
            },
            ChannelSubscription {
                channel_id: "c2".into(),
                name: "beta".into(),
                handle: None,
                avatar_url: None,
                subscribed_at: 100,
                unread: true,
            },
            ChannelSubscription {
                channel_id: "c3".into(),
                name: "Alpha".into(),
                handle: None,
                avatar_url: None,
                subscribed_at: 300,
                unread: true,
            },
        ];
        assert_eq!(
            sort_subscription_indices(&subs, SubscriptionSort::Activity),
            vec![2, 1, 0]
        );
        assert_eq!(
            sort_subscription_indices(&subs, SubscriptionSort::NameAsc),
            vec![2, 1, 0]
        );
        assert_eq!(
            sort_subscription_indices(&subs, SubscriptionSort::RecentlyAdded),
            vec![0, 2, 1]
        );
    }

    #[test]
    fn repeat_mode_cycles_and_playback_order_prefs_serde_defaults() {
        assert_eq!(RepeatMode::default(), RepeatMode::Off);
        assert!(!RepeatMode::Off.is_active());
        assert!(RepeatMode::All.is_active());
        assert!(RepeatMode::One.is_active());
        assert_eq!(RepeatMode::Off.next(), RepeatMode::All);
        assert_eq!(RepeatMode::All.next(), RepeatMode::One);
        assert_eq!(RepeatMode::One.next(), RepeatMode::Off);

        let from_empty: PlaybackOrderPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(from_empty, PlaybackOrderPrefs::default());
        assert_eq!(from_empty.repeat, RepeatMode::Off);
        assert!(!from_empty.shuffle);

        let custom = PlaybackOrderPrefs {
            repeat: RepeatMode::One,
            shuffle: true,
        };
        let rt: PlaybackOrderPrefs =
            serde_json::from_str(&serde_json::to_string(&custom).unwrap()).unwrap();
        assert_eq!(rt, custom);
    }
}
