use crate::i18n::{strings, UiStrings};
use crate::icons::{render_icon, IconKind};
use crate::macos_window::{self, DisplayNotchGeometry, IslandPointerState};
use crate::marquee::{render_conveyor_marquee, MarqueeConfig};
use crate::motion::{SpringRgb, SpringValue, SPRING_INERTIA};
use crate::state::ZefluxServices;
use crate::text::clean_clamp;
use crate::views::row_window::{ListAnchor, ListViewport};
use gpui::{
    canvas, div, img, point, prelude::*, px, quad, rgba, size, BorderStyle, Bounds, BoxShadow,
    Context, Corners, Edges, ExternalPaths, FocusHandle, FontWeight, KeyDownEvent, MouseButton,
    MouseMoveEvent, ObjectFit, Pixels, Render, ScrollHandle, ScrollWheelEvent, SharedString,
    Window,
};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeflux_core::{
    model::format_duration, AmbientSettings, DownloadStatus, DynamicIslandDisplayMode,
    DynamicIslandHoverMode, PlaybackMode, RepeatMode, SpringParams, ZefluxPalette,
    SPRING_ISLAND_COLLAPSE, SPRING_ISLAND_CONTENT, SPRING_ISLAND_ELASTIC, SPRING_ISLAND_PEEK,
    SPRING_ISLAND_REDUCED, SPRING_ISLAND_TAB,
};
use zeflux_gpu::{
    paint_brand_mark, paint_download_ring, paint_dynamic_island_shell,
    paint_dynamic_island_spectrum, paint_island_hud_bar, paint_vinyl_halo,
    paint_waveform_scrubber_with_duration, DynamicIslandShellStyle,
};
use zeflux_yt::{extract_playlist_id, parse_youtube_url};

/// Fixed transparent GPUI overlay canvas dimensions (no OS window resize per animation frame).
pub const ISLAND_CANVAS_W: f32 = 540.0;
pub const ISLAND_CANVAS_H: f32 = 312.0;

/// Leave hysteresis delay before collapsing an unpinned Expanded island (`350ms`).
pub const LEAVE_HYSTERESIS_MS: u64 = 350;
/// Grace period after pausing playback before Compact settles dormantly into the notch.
pub const PAUSE_TO_DORMANT_SECS: u64 = 4;

/// Active Mini-Hub tab inside the Expanded Dynamic Island.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IslandTab {
    #[default]
    NowPlaying,
    Lyrics,
    Queue,
    Ambient,
    Downloads,
}

impl IslandTab {
    pub const ALL: [Self; 5] = [
        Self::NowPlaying,
        Self::Lyrics,
        Self::Queue,
        Self::Ambient,
        Self::Downloads,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::NowPlaying => 0,
            Self::Lyrics => 1,
            Self::Queue => 2,
            Self::Ambient => 3,
            Self::Downloads => 4,
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::NowPlaying => IconKind::AudioWave,
            Self::Lyrics => IconKind::LyricsLines,
            Self::Queue => IconKind::QueueList,
            Self::Ambient => IconKind::AmbientWave,
            Self::Downloads => IconKind::Download,
        }
    }

    pub fn label(self, s: &UiStrings) -> &'static str {
        match self {
            Self::NowPlaying => s.island_tab_playing,
            Self::Lyrics => s.island_tab_lyrics,
            Self::Queue => s.island_tab_queue,
            Self::Ambient => s.island_tab_ambient,
            Self::Downloads => s.island_tab_downloads,
        }
    }
}

/// Top-level visual state of the Dynamic Island state machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IslandMode {
    /// Disabled in Settings or hidden during fullscreen video.
    Hidden,
    /// Fused quietly into the physical notch (or tiny dormant pill) while paused & idle.
    #[default]
    Dormant,
    /// Active playback wings flanking the notch (Vinyl/Art left + FFT Spectrum right).
    Compact,
    /// Transient Live Activity banner popping cleanly out of the notch.
    Peek,
    /// Full 5-tab Zeflux Mini-Hub opened via hover dwell, click, or shortcut.
    Expanded,
    /// Drag-and-drop receiver opened automatically when files/URLs approach the notch.
    DropZone,
}

/// Icon class for Control HUD live activity peeks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandHudIcon {
    Volume,
    Muted,
    ModeVideo,
    ModeAudio,
    EqPreset,
}

/// Real-time Zeflux Live Activity events that trigger a smooth Peek morph out of the notch.
#[derive(Clone, Debug, PartialEq)]
pub enum IslandLiveActivity {
    /// P1: SponsorBlock auto-skip with 1-click Undo right on the notch.
    SponsorSkipped {
        label: String,
        skipped_duration_sec: f64,
    },
    /// P2: Tactile Control HUD feedback (Volume / Mute / Morph M / EQ Preset).
    ControlHud {
        icon: IslandHudIcon,
        label: String,
        value_01: Option<f32>,
        value_text: String,
        muted: bool,
    },
    /// P3: Download milestone / completion ping.
    DownloadUpdate {
        download_id: String,
        title: String,
        progress_01: f32,
        completed: bool,
    },
    /// P4: New track started playing.
    TrackChanged {
        title: String,
        artist: String,
        thumbnail_url: Option<String>,
    },
    /// P5: Sleep Timer countdown or Ambient soundscape changed.
    SleepOrAmbient {
        label: String,
        detail: String,
    },
}

impl IslandLiveActivity {
    /// Priority rank (lower number = higher priority).
    pub fn priority(&self) -> u8 {
        match self {
            Self::SponsorSkipped { .. } => 1,
            Self::ControlHud { .. } => 2,
            Self::DownloadUpdate { .. } => 3,
            Self::TrackChanged { .. } => 4,
            Self::SleepOrAmbient { .. } => 5,
        }
    }

    /// Automatic dismissal timeout before collapsing back to Compact / Dormant.
    pub fn default_duration(&self) -> Duration {
        match self {
            Self::SponsorSkipped { .. } => Duration::from_millis(4000),
            Self::ControlHud { .. } => Duration::from_millis(1650),
            Self::DownloadUpdate { completed, .. } => {
                if *completed {
                    Duration::from_millis(3000)
                } else {
                    Duration::from_millis(2200)
                }
            }
            Self::TrackChanged { .. } => Duration::from_millis(2600),
            Self::SleepOrAmbient { .. } => Duration::from_millis(2400),
        }
    }
}

/// Timestamped live activity pushed across `SharedPlaybackState`.
#[derive(Clone, Debug)]
pub struct QueuedLiveActivity {
    pub seq: u64,
    pub activity: IslandLiveActivity,
    pub created_at: Instant,
}

/// Commands dispatched from `DynamicIslandWindow` back to `ZefluxAppShell`.
#[derive(Clone, Debug)]
pub enum IslandCommand {
    TogglePlayPause,
    Prev,
    Next,
    Seek(f64),
    SetVolume(f32),
    ToggleMute,
    MorphPlaybackMode,
    TogglePip,
    FocusMainWindow { open_stage: bool },
    PlayQueueIndex(usize),
    PlayAutoplayIndex(usize),
    ToggleAutoplay,
    EnsureAutoplayLoaded,
    CycleDisplay,
    ToggleShuffle,
    CycleRepeat,
    SetAmbient(AmbientSettings),
    SetSleepTimer(Option<u32>),
    AdjustLyricsOffset(f64),
    UndoSponsorSkip,
    CancelDownload(String),
    PlayDownload(String),
    RevealDownload(String),
    DropExternalPaths { paths: Vec<PathBuf>, enqueue_only: bool },
    DropUrl { url: String, enqueue_only: bool },
    PickLocalFiles { enqueue_only: bool },
}

/// Target geometry computed purely from `(mode, tab, notch_geometry, scroll_swell)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IslandTargetGeometry {
    pub width: f32,
    pub height: f32,
    pub ear_radius: f32,
    pub corner_radius: f32,
    pub top_offset: f32,
    pub opacity: f32,
}

/// Pure geometry resolver for all Dynamic Island states across:
/// 1. Physical MacBook Notch (`has_notch = true, attach_to_top_edge = true`)
/// 2. macOS Virtual Top-Edge Notch centered inside the Menu Bar (`has_notch = false, attach_to_top_edge = true`)
/// 3. Non-macOS Detached Top-Center Floating Pill (`attach_to_top_edge = false`)
pub fn compute_island_target_geometry(
    mode: IslandMode,
    tab: IslandTab,
    geom: DisplayNotchGeometry,
    scroll_swell: f32,
    peek_tall: bool,
) -> IslandTargetGeometry {
    let attached = geom.attach_to_top_edge || geom.has_notch;
    let physical_notch = geom.has_notch;
    let dormant_w = if physical_notch {
        geom.notch_width.clamp(160.0, 224.0)
    } else if attached {
        // Sleek virtual notch centered inside the empty middle of the macOS Menu Bar
        136.0
    } else {
        136.0
    };
    let dormant_h = if physical_notch {
        geom.notch_height.clamp(30.0, 38.0)
    } else if attached {
        // Fits cleanly inside the standard 24-30pt macOS Menu Bar without overlapping app windows
        geom.menu_bar_height.clamp(24.0, 30.0)
    } else {
        28.0
    };
    let top_offset = if attached { 0.0 } else { 8.0 };
    let swell = scroll_swell.clamp(0.0, 14.0);

    match mode {
        IslandMode::Hidden => IslandTargetGeometry {
            width: dormant_w * 0.85,
            height: if attached { dormant_h * 0.85 } else { 18.0 },
            ear_radius: if attached { 6.0 } else { 0.0 },
            corner_radius: 12.0,
            top_offset,
            opacity: 0.0,
        },
        IslandMode::Dormant => IslandTargetGeometry {
            width: dormant_w,
            height: dormant_h,
            ear_radius: if attached { 9.0 } else { 0.0 },
            corner_radius: if attached { 13.0 } else { 14.0 },
            top_offset,
            // Visible as a subtle flush virtual notch on macOS; hidden when detached on Win/Linux until hovered
            opacity: if attached { 1.0 } else { 0.0 },
        },
        IslandMode::Compact => IslandTargetGeometry {
            width: (if physical_notch {
                dormant_w + 106.0
            } else {
                262.0
            }) + swell,
            height: if physical_notch {
                dormant_h.max(36.0)
            } else if attached {
                dormant_h.max(32.0)
            } else {
                36.0
            },
            ear_radius: if attached { 11.0 } else { 0.0 },
            corner_radius: if attached { 16.0 } else { 18.0 },
            top_offset,
            opacity: 1.0,
        },
        IslandMode::Peek => IslandTargetGeometry {
            width: (if peek_tall { 392.0 } else { 368.0 }) + swell * 0.5,
            height: if peek_tall {
                if physical_notch { 78.0 } else { 66.0 }
            } else if physical_notch {
                64.0
            } else {
                56.0
            },
            ear_radius: if attached { 13.0 } else { 0.0 },
            corner_radius: if attached { 21.0 } else { 22.0 },
            top_offset,
            opacity: 1.0,
        },
        IslandMode::Expanded => {
            let extra_top = if physical_notch { 14.0 } else { 0.0 };
            let h = match tab {
                IslandTab::NowPlaying => 216.0 + extra_top,
                IslandTab::Lyrics => 254.0 + extra_top,
                IslandTab::Queue => 260.0 + extra_top,
                IslandTab::Ambient => 250.0 + extra_top,
                IslandTab::Downloads => 254.0 + extra_top,
            };
            IslandTargetGeometry {
                width: 472.0,
                height: h,
                ear_radius: if attached { 16.0 } else { 0.0 },
                corner_radius: if attached { 26.0 } else { 24.0 },
                top_offset,
                opacity: 1.0,
            }
        }
        IslandMode::DropZone => IslandTargetGeometry {
            width: 448.0,
            height: if physical_notch { 196.0 } else { 182.0 },
            ear_radius: if attached { 15.0 } else { 0.0 },
            corner_radius: if attached { 26.0 } else { 24.0 },
            top_offset,
            opacity: 1.0,
        },
    }
}

/// Select the calibrated spring preset for a transition between two Dynamic Island modes.
pub fn select_island_shell_spring(
    from: IslandMode,
    to: IslandMode,
    reduced_motion: bool,
) -> SpringParams {
    if reduced_motion {
        return SPRING_ISLAND_REDUCED;
    }
    match to {
        IslandMode::Expanded | IslandMode::DropZone => SPRING_ISLAND_ELASTIC,
        IslandMode::Peek => SPRING_ISLAND_PEEK,
        IslandMode::Compact => {
            if matches!(from, IslandMode::Expanded | IslandMode::DropZone | IslandMode::Peek) {
                SPRING_ISLAND_COLLAPSE
            } else {
                SPRING_ISLAND_ELASTIC
            }
        }
        IslandMode::Dormant | IslandMode::Hidden => SPRING_ISLAND_COLLAPSE,
    }
}

/// Smoothstep helper `t ∈ [edge0, edge1] -> [0.0, 1.0]` for phase-offset staggered content reveal.
#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Extract a YouTube URL from a dropped macOS `.webloc` or Windows `.url` bookmark file.
pub fn extract_youtube_url_from_bookmark_file(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "webloc" && ext != "url" {
        return None;
    }
    let raw = std::fs::read_to_string(path).ok()?;
    for token in raw.split(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"' || c == '\'')
    {
        let candidate = token.trim().trim_start_matches("URL=");
        if (candidate.starts_with("https://") || candidate.starts_with("http://"))
            && parse_youtube_url(candidate).is_some()
        {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Check if a file path has a supported audio/video media extension for direct Dynamic Island drop.
pub fn is_supported_media_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "opus" | "mp4" | "mkv" | "mov" | "webm"
    )
}

/// Validated media payload extracted from the OS clipboard for Dynamic Island DropZone paste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardDropPayload {
    YouTubeUrl(String),
    LocalPaths(Vec<PathBuf>),
}

fn normalize_youtube_url_candidate(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches(['<', '>', '"', '\'', '(', ')', '[', ']'])
        .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}']);
    if trimmed.is_empty() {
        return None;
    }
    if parse_youtube_url(trimmed).is_some() {
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            return Some(trimmed.to_string());
        }
        return Some(format!("https://{trimmed}"));
    }
    None
}

fn decode_percent_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_pasted_local_media_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches(['"', '\'', '<', '>']);
    if trimmed.is_empty() {
        return None;
    }
    let path_str = if let Some(rest) = trimmed.strip_prefix("file://localhost/") {
        format!("/{}", decode_percent_path(rest))
    } else if let Some(rest) = trimmed.strip_prefix("file:///") {
        format!("/{}", decode_percent_path(rest))
    } else if trimmed.starts_with('/') || trimmed.starts_with("~/") {
        trimmed.to_string()
    } else {
        return None;
    };
    let path = if let Some(rel) = path_str.strip_prefix("~/") {
        std::env::var_os("HOME").map(PathBuf::from)?.join(rel)
    } else {
        PathBuf::from(path_str)
    };
    if is_supported_media_path(&path) && path.exists() {
        Some(path)
    } else {
        None
    }
}

/// Extract a playable YouTube URL (even inside multi-word share text, newlines, or brackets)
/// or copied local audio/video file paths from clipboard texts & Finder file URLs.
pub fn extract_drop_payload_from_clipboard(
    texts: &[String],
    file_paths: &[PathBuf],
) -> Option<ClipboardDropPayload> {
    // 1. Check copied Finder files & .webloc/.url bookmarks first
    let mut media_paths = Vec::new();
    for p in file_paths {
        if let Some(url) = extract_youtube_url_from_bookmark_file(p) {
            return Some(ClipboardDropPayload::YouTubeUrl(url));
        }
        if is_supported_media_path(p) || p.is_dir() {
            media_paths.push(p.clone());
        }
    }
    if !media_paths.is_empty() {
        return Some(ClipboardDropPayload::LocalPaths(media_paths));
    }

    // 2. Scan clipboard strings for direct or embedded YouTube / YouTube Music URLs
    for text in texts {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(url) = normalize_youtube_url_candidate(trimmed) {
            return Some(ClipboardDropPayload::YouTubeUrl(url));
        }
        for token in trimmed.split(|c: char| {
            c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | '[' | ']')
        }) {
            if let Some(url) = normalize_youtube_url_candidate(token) {
                return Some(ClipboardDropPayload::YouTubeUrl(url));
            }
        }
        // Bare YouTube playlist ID (`PL...`, `OLAK5uy_...`, etc.)
        if let Some(pid) = extract_playlist_id(trimmed) {
            return Some(ClipboardDropPayload::YouTubeUrl(format!(
                "https://www.youtube.com/playlist?list={pid}"
            )));
        }
    }

    // 3. Fallback: pasted local audio/video paths (`file:///...` or `/path/to/song.flac`)
    let mut text_paths = Vec::new();
    for text in texts {
        for line in text.lines() {
            if let Some(p) = parse_pasted_local_media_path(line) {
                if !text_paths.contains(&p) {
                    text_paths.push(p);
                }
            }
        }
    }
    if !text_paths.is_empty() {
        return Some(ClipboardDropPayload::LocalPaths(text_paths));
    }

    None
}

/// Pure pin / outside-click dismissal rule:
/// - Explicitly `pinned == true` NEVER dismisses when clicking or focusing outside on other apps.
/// - Temporarily `click_opened == true` (opened by clicking Compact/Dormant/Peek without pinning)
///   cleanly dismisses on an outside click.
#[inline]
pub fn should_outside_click_dismiss(pinned: bool, click_opened: bool) -> bool {
    !pinned && click_opened
}

/// Pure hover-leave collapse rule: collapses Expanded on leave hysteresis ONLY when neither
/// explicitly `pinned` nor temporarily `click_opened` nor actively dragging a slider.
#[inline]
pub fn should_hover_leave_collapse(
    pinned: bool,
    click_opened: bool,
    dragging_control: bool,
) -> bool {
    !pinned && !click_opened && !dragging_control
}

/// Active Peek item held inside `DynamicIslandWindow`.
#[derive(Clone, Debug)]
struct ActivePeek {
    activity: IslandLiveActivity,
    expires_at: Instant,
    started_at: Instant,
}

/// What the island does between two ticks of its loop, and the milliseconds between them.
enum Pace {
    /// Its picture moves on its own, so every tick draws it.
    Moving(u64),
    /// Its picture rests, so a tick only looks for something that changed it.
    Resting(u64),
}

/// Everything a resting island draws. While it stays equal, the last painted frame is still right.
#[derive(Clone, Debug, PartialEq)]
struct StillPicture {
    mode: IslandMode,
    display: DisplayNotchGeometry,
    /// RMS, vocal and beat, which tint the shell rim and the vinyl halo.
    energy: [f32; 3],
    /// Contents of the Compact wings.
    wings: Option<StillWings>,
}

#[derive(Clone, Debug, PartialEq)]
struct StillWings {
    title: Option<String>,
    artwork_ready: bool,
    vinyl_angle_rad: f32,
    download_pct: Option<f32>,
    sleep_timer_set: bool,
}

/// System-wide floating Notch / Top-Pill Dynamic Island GPUI Window.
pub struct DynamicIslandWindow {
    services: Arc<ZefluxServices>,
    focus_handle: FocusHandle,
    mode: IslandMode,
    tab: IslandTab,
    /// Explicitly locked open via the Pin button — stays fixed even when clicking/focusing other apps.
    pinned: bool,
    /// Temporarily opened by clicking Compact/Dormant/Peek (dismisses on outside click unless pinned).
    click_opened: bool,
    display_geom: DisplayNotchGeometry,
    last_display_mode: DynamicIslandDisplayMode,
    last_display_name: Option<String>,
    last_display_poll: Instant,
    queue_scroll: ScrollHandle,
    queue_anchor: ListAnchor,
    last_track_id: Option<String>,
    track_marquee_epoch: Instant,

    // Hover dwell, leave hysteresis & DropZone tracking
    pointer_inside_hit: bool,
    hover_entered_at: Option<Instant>,
    hover_left_at: Option<Instant>,
    was_ignoring_mouse: bool,
    was_mouse_down_outside: bool,
    drop_target_enqueue: bool,
    external_drag_active: bool,
    drop_opened_by_click: bool,
    drop_feedback: Option<(String, bool, Instant)>,
    drop_clipboard_change_count: Option<isize>,
    drop_clipboard_preview: Option<ClipboardDropPayload>,

    // Playback & Live Activity tracking
    active_peek: Option<ActivePeek>,
    last_seen_activity_seq: u64,
    last_playing_at: Option<Instant>,
    scrubber_hover_progress: Option<f32>,
    scrubber_dragging: bool,
    volume_dragging: bool,

    // 120Hz Apple Liquid Elastic Spring Choreography
    width_spring: SpringValue,
    height_spring: SpringValue,
    ear_spring: SpringValue,
    corner_spring: SpringValue,
    top_spring: SpringValue,
    opacity_spring: SpringValue,
    expand_spring: SpringValue,
    content_spring: SpringValue,
    compact_spring: SpringValue,
    peek_spring: SpringValue,
    drop_spring: SpringValue,
    tab_spring: SpringValue,
    hud_bar_spring: SpringValue,
    scroll_swell_spring: SpringValue,
    ambient_rgb_spring: SpringRgb,

    started_at: Instant,
    last_tick_at: Instant,
    expand_triggered_at: Option<Instant>,
    shimmer_burst_start: Option<Instant>,
    /// Picture of the last painted frame, `None` while something on it was moving.
    painted: Option<StillPicture>,
}

impl DynamicIslandWindow {
    pub fn new(services: Arc<ZefluxServices>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (init_disp_mode, init_disp_name, init_track_id) = {
            let b = services.shared_bridge.read();
            (
                b.island_display_mode,
                b.island_display_name.clone(),
                b.current_item.as_ref().map(|i| i.id.clone()),
            )
        };
        let geom = macos_window::detect_display_notch_geometry(
            init_disp_mode,
            init_disp_name.as_deref(),
        );
        // Defer AppKit `setStyleMask` + `setFrame` out of GPUI's `open_window` borrow to prevent
        // synchronous `windowDidResize:` / `displayLayer:` re-entrancy (`RefCell already borrowed`).
        window.defer(cx, move |window, _| {
            macos_window::configure_dynamic_island_window(window);
            macos_window::position_dynamic_island_window(
                window,
                geom,
                ISLAND_CANVAS_W as f64,
                ISLAND_CANVAS_H as f64,
            );
        });

        let init_mode = if services.media.snapshot().is_playing {
            IslandMode::Compact
        } else {
            IslandMode::Dormant
        };
        let target = compute_island_target_geometry(init_mode, IslandTab::NowPlaying, geom, 0.0, false);
        let now = Instant::now();

        let focus_handle = cx.focus_handle();

        // Adaptive 120Hz / 60Hz / 22Hz / 5Hz Eco render & global pointer poller
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let sleep_ms = this
                    .read_with(cx, |island, _| match island.pace() {
                        Pace::Moving(ms) | Pace::Resting(ms) => ms,
                    })
                    .unwrap_or(100);
                cx.background_executor()
                    .timer(Duration::from_millis(sleep_ms))
                    .await;
                let alive = this
                    .update_in(cx, |island, window, cx| {
                        island.on_background_tick(window, cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        Self {
            services,
            focus_handle,
            mode: init_mode,
            tab: IslandTab::NowPlaying,
            pinned: false,
            click_opened: false,
            display_geom: geom,
            last_display_mode: init_disp_mode,
            last_display_name: init_disp_name,
            last_display_poll: now,
            queue_scroll: ScrollHandle::new(),
            queue_anchor: ListAnchor::default(),
            last_track_id: init_track_id,
            track_marquee_epoch: now,
            pointer_inside_hit: false,
            hover_entered_at: None,
            hover_left_at: None,
            was_ignoring_mouse: true,
            was_mouse_down_outside: false,
            drop_target_enqueue: false,
            external_drag_active: false,
            drop_opened_by_click: false,
            drop_feedback: None,
            drop_clipboard_change_count: None,
            drop_clipboard_preview: None,
            active_peek: None,
            last_seen_activity_seq: 0,
            last_playing_at: None,
            scrubber_hover_progress: None,
            scrubber_dragging: false,
            volume_dragging: false,
            width_spring: SpringValue::new(target.width, SPRING_ISLAND_ELASTIC),
            height_spring: SpringValue::new(target.height, SPRING_ISLAND_ELASTIC),
            ear_spring: SpringValue::new(target.ear_radius, SPRING_ISLAND_ELASTIC),
            corner_spring: SpringValue::new(target.corner_radius, SPRING_ISLAND_ELASTIC),
            top_spring: SpringValue::new(target.top_offset, SPRING_ISLAND_CONTENT),
            opacity_spring: SpringValue::new(target.opacity, SPRING_ISLAND_CONTENT),
            expand_spring: SpringValue::new(0.0, SPRING_ISLAND_ELASTIC),
            content_spring: SpringValue::new(0.0, SPRING_ISLAND_CONTENT),
            compact_spring: SpringValue::new(
                if init_mode == IslandMode::Compact { 1.0 } else { 0.0 },
                SPRING_ISLAND_CONTENT,
            ),
            peek_spring: SpringValue::new(0.0, SPRING_ISLAND_PEEK),
            drop_spring: SpringValue::new(0.0, SPRING_ISLAND_ELASTIC),
            tab_spring: SpringValue::new(0.0, SPRING_ISLAND_TAB),
            hud_bar_spring: SpringValue::new(0.8, SPRING_ISLAND_TAB),
            scroll_swell_spring: SpringValue::new(0.0, SPRING_ISLAND_PEEK),
            ambient_rgb_spring: SpringRgb::new([0.16, 0.28, 0.72], SPRING_INERTIA),
            started_at: now,
            last_tick_at: now,
            expand_triggered_at: None,
            shimmer_burst_start: None,
            painted: None,
        }
    }

    /// Whether the island changes its shape or what it shows. Its tint is left out: that follows the
    /// colours of a playing video and never comes to rest.
    fn is_any_spring_animating(&self) -> bool {
        self.width_spring.is_animating()
            || self.height_spring.is_animating()
            || self.ear_spring.is_animating()
            || self.corner_spring.is_animating()
            || self.top_spring.is_animating()
            || self.opacity_spring.is_animating()
            || self.expand_spring.is_animating()
            || self.content_spring.is_animating()
            || self.compact_spring.is_animating()
            || self.peek_spring.is_animating()
            || self.drop_spring.is_animating()
            || self.tab_spring.is_animating()
            || self.hud_bar_spring.is_animating()
            || self.scroll_swell_spring.is_animating()
    }

    /// How often the island draws or looks around, which depends on what there is to see:
    /// springs and drags at 120Hz, an open island at 60Hz, and at 30Hz the bars and the title of the
    /// small one, which shows them for as long as something plays.
    fn pace(&self) -> Pace {
        if self.is_any_spring_animating()
            || self.scrubber_dragging
            || self.volume_dragging
            || self.shimmer_burst_start.is_some_and(|t| t.elapsed() < Duration::from_millis(650))
        {
            return Pace::Moving(8);
        }
        let playing = self.services.media.snapshot().is_playing;
        let (has_track, marquee_active) = {
            let b = self.services.shared_bridge.read();
            let has_track = b.current_item.is_some();
            // A physical notch leaves no room for the title between the Compact wings.
            let title_shown = !self.display_geom.has_notch;
            (has_track, title_shown && b.marquee_enabled && !b.reduced_motion && has_track)
        };
        let drifts = playing || marquee_active || self.ambient_rgb_spring.is_animating();
        match self.mode {
            IslandMode::Hidden => Pace::Resting(180),
            IslandMode::Expanded | IslandMode::DropZone => Pace::Moving(16),
            _ if self.hover_entered_at.is_some() => Pace::Moving(16),
            IslandMode::Peek if has_track || self.active_peek.is_some() => Pace::Moving(16),
            IslandMode::Compact if self.active_peek.is_some() => Pace::Moving(16),
            IslandMode::Compact | IslandMode::Peek if drifts => Pace::Moving(33),
            IslandMode::Dormant if self.ambient_rgb_spring.is_animating() => Pace::Moving(33),
            IslandMode::Compact | IslandMode::Peek | IslandMode::Dormant => Pace::Resting(45),
        }
    }

    /// A moving island advances in its render pass, right before it is drawn. At rest the pointer,
    /// the display and the shared state are sampled here, and the window is left alone until that
    /// changes the picture: an idle island costs no frames.
    fn on_background_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_picture().is_some() {
            self.step_frame(window, cx);
        }
        let picture = self.still_picture();
        if picture.is_none() || picture != self.painted {
            cx.notify();
        }
    }

    /// The picture at rest, or `None` while a spring, playback, a marquee or a gesture moves it.
    fn still_picture(&self) -> Option<StillPicture> {
        if let Pace::Moving(_) = self.pace() {
            return None;
        }
        let metrics = self.services.media.latest_metrics();
        Some(StillPicture {
            mode: self.mode,
            display: self.display_geom,
            energy: [metrics.rms, metrics.vocal, metrics.beat_pulse],
            wings: (self.mode == IslandMode::Compact).then(|| {
                let b = self.services.shared_bridge.read();
                let item = b.current_item.as_ref();
                StillWings {
                    title: item.map(|i| i.title.clone()),
                    artwork_ready: item
                        .and_then(|i| i.thumbnail_url.as_deref())
                        .is_some_and(|u| self.services.thumbnails.get_circle(u).is_some()),
                    vinyl_angle_rad: b.vinyl_angle_rad,
                    download_pct: b
                        .downloads
                        .iter()
                        .find(|d| d.status.is_active())
                        .map(|d| d.progress_pct),
                    sleep_timer_set: self
                        .services
                        .media
                        .snapshot()
                        .sleep_timer_remaining_sec
                        .is_some(),
                }
            }),
        })
    }

    fn push_command(&self, cmd: IslandCommand) {
        self.services
            .shared_bridge
            .write()
            .island_commands
            .push_back(cmd);
        self.services.island_cmd_notify.notify_one();
    }

    fn set_mode(&mut self, next: IslandMode, reduced_motion: bool, with_haptic: bool) {
        if self.mode == next {
            return;
        }
        let prev = self.mode;
        self.mode = next;
        let shell_params = select_island_shell_spring(prev, next, reduced_motion);
        self.width_spring.params = shell_params;
        self.height_spring.params = shell_params;
        self.ear_spring.params = shell_params;
        self.corner_spring.params = shell_params;

        let now = Instant::now();
        if next == IslandMode::Expanded || next == IslandMode::DropZone {
            self.expand_triggered_at = Some(now);
            self.shimmer_burst_start = Some(now);
        } else if next == IslandMode::Peek {
            self.shimmer_burst_start = Some(now);
        } else {
            self.expand_triggered_at = None;
        }

        if with_haptic && !reduced_motion {
            macos_window::trigger_haptic_alignment();
        }
    }

    fn select_tab(&mut self, tab: IslandTab, reduced_motion: bool) {
        if self.tab != tab {
            self.tab = tab;
            self.tab_spring.params = if reduced_motion {
                SPRING_ISLAND_REDUCED
            } else {
                SPRING_ISLAND_TAB
            };
            self.tab_spring.set_target(tab.index() as f32);
            self.width_spring.params = if reduced_motion {
                SPRING_ISLAND_REDUCED
            } else {
                SPRING_ISLAND_ELASTIC
            };
            self.height_spring.params = self.width_spring.params;
            if tab == IslandTab::Queue {
                let needs_autoplay = {
                    let b = self.services.shared_bridge.read();
                    b.current_item.is_some()
                        && b.autoplay_enabled
                        && b.autoplay_suggestions.is_empty()
                        && !b.autoplay_loading
                };
                if needs_autoplay {
                    self.push_command(IslandCommand::EnsureAutoplayLoaded);
                }
            }
            if !reduced_motion {
                macos_window::trigger_haptic_alignment();
            }
        }
    }

    fn dismiss_expanded(&mut self, is_playing: bool, reduced_motion: bool) {
        self.pinned = false;
        self.click_opened = false;
        self.hover_entered_at = None;
        self.hover_left_at = None;
        let fallback = if is_playing {
            IslandMode::Compact
        } else {
            IslandMode::Dormant
        };
        self.set_mode(fallback, reduced_motion, false);
    }

    /// Evaluate hit-rect of the currently rendered island silhouette inside the fixed canvas.
    fn current_hit_rect(&self) -> (f32, f32, f32, f32) {
        let attached = self.display_geom.attach_to_top_edge || self.display_geom.has_notch;
        let w = self.width_spring.value.max(136.0);
        let h = self.height_spring.value.max(26.0);
        let top = if attached {
            0.0
        } else {
            self.top_spring.value.max(0.0)
        };
        let pad_x = if self.mode == IslandMode::Dormant { 14.0 } else { 10.0 };
        let pad_bottom = if self.mode == IslandMode::Dormant { 6.0 } else { 8.0 };
        let x0 = (ISLAND_CANVAS_W - w) * 0.5 - pad_x;
        let y0 = if attached {
            0.0
        } else {
            (top - 8.0).max(0.0)
        };
        let x1 = x0 + w + pad_x * 2.0;
        let y1 = top + h + pad_bottom;
        (x0, y0, x1, y1)
    }

    /// Advance display detection, Live Activity ingestion, hover dwell/hysteresis,
    /// click-through gating, and 120Hz spring physics before painting this frame.
    fn step_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick_at).as_secs_f32().clamp(0.001, 0.05);
        self.last_tick_at = now;

        // Read bridge state & ingest any new live activities
        let (
            enabled,
            display_mode,
            display_name,
            hover_mode,
            live_activities_enabled,
            reduced_motion,
            app_video_fs,
            aura_rgb,
            new_activity,
            has_active_download,
            toggle_expand_req,
            current_track_id,
        ) = {
            let mut b = self.services.shared_bridge.write();
            let incoming = b
                .island_live_activity
                .as_ref()
                .filter(|ev| ev.seq > self.last_seen_activity_seq)
                .cloned();
            if let Some(ref ev) = incoming {
                self.last_seen_activity_seq = ev.seq;
            }
            let dl_active = b.downloads.iter().any(|d| d.status.is_active());
            let toggle_req = std::mem::take(&mut b.request_toggle_island_expand);
            (
                b.island_enabled,
                b.island_display_mode,
                b.island_display_name.clone(),
                b.island_hover_mode,
                b.island_live_activities,
                b.reduced_motion,
                b.video_fullscreen_active,
                b.aura_rgb,
                incoming,
                dl_active,
                toggle_req,
                b.current_item.as_ref().map(|i| i.id.clone()),
            )
        };

        if current_track_id != self.last_track_id {
            self.last_track_id = current_track_id;
            self.track_marquee_epoch = now;
        }

        let snap = self.services.media.snapshot();
        let is_playing = snap.is_playing || snap.mic_active;
        if is_playing {
            self.last_playing_at = Some(now);
        }

        if self.mode == IslandMode::DropZone {
            if let Some((_, _, shown_at)) = &self.drop_feedback {
                if now.duration_since(*shown_at) >= Duration::from_secs(3) {
                    self.drop_feedback = None;
                }
            }
            let cur_cc = macos_window::clipboard_change_count();
            if cur_cc.is_none() || cur_cc != self.drop_clipboard_change_count {
                self.drop_clipboard_change_count = cur_cc;
                self.drop_clipboard_preview = self.read_clipboard_payload(cx);
            }
        } else if self.drop_feedback.is_some() {
            self.drop_feedback = None;
        }

        // 1. Poll macOS display / notch / fullscreen geometry immediately on display change or ~4Hz
        let display_pref_changed =
            display_mode != self.last_display_mode || display_name != self.last_display_name;
        if display_pref_changed
            || now.duration_since(self.last_display_poll) >= Duration::from_millis(250)
        {
            self.last_display_poll = now;
            self.last_display_mode = display_mode;
            self.last_display_name = display_name.clone();
            let next_geom = macos_window::detect_display_notch_geometry(
                display_mode,
                display_name.as_deref(),
            );
            if next_geom != self.display_geom {
                self.display_geom = next_geom;
                let g = next_geom;
                window.defer(cx, move |window, _| {
                    macos_window::position_dynamic_island_window(
                        window,
                        g,
                        ISLAND_CANVAS_W as f64,
                        ISLAND_CANVAS_H as f64,
                    );
                });
            }
        }

        // 2. Fullscreen / Disabled hard hide gate
        let should_hide = !enabled || app_video_fs || self.display_geom.fullscreen_space_likely;
        if should_hide {
            if !enabled {
                self.pinned = false;
                self.click_opened = false;
            }
            self.hover_entered_at = None;
            self.hover_left_at = None;
            self.active_peek = None;
            self.set_mode(IslandMode::Hidden, reduced_motion, false);
            if !self.was_ignoring_mouse {
                macos_window::set_window_ignores_mouse_events(window, true);
                self.was_ignoring_mouse = true;
            }
        } else {
            // Wake from Hidden cleanly (restore Expanded if user had explicitly pinned it)
            if self.mode == IslandMode::Hidden {
                let wake_mode = if self.pinned {
                    IslandMode::Expanded
                } else if is_playing || has_active_download {
                    IslandMode::Compact
                } else {
                    IslandMode::Dormant
                };
                self.set_mode(wake_mode, reduced_motion, false);
            }

            // 3. Ingest new Live Activity event respecting priority rules
            if live_activities_enabled {
                if let Some(ev) = new_activity {
                    if let IslandLiveActivity::ControlHud {
                        value_01: Some(v), ..
                    } = &ev.activity
                    {
                        self.hud_bar_spring.set_target(*v);
                    }
                    let should_replace = self.active_peek.as_ref().is_none_or(|cur| {
                        ev.activity.priority() <= cur.activity.priority()
                            || now >= cur.expires_at
                    });
                    if should_replace {
                        let dur = ev.activity.default_duration();
                        self.active_peek = Some(ActivePeek {
                            activity: ev.activity,
                            started_at: now,
                            expires_at: now + dur,
                        });
                        // Only pop into Peek if user isn't actively using Expanded Mini-Hub or DropZone
                        if !matches!(self.mode, IslandMode::Expanded | IslandMode::DropZone) {
                            self.set_mode(IslandMode::Peek, reduced_motion, false);
                        }
                    }
                }
            }

            // Expire finished Peek
            if let Some(ref peek) = self.active_peek {
                if now >= peek.expires_at {
                    self.active_peek = None;
                }
            }

            // Keyboard shortcut toggle from main shell (`⌘⇧I` or similar expand trigger)
            if toggle_expand_req {
                if self.mode == IslandMode::Expanded {
                    self.dismiss_expanded(is_playing, reduced_motion);
                } else {
                    self.click_opened = true;
                    self.set_mode(IslandMode::Expanded, reduced_motion, true);
                }
            }

            // 4. Global pointer sampling for click-through, hover dwell (~200ms),
            //    leave hysteresis (~350ms), outside-click unpin, and drag-approach DropZone!
            if let Some(ptr) = macos_window::sample_island_pointer(window) {
                self.process_global_pointer(
                    window,
                    ptr,
                    hover_mode,
                    is_playing,
                    has_active_download,
                    reduced_motion,
                    now,
                );
            } else {
                // Non-macOS fallback (Windows/Linux): advance dwell/hysteresis from GPUI `.on_hover` state.
                self.process_fallback_hover_timers(
                    hover_mode,
                    is_playing,
                    has_active_download,
                    reduced_motion,
                    now,
                );
            }

            // 5. Settle mode automatically when not Expanded / DropZone
            if !matches!(self.mode, IslandMode::Expanded | IslandMode::DropZone) {
                let sleep_active = snap.sleep_timer_remaining_sec.is_some();
                let ambient_active = snap.ambient.is_active();
                let recently_paused = self
                    .last_playing_at
                    .is_some_and(|t| now.duration_since(t) < Duration::from_secs(PAUSE_TO_DORMANT_SECS));

                let desired = if self.active_peek.is_some() {
                    IslandMode::Peek
                } else if is_playing
                    || recently_paused
                    || has_active_download
                    || sleep_active
                    || ambient_active
                    || (!self.display_geom.has_notch && self.pointer_inside_hit)
                {
                    IslandMode::Compact
                } else {
                    IslandMode::Dormant
                };
                self.set_mode(desired, reduced_motion, false);
            }
        }

        // 6. Compute target dimensions & step all 120Hz springs
        let peek_tall = matches!(
            self.active_peek.as_ref().map(|p| &p.activity),
            Some(IslandLiveActivity::SponsorSkipped { .. } | IslandLiveActivity::TrackChanged { .. })
        );
        let target = compute_island_target_geometry(
            self.mode,
            self.tab,
            self.display_geom,
            self.scroll_swell_spring.value,
            peek_tall,
        );

        self.width_spring.set_target(target.width);
        self.height_spring.set_target(target.height);
        self.ear_spring.set_target(target.ear_radius);
        self.corner_spring.set_target(target.corner_radius);
        self.top_spring.set_target(target.top_offset);
        self.opacity_spring.set_target(target.opacity);

        let is_expanded = self.mode == IslandMode::Expanded;
        let is_compact = self.mode == IslandMode::Compact;
        let is_peek = self.mode == IslandMode::Peek;
        let is_drop = self.mode == IslandMode::DropZone;

        self.expand_spring.set_target(if is_expanded { 1.0 } else { 0.0 });
        // Staggered ~40ms phase offset before fading in Expanded Mini-Hub content (prevents clip reflow!)
        let content_ready = is_expanded
            && self
                .expand_triggered_at
                .is_none_or(|t| reduced_motion || now.duration_since(t) >= Duration::from_millis(40));
        self.content_spring.set_target(if content_ready { 1.0 } else { 0.0 });
        self.compact_spring.set_target(if is_compact { 1.0 } else { 0.0 });
        self.peek_spring.set_target(if is_peek { 1.0 } else { 0.0 });
        self.drop_spring.set_target(if is_drop { 1.0 } else { 0.0 });
        self.scroll_swell_spring.set_target(0.0);
        self.ambient_rgb_spring.set_target(aura_rgb);

        self.width_spring.step(dt);
        self.height_spring.step(dt);
        self.ear_spring.step(dt);
        self.corner_spring.step(dt);
        self.top_spring.step(dt);
        self.opacity_spring.step(dt);
        self.expand_spring.step(dt);
        self.content_spring.step(dt);
        self.compact_spring.step(dt);
        self.peek_spring.step(dt);
        self.drop_spring.step(dt);
        self.tab_spring.step(dt);
        self.hud_bar_spring.step(dt);
        self.scroll_swell_spring.step(dt);
        self.ambient_rgb_spring.step(dt);

        // Inform ZefluxAppShell whether Dynamic Island currently needs live FFT spectrum bars
        let needs_fft = is_playing
            && matches!(
                self.mode,
                IslandMode::Compact | IslandMode::Peek | IslandMode::Expanded
            );
        {
            let mut b = self.services.shared_bridge.write();
            if b.island_fft_needed != needs_fft {
                b.island_fft_needed = needs_fft;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn process_global_pointer(
        &mut self,
        window: &mut Window,
        ptr: IslandPointerState,
        hover_mode: DynamicIslandHoverMode,
        is_playing: bool,
        has_active_download: bool,
        reduced_motion: bool,
        now: Instant,
    ) {
        let (x0, y0, x1, y1) = self.current_hit_rect();
        let in_hit = ptr.inside_window
            && ptr.rel_x >= x0
            && ptr.rel_x <= x1
            && ptr.rel_y >= y0
            && ptr.rel_y <= y1;
        // Slightly wider approach band at top center when dragging a file/URL from Finder or browser
        let in_drop_approach = ptr.inside_window
            && ptr.rel_x >= (ISLAND_CANVAS_W - 380.0) * 0.5
            && ptr.rel_x <= (ISLAND_CANVAS_W + 380.0) * 0.5
            && ptr.rel_y >= 0.0
            && ptr.rel_y <= if self.mode == IslandMode::DropZone { 196.0 } else { 78.0 };

        self.pointer_inside_hit = in_hit;

        // 1. Auto-open DropZone when dragging an external file/URL into the top notch zone
        let dragging_into_notch =
            ptr.mouse_buttons_down && !self.scrubber_dragging && !self.volume_dragging && in_drop_approach;
        if dragging_into_notch && !self.was_mouse_down_outside && !in_hit {
            // Drag started outside our window and just reached the notch!
            self.external_drag_active = true;
        }
        if self.external_drag_active && ptr.mouse_buttons_down && in_drop_approach {
            if self.mode != IslandMode::DropZone {
                self.drop_opened_by_click = false;
                self.set_mode(IslandMode::DropZone, reduced_motion, true);
            }
            self.drop_target_enqueue = ptr.rel_x >= ISLAND_CANVAS_W * 0.5;
        } else if self.mode == IslandMode::DropZone && !ptr.mouse_buttons_down {
            // Released or drag cancelled outside (keep click-opened DropZone steady so the user
            // can copy a link in their browser and move back to paste!)
            let was_drag = self.external_drag_active;
            self.external_drag_active = false;
            if was_drag && !self.drop_opened_by_click && !in_hit {
                let fallback = if is_playing || has_active_download {
                    IslandMode::Compact
                } else {
                    IslandMode::Dormant
                };
                self.set_mode(fallback, reduced_motion, false);
            }
        } else if !ptr.mouse_buttons_down {
            self.external_drag_active = false;
        }

        // Track whether mouse press began outside the island (used for drag detection & outside-click
        // dismissal of non-pinned click-opened islands). Explicitly `pinned` islands stay locked
        // open even when clicking or focusing outside on other apps!
        if !in_hit {
            if ptr.mouse_buttons_down
                && !self.was_mouse_down_outside
                && should_outside_click_dismiss(self.pinned, self.click_opened)
            {
                self.dismiss_expanded(is_playing || has_active_download, reduced_motion);
            }
            self.was_mouse_down_outside = ptr.mouse_buttons_down;
        } else if !ptr.mouse_buttons_down {
            self.was_mouse_down_outside = false;
        }

        // 2. Toggle click-through dynamically so transparent canvas NEVER eats Menu Bar clicks
        let should_capture_mouse =
            in_hit || self.scrubber_dragging || self.volume_dragging || self.mode == IslandMode::DropZone;
        let should_ignore = !should_capture_mouse;
        if should_ignore != self.was_ignoring_mouse {
            macos_window::set_window_ignores_mouse_events(window, should_ignore);
            self.was_ignoring_mouse = should_ignore;
        }

        // 3. Smart hover dwell (~200ms) -> Expand, and leave hysteresis (~350ms) -> Collapse
        if self.mode != IslandMode::DropZone {
            if in_hit {
                self.hover_left_at = None;
                if self.mode != IslandMode::Expanded {
                    if let Some(dwell_ms) = hover_mode.dwell_ms() {
                        let entered = *self.hover_entered_at.get_or_insert(now);
                        if now.duration_since(entered) >= Duration::from_millis(dwell_ms)
                            && !ptr.mouse_buttons_down
                        {
                            self.set_mode(IslandMode::Expanded, reduced_motion, true);
                        }
                    }
                }
            } else {
                self.hover_entered_at = None;
                if self.mode == IslandMode::Expanded
                    && should_hover_leave_collapse(
                        self.pinned,
                        self.click_opened,
                        self.scrubber_dragging || self.volume_dragging,
                    )
                {
                    let left = *self.hover_left_at.get_or_insert(now);
                    if now.duration_since(left) >= Duration::from_millis(LEAVE_HYSTERESIS_MS) {
                        self.hover_left_at = None;
                        let fallback = if self.active_peek.is_some() {
                            IslandMode::Peek
                        } else if is_playing || has_active_download {
                            IslandMode::Compact
                        } else {
                            IslandMode::Dormant
                        };
                        self.set_mode(fallback, reduced_motion, false);
                    }
                }
            }
        }
    }

    #[allow(dead_code)]
    fn process_fallback_hover_timers(
        &mut self,
        hover_mode: DynamicIslandHoverMode,
        is_playing: bool,
        has_active_download: bool,
        reduced_motion: bool,
        now: Instant,
    ) {
        if self.mode == IslandMode::DropZone {
            return;
        }
        if self.pointer_inside_hit {
            self.hover_left_at = None;
            if self.mode != IslandMode::Expanded {
                if let Some(dwell_ms) = hover_mode.dwell_ms() {
                    let entered = *self.hover_entered_at.get_or_insert(now);
                    if now.duration_since(entered) >= Duration::from_millis(dwell_ms) {
                        self.set_mode(IslandMode::Expanded, reduced_motion, false);
                    }
                }
            }
        } else {
            self.hover_entered_at = None;
            if self.mode == IslandMode::Expanded
                && should_hover_leave_collapse(
                    self.pinned,
                    self.click_opened,
                    self.scrubber_dragging || self.volume_dragging,
                )
            {
                let left = *self.hover_left_at.get_or_insert(now);
                if now.duration_since(left) >= Duration::from_millis(LEAVE_HYSTERESIS_MS) {
                    self.hover_left_at = None;
                    let fallback = if self.active_peek.is_some() {
                        IslandMode::Peek
                    } else if is_playing || has_active_download {
                        IslandMode::Compact
                    } else {
                        IslandMode::Dormant
                    };
                    self.set_mode(fallback, reduced_motion, false);
                }
            }
        }
    }

    fn handle_external_paths_drop(&mut self, paths: &ExternalPaths, enqueue_only: bool, reduced_motion: bool) {
        let mut media_paths = Vec::new();
        let mut first_yt_url = None;
        for p in paths.paths() {
            if let Some(url) = extract_youtube_url_from_bookmark_file(p) {
                if first_yt_url.is_none() {
                    first_yt_url = Some(url);
                }
            } else if is_supported_media_path(p) || p.is_dir() {
                media_paths.push(p.clone());
            }
        }

        if let Some(url) = first_yt_url {
            self.push_command(IslandCommand::DropUrl { url, enqueue_only });
            if !reduced_motion {
                macos_window::trigger_haptic_alignment();
            }
        }
        if !media_paths.is_empty() {
            self.push_command(IslandCommand::DropExternalPaths {
                paths: media_paths,
                enqueue_only,
            });
            if !reduced_motion {
                macos_window::trigger_haptic_alignment();
            }
        }
        self.external_drag_active = false;
        self.drop_opened_by_click = false;
        self.drop_feedback = None;
        self.set_mode(IslandMode::Compact, reduced_motion, false);
    }

    fn read_clipboard_payload(&self, cx: &Context<Self>) -> Option<ClipboardDropPayload> {
        let mut sys = macos_window::read_system_clipboard();
        if let Some(item) = cx.read_from_clipboard() {
            if let Some(text) = item.text() {
                let trimmed = text.trim();
                if !trimmed.is_empty() && !sys.texts.iter().any(|t| t == trimmed) {
                    sys.texts.push(trimmed.to_string());
                }
            }
        }
        extract_drop_payload_from_clipboard(&sys.texts, &sys.file_paths)
    }

    fn refresh_drop_clipboard_preview(&mut self, cx: &Context<Self>) {
        self.drop_clipboard_change_count = macos_window::clipboard_change_count();
        self.drop_clipboard_preview = self.read_clipboard_payload(cx);
    }

    fn paste_clipboard_url(&mut self, enqueue_only: bool, reduced_motion: bool, cx: &mut Context<Self>) {
        let payload = self.read_clipboard_payload(cx);
        self.drop_clipboard_preview = payload.clone();
        self.drop_clipboard_change_count = macos_window::clipboard_change_count();

        match payload {
            Some(ClipboardDropPayload::YouTubeUrl(url)) => {
                self.push_command(IslandCommand::DropUrl { url, enqueue_only });
                self.drop_feedback = None;
                self.drop_opened_by_click = false;
                let next_mode = if self.pinned {
                    IslandMode::Expanded
                } else {
                    IslandMode::Compact
                };
                self.set_mode(next_mode, reduced_motion, true);
                cx.notify();
            }
            Some(ClipboardDropPayload::LocalPaths(paths)) => {
                self.push_command(IslandCommand::DropExternalPaths {
                    paths,
                    enqueue_only,
                });
                self.drop_feedback = None;
                self.drop_opened_by_click = false;
                let next_mode = if self.pinned {
                    IslandMode::Expanded
                } else {
                    IslandMode::Compact
                };
                self.set_mode(next_mode, reduced_motion, true);
                cx.notify();
            }
            None => {
                let lang = self.services.shared_bridge.read().app_language;
                let s = strings(lang);
                self.drop_feedback = Some((
                    s.island_drop_invalid_clipboard.to_string(),
                    true,
                    Instant::now(),
                ));
                cx.notify();
            }
        }
    }

    fn handle_compact_scroll(&mut self, ev: &ScrollWheelEvent, reduced_motion: bool) {
        let delta = ev.delta.pixel_delta(px(18.0));
        let dy = f32::from(delta.y);
        if dy.abs() < 0.25 {
            return;
        }
        let cur = self.services.media.snapshot().volume;
        // Subtle natural trackpad/wheel volume step
        let step = (dy / 180.0).clamp(-0.08, 0.08);
        let next = (cur + step).clamp(0.0, 1.0);
        self.services.media.set_volume(next);
        self.push_command(IslandCommand::SetVolume(next));
        self.hud_bar_spring.set_target(next);
        if !reduced_motion {
            self.scroll_swell_spring.set_target(8.0);
        }
    }
}

impl Render for DynamicIslandWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.step_frame(window, cx);
        self.painted = self.still_picture();

        let pal = ZefluxPalette::hardware_obsidian();
        let bridge = self.services.shared_bridge.read().clone();
        let snap = self.services.media.snapshot();
        let metrics = self.services.media.latest_metrics();
        let s = strings(bridge.app_language);

        let is_playing = snap.is_playing || snap.mic_active;
        let opacity = self.opacity_spring.value.clamp(0.0, 1.0);
        let shell_w = self.width_spring.value.max(0.0);
        let shell_h = self.height_spring.value.max(0.0);
        let ear_r = self.ear_spring.value.max(0.0);
        let corner_r = self.corner_spring.value.max(8.0);
        let attached = self.display_geom.attach_to_top_edge || self.display_geom.has_notch;
        let physical_notch = self.display_geom.has_notch;
        let top_off = if attached {
            0.0
        } else {
            self.top_spring.value.max(0.0)
        };
        let expand_t = self.expand_spring.value.clamp(0.0, 1.0);
        // Strictly mutually exclusive cross-fade windows: Compact/Peek fade out by 0.30,
        // Expanded content fades in ONLY after 0.52 -> ZERO visual overlap mid-morph!
        let content_t =
            smoothstep(0.05, 0.96, self.content_spring.value) * smoothstep(0.52, 0.94, expand_t);
        let compact_t =
            self.compact_spring.value.clamp(0.0, 1.0) * (1.0 - expand_t / 0.30).clamp(0.0, 1.0);
        let peek_t =
            self.peek_spring.value.clamp(0.0, 1.0) * (1.0 - expand_t / 0.30).clamp(0.0, 1.0);
        let drop_t = self.drop_spring.value.clamp(0.0, 1.0);
        let dormant_t = if self.mode == IslandMode::Dormant && !physical_notch {
            ((1.0 - expand_t / 0.25) * (1.0 - compact_t) * (1.0 - peek_t) * (1.0 - drop_t))
                .clamp(0.0, 1.0)
        } else {
            0.0
        };

        let aura_rgb = self.ambient_rgb_spring.value();
        let elapsed_sec = self.started_at.elapsed().as_secs_f32();
        let shimmer_t = if bridge.reduced_motion {
            0.5
        } else if let Some(burst) = self.shimmer_burst_start {
            let b_sec = burst.elapsed().as_secs_f32();
            if b_sec < 0.60 {
                (b_sec / 0.60).clamp(0.0, 1.0)
            } else {
                (elapsed_sec * 0.16).fract()
            }
        } else if is_playing {
            (elapsed_sec * 0.16).fract()
        } else {
            0.5
        };

        let shell_style = DynamicIslandShellStyle {
            width: shell_w,
            height: shell_h,
            top_offset: top_off,
            ear_radius: ear_r,
            corner_radius: corner_r,
            notch_attached: attached,
            opacity,
            expand_t,
            drop_zone_t: drop_t,
            aura_rgb,
            rms: metrics.rms,
            beat_pulse: metrics.beat_pulse,
            shimmer_t,
            is_playing,
        };

        let shell_left = ((ISLAND_CANVAS_W - shell_w) * 0.5).max(0.0);
        let notch_attached = attached;
        let reduced_motion = bridge.reduced_motion;

        // Shared cover artwork for both Compact wing & Expanded Now Playing hero
        let circle_art = bridge
            .current_item
            .as_ref()
            .and_then(|i| i.thumbnail_url.as_deref())
            .and_then(|u| self.services.thumbnails.get_circle(u));
        let square_art = bridge
            .current_item
            .as_ref()
            .and_then(|i| i.thumbnail_url.as_deref())
            .and_then(|u| self.services.thumbnails.get_square(u));

        let active_download = bridge.downloads.iter().find(|d| d.status.is_active()).cloned();

        // Main transparent root canvas (`ISLAND_CANVAS_W × ISLAND_CANVAS_H`)
        div()
            .id("zeflux-dynamic-island-canvas")
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(move |island, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    island.drop_opened_by_click = false;
                    island.drop_feedback = None;
                    island.dismiss_expanded(is_playing, reduced_motion);
                    cx.notify();
                } else if ev.keystroke.key == "space" && island.mode == IslandMode::Expanded {
                    island.push_command(IslandCommand::TogglePlayPause);
                } else if (ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control)
                    && ev.keystroke.key.eq_ignore_ascii_case("v")
                    && matches!(island.mode, IslandMode::DropZone | IslandMode::Expanded)
                {
                    let enqueue = island.mode == IslandMode::DropZone && island.drop_target_enqueue;
                    island.paste_clipboard_url(enqueue, reduced_motion, cx);
                }
            }))
            // Layer 1: Hardware-Obsidian Bezier Shell + Concave Ears + Specular Rim + Glow
            .child(
                div().absolute().inset_0().child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            paint_dynamic_island_shell(window, bounds, shell_style);
                        },
                    )
                    .size_full(),
                ),
            )
            // Layer 2: Interactive Clipped Island Core matching animated `(shell_w × shell_h)`
            // with smooth real GPUI Metal Gaussian BoxShadow (zero stair-stepped grey rings!)
            .when(opacity > 0.02 && shell_w >= 24.0 && shell_h >= 20.0, |root| {
                let shadow_alpha = ((0.18 + 0.42 * expand_t + 0.24 * drop_t) * opacity).clamp(0.0, 0.65);
                let shadow_col: gpui::Hsla = gpui::Rgba {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: shadow_alpha,
                }
                .into();
                let mut core = div()
                    .id("zeflux-island-core")
                    .absolute()
                    .left(px(shell_left))
                    .top(px(top_off))
                    .w(px(shell_w))
                    .h(px(shell_h))
                    .rounded_b(px(corner_r))
                    .when(!notch_attached, |d| d.rounded_t(px(corner_r)))
                    .shadow(vec![BoxShadow {
                        color: shadow_col,
                        offset: point(px(0.0), px(3.0 + 9.0 * expand_t)),
                        blur_radius: px(10.0 + 18.0 * expand_t),
                        spread_radius: px(0.0),
                    }])
                    .overflow_hidden()
                    .opacity(opacity)
                    .on_hover(cx.listener(|island, over: &bool, _, cx| {
                        #[cfg(not(target_os = "macos"))]
                        {
                            island.pointer_inside_hit = *over;
                            cx.notify();
                        }
                        #[cfg(target_os = "macos")]
                        {
                            let _ = (island, over, cx);
                        }
                    }))
                    .on_drop(cx.listener(move |island, paths: &ExternalPaths, _, cx| {
                        let enqueue = island.drop_target_enqueue;
                        island.handle_external_paths_drop(paths, enqueue, reduced_motion);
                        cx.notify();
                    }));

                // Dormant Virtual-Notch Layer (subtle centered Zeflux mark on non-notched macOS Menu Bar)
                if dormant_t > 0.02 {
                    let brand_col = pal.text_secondary;
                    core = core.child(
                        div()
                            .id("island-dormant-layer")
                            .absolute()
                            .inset_0()
                            .opacity(dormant_t * 0.72)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .on_click(cx.listener(move |island, _, _, cx| {
                                island.click_opened = true;
                                island.set_mode(IslandMode::Expanded, reduced_motion, true);
                                cx.notify();
                            }))
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        paint_brand_mark(window, bounds, brand_col, false, 0.0);
                                    },
                                )
                                .w(px(11.0))
                                .h(px(11.0)),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text_secondary)
                                    .child("zeflux"),
                            ),
                    );
                }

                // Compact Layer (active wings flanking the notch)
                if compact_t > 0.02 && self.mode != IslandMode::DropZone {
                    let dl_prog = active_download
                        .as_ref()
                        .map(|d| (d.progress_pct / 100.0).clamp(0.0, 1.0));
                    let sleep_rem = snap.sleep_timer_remaining_sec;
                    let vinyl_phase = bridge.vinyl_angle_rad;
                    let circle_compact = circle_art.clone();
                    let brand_col = pal.text_primary;

                    core = core.child(
                        div()
                            .id("island-compact-layer")
                            .absolute()
                            .inset_0()
                            .px(px(11.0))
                            .opacity(compact_t)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .on_scroll_wheel(cx.listener(move |island, ev: &ScrollWheelEvent, _, cx| {
                                island.handle_compact_scroll(ev, reduced_motion);
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |island, _, _, cx| {
                                island.click_opened = true;
                                island.set_mode(IslandMode::Expanded, reduced_motion, true);
                                cx.notify();
                            }))
                            // Left Wing: Spinning Vinyl / Artwork (22x22)
                            .child(
                                div()
                                    .relative()
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div().absolute().inset_0().child(
                                            canvas(
                                                |_, _, _| {},
                                                move |bounds, _, window, _| {
                                                    paint_vinyl_halo(
                                                        window,
                                                        bounds,
                                                        metrics.vocal,
                                                        metrics.rms,
                                                        metrics.beat_pulse,
                                                        aura_rgb,
                                                        vinyl_phase,
                                                        is_playing,
                                                    );
                                                },
                                            )
                                            .size_full(),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .rounded_full()
                                            .overflow_hidden()
                                            .bg(pal.plate)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .map(|d| {
                                                if let Some(art) = circle_compact {
                                                    d.child(
                                                        img(art)
                                                            .size_full()
                                                            .rounded_full()
                                                            .object_fit(ObjectFit::Cover),
                                                    )
                                                } else {
                                                    d.child(
                                                        canvas(
                                                            |_, _, _| {},
                                                            move |bounds, _, window, _| {
                                                                paint_brand_mark(
                                                                    window,
                                                                    bounds,
                                                                    brand_col,
                                                                    false,
                                                                    0.0,
                                                                );
                                                            },
                                                        )
                                                        .w(px(11.0))
                                                        .h(px(11.0)),
                                                    )
                                                }
                                            }),
                                    ),
                            )
                            // Center (non-physical-notch virtual/detached pill shows sleek conveyor-belt track title)
                            .when(!physical_notch, |row| {
                                let label = bridge
                                    .current_item
                                    .as_ref()
                                    .map(|i| i.title.clone())
                                    .unwrap_or_else(|| "zeflux".to_string());
                                let mq_speed = if bridge.marquee_speed_px_sec > 8.0 {
                                    bridge.marquee_speed_px_sec
                                } else {
                                    36.0
                                };
                                let mq_animate = bridge.marquee_enabled
                                    && !reduced_motion
                                    && bridge.current_item.is_some();
                                let mq_elapsed = self.track_marquee_epoch.elapsed().as_secs_f32();
                                row.child(
                                    div().flex_1().min_w_0().px(px(8.0)).child(
                                        render_conveyor_marquee(MarqueeConfig {
                                            text: label,
                                            font_size: px(11.0),
                                            line_height: px(15.0),
                                            font_weight: FontWeight::MEDIUM,
                                            color: pal.text_primary,
                                            fade_bg: pal.canvas,
                                            centered_when_fits: true,
                                            animate: mq_animate,
                                            elapsed_sec: mq_elapsed,
                                            speed_px_sec: mq_speed,
                                        }),
                                    ),
                                )
                            })
                            // Right Wing: Real-Time 5-Bar FFT Spectrum (or Download Ring + Sleep dot)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .when_some(dl_prog, |r, prog| {
                                        let accent = pal.spark_violet;
                                        r.child(
                                            canvas(
                                                |_, _, _| {},
                                                move |bounds, _, window, _| {
                                                    paint_download_ring(
                                                        window, bounds, prog, false, accent,
                                                    );
                                                },
                                            )
                                            .w(px(14.0))
                                            .h(px(14.0)),
                                        )
                                    })
                                    .when(sleep_rem.is_some() && dl_prog.is_none(), |r| {
                                        r.child(
                                            div()
                                                .w(px(5.0))
                                                .h(px(5.0))
                                                .rounded_full()
                                                .bg(pal.spark_ember),
                                        )
                                    })
                                    .child(
                                        canvas(
                                            |_, _, _| {},
                                            move |bounds, _, window, _| {
                                                paint_dynamic_island_spectrum(
                                                    window,
                                                    bounds,
                                                    &metrics,
                                                    aura_rgb,
                                                    elapsed_sec,
                                                    is_playing,
                                                );
                                            },
                                        )
                                        .w(px(24.0))
                                        .h(px(15.0)),
                                    ),
                            ),
                    );
                }

                // Live Activity Peek Layer (5 real-time event banners)
                if peek_t > 0.02 && self.mode != IslandMode::DropZone {
                    if let Some(peek) = self.active_peek.clone() {
                        core = core.child(self.render_peek_layer(
                            &peek,
                            peek_t,
                            physical_notch,
                            &pal,
                            &s,
                            aura_rgb,
                            &metrics,
                            elapsed_sec,
                            is_playing,
                            reduced_motion,
                            cx,
                        ));
                    }
                }

                // Expanded Full Zeflux Mini-Hub (5 Tabs) — centered fixed 472px layout prevents asymmetric clipping!
                if content_t > 0.02 && self.mode != IslandMode::DropZone {
                    core = core.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .justify_center()
                            .child(self.render_expanded_mini_hub(
                                &bridge,
                                &snap,
                                &metrics,
                                &pal,
                                &s,
                                content_t,
                                physical_notch,
                                aura_rgb,
                                elapsed_sec,
                                square_art,
                                circle_art,
                                reduced_motion,
                                cx,
                            )),
                    );
                }

                // Drag-and-Drop DropZone Layer (Play Now / Add to Queue + Clipboard YouTube URL Paste)
                if drop_t > 0.02 {
                    core = core.child(self.render_drop_zone_layer(
                        drop_t,
                        physical_notch,
                        &pal,
                        &s,
                        reduced_motion,
                        cx,
                    ));
                }

                root.child(core)
            })
    }
}

impl DynamicIslandWindow {
    #[allow(clippy::too_many_arguments)]
    fn render_peek_layer(
        &self,
        peek: &ActivePeek,
        peek_t: f32,
        notch_attached: bool,
        pal: &ZefluxPalette,
        s: &UiStrings,
        aura_rgb: [f32; 3],
        metrics: &zeflux_core::AudioMetrics,
        elapsed_sec: f32,
        is_playing: bool,
        reduced_motion: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let top_pad = if notch_attached { 14.0 } else { 8.0 };
        let slide_y = (1.0 - peek_t) * 6.0;
        let pal_copy = *pal;

        let inner = match &peek.activity {
            IslandLiveActivity::SponsorSkipped {
                label,
                skipped_duration_sec,
            } => {
                let secs = skipped_duration_sec.round() as u64;
                let total_ms = peek
                    .expires_at
                    .saturating_duration_since(peek.started_at)
                    .as_secs_f32()
                    .max(0.1);
                let rem_ratio = (1.0 - peek.started_at.elapsed().as_secs_f32() / total_ms).clamp(0.0, 1.0);
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .rounded_full()
                                            .bg(rgba(0x12a57428))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(render_icon(
                                                IconKind::ShieldCheck,
                                                px(14.0),
                                                pal_copy.semantic_sponsor,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(pal_copy.text_primary)
                                                    .child(format!("{} {label}", s.island_skipped)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(pal_copy.text_muted)
                                                    .child(format!("-{secs}s · {}", s.island_skipped)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("island-peek-undo-sponsor")
                                    .h(px(26.0))
                                    .px(px(10.0))
                                    .rounded_full()
                                    .bg(pal_copy.cta_fill)
                                    .text_color(pal_copy.cta_text)
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |island, _, _, cx| {
                                        island.push_command(IslandCommand::UndoSponsorSkip);
                                        island.active_peek = None;
                                        if !reduced_motion {
                                            macos_window::trigger_haptic_alignment();
                                        }
                                        cx.notify();
                                    }))
                                    .child(s.island_undo),
                            ),
                    )
                    // Subtle mint countdown hairline showing remaining Undo window
                    .child(
                        div()
                            .w_full()
                            .h(px(2.0))
                            .rounded_full()
                            .bg(rgba(0x12a57424))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(rem_ratio))
                                    .rounded_full()
                                    .bg(pal_copy.semantic_sponsor),
                            ),
                    )
                    .into_any_element()
            }
            IslandLiveActivity::ControlHud {
                icon,
                label,
                value_01,
                value_text,
                muted,
            } => {
                let kind = match icon {
                    IslandHudIcon::Volume => IconKind::VolumeHigh,
                    IslandHudIcon::Muted => IconKind::VolumeMuted,
                    IslandHudIcon::ModeVideo => IconKind::CinemaLens,
                    IslandHudIcon::ModeAudio => IconKind::AudioWave,
                    IslandHudIcon::EqPreset => IconKind::Sliders,
                };
                let bar_val = value_01.map(|_| self.hud_bar_spring.value.clamp(0.0, 1.0));
                let is_muted = *muted;
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(render_icon(kind, px(15.0), pal_copy.text_primary))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal_copy.text_primary)
                                    .child(label.clone()),
                            ),
                    )
                    .when_some(bar_val, |row, v| {
                        row.child(
                            div().flex_1().h(px(6.0)).child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        paint_island_hud_bar(window, bounds, v, is_muted, aura_rgb);
                                    },
                                )
                                .size_full(),
                            ),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal_copy.text_secondary)
                            .child(value_text.clone()),
                    )
                    .into_any_element()
            }
            IslandLiveActivity::DownloadUpdate {
                download_id,
                title,
                progress_01,
                completed,
            } => {
                let prog = *progress_01;
                let done = *completed;
                let dl_id = download_id.clone();
                let accent = pal_copy.spark_violet;
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(9.0))
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        paint_download_ring(window, bounds, prog, done, accent);
                                    },
                                )
                                .w(px(22.0))
                                .h(px(22.0))
                                .flex_none(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal_copy.text_primary)
                                            .child(clean_clamp(title, 28)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(pal_copy.text_muted)
                                            .child(if done {
                                                s.island_download_done.to_string()
                                            } else {
                                                format!("{}%", (prog * 100.0).round() as u32)
                                            }),
                                    ),
                            ),
                    )
                    .when(done, |row| {
                        row.child(
                            div()
                                .id("island-peek-play-dl")
                                .h(px(24.0))
                                .px(px(10.0))
                                .rounded_full()
                                .bg(pal_copy.cta_fill)
                                .text_color(pal_copy.cta_text)
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(move |island, _, _, cx| {
                                    island.push_command(IslandCommand::PlayDownload(dl_id.clone()));
                                    island.active_peek = None;
                                    cx.notify();
                                }))
                                .child(s.island_play_now),
                        )
                    })
                    .into_any_element()
            }
            IslandLiveActivity::TrackChanged {
                title,
                artist,
                thumbnail_url,
            } => {
                let art = thumbnail_url
                    .as_deref()
                    .and_then(|u| self.services.thumbnails.get_circle(u));
                let m_copy = *metrics;
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .w(px(34.0))
                                    .h(px(34.0))
                                    .flex_none()
                                    .rounded_full()
                                    .overflow_hidden()
                                    .bg(pal_copy.plate)
                                    .when_some(art, |d, image| {
                                        d.child(
                                            img(image)
                                                .size_full()
                                                .rounded_full()
                                                .object_fit(ObjectFit::Cover),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(render_conveyor_marquee(MarqueeConfig {
                                        text: title.clone(),
                                        font_size: px(12.5),
                                        line_height: px(16.0),
                                        font_weight: FontWeight::MEDIUM,
                                        color: pal_copy.text_primary,
                                        fade_bg: pal_copy.canvas,
                                        centered_when_fits: false,
                                        animate: !reduced_motion,
                                        elapsed_sec: peek.started_at.elapsed().as_secs_f32(),
                                        speed_px_sec: 38.0,
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(pal_copy.text_secondary)
                                            .child(clean_clamp(artist, 28)),
                                    ),
                            ),
                    )
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                paint_dynamic_island_spectrum(
                                    window,
                                    bounds,
                                    &m_copy,
                                    aura_rgb,
                                    elapsed_sec,
                                    is_playing,
                                );
                            },
                        )
                        .w(px(24.0))
                        .h(px(16.0))
                        .flex_none(),
                    )
                    .into_any_element()
            }
            IslandLiveActivity::SleepOrAmbient { label, detail } => div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(render_icon(
                            IconKind::AmbientWave,
                            px(15.0),
                            pal_copy.spark_ember,
                        ))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal_copy.text_primary)
                                .child(label.clone()),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal_copy.text_secondary)
                        .child(detail.clone()),
                )
                .into_any_element(),
        };

        div()
            .id("island-peek-layer")
            .absolute()
            .inset_0()
            .px(px(14.0))
            .pt(px(top_pad + slide_y))
            .pb(px(8.0))
            .opacity(peek_t)
            .flex()
            .items_center()
            .cursor_pointer()
            .on_click(cx.listener(move |island, _, _, cx| {
                island.click_opened = true;
                island.set_mode(IslandMode::Expanded, reduced_motion, true);
                cx.notify();
            }))
            .child(inner)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_expanded_mini_hub(
        &self,
        bridge: &crate::state::SharedPlaybackState,
        snap: &zeflux_media::PlayerSnapshot,
        metrics: &zeflux_core::AudioMetrics,
        pal: &ZefluxPalette,
        s: &UiStrings,
        content_t: f32,
        notch_attached: bool,
        aura_rgb: [f32; 3],
        elapsed_sec: f32,
        square_art: Option<Arc<gpui::RenderImage>>,
        circle_art: Option<Arc<gpui::RenderImage>>,
        reduced_motion: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pal_copy = *pal;
        let slide_y = (1.0 - content_t) * 7.0;
        let top_safe = if notch_attached { 14.0 } else { 10.0 };
        let tab_pos = self.tab_spring.value.clamp(0.0, 4.0);
        let active_tab = self.tab;
        let is_pinned = self.pinned;
        let active_dl_count = bridge.downloads.iter().filter(|d| d.status.is_active()).count();
        let sleep_rem = snap.sleep_timer_remaining_sec;
        let has_multi_displays = macos_window::list_connected_displays().len() > 1;

        // Fixed 472px internal container so text NEVER re-wraps mid-spring morph!
        div()
            .id("island-expanded-hub")
            .w(px(472.0))
            .h_full()
            .px(px(16.0))
            .pt(px(top_safe + slide_y))
            .pb(px(14.0))
            .opacity(content_t)
            .flex()
            .flex_col()
            .gap(px(10.0))
            // Header Row: 5-Tab Spring Sliding Switcher (left) + Status/Pin/Open Zeflux (right)
            .child(
                div()
                    .w_full()
                    .h(px(30.0))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    // 5-Tab Sliding Pill Bar
                    .child(
                        div()
                            .relative()
                            .h(px(28.0))
                            .p(px(2.0))
                            .rounded_full()
                            .bg(pal.panel)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.0))
                            // Sliding Spring Indicator
                            .child(
                                div().absolute().inset_0().child(
                                    canvas(
                                        |_, _, _| {},
                                        move |bounds, _, window, _| {
                                            let pad = 2.0_f32;
                                            let slot_w = 30.0_f32;
                                            let gap = 2.0_f32;
                                            let x = f32::from(bounds.origin.x)
                                                + pad
                                                + tab_pos * (slot_w + gap);
                                            let y = f32::from(bounds.origin.y) + pad;
                                            let pill = Bounds::new(
                                                point(px(x), px(y)),
                                                size(px(slot_w), px(22.0)),
                                            );
                                            window.paint_quad(quad(
                                                pill,
                                                Corners::all(px(11.0)),
                                                pal_copy.cta_fill,
                                                Edges::all(px(0.0)),
                                                pal_copy.cta_fill,
                                                BorderStyle::Solid,
                                            ));
                                        },
                                    )
                                    .size_full(),
                                ),
                            )
                            .children(IslandTab::ALL.into_iter().map(|tab| {
                                let active = tab == active_tab;
                                let show_dl_dot = tab == IslandTab::Downloads && active_dl_count > 0;
                                let show_amb_dot =
                                    tab == IslandTab::Ambient && (snap.ambient.is_active() || sleep_rem.is_some());
                                div()
                                    .id(SharedString::from(format!("island-tab-{tab:?}")))
                                    .relative()
                                    .w(px(30.0))
                                    .h(px(22.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |island, _, _, cx| {
                                        island.select_tab(tab, reduced_motion);
                                        cx.notify();
                                    }))
                                    .child(render_icon(
                                        tab.icon(),
                                        px(13.0),
                                        if active {
                                            pal_copy.cta_text
                                        } else {
                                            pal_copy.text_secondary
                                        },
                                    ))
                                    .when(show_dl_dot || show_amb_dot, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top(px(2.0))
                                                .right(px(3.0))
                                                .w(px(4.5))
                                                .h(px(4.5))
                                                .rounded_full()
                                                .bg(if show_dl_dot {
                                                    pal_copy.spark_violet
                                                } else {
                                                    pal_copy.spark_ember
                                                }),
                                        )
                                    })
                            })),
                    )
                    // Active Tab Name (subtle whisper label)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(4.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text_muted)
                            .child(active_tab.label(s)),
                    )
                    // Right Utility Pills: Sleep Timer badge + Paste URL + Pin + Open Zeflux
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .when_some(sleep_rem, |r, rem| {
                                r.child(
                                    div()
                                        .h(px(22.0))
                                        .px(px(7.0))
                                        .rounded_full()
                                        .bg(rgba(0xff470422))
                                        .text_size(px(10.0))
                                        .text_color(pal.spark_ember)
                                        .flex()
                                        .items_center()
                                        .child(format_duration(rem)),
                                )
                            })
                            .when(has_multi_displays, |r| {
                                r.child(
                                    div()
                                        .id("island-switch-display-btn")
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .rounded_full()
                                        .bg(pal.panel)
                                        .border_1()
                                        .border_color(pal.border_hairline)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(pal.plate))
                                        .on_click(cx.listener(move |island, _, _, cx| {
                                            island.push_command(IslandCommand::CycleDisplay);
                                            if !reduced_motion {
                                                macos_window::trigger_haptic_alignment();
                                            }
                                            cx.notify();
                                        }))
                                        .child(render_icon(
                                            IconKind::Display,
                                            px(11.5),
                                            pal.text_secondary,
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .id("island-open-dropzone")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded_full()
                                    .bg(pal.panel)
                                    .border_1()
                                    .border_color(pal.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(move |island, _, window, cx| {
                                        island.drop_opened_by_click = true;
                                        island.drop_feedback = None;
                                        island.refresh_drop_clipboard_preview(cx);
                                        island.set_mode(IslandMode::DropZone, reduced_motion, true);
                                        window.focus(&island.focus_handle);
                                        cx.notify();
                                    }))
                                    .child(render_icon(
                                        IconKind::Link,
                                        px(11.5),
                                        pal.text_secondary,
                                    )),
                            )
                            .child(
                                div()
                                    .id("island-pin-btn")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded_full()
                                    .bg(if is_pinned { pal.cta_fill } else { pal.panel })
                                    .border_1()
                                    .border_color(pal.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |island, _, _, cx| {
                                        island.pinned = !island.pinned;
                                        island.click_opened = false;
                                        if !reduced_motion {
                                            macos_window::trigger_haptic_alignment();
                                        }
                                        cx.notify();
                                    }))
                                    .child(render_icon(
                                        IconKind::Pin,
                                        px(11.5),
                                        if is_pinned {
                                            pal.cta_text
                                        } else {
                                            pal.text_secondary
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("island-open-main-btn")
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .rounded_full()
                                    .bg(pal.panel)
                                    .border_1()
                                    .border_color(pal.border_hairline)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::FocusMainWindow {
                                            open_stage: true,
                                        });
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.text_primary)
                                            .child("Zeflux"),
                                    )
                                    .child(render_icon(
                                        IconKind::External,
                                        px(10.0),
                                        pal.text_secondary,
                                    )),
                            ),
                    ),
            )
            // Body Content per Active Mini-Hub Tab
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(match active_tab {
                        IslandTab::NowPlaying => self
                            .render_tab_now_playing(
                                bridge,
                                snap,
                                metrics,
                                pal,
                                s,
                                aura_rgb,
                                elapsed_sec,
                                square_art,
                                circle_art,
                                reduced_motion,
                                cx,
                            )
                            .into_any_element(),
                        IslandTab::Lyrics => self
                            .render_tab_lyrics(bridge, snap, pal, s, cx)
                            .into_any_element(),
                        IslandTab::Queue => self
                            .render_tab_queue(bridge, pal, s, cx)
                            .into_any_element(),
                        IslandTab::Ambient => self
                            .render_tab_ambient(snap, pal, s, cx)
                            .into_any_element(),
                        IslandTab::Downloads => self
                            .render_tab_downloads(bridge, pal, s, cx)
                            .into_any_element(),
                    }),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tab_now_playing(
        &self,
        bridge: &crate::state::SharedPlaybackState,
        snap: &zeflux_media::PlayerSnapshot,
        metrics: &zeflux_core::AudioMetrics,
        pal: &ZefluxPalette,
        s: &UiStrings,
        aura_rgb: [f32; 3],
        elapsed_sec: f32,
        square_art: Option<Arc<gpui::RenderImage>>,
        circle_art: Option<Arc<gpui::RenderImage>>,
        reduced_motion: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_playing = snap.is_playing;
        let is_video = bridge.playback_mode == PlaybackMode::CinemaVideo;
        let duration_sec = if snap.duration_sec > 0.0 {
            snap.duration_sec
        } else {
            bridge
                .current_item
                .as_ref()
                .map(|i| i.duration_sec)
                .unwrap_or(0.0)
        };
        let progress = if duration_sec > 0.0 {
            (snap.position_sec / duration_sec).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let title = bridge
            .current_item
            .as_ref()
            .map(|i| i.title.clone())
            .unwrap_or_else(|| s.nothing_playing.to_string());
        let artist = bridge
            .current_item
            .as_ref()
            .map(|i| i.channel.clone())
            .unwrap_or_else(|| s.press_cmd_k.to_string());
        let marquee_elapsed = self.track_marquee_epoch.elapsed().as_secs_f32();
        let badge = bridge.current_item.as_ref().and_then(|item| {
            if is_video {
                item.video_stream
                    .as_ref()
                    .or(item.audio_stream.as_ref())
                    .map(|st| st.badge_label())
            } else {
                item.audio_stream
                    .as_ref()
                    .map(|st| st.badge_label())
                    .or_else(|| item.source.is_local().then(|| "LOCAL".to_string()))
            }
        });

        let marquee_speed = if bridge.marquee_speed_px_sec > 8.0 {
            bridge.marquee_speed_px_sec
        } else {
            36.0
        };
        let marquee_animate =
            bridge.marquee_enabled && !reduced_motion && bridge.current_item.is_some();

        let scrub_bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let scrub_paint = Rc::clone(&scrub_bounds);
        let scrub_down = Rc::clone(&scrub_bounds);
        let scrub_move = Rc::clone(&scrub_bounds);

        let vol_bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let vol_paint = Rc::clone(&vol_bounds);
        let vol_down = Rc::clone(&vol_bounds);
        let vol_move = Rc::clone(&vol_bounds);

        let peaks = bridge.peaks.clone();
        let chapters = bridge.chapters.clone();
        let sponsors = bridge.sponsors.clone();
        let hover_prog = self.scrubber_hover_progress;
        let pal_copy = *pal;
        let m_copy = *metrics;
        let speaker_muted = snap.speaker_muted;
        let vol = if speaker_muted {
            0.0
        } else {
            snap.volume.clamp(0.0, 1.0)
        };
        let beat_grow = if is_playing && !reduced_motion {
            (metrics.beat_pulse * 1.8).clamp(0.0, 1.8)
        } else {
            0.0
        };
        let play_size = 34.0 + beat_grow;
        let brand_col = pal.text_primary;

        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(8.0))
            // Row 1: Artwork + Title/Artist + Badge + Live Mini FFT
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    // 58x58 Artwork Tile with smooth subtle album halo
                    .child(
                        div()
                            .id("island-np-art")
                            .w(px(58.0))
                            .h(px(58.0))
                            .flex_none()
                            .rounded(px(14.0))
                            .overflow_hidden()
                            .bg(pal.plate)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|island, _, _, _| {
                                island.push_command(IslandCommand::FocusMainWindow {
                                    open_stage: true,
                                });
                            }))
                            .map(|d| {
                                if let Some(art) = square_art.or(circle_art) {
                                    d.child(
                                        img(art)
                                            .size_full()
                                            .rounded(px(13.0))
                                            .object_fit(ObjectFit::Cover),
                                    )
                                } else {
                                    d.child(
                                        canvas(
                                            |_, _, _| {},
                                            move |bounds, _, window, _| {
                                                paint_brand_mark(
                                                    window, bounds, brand_col, true, 0.5,
                                                );
                                            },
                                        )
                                        .w(px(26.0))
                                        .h(px(26.0)),
                                    )
                                }
                            }),
                    )
                    // Track Title Marquee + Artist + Format Badge
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(render_conveyor_marquee(MarqueeConfig {
                                text: title,
                                font_size: px(14.0),
                                line_height: px(18.0),
                                font_weight: FontWeight::MEDIUM,
                                color: pal.text_primary,
                                fade_bg: pal.canvas,
                                centered_when_fits: false,
                                animate: marquee_animate,
                                elapsed_sec: marquee_elapsed,
                                speed_px_sec: marquee_speed,
                            }))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().flex_1().min_w_0().child(
                                        render_conveyor_marquee(MarqueeConfig {
                                            text: artist,
                                            font_size: px(12.0),
                                            line_height: px(16.0),
                                            font_weight: FontWeight::NORMAL,
                                            color: pal.text_secondary,
                                            fade_bg: pal.canvas,
                                            centered_when_fits: false,
                                            animate: marquee_animate,
                                            elapsed_sec: marquee_elapsed,
                                            speed_px_sec: (marquee_speed * 0.85).max(20.0),
                                        }),
                                    ))
                                    .when_some(badge, |r, b| {
                                        r.child(
                                            div()
                                                .flex_none()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(pal.plate)
                                                .text_size(px(9.5))
                                                .text_color(pal.text_muted)
                                                .child(b),
                                        )
                                    }),
                            ),
                    )
                    // Right live FFT mini spectrum
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                paint_dynamic_island_spectrum(
                                    window,
                                    bounds,
                                    &m_copy,
                                    aura_rgb,
                                    elapsed_sec,
                                    is_playing,
                                );
                            },
                        )
                        .w(px(28.0))
                        .h(px(18.0))
                        .flex_none(),
                    ),
            )
            // Row 2: Tactile Waveform Scrubber + Timecodes
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(34.0))
                            .text_size(px(10.5))
                            .text_color(pal.text_muted)
                            .child(format_duration(snap.position_sec)),
                    )
                    .child(
                        div()
                            .id("island-np-scrubber")
                            .flex_1()
                            .h(px(28.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |island, ev: &gpui::MouseDownEvent, _, cx| {
                                    let b = scrub_down.get();
                                    let w = f32::from(b.size.width).max(1.0);
                                    let ratio = ((f32::from(ev.position.x) - f32::from(b.origin.x))
                                        / w)
                                        .clamp(0.0, 1.0);
                                    island.scrubber_dragging = true;
                                    island.scrubber_hover_progress = Some(ratio);
                                    if duration_sec > 0.0 {
                                        let target = (ratio as f64) * duration_sec;
                                        island.services.media.seek(target);
                                        island.push_command(IslandCommand::Seek(target));
                                    }
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                move |island, ev: &MouseMoveEvent, _, cx| {
                                    let b = scrub_move.get();
                                    let w = f32::from(b.size.width).max(1.0);
                                    let ratio = ((f32::from(ev.position.x) - f32::from(b.origin.x))
                                        / w)
                                        .clamp(0.0, 1.0);
                                    island.scrubber_hover_progress = Some(ratio);
                                    if island.scrubber_dragging && ev.pressed_button == Some(MouseButton::Left) {
                                        if duration_sec > 0.0 {
                                            let target = (ratio as f64) * duration_sec;
                                            island.services.media.seek(target);
                                            island.push_command(IslandCommand::Seek(target));
                                        }
                                    } else if island.scrubber_dragging {
                                        island.scrubber_dragging = false;
                                    }
                                    cx.notify();
                                },
                            ))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|island, _, _, _| {
                                    island.scrubber_dragging = false;
                                }),
                            )
                            .on_hover(cx.listener(|island, over: &bool, _, cx| {
                                if !*over {
                                    island.scrubber_hover_progress = None;
                                    island.scrubber_dragging = false;
                                    cx.notify();
                                }
                            }))
                            .child(
                                canvas(
                                    move |bounds, _, _| {
                                        scrub_paint.set(bounds);
                                    },
                                    move |bounds, _, window, _| {
                                        paint_waveform_scrubber_with_duration(
                                            window,
                                            bounds,
                                            &peaks,
                                            progress,
                                            hover_prog,
                                            &chapters,
                                            &sponsors,
                                            if duration_sec > 0.0 {
                                                Some(duration_sec)
                                            } else {
                                                None
                                            },
                                            &m_copy,
                                            &pal_copy,
                                        );
                                    },
                                )
                                .size_full(),
                            ),
                    )
                    .child(
                        div()
                            .w(px(34.0))
                            .text_size(px(10.5))
                            .text_color(pal.text_muted)
                            .flex()
                            .justify_end()
                            .child(format_duration(duration_sec)),
                    ),
            )
            // Row 3: Transport Controls + Volume Slider + Morph (M) + PiP (P)
            .child(
                div()
                    .w_full()
                    .h(px(38.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    // Left: Morph Mode Pill (`M`) + PiP (`P`)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .id("island-np-morph")
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded_full()
                                    .bg(pal.panel)
                                    .border_1()
                                    .border_color(pal.border_hairline)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::MorphPlaybackMode);
                                    }))
                                    .child(render_icon(
                                        if is_video {
                                            IconKind::CinemaLens
                                        } else {
                                            IconKind::AudioWave
                                        },
                                        px(11.5),
                                        pal.text_primary,
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.text_secondary)
                                            .child(if is_video { s.video } else { s.audio }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("island-np-pip")
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded_full()
                                    .bg(pal.panel)
                                    .border_1()
                                    .border_color(pal.border_hairline)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::TogglePip);
                                    }))
                                    .child(render_icon(
                                        IconKind::Pip,
                                        px(12.0),
                                        pal.text_secondary,
                                    )),
                            ),
                    )
                    // Center: Prev · Beat-Pulsing Play/Pause · Next
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("island-np-prev")
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::Prev);
                                    }))
                                    .child(render_icon(
                                        IconKind::Prev,
                                        px(14.0),
                                        pal.text_primary,
                                    )),
                            )
                            .child(
                                div()
                                    .id("island-np-play")
                                    .w(px(play_size))
                                    .h(px(play_size))
                                    .rounded_full()
                                    .bg(pal.cta_fill)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |island, _, _, _| {
                                        island.push_command(IslandCommand::TogglePlayPause);
                                        if !reduced_motion {
                                            macos_window::trigger_haptic_alignment();
                                        }
                                    }))
                                    .child(render_icon(
                                        if is_playing {
                                            IconKind::Pause
                                        } else {
                                            IconKind::Play
                                        },
                                        px(15.0),
                                        pal.cta_text,
                                    )),
                            )
                            .child(
                                div()
                                    .id("island-np-next")
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::Next);
                                    }))
                                    .child(render_icon(
                                        IconKind::Next,
                                        px(14.0),
                                        pal.text_primary,
                                    )),
                            ),
                    )
                    // Right: Mute + Compact Volume Slider
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("island-np-mute")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::ToggleMute);
                                    }))
                                    .child(render_icon(
                                        if snap.speaker_muted || vol <= 0.01 {
                                            IconKind::VolumeMuted
                                        } else if vol < 0.5 {
                                            IconKind::VolumeLow
                                        } else {
                                            IconKind::VolumeHigh
                                        },
                                        px(13.0),
                                        pal.text_secondary,
                                    )),
                            )
                            .child(
                                div()
                                    .id("island-np-vol-slider")
                                    .w(px(74.0))
                                    .h(px(18.0))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |island, ev: &gpui::MouseDownEvent, _, cx| {
                                            let b = vol_down.get();
                                            let w = f32::from(b.size.width).max(1.0);
                                            let v = ((f32::from(ev.position.x) - f32::from(b.origin.x))
                                                / w)
                                                .clamp(0.0, 1.0);
                                            island.volume_dragging = true;
                                            island.services.media.set_volume(v);
                                            island.push_command(IslandCommand::SetVolume(v));
                                            cx.notify();
                                        }),
                                    )
                                    .on_mouse_move(cx.listener(
                                        move |island, ev: &MouseMoveEvent, _, cx| {
                                            if island.volume_dragging
                                                && ev.pressed_button == Some(MouseButton::Left)
                                            {
                                                let b = vol_move.get();
                                                let w = f32::from(b.size.width).max(1.0);
                                                let v = ((f32::from(ev.position.x)
                                                    - f32::from(b.origin.x))
                                                    / w)
                                                    .clamp(0.0, 1.0);
                                                island.services.media.set_volume(v);
                                                island.push_command(IslandCommand::SetVolume(v));
                                                cx.notify();
                                            } else if island.volume_dragging {
                                                island.volume_dragging = false;
                                            }
                                        },
                                    ))
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(|island, _, _, _| {
                                            island.volume_dragging = false;
                                        }),
                                    )
                                    .child(
                                        canvas(
                                            move |bounds, _, _| {
                                                vol_paint.set(bounds);
                                            },
                                            move |bounds, _, window, _| {
                                                let bar_h = 4.5_f32;
                                                let y = f32::from(bounds.origin.y)
                                                    + (f32::from(bounds.size.height) - bar_h) * 0.5;
                                                let bar_b = Bounds::new(
                                                    point(bounds.origin.x, px(y)),
                                                    size(bounds.size.width, px(bar_h)),
                                                );
                                                paint_island_hud_bar(
                                                    window,
                                                    bar_b,
                                                    vol,
                                                    speaker_muted,
                                                    aura_rgb,
                                                );
                                            },
                                        )
                                        .size_full(),
                                    ),
                            ),
                    ),
            )
    }

    fn render_tab_lyrics(
        &self,
        bridge: &crate::state::SharedPlaybackState,
        snap: &zeflux_media::PlayerSnapshot,
        pal: &ZefluxPalette,
        s: &UiStrings,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if bridge.lyrics.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .child(render_icon(IconKind::LyricsLines, px(20.0), pal.text_muted))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.text_muted)
                        .child(s.no_synced_lyrics),
                )
                .into_any_element();
        }

        let pos = (snap.position_sec + bridge.lyrics_offset_sec).max(0.0);
        let mut active_idx = 0usize;
        for (i, line) in bridge.lyrics.iter().enumerate() {
            if line.time_sec <= pos + 0.12 {
                active_idx = i;
            } else {
                break;
            }
        }
        let start = active_idx.saturating_sub(1);
        let end = (start + 5).min(bridge.lyrics.len());
        let visible_lines: Vec<(usize, f64, String)> = bridge.lyrics[start..end]
            .iter()
            .enumerate()
            .map(|(off, l)| (start + off, l.time_sec, l.text.clone()))
            .collect();

        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(5.0))
                    .children(visible_lines.into_iter().map(|(idx, time_sec, text)| {
                        let dist = idx.abs_diff(active_idx);
                        let is_active = idx == active_idx;
                        let opacity = match dist {
                            0 => 1.0,
                            1 => 0.62,
                            2 => 0.38,
                            _ => 0.22,
                        };
                        div()
                            .id(SharedString::from(format!("island-lyric-{idx}")))
                            .w_full()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(8.0))
                            .opacity(opacity)
                            .cursor_pointer()
                            .hover(|st| st.bg(pal.plate).opacity(0.95))
                            .on_click(cx.listener(move |island, _, _, _| {
                                island.services.media.seek(time_sec);
                                island.push_command(IslandCommand::Seek(time_sec));
                            }))
                            .text_size(if is_active { px(14.0) } else { px(12.0) })
                            .font_weight(if is_active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if is_active {
                                pal.text_primary
                            } else {
                                pal.text_secondary
                            })
                            .child(clean_clamp(&text, 56))
                    })),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(pal.text_muted)
                            .child(format!(
                                "{} {:+.1}s · {}",
                                s.island_lyrics_sync_prefix,
                                bridge.lyrics_offset_sec,
                                s.island_click_lyric_seek
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("island-lyric-minus")
                                    .h(px(20.0))
                                    .px(px(7.0))
                                    .rounded_full()
                                    .bg(pal.panel)
                                    .text_size(px(10.0))
                                    .text_color(pal.text_secondary)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::AdjustLyricsOffset(-0.5));
                                    }))
                                    .child("-0.5s"),
                            )
                            .child(
                                div()
                                    .id("island-lyric-plus")
                                    .h(px(20.0))
                                    .px(px(7.0))
                                    .rounded_full()
                                    .bg(pal.panel)
                                    .text_size(px(10.0))
                                    .text_color(pal.text_secondary)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::AdjustLyricsOffset(0.5));
                                    }))
                                    .child("+0.5s"),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_tab_queue(
        &self,
        bridge: &crate::state::SharedPlaybackState,
        pal: &ZefluxPalette,
        s: &UiStrings,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        /// Fixed height of a queue row and the space between two of them.
        const ROW_H: f32 = 34.0;
        const ROW_GAP: f32 = 3.0;
        let shuffle_on = bridge.shuffle_enabled;
        let repeat_mode = bridge.repeat_mode;
        let autoplay_on = bridge.autoplay_enabled;
        let autoplay_loading = bridge.autoplay_loading;

        let first = bridge
            .queue_index
            .unwrap_or(0)
            .min(bridge.queue.len().saturating_sub(1));
        let upcoming = &bridge.queue[first..];
        let suggestions = &bridge.autoplay_suggestions;
        let autoplay_items = if autoplay_on {
            &suggestions[..suggestions.len().min(16)]
        } else {
            &[]
        };
        let total_up_next = upcoming.len() + autoplay_items.len();
        let canvas_size = size(px(ISLAND_CANVAS_W), px(ISLAND_CANVAS_H));
        let queue_rows = self.queue_anchor.window(
            &ListViewport::new(&self.queue_scroll, canvas_size, "queue"),
            upcoming.len(),
            ROW_GAP,
            |_| ROW_H,
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            // Queue controls bar: Up Next count + Autoplay + Shuffle + Repeat
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.text_muted)
                            .child(format!("{} ({})", s.up_next, total_up_next)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("island-q-autoplay")
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .rounded_full()
                                    .bg(if autoplay_on { pal.cta_fill } else { pal.panel })
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if autoplay_on {
                                        pal.cta_text
                                    } else {
                                        pal.text_secondary
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::ToggleAutoplay);
                                    }))
                                    .child(s.autoplay),
                            )
                            .child(
                                div()
                                    .id("island-q-shuffle")
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .rounded_full()
                                    .bg(if shuffle_on { pal.cta_fill } else { pal.panel })
                                    .text_size(px(10.0))
                                    .text_color(if shuffle_on {
                                        pal.cta_text
                                    } else {
                                        pal.text_secondary
                                    })
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::ToggleShuffle);
                                    }))
                                    .child(render_icon(
                                        IconKind::Shuffle,
                                        px(10.5),
                                        if shuffle_on {
                                            pal.cta_text
                                        } else {
                                            pal.text_secondary
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("island-q-repeat")
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .rounded_full()
                                    .bg(if repeat_mode != RepeatMode::Off {
                                        pal.cta_fill
                                    } else {
                                        pal.panel
                                    })
                                    .text_size(px(10.0))
                                    .text_color(if repeat_mode != RepeatMode::Off {
                                        pal.cta_text
                                    } else {
                                        pal.text_secondary
                                    })
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|island, _, _, _| {
                                        island.push_command(IslandCommand::CycleRepeat);
                                    }))
                                    .child(render_icon(
                                        IconKind::Loop,
                                        px(10.5),
                                        if repeat_mode != RepeatMode::Off {
                                            pal.cta_text
                                        } else {
                                            pal.text_secondary
                                        },
                                    ))
                                    .when(repeat_mode == RepeatMode::One, |r| r.child("1")),
                            ),
                    ),
            )
            // Scrollable 2-Section Queue + Smart Autoplay Up Next list
            .child(
                if upcoming.is_empty() && autoplay_items.is_empty() && !autoplay_loading {
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child(if !autoplay_on && bridge.current_item.is_some() {
                            s.autoplay_paused_hint
                        } else {
                            s.island_queue_empty
                        })
                        .into_any_element()
                } else {
                    div()
                        .id("island-queue-scroll")
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.queue_scroll)
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(ROW_GAP))
                                // Section 1: Manual Queue (from current track onward)
                                .children(queue_rows.children(|row| {
                                    let idx = first + row;
                                    let item = &upcoming[row];
                                    let is_current = bridge.queue_index == Some(idx);
                                    let art = item
                                        .thumbnail_url
                                        .as_deref()
                                        .and_then(|u| self.services.thumbnails.get_circle(u));
                                    div()
                                        .id(SharedString::from(format!("island-q-row-{idx}")))
                                        .w_full()
                                        .h(px(ROW_H))
                                        .px(px(7.0))
                                        .rounded(px(10.0))
                                        .bg(if is_current {
                                            pal.plate
                                        } else {
                                            rgba(0x00000000).into()
                                        })
                                        .hover(|st| st.bg(pal.panel))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |island, _, _, _| {
                                            island.push_command(IslandCommand::PlayQueueIndex(idx));
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .w(px(24.0))
                                                        .h(px(24.0))
                                                        .flex_none()
                                                        .rounded_full()
                                                        .overflow_hidden()
                                                        .bg(pal.panel)
                                                        .when_some(art, |d, image| {
                                                            d.child(
                                                                img(image)
                                                                    .size_full()
                                                                    .rounded_full()
                                                                    .object_fit(ObjectFit::Cover),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .child(
                                                            div()
                                                                .text_size(px(11.5))
                                                                .font_weight(if is_current {
                                                                    FontWeight::MEDIUM
                                                                } else {
                                                                    FontWeight::NORMAL
                                                                })
                                                                .text_color(pal.text_primary)
                                                                .child(clean_clamp(&item.title, 36)),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(10.0))
                                                                .text_color(pal.text_muted)
                                                                .child(clean_clamp(
                                                                    &item.channel,
                                                                    30,
                                                                )),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(pal.text_muted)
                                                .child(format_duration(item.duration_sec)),
                                        )
                                }))
                                // Section 2: Smart Autoplay Up Next (Auto-Mix / Watch Next)
                                .when(!autoplay_items.is_empty() || autoplay_loading, |col| {
                                    col.child(
                                        div()
                                            .w_full()
                                            .pt(px(5.0))
                                            .pb(px(2.0))
                                            .px(px(6.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(pal.text_muted)
                                                    .child(format!(
                                                        "{} · {}",
                                                        s.up_next, s.autoplay
                                                    )),
                                            )
                                            .when(autoplay_loading, |r| {
                                                r.child(
                                                    div()
                                                        .text_size(px(10.0))
                                                        .text_color(pal.text_muted)
                                                        .child(s.autoplay_loading),
                                                )
                                            }),
                                    )
                                    .children(autoplay_items.iter().enumerate().map(
                                        |(idx, item)| {
                                            let art = item.thumbnail_url.as_deref().and_then(|u| {
                                                self.services.thumbnails.get_circle(u)
                                            });
                                            div()
                                                .id(SharedString::from(format!(
                                                    "island-ap-row-{idx}"
                                                )))
                                                .w_full()
                                                .h(px(ROW_H))
                                                .px(px(7.0))
                                                .rounded(px(10.0))
                                                .hover(|st| st.bg(pal.panel))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |island, _, _, _| {
                                                    island.push_command(
                                                        IslandCommand::PlayAutoplayIndex(idx),
                                                    );
                                                }))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(8.0))
                                                        .child(
                                                            div()
                                                                .w(px(24.0))
                                                                .h(px(24.0))
                                                                .flex_none()
                                                                .rounded_full()
                                                                .overflow_hidden()
                                                                .bg(pal.panel)
                                                                .when_some(art, |d, image| {
                                                                    d.child(
                                                                        img(image)
                                                                            .size_full()
                                                                            .rounded_full()
                                                                            .object_fit(
                                                                                ObjectFit::Cover,
                                                                            ),
                                                                    )
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .flex()
                                                                .flex_col()
                                                                .child(
                                                                    div()
                                                                        .text_size(px(11.5))
                                                                        .text_color(
                                                                            pal.text_primary,
                                                                        )
                                                                        .child(clean_clamp(
                                                                            &item.title,
                                                                            36,
                                                                        )),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(10.0))
                                                                        .text_color(pal.text_muted)
                                                                        .child(clean_clamp(
                                                                            &item.channel,
                                                                            30,
                                                                        )),
                                                                ),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.0))
                                                        .text_color(pal.text_muted)
                                                        .child(format_duration(item.duration_sec)),
                                                )
                                        },
                                    ))
                                }),
                        )
                        .into_any_element()
                },
            )
    }

    fn render_tab_ambient(
        &self,
        snap: &zeflux_media::PlayerSnapshot,
        pal: &ZefluxPalette,
        s: &UiStrings,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let amb = snap.ambient;
        let sleep_rem = snap.sleep_timer_remaining_sec;

        let make_layer_row = |id_tag: &'static str,
                              label: &'static str,
                              level: f32,
                              apply_level: fn(AmbientSettings, f32) -> AmbientSettings,
                              cx: &mut Context<Self>| {
            let active = level > 0.01;
            let pct = (level * 100.0).round() as u32;
            let row_bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
            let paint_b = Rc::clone(&row_bounds);
            let down_b = Rc::clone(&row_bounds);
            let cur_amb = amb;

            div()
                .w_full()
                .h(px(30.0))
                .px(px(8.0))
                .rounded(px(10.0))
                .bg(pal.panel)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .id(SharedString::from(format!("island-amb-toggle-{id_tag}")))
                        .w(px(104.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .cursor_pointer()
                        .on_click(cx.listener(move |island, _, _, _| {
                            let next_val = if active { 0.0 } else { 0.45 };
                            let next = apply_level(cur_amb, next_val);
                            island.services.media.set_ambient(next);
                            island.push_command(IslandCommand::SetAmbient(next));
                        }))
                        .child(
                            div()
                                .w(px(7.0))
                                .h(px(7.0))
                                .rounded_full()
                                .bg(if active { pal.spark_ember } else { pal.text_tertiary }),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if active {
                                    pal.text_primary
                                } else {
                                    pal.text_secondary
                                })
                                .child(label),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("island-amb-slider-{id_tag}")))
                        .flex_1()
                        .h(px(18.0))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |island, ev: &gpui::MouseDownEvent, _, cx| {
                                let b = down_b.get();
                                let w = f32::from(b.size.width).max(1.0);
                                let v = ((f32::from(ev.position.x) - f32::from(b.origin.x)) / w)
                                    .clamp(0.0, 1.0);
                                let next = apply_level(cur_amb, v);
                                island.services.media.set_ambient(next);
                                island.push_command(IslandCommand::SetAmbient(next));
                                cx.notify();
                            }),
                        )
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    paint_b.set(bounds);
                                },
                                move |bounds, _, window, _| {
                                    let bh = 5.0_f32;
                                    let y = f32::from(bounds.origin.y)
                                        + (f32::from(bounds.size.height) - bh) * 0.5;
                                    let bar = Bounds::new(
                                        point(bounds.origin.x, px(y)),
                                        size(bounds.size.width, px(bh)),
                                    );
                                    paint_island_hud_bar(
                                        window,
                                        bar,
                                        level,
                                        !active,
                                        [1.0, 0.28, 0.02],
                                    );
                                },
                            )
                            .size_full(),
                        ),
                )
                .child(
                    div()
                        .w(px(32.0))
                        .text_size(px(10.5))
                        .text_color(pal.text_muted)
                        .flex()
                        .justify_end()
                        .child(format!("{pct}%")),
                )
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(8.0))
            // 3 Procedural Ambient Layers
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(make_layer_row(
                        "vinyl",
                        s.island_amb_vinyl,
                        amb.vinyl_level,
                        |mut a, v| {
                            a.vinyl_level = v;
                            a
                        },
                        cx,
                    ))
                    .child(make_layer_row(
                        "rain",
                        s.island_amb_rain,
                        amb.rain_level,
                        |mut a, v| {
                            a.rain_level = v;
                            a
                        },
                        cx,
                    ))
                    .child(make_layer_row(
                        "brown",
                        s.island_amb_brown,
                        amb.brown_noise_level,
                        |mut a, v| {
                            a.brown_noise_level = v;
                            a
                        },
                        cx,
                    )),
            )
            // Sleep Timer Row
            .child(
                div()
                    .w_full()
                    .px(px(8.0))
                    .py(px(7.0))
                    .rounded(px(12.0))
                    .bg(pal.panel)
                    .border_1()
                    .border_color(pal.border_hairline)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text_primary)
                                    .child(s.island_sleep_timer),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(if sleep_rem.is_some() {
                                        pal.spark_ember
                                    } else {
                                        pal.text_muted
                                    })
                                    .child(match sleep_rem {
                                        Some(rem) => format_duration(rem),
                                        None => s.island_sleep_off.to_string(),
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .children(
                                [
                                    (None, s.island_sleep_off),
                                    (Some(15), "15m"),
                                    (Some(30), "30m"),
                                    (Some(45), "45m"),
                                    (Some(60), "60m"),
                                ]
                                .into_iter()
                                .map(|(mins, label)| {
                                    let active = amb.sleep_timer_mins == mins;
                                    div()
                                        .id(SharedString::from(format!("island-sleep-{label}")))
                                        .h(px(24.0))
                                        .px(px(8.0))
                                        .rounded_full()
                                        .bg(if active { pal.cta_fill } else { pal.plate })
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if active {
                                            pal.cta_text
                                        } else {
                                            pal.text_secondary
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |island, _, _, _| {
                                            island.services.media.set_sleep_timer(mins);
                                            island.push_command(IslandCommand::SetSleepTimer(mins));
                                        }))
                                        .child(label)
                                }),
                            ),
                    ),
            )
    }

    fn render_tab_downloads(
        &self,
        bridge: &crate::state::SharedPlaybackState,
        pal: &ZefluxPalette,
        s: &UiStrings,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if bridge.downloads.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .child(render_icon(IconKind::Download, px(20.0), pal.text_muted))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.text_muted)
                        .child(s.island_downloads_empty),
                )
                .into_any_element();
        }

        let items: Vec<zeflux_core::DownloadRecord> =
            bridge.downloads.iter().take(4).cloned().collect();
        let accent = pal.spark_violet;

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .overflow_hidden()
            .children(items.into_iter().map(|rec| {
                let is_active = rec.status.is_active();
                let is_done = rec.status == DownloadStatus::Completed;
                let prog = (rec.progress_pct / 100.0).clamp(0.0, 1.0);
                let id_for_play = rec.id.clone();
                let id_for_reveal = rec.id.clone();
                let id_for_cancel = rec.id.clone();

                let sub = if is_active {
                    match (&rec.speed_text, &rec.eta_text) {
                        (Some(sp), Some(eta)) => format!("{}% · {sp} · {eta}", rec.progress_pct.round() as u32),
                        _ => format!("{}% · {}", rec.progress_pct.round() as u32, rec.status.label()),
                    }
                } else {
                    format!("{} · {}", rec.kind.label(), rec.status.label())
                };

                div()
                    .id(SharedString::from(format!("island-dl-row-{}", rec.id)))
                    .w_full()
                    .h(px(40.0))
                    .px(px(9.0))
                    .rounded(px(11.0))
                    .bg(pal.panel)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(9.0))
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        paint_download_ring(window, bounds, prog, is_done, accent);
                                    },
                                )
                                .w(px(20.0))
                                .h(px(20.0))
                                .flex_none(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.text_primary)
                                            .child(clean_clamp(&rec.title, 32)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(pal.text_muted)
                                            .child(sub),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .when(is_done, |r| {
                                r.child(
                                    div()
                                        .id(SharedString::from(format!("island-dl-play-{}", rec.id)))
                                        .h(px(22.0))
                                        .px(px(8.0))
                                        .rounded_full()
                                        .bg(pal.cta_fill)
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.cta_text)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |island, _, _, _| {
                                            island.push_command(IslandCommand::PlayDownload(
                                                id_for_play.clone(),
                                            ));
                                        }))
                                        .child(s.island_play_now),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("island-dl-rev-{}", rec.id)))
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded_full()
                                        .bg(pal.plate)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |island, _, _, _| {
                                            island.push_command(IslandCommand::RevealDownload(
                                                id_for_reveal.clone(),
                                            ));
                                        }))
                                        .child(render_icon(
                                            IconKind::Folder,
                                            px(11.0),
                                            pal.text_secondary,
                                        )),
                                )
                            })
                            .when(is_active, |r| {
                                r.child(
                                    div()
                                        .id(SharedString::from(format!("island-dl-cancel-{}", rec.id)))
                                        .h(px(22.0))
                                        .px(px(8.0))
                                        .rounded_full()
                                        .bg(pal.plate)
                                        .text_size(px(10.0))
                                        .text_color(pal.text_secondary)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |island, _, _, _| {
                                            island.push_command(IslandCommand::CancelDownload(
                                                id_for_cancel.clone(),
                                            ));
                                        }))
                                        .child(s.cancel),
                                )
                            }),
                    )
            }))
            .into_any_element()
    }

    fn render_drop_zone_layer(
        &self,
        drop_t: f32,
        notch_attached: bool,
        pal: &ZefluxPalette,
        s: &UiStrings,
        reduced_motion: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let top_safe = if notch_attached { 18.0 } else { 12.0 };
        let enqueue_hl = self.drop_target_enqueue;
        let feedback = self.drop_feedback.clone();
        let ready_status = match &self.drop_clipboard_preview {
            Some(ClipboardDropPayload::YouTubeUrl(_)) => Some((s.island_drop_ready_url, true)),
            Some(ClipboardDropPayload::LocalPaths(_)) => Some((s.island_drop_ready_files, true)),
            None => None,
        };

        div()
            .id("island-dropzone-layer")
            .absolute()
            .inset_0()
            .px(px(16.0))
            .pt(px(top_safe))
            .pb(px(14.0))
            .opacity(drop_t)
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(8.0))
            // Header row: title + Browse local file + Cancel
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
                            .child(clean_clamp(s.island_drop_title, 48)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .id("island-drop-browse")
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .rounded_full()
                                    .bg(pal.panel)
                                    .border_1()
                                    .border_color(pal.border_hairline)
                                    .text_size(px(10.0))
                                    .text_color(pal.text_secondary)
                                    .whitespace_nowrap()
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate).text_color(pal.text_primary))
                                    .on_click(cx.listener(move |island, _, _, cx| {
                                        let enqueue = island.drop_target_enqueue;
                                        island.push_command(IslandCommand::PickLocalFiles {
                                            enqueue_only: enqueue,
                                        });
                                        island.drop_opened_by_click = false;
                                        island.set_mode(IslandMode::Compact, reduced_motion, true);
                                        cx.notify();
                                    }))
                                    .child(s.island_drop_choose_file),
                            )
                            .child(
                                div()
                                    .id("island-drop-close")
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .rounded_full()
                                    .bg(pal.panel)
                                    .text_size(px(10.5))
                                    .text_color(pal.text_secondary)
                                    .whitespace_nowrap()
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(pal.plate))
                                    .on_click(cx.listener(move |island, _, _, cx| {
                                        island.drop_opened_by_click = false;
                                        island.drop_feedback = None;
                                        island.set_mode(IslandMode::Expanded, reduced_motion, false);
                                        cx.notify();
                                    }))
                                    .child(s.cancel),
                            ),
                    ),
            )
            // Live Clipboard Status / Error Feedback Pill
            .when_some(feedback, |col, (msg, is_err, _)| {
                col.child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(9.0))
                        .bg(if is_err { rgba(0xff470422) } else { rgba(0x12a57424) })
                        .border_1()
                        .border_color(if is_err {
                            pal.spark_ember
                        } else {
                            pal.semantic_sponsor
                        })
                        .text_size(px(10.5))
                        .text_color(if is_err {
                            pal.text_primary
                        } else {
                            pal.semantic_sponsor
                        })
                        .child(clean_clamp(&msg, 72)),
                )
            })
            .when(self.drop_feedback.is_none(), |col| {
                col.when_some(ready_status, |c, (msg, _)| {
                    c.child(
                        div()
                            .w_full()
                            .px(px(10.0))
                            .py(px(3.5))
                            .rounded(px(9.0))
                            .bg(rgba(0x12a5741f))
                            .border_1()
                            .border_color(rgba(0x12a57455))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(pal.semantic_sponsor),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(10.5))
                                    .text_color(pal.text_secondary)
                                    .child(clean_clamp(msg, 66)),
                            ),
                    )
                })
            })
            // Two Drop Targets side-by-side: Play Now vs. Add to Queue
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .gap(px(10.0))
                    // Left Target: Play Now
                    .child(
                        div()
                            .id("island-drop-play")
                            .flex_1()
                            .h_full()
                            .rounded(px(16.0))
                            .bg(if !enqueue_hl { rgba(0x0447ff24).into() } else { pal.panel })
                            .border_1()
                            .border_color(if !enqueue_hl {
                                pal.spark_violet
                            } else {
                                pal.border_hairline
                            })
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .on_hover(cx.listener(|island, over: &bool, _, cx| {
                                if *over {
                                    island.drop_target_enqueue = false;
                                    cx.notify();
                                }
                            }))
                            .on_drop(cx.listener(move |island, paths: &ExternalPaths, _, cx| {
                                island.handle_external_paths_drop(paths, false, reduced_motion);
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |island, _, _, cx| {
                                island.paste_clipboard_url(false, reduced_motion, cx);
                            }))
                            .child(render_icon(IconKind::Play, px(17.0), pal.text_primary))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text_primary)
                                    .child(s.island_drop_play_now),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(pal.text_muted)
                                    .child(s.island_drop_paste_hint),
                            ),
                    )
                    // Right Target: Add to Queue
                    .child(
                        div()
                            .id("island-drop-queue")
                            .flex_1()
                            .h_full()
                            .rounded(px(16.0))
                            .bg(if enqueue_hl { rgba(0xff470422).into() } else { pal.panel })
                            .border_1()
                            .border_color(if enqueue_hl {
                                pal.spark_ember
                            } else {
                                pal.border_hairline
                            })
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .on_hover(cx.listener(|island, over: &bool, _, cx| {
                                if *over {
                                    island.drop_target_enqueue = true;
                                    cx.notify();
                                }
                            }))
                            .on_drop(cx.listener(move |island, paths: &ExternalPaths, _, cx| {
                                island.handle_external_paths_drop(paths, true, reduced_motion);
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |island, _, _, cx| {
                                island.paste_clipboard_url(true, reduced_motion, cx);
                            }))
                            .child(render_icon(IconKind::QueueAdd, px(17.0), pal.text_primary))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text_primary)
                                    .child(s.island_drop_add_queue),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(pal.text_muted)
                                    .child(s.island_drop_paste_hint),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::SpringValue;

    #[test]
    fn notch_and_detached_geometries_scale_cleanly_across_modes() {
        let notched = DisplayNotchGeometry {
            screen_width: 1512.0,
            screen_height: 982.0,
            has_notch: true,
            attach_to_top_edge: true,
            notch_width: 188.0,
            notch_height: 32.0,
            menu_bar_height: 32.0,
            ..Default::default()
        };
        let mac_virtual_notch = DisplayNotchGeometry {
            screen_width: 1440.0,
            screen_height: 900.0,
            has_notch: false,
            attach_to_top_edge: true,
            notch_width: 0.0,
            notch_height: 0.0,
            menu_bar_height: 30.0,
            ..Default::default()
        };
        let detached = DisplayNotchGeometry {
            screen_width: 2560.0,
            screen_height: 1440.0,
            has_notch: false,
            attach_to_top_edge: false,
            notch_width: 0.0,
            notch_height: 0.0,
            menu_bar_height: 25.0,
            ..Default::default()
        };

        let n_dormant = compute_island_target_geometry(IslandMode::Dormant, IslandTab::NowPlaying, notched, 0.0, false);
        let n_compact = compute_island_target_geometry(IslandMode::Compact, IslandTab::NowPlaying, notched, 0.0, false);
        let n_expanded = compute_island_target_geometry(IslandMode::Expanded, IslandTab::Queue, notched, 0.0, false);
        assert!(n_dormant.ear_radius > 0.0);
        assert_eq!(n_dormant.top_offset, 0.0);
        assert!(n_compact.width > n_dormant.width);
        assert!(n_expanded.width > n_compact.width);
        assert!(n_expanded.height > n_compact.height);
        assert!(n_expanded.width <= ISLAND_CANVAS_W - 20.0);
        assert!(n_expanded.height <= ISLAND_CANVAS_H - 20.0);

        let v_dormant = compute_island_target_geometry(IslandMode::Dormant, IslandTab::NowPlaying, mac_virtual_notch, 0.0, false);
        assert_eq!(v_dormant.top_offset, 0.0);
        assert!(v_dormant.ear_radius > 0.0);
        assert_eq!(v_dormant.opacity, 1.0);
        assert!(v_dormant.height <= 30.0);

        let d_dormant = compute_island_target_geometry(IslandMode::Dormant, IslandTab::NowPlaying, detached, 0.0, false);
        let d_compact = compute_island_target_geometry(IslandMode::Compact, IslandTab::NowPlaying, detached, 0.0, false);
        assert_eq!(d_dormant.ear_radius, 0.0);
        assert_eq!(d_dormant.opacity, 0.0);
        assert_eq!(d_compact.ear_radius, 0.0);
        assert_eq!(d_compact.top_offset, 8.0);
        assert_eq!(d_compact.opacity, 1.0);
    }

    #[test]
    fn liquid_elastic_spring_has_subtle_controlled_overshoot_and_settles() {
        let mut s = SpringValue::new(0.0, SPRING_ISLAND_ELASTIC);
        s.set_target(1.0);
        let mut max_val = 0.0_f32;
        for _ in 0..240 {
            s.step(1.0 / 120.0);
            max_val = max_val.max(s.value);
        }
        // Apple Liquid Elastic target: ~3..7% controlled organic overshoot, then settles cleanly to 1.0
        assert!(
            max_val > 1.02 && max_val < 1.09,
            "Expected subtle 2-9% liquid elastic overshoot, got {max_val:.4}"
        );
        assert!(!s.is_animating(), "Spring must settle to true 0 FPS idle");
        assert!((s.value - 1.0).abs() < 0.002);
    }

    #[test]
    fn reduced_motion_spring_has_zero_overshoot() {
        let params = select_island_shell_spring(IslandMode::Compact, IslandMode::Expanded, true);
        let mut s = SpringValue::new(0.0, params);
        s.set_target(1.0);
        let mut max_val = 0.0_f32;
        for _ in 0..240 {
            s.step(1.0 / 120.0);
            max_val = max_val.max(s.value);
        }
        assert!(
            max_val <= 1.001,
            "Reduced motion must not overshoot, got {max_val:.4}"
        );
        assert!(!s.is_animating());
    }

    #[test]
    fn live_activity_priorities_order_sponsor_and_hud_first() {
        let sponsor = IslandLiveActivity::SponsorSkipped {
            label: "Sponsor".into(),
            skipped_duration_sec: 30.0,
        };
        let hud = IslandLiveActivity::ControlHud {
            icon: IslandHudIcon::Volume,
            label: "Volume".into(),
            value_01: Some(0.5),
            value_text: "50%".into(),
            muted: false,
        };
        let dl = IslandLiveActivity::DownloadUpdate {
            download_id: "1".into(),
            title: "Song".into(),
            progress_01: 1.0,
            completed: true,
        };
        let track = IslandLiveActivity::TrackChanged {
            title: "Song".into(),
            artist: "Artist".into(),
            thumbnail_url: None,
        };
        let sleep = IslandLiveActivity::SleepOrAmbient {
            label: "Sleep".into(),
            detail: "30m".into(),
        };

        assert!(sponsor.priority() < hud.priority());
        assert!(hud.priority() < dl.priority());
        assert!(dl.priority() < track.priority());
        assert!(track.priority() < sleep.priority());
    }

    #[test]
    fn supported_media_extensions_filter_cleanly() {
        assert!(is_supported_media_path(Path::new("/tmp/track.flac")));
        assert!(is_supported_media_path(Path::new("/tmp/video.MP4")));
        assert!(!is_supported_media_path(Path::new("/tmp/notes.txt")));
    }

    #[test]
    fn dynamic_island_settings_backward_compatible_json_defaults() {
        // Existing saved JSON without Dynamic Island fields must deserialize with defaults enabled.
        let legacy_json = r#"{"language":"Vi","marquee_enabled":true}"#;
        let parsed: zeflux_core::AppSettings = serde_json::from_str(legacy_json).unwrap();
        assert!(parsed.dynamic_island_enabled);
        assert_eq!(parsed.dynamic_island_display, DynamicIslandDisplayMode::Primary);
        assert_eq!(parsed.dynamic_island_display_name, None);
        assert_eq!(parsed.dynamic_island_hover_mode, DynamicIslandHoverMode::Balanced);
        assert!(parsed.dynamic_island_live_activities);
        assert!(parsed.dynamic_island_close_to_background);

        // Specific monitor round-trip
        let specific_json = r#"{"dynamic_island_display":"Specific","dynamic_island_display_name":"IP2407SG"}"#;
        let specific: zeflux_core::AppSettings = serde_json::from_str(specific_json).unwrap();
        assert_eq!(specific.dynamic_island_display, DynamicIslandDisplayMode::Specific);
        assert_eq!(specific.dynamic_island_display_name.as_deref(), Some("IP2407SG"));
    }

    #[test]
    fn pinned_island_stays_fixed_when_focusing_outside_while_click_opened_dismisses() {
        // Explicitly pinned -> NEVER dismisses on outside click or hover leave
        assert!(!should_outside_click_dismiss(true, false));
        assert!(!should_outside_click_dismiss(true, true));
        assert!(!should_hover_leave_collapse(true, false, false));

        // Opened by click without pinning -> dismisses on outside click, does NOT collapse on hover leave
        assert!(should_outside_click_dismiss(false, true));
        assert!(!should_hover_leave_collapse(false, true, false));

        // Opened by hover only -> collapses on hover leave (unless dragging a control)
        assert!(!should_outside_click_dismiss(false, false));
        assert!(should_hover_leave_collapse(false, false, false));
        assert!(!should_hover_leave_collapse(false, false, true));
    }

    #[test]
    fn concave_ear_and_detached_island_paths_build_cleanly() {
        assert!(zeflux_gpu::build_dynamic_island_fill_path(100.0, 0.0, 294.0, 36.0, 11.0, 17.0, true).is_some());
        assert!(zeflux_gpu::build_dynamic_island_fill_path(100.0, 28.0, 472.0, 216.0, 0.0, 26.0, false).is_some());
        assert!(zeflux_gpu::build_dynamic_island_fill_path(0.0, 0.0, 2.0, 2.0, 0.0, 4.0, true).is_none());
    }

    #[test]
    fn clipboard_extractor_handles_share_text_bare_urls_playlists_and_files() {
        // Direct YouTube URL with whitespace/newline
        let direct = extract_drop_payload_from_clipboard(
            &["  https://www.youtube.com/watch?v=dQw4w9WgXcQ\n".to_string()],
            &[],
        );
        assert_eq!(
            direct,
            Some(ClipboardDropPayload::YouTubeUrl(
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string()
            ))
        );

        // Embedded inside Vietnamese share text with trailing punctuation
        let share = extract_drop_payload_from_clipboard(
            &["Nghe bài này hay lắm: https://youtu.be/dQw4w9WgXcQ?si=abc123!".to_string()],
            &[],
        );
        assert_eq!(
            share,
            Some(ClipboardDropPayload::YouTubeUrl(
                "https://youtu.be/dQw4w9WgXcQ?si=abc123".to_string()
            ))
        );

        // Bare domain without https://
        let bare = extract_drop_payload_from_clipboard(
            &["music.youtube.com/watch?v=dQw4w9WgXcQ".to_string()],
            &[],
        );
        assert_eq!(
            bare,
            Some(ClipboardDropPayload::YouTubeUrl(
                "https://music.youtube.com/watch?v=dQw4w9WgXcQ".to_string()
            ))
        );

        // Bare playlist ID
        let pl = extract_drop_payload_from_clipboard(&["PL1234567890abcdef".to_string()], &[]);
        assert_eq!(
            pl,
            Some(ClipboardDropPayload::YouTubeUrl(
                "https://www.youtube.com/playlist?list=PL1234567890abcdef".to_string()
            ))
        );

        // Finder copied audio file
        let files = extract_drop_payload_from_clipboard(
            &["song.flac".to_string()],
            &[PathBuf::from("/tmp/song.flac")],
        );
        assert_eq!(
            files,
            Some(ClipboardDropPayload::LocalPaths(vec![PathBuf::from(
                "/tmp/song.flac"
            )]))
        );

        // Non-YouTube text -> None
        assert_eq!(
            extract_drop_payload_from_clipboard(&["xin chào thế giới".to_string()], &[]),
            None
        );
    }
}
