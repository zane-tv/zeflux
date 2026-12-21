use crate::auth::{AuthManager, YOUTUBE_MUSIC_ORIGIN, YOUTUBE_ORIGIN};
use crate::download::extract_clen_from_url;
use crate::http::{
    is_valid_channel_id, read_bounded_json, shared_http_client, MAX_RESPONSE_BYTES,
};
use crate::text::sanitize_display_text;
use crate::ytdlp::{prune_caption_tracks, CaptionTrack, ResolvedMedia, YtDlpResolver};
use anyhow::{anyhow, Context, Result};
use parking_lot::RwLock as SyncRwLock;
use reqwest::header::HeaderMap;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::debug;
use url::Url;
use zeflux_core::{
    sort_media_indices_by_feed, sort_media_indices_by_search, ChannelVideoSort, Chapter, FeedSort,
    MediaItem, SearchSort, StreamFormat,
};

const YT_WEB_SEARCH_URL: &str = "https://www.youtube.com/youtubei/v1/search?prettyPrint=false";
const YT_WEB_BROWSE_URL: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YT_WEB_NEXT_URL: &str = "https://www.youtube.com/youtubei/v1/next?prettyPrint=false";
const YT_PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const YT_VISITOR_ID_URL: &str = "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";
const YT_MUSIC_SEARCH_URL: &str = "https://music.youtube.com/youtubei/v1/search?prettyPrint=false";
const YT_MUSIC_BROWSE_URL: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";

const VISIONOS_CLIENT_NAME_ID: &str = "101";
const VISIONOS_CLIENT_VERSION: &str = "1.02";
const VISIONOS_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";

const ANDROID_VR_CLIENT_NAME_ID: &str = "28";
const ANDROID_VR_LEGACY_CLIENT_VERSION: &str = "1.61.48";
const ANDROID_VR_LEGACY_USER_AGENT: &str = "com.google.android.apps.youtube.vr.oculus/1.61.48 (Linux; U; Android 12L; en_US; Quest 3; Build/SQ3A.220605.009.A1; eureka-user) gzip";
const ANDROID_VR_CLIENT_VERSION: &str = "1.65.10";
const ANDROID_VR_USER_AGENT: &str = "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; en_US; Quest 3; Build/SQ3A.220605.009.A1; eureka-user) gzip";

const IOS_CLIENT_NAME_ID: &str = "5";
const IOS_CLIENT_VERSION: &str = "20.10.4";
const IOS_USER_AGENT: &str =
    "com.google.ios.youtube/20.10.4 (iPhone17,1; U; CPU iOS 18_3 like Mac OS X; en_US)";

const WEB_CLIENT_NAME_ID: &str = "1";
const WEB_CLIENT_VERSION: &str = "2.20260401.00.00";
const WEB_REMIX_CLIENT_NAME_ID: &str = "67";
const WEB_REMIX_CLIENT_VERSION: &str = "1.20260401.01.00";

const INNERTUBE_PLAYER_TIMEOUT: Duration = Duration::from_secs(10);
const VISITOR_DATA_TTL: Duration = Duration::from_secs(30 * 60);
const HOME_CHIPS_TTL: Duration = Duration::from_secs(15 * 60);
const GVS_REACHABILITY_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Paginated InnerTube result batch returned by Watch, Listen, and Search infinite scroll.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PagedFeed {
    pub items: Vec<MediaItem>,
    pub continuation: Option<String>,
}

/// Paginated YouTube channel videos batch with server-side sort chip continuation tokens
/// (`Latest` / `Popular` / `Oldest`) extracted from the Channel Videos tab.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelPageData {
    pub items: Vec<MediaItem>,
    pub continuation: Option<String>,
    pub sort_tokens: HashMap<ChannelVideoSort, String>,
}

impl ChannelPageData {
    /// Convert into a plain `PagedFeed` (preserving `items` and `continuation`).
    pub fn into_paged_feed(self) -> PagedFeed {
        PagedFeed {
            items: self.items,
            continuation: self.continuation,
        }
    }
}

/// Internal hint passed by `ZefluxYt` when cached channel sort chip tokens or header avatar
/// are already known from an earlier Videos tab browse (enabling 1-RTT Popular/Oldest switches).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ChannelSortHint<'a> {
    pub sort_tokens: Option<&'a HashMap<ChannelVideoSort, String>>,
    pub header_avatar: Option<&'a str>,
}

/// Paginated Smart Up Next / Autoplay recommendations for Music Auto-Mix or Watch Next feeds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpNextPage {
    pub items: Vec<MediaItem>,
    pub continuation: Option<String>,
}

/// Paginated YouTube / YouTube Music playlist batch returned by fast InnerTube `VL<id>` browse
/// (with `continuation` for playlists exceeding `max_items` and `yt-dlp` fallback).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResolvedPlaylistPage {
    pub playlist_id: String,
    pub title: String,
    pub author: Option<String>,
    pub thumbnail_url: Option<String>,
    pub total_count_text: Option<String>,
    pub items: Vec<MediaItem>,
    pub continuation: Option<String>,
}

const WATCH_DISCOVERY_QUERIES: &[&str] = &[
    "4k documentary cinematography film",
    "live studio concert architecture design",
    "nature wildlife 4k documentary film",
    "industrial design photography short film",
    "acoustic studio live session performance",
    "space science documentary 4k",
];

const LISTEN_DISCOVERY_QUERIES: &[&str] = &[
    "ambient electronic instrumental",
    "indie acoustic studio session",
    "modern classical piano",
    "jazz trio live recording",
    "lofi chill beats instrumental",
];

const WATCH_MUSIC_FILTER_QUERIES: &[&str] = &[
    "official music video live session 4k",
    "acoustic live performance studio session music",
    "official mv new music release 4k",
    "tiny desk concert live music performance",
];

const WATCH_LIVE_FILTER_QUERIES: &[&str] = &[
    "live music radio lofi concert",
    "live stream news world space earth cam",
    "live acoustic jazz piano ambient",
    "live",
];

const WATCH_LONG_FILTER_QUERIES: &[&str] = &[
    "documentary 4k film full concert",
    "architecture design science documentary 4k",
    "live full set concert studio performance",
    "history nature documentary full episode",
];

/// Map `SearchSort` to YouTube InnerTube `/youtubei/v1/search` `params`:
/// - `Relevance` / `DurationDesc` / `DurationAsc` -> `"EgIQAQ%3D%3D"` (Videos; duration sorted client-side)
/// - `UploadDate` -> `"CAISAhAB"` (Videos sorted by Upload Date)
/// - `ViewCount` -> `"CAMSAhAB"` (Videos sorted by View Count)
pub fn search_sort_params(sort: SearchSort) -> &'static str {
    match sort {
        SearchSort::UploadDate => "CAISAhAB",
        SearchSort::ViewCount => "CAMSAhAB",
        SearchSort::Relevance | SearchSort::DurationDesc | SearchSort::DurationAsc => {
            "EgIQAQ%3D%3D"
        }
    }
}

fn reorder_media_items(items: &mut Vec<MediaItem>, indices: &[usize]) {
    if indices.len() != items.len() {
        return;
    }
    let mut slots: Vec<Option<MediaItem>> = items.drain(..).map(Some).collect();
    for &idx in indices {
        if let Some(slot) = slots.get_mut(idx) {
            if let Some(item) = slot.take() {
                items.push(item);
            }
        }
    }
}

/// Graceful client-side fallback when YouTube omits sort chips (`Popular` / `Oldest`)
/// on tiny channels or channel-name search fallback responses.
pub fn apply_channel_sort_fallback(items: &mut Vec<MediaItem>, sort: ChannelVideoSort) {
    match sort {
        ChannelVideoSort::Popular => {
            let order = sort_media_indices_by_feed(items, FeedSort::ViewsDesc);
            reorder_media_items(items, &order);
        }
        ChannelVideoSort::Oldest => {
            items.reverse();
        }
        ChannelVideoSort::Latest
        | ChannelVideoSort::DurationDesc
        | ChannelVideoSort::DurationAsc
        | ChannelVideoSort::TitleAsc => {}
    }
}

fn extract_chip_label(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(s) = v.get("content").and_then(Value::as_str) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    extract_text(v)
}

fn classify_channel_sort_chip_label(label: &str) -> Option<ChannelVideoSort> {
    match label.trim().to_lowercase().as_str() {
        "latest" | "recently uploaded" | "newest" | "mới nhất" => Some(ChannelVideoSort::Latest),
        "popular" | "most popular" | "phổ biến" => Some(ChannelVideoSort::Popular),
        "oldest" | "cũ nhất" => Some(ChannelVideoSort::Oldest),
        _ => None,
    }
}

fn is_non_sort_category_chip(label: &str) -> bool {
    matches!(
        label.trim().to_lowercase().as_str(),
        "all" | "tất cả" | "shorts" | "live" | "trực tiếp" | "playlists" | "danh sách phát"
    )
}

fn extract_chip_entries(bar: &Value, modern_view_model: bool) -> Vec<(Option<String>, Option<String>)> {
    let list = if modern_view_model {
        bar.get("chips").and_then(Value::as_array)
    } else {
        bar.get("contents").and_then(Value::as_array)
    };
    let Some(arr) = list else {
        return Vec::new();
    };

    let mut entries = Vec::with_capacity(arr.len());
    for entry in arr {
        if modern_view_model {
            let Some(cvm) = entry.get("chipViewModel") else {
                continue;
            };
            let label = cvm.get("text").and_then(extract_chip_label);
            let token = [
                "/tapCommand/innertubeCommand/continuationCommand/token",
                "/tapCommand/continuationCommand/token",
                "/onTap/innertubeCommand/continuationCommand/token",
                "/onTap/continuationCommand/token",
            ]
            .into_iter()
            .find_map(|ptr| {
                cvm.pointer(ptr)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
            entries.push((label, token));
        } else {
            let Some(ccr) = entry.get("chipCloudChipRenderer") else {
                continue;
            };
            let label = ccr.get("text").and_then(extract_chip_label);
            let token = [
                "/navigationEndpoint/continuationCommand/token",
                "/navigationEndpoint/innertubeCommand/continuationCommand/token",
            ]
            .into_iter()
            .find_map(|ptr| {
                ccr.pointer(ptr)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
            entries.push((label, token));
        }
    }
    entries
}

fn collect_channel_sort_tokens(
    val: &Value,
    in_rich_grid: bool,
    depth: usize,
    out: &mut HashMap<ChannelVideoSort, String>,
) {
    if depth > 64 {
        return;
    }
    match val {
        Value::Object(map) => {
            for (bar_key, is_modern) in [
                ("chipBarViewModel", true),
                ("feedFilterChipBarRenderer", false),
            ] {
                if let Some(bar) = map.get(bar_key) {
                    let entries = extract_chip_entries(bar, is_modern);
                    if !entries.is_empty() {
                        let mut matched_any_label = false;
                        for (label, token) in &entries {
                            if let (Some(lbl), Some(tok)) = (label, token) {
                                if let Some(sort) = classify_channel_sort_chip_label(lbl) {
                                    out.entry(sort).or_insert_with(|| tok.clone());
                                    matched_any_label = true;
                                }
                            }
                        }

                        // Positional fallback for non-EN/VI YouTube locales (fixed canonical order:
                        // [0] Latest, [1] Popular, [2] Oldest) when inside a Videos `richGridRenderer`
                        // or standalone 2–3 chip sort bar with no non-sort category labels.
                        let has_any_token = entries.iter().any(|(_, tok)| tok.is_some());
                        let looks_like_category_bar = entries
                            .iter()
                            .filter_map(|(lbl, _)| lbl.as_deref())
                            .any(is_non_sort_category_chip);
                        if !matched_any_label
                            && has_any_token
                            && !looks_like_category_bar
                            && (2..=3).contains(&entries.len())
                            && (in_rich_grid || out.is_empty())
                        {
                            let positional = [
                                ChannelVideoSort::Latest,
                                ChannelVideoSort::Popular,
                                ChannelVideoSort::Oldest,
                            ];
                            for (idx, (_, tok)) in entries.iter().enumerate() {
                                if let (Some(&sort), Some(t)) = (positional.get(idx), tok.as_ref()) {
                                    out.entry(sort).or_insert_with(|| t.clone());
                                }
                            }
                        }
                    }
                }
            }

            for (key, child) in map {
                let child_in_grid = in_rich_grid || key == "richGridRenderer";
                collect_channel_sort_tokens(child, child_in_grid, depth + 1, out);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_channel_sort_tokens(child, in_rich_grid, depth + 1, out);
            }
        }
        _ => {}
    }
}

/// Extract server-side Channel Videos sort chip continuation tokens (`Latest` / `Popular` /
/// `Oldest`) from a YouTube Channel Videos tab InnerTube JSON response.
///
/// Supports BOTH modern 2026 `chipBarViewModel.chips[].chipViewModel` AND legacy
/// `feedFilterChipBarRenderer.contents[].chipCloudChipRenderer` layouts, with EN/VI label
/// matching and positional fallback for localized accounts.
pub fn extract_channel_sort_tokens(root: &Value) -> HashMap<ChannelVideoSort, String> {
    let mut out = HashMap::new();
    collect_channel_sort_tokens(root, false, 0, &mut out);
    out
}

/// InnerTube WEB search `params` for Watch filter tabs:
/// - `1` (`Music` / `Âm nhạc`): Videos (`EgIQAQ%3D%3D`)
/// - `2` (`Live` / `Trực tiếp`): Live broadcasts (`EgJAAQ%3D%3D`)
/// - `3` (`Long` / `Video dài`): Duration > 20 minutes (`EgIYAg%3D%3D`)
pub fn watch_filter_search_spec(
    filter_idx: usize,
    page_idx: usize,
) -> Option<(&'static str, &'static str)> {
    match filter_idx {
        1 => WATCH_MUSIC_FILTER_QUERIES
            .get(page_idx)
            .map(|&q| (q, "EgIQAQ%3D%3D")),
        2 => WATCH_LIVE_FILTER_QUERIES
            .get(page_idx)
            .map(|&q| (q, "EgJAAQ%3D%3D")),
        3 => WATCH_LONG_FILTER_QUERIES
            .get(page_idx)
            .map(|&q| (q, "EgIYAg%3D%3D")),
        _ => None,
    }
}

/// Inspect YouTube's authoritative `responseContext` to determine whether the server treated
/// this request as authenticated (`Some(true)`), logged-out (`Some(false)`), or unknown (`None`).
pub fn is_response_logged_in(root: &Value) -> Option<bool> {
    if let Some(arr) = root
        .pointer("/responseContext/serviceTrackingParams")
        .and_then(Value::as_array)
    {
        for svc in arr {
            if let Some(params) = svc.get("params").and_then(Value::as_array) {
                for p in params {
                    if p.get("key").and_then(Value::as_str) == Some("logged_in") {
                        match p.get("value").and_then(Value::as_str) {
                            Some("1") | Some("true") => return Some(true),
                            Some("0") | Some("false") => return Some(false),
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    if let Some(logged_out) = root
        .pointer("/responseContext/mainAppWebResponseContext/loggedOut")
        .and_then(Value::as_bool)
    {
        return Some(!logged_out);
    }
    None
}

/// Extract personalized Watch Home filter chip continuation tokens (`1 = Music`, `2 = Live`)
/// from an authenticated `FEwhat_to_watch` response (`feedFilterChipBarRenderer` /
/// `chipCloudChipRenderer` and 2026 `chipBarViewModel` / `chipViewModel`).
pub fn extract_home_filter_chips(root: &Value) -> HashMap<usize, String> {
    let mut out = HashMap::new();
    collect_home_filter_chips(root, &mut out);
    out
}

fn classify_home_filter_chip(label: &str) -> Option<usize> {
    let norm = label.trim().to_lowercase();
    if norm == "music" || norm == "âm nhạc" {
        Some(1)
    } else if norm == "live" || norm == "trực tiếp" {
        Some(2)
    } else {
        None
    }
}

fn collect_home_filter_chips(val: &Value, out: &mut HashMap<usize, String>) {
    match val {
        Value::Object(map) => {
            if let Some(chip) = map.get("chipCloudChipRenderer") {
                if let Some(label) = chip.get("text").and_then(extract_text) {
                    if let Some(filter_idx) = classify_home_filter_chip(&label) {
                        if let Some(tok) = chip
                            .pointer("/navigationEndpoint/continuationCommand/token")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            out.entry(filter_idx).or_insert_with(|| tok.to_string());
                        }
                    }
                }
            }
            if let Some(chip_vm) = map.get("chipViewModel") {
                if let Some(label) = chip_vm.get("text").and_then(Value::as_str) {
                    if let Some(filter_idx) = classify_home_filter_chip(label) {
                        if let Some(tok) = chip_vm
                            .pointer("/tapCommand/innertubeCommand/continuationCommand/token")
                            .or_else(|| {
                                chip_vm.pointer(
                                    "/onTap/innertubeCommand/continuationCommand/token",
                                )
                            })
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            out.entry(filter_idx).or_insert_with(|| tok.to_string());
                        }
                    }
                }
            }
            for child in map.values() {
                collect_home_filter_chips(child, out);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_home_filter_chips(child, out);
            }
        }
        _ => {}
    }
}

/// Returns `Some(token)` when an InnerTube browse shell came back with `0` items yet carries
/// a lazy continuation token that should be followed for 1 hop before declaring empty.
pub fn should_follow_lazy_continuation(page: &PagedFeed) -> Option<&str> {
    if page.items.is_empty() {
        page.continuation
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    }
}

/// Recursively extract the next InnerTube pagination continuation token from a `WEB`
/// (`continuationItemRenderer`, 2026 `continuationItemViewModel`) or `WEB_REMIX`
/// (`nextContinuationData.continuation`) JSON response.
pub fn extract_continuation_token(root: &Value) -> Option<String> {
    match root {
        Value::Object(map) => {
            for ptr in [
                "/continuationItemRenderer/continuationEndpoint/continuationCommand/token",
                "/continuationItemViewModel/continuationCommand/innertubeCommand/continuationCommand/token",
                "/nextContinuationData/continuation",
            ] {
                if let Some(tok) = root
                    .pointer(ptr)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return Some(tok.to_string());
                }
            }
            for child in map.values() {
                if let Some(found) = extract_continuation_token(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(extract_continuation_token),
        _ => None,
    }
}

/// Parsed components of a YouTube or YouTube Music URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedYouTubeUrl {
    pub video_id: Option<String>,
    pub playlist_id: Option<String>,
    pub is_music: bool,
    pub start_sec: Option<u64>,
}

/// Validate a standard 11-character YouTube video ID.
pub fn is_valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_valid_playlist_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && (2..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Extract and validate a YouTube / YouTube Music playlist ID from:
/// - `youtube.com/playlist?list=...`, `music.youtube.com/playlist?list=...`
/// - `youtube.com/watch?v=...&list=...`, `youtu.be/...?list=...`
/// - Bare playlist IDs (`PL...`, `OLAK5uy_...`, `RDCLAK...`, `UU...`, `LL`, `WL`, `LM`, or `VL...`)
///
/// Strictly validates `[A-Za-z0-9_-]{2,128}` and rejects flags, whitespace, or control chars.
pub fn extract_playlist_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }

    if let Some(parsed) = parse_youtube_url(trimmed) {
        if let Some(pid) = parsed.playlist_id {
            let clean = pid.strip_prefix("VL").unwrap_or(&pid);
            if is_valid_playlist_id(clean) {
                return Some(clean.to_string());
            }
        }
        return None;
    }

    // Handle other valid YouTube URL shapes containing `?list=...`
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let url = Url::parse(trimmed).ok()?;
        let host = url.host_str()?.to_ascii_lowercase();
        let is_yt = host == "youtube.com" || host.ends_with(".youtube.com") || host == "youtu.be";
        if !is_yt {
            return None;
        }
        for (k, v) in url.query_pairs() {
            if k == "list" {
                let clean = v.trim().strip_prefix("VL").unwrap_or(v.trim());
                if is_valid_playlist_id(clean) {
                    return Some(clean.to_string());
                }
            }
        }
        return None;
    }

    // Bare playlist ID (`PL...`, `OLAK5uy_...`, `RDCLAK...`, `UU...`, `LL`, `WL`, `LM`, etc.)
    let has_vl = trimmed.starts_with("VL");
    let bare = trimmed.strip_prefix("VL").unwrap_or(trimmed);
    if !is_valid_playlist_id(bare) || bare.starts_with("UC") || bare.starts_with("FE") {
        return None;
    }
    let known_prefix = bare.starts_with("PL")
        || bare.starts_with("OLAK5uy_")
        || bare.starts_with("RDCLAK")
        || bare.starts_with("RD")
        || bare.starts_with("UU")
        || bare.starts_with("FL")
        || bare.starts_with("LP")
        || bare.starts_with("EL")
        || bare.starts_with("PU")
        || bare.starts_with("TL")
        || bare.starts_with("CL");
    let known_special = matches!(bare, "LL" | "WL" | "LM" | "SE");
    if has_vl || known_prefix || known_special {
        Some(bare.to_string())
    } else {
        None
    }
}

/// Parse YouTube URL time parameters such as `90`, `90s`, `1m30s`, `1h2m3s`.
fn parse_url_timestamp(raw: &str) -> Option<u64> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Ok(secs) = s.parse::<u64>() {
        return Some(secs);
    }
    let mut total = 0u64;
    let mut num = 0u64;
    let mut has_digit = false;
    for ch in s.chars() {
        if let Some(d) = ch.to_digit(10) {
            num = num.saturating_mul(10).saturating_add(d as u64);
            has_digit = true;
        } else {
            if !has_digit {
                return None;
            }
            match ch {
                'h' => total = total.saturating_add(num.saturating_mul(3600)),
                'm' => total = total.saturating_add(num.saturating_mul(60)),
                's' => total = total.saturating_add(num),
                _ => return None,
            }
            num = 0;
            has_digit = false;
        }
    }
    if has_digit {
        total = total.saturating_add(num);
    }
    Some(total)
}

/// Detect and parse direct YouTube / YouTube Music URLs (`youtube.com/watch?v=...`,
/// `youtu.be/...`, `music.youtube.com/...`, `/shorts/...`, `/embed/...`, `/live/...`,
/// `/playlist?list=...`). Returns `None` for non-YouTube URLs or plain search text.
pub fn parse_youtube_url(input: &str) -> Option<ParsedYouTubeUrl> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return None;
    }

    let candidate = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.starts_with("youtube.com/")
        || trimmed.starts_with("www.youtube.com/")
        || trimmed.starts_with("m.youtube.com/")
        || trimmed.starts_with("music.youtube.com/")
        || trimmed.starts_with("youtu.be/")
    {
        format!("https://{trimmed}")
    } else {
        return None;
    };

    let url = Url::parse(&candidate).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();

    let is_short_host = host == "youtu.be" || host == "www.youtu.be";
    let is_music = host == "music.youtube.com";
    let is_yt_host = is_short_host
        || is_music
        || host == "youtube.com"
        || host == "www.youtube.com"
        || host == "m.youtube.com"
        || host == "youtube-nocookie.com"
        || host == "www.youtube-nocookie.com";

    if !is_yt_host {
        return None;
    }

    let mut video_id: Option<String> = None;
    let mut playlist_id: Option<String> = None;
    let mut start_sec: Option<u64> = None;

    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "v" if is_valid_video_id(v.as_ref()) => video_id = Some(v.into_owned()),
            "list" if is_valid_playlist_id(v.as_ref()) => playlist_id = Some(v.into_owned()),
            "t" | "start" => {
                if let Some(secs) = parse_url_timestamp(v.as_ref()) {
                    start_sec = Some(secs);
                }
            }
            _ => {}
        }
    }

    let segments: Vec<&str> = url
        .path_segments()
        .map(|s| s.filter(|seg| !seg.is_empty()).collect())
        .unwrap_or_default();

    if video_id.is_none() {
        if is_short_host {
            if let Some(first) = segments.first() {
                if is_valid_video_id(first) {
                    video_id = Some((*first).to_string());
                }
            }
        } else if let Some(first) = segments.first() {
            if matches!(*first, "shorts" | "embed" | "live" | "v") {
                if let Some(second) = segments.get(1) {
                    if is_valid_video_id(second) {
                        video_id = Some((*second).to_string());
                    }
                }
            }
        }
    }

    if video_id.is_none() && playlist_id.is_none() {
        return None;
    }

    Some(ParsedYouTubeUrl {
        video_id,
        playlist_id,
        is_music,
        start_sec,
    })
}

struct PlayerClientSpec<'a> {
    label: &'a str,
    context: Value,
    user_agent: Option<&'a str>,
    client_name_id: Option<&'a str>,
    client_version: Option<&'a str>,
}

type HomeFilterChipCache = Arc<SyncRwLock<Option<(HashMap<usize, String>, Instant)>>>;

/// Direct YouTube & YouTube Music InnerTube HTTP client (`VISIONOS`, `ANDROID_VR`, `WEB`,
/// `WEB_REMIX`, `IOS`) with cached `visitorData`, GVS past-64KB reachability verification, and
/// optional `yt-dlp` fallback.
#[derive(Clone, Debug)]
pub struct InnerTubeClient {
    http: Client,
    ytdlp: YtDlpResolver,
    visitor_data_cache: Arc<SyncRwLock<Option<(String, Instant)>>>,
    locale_hl: Arc<SyncRwLock<String>>,
    home_filter_chips: HomeFilterChipCache,
}

impl Default for InnerTubeClient {
    fn default() -> Self {
        Self::new()
    }
}

impl InnerTubeClient {
    pub fn new() -> Self {
        Self {
            http: shared_http_client(),
            ytdlp: YtDlpResolver::new(),
            visitor_data_cache: Arc::new(SyncRwLock::new(None)),
            locale_hl: Arc::new(SyncRwLock::new("en".to_string())),
            home_filter_chips: Arc::new(SyncRwLock::new(None)),
        }
    }

    pub fn with_components(http: Client, ytdlp: YtDlpResolver) -> Self {
        Self {
            http,
            ytdlp,
            visitor_data_cache: Arc::new(SyncRwLock::new(None)),
            locale_hl: Arc::new(SyncRwLock::new("en".to_string())),
            home_filter_chips: Arc::new(SyncRwLock::new(None)),
        }
    }

    /// Update the InnerTube `hl` language hint (e.g. `"vi"` or `"en"`).
    /// Region (`gl`) is intentionally omitted so YouTube honors the signed-in account's real
    /// country & preferences (or the user's real IP country when logged out).
    pub fn set_locale_hl(&self, hl: &str) {
        let clean = hl.trim();
        if !clean.is_empty() {
            *self.locale_hl.write() = clean.to_string();
        }
    }

    /// Clear cached personalized Watch Home filter chip tokens (e.g. on account switch / sign-out).
    pub fn invalidate_home_filter_chips(&self) {
        *self.home_filter_chips.write() = None;
    }

    /// Evict any cached `visitorData` token so the next stream resolve fetches a fresh token
    /// (prevents sticking on a YouTube GVS 403 experiment bucket for 30 minutes).
    pub fn invalidate_visitor_data(&self) {
        *self.visitor_data_cache.write() = None;
    }

    fn current_hl(&self) -> String {
        self.locale_hl.read().clone()
    }

    fn cache_home_filter_chips(&self, chips: HashMap<usize, String>) {
        if !chips.is_empty() {
            *self.home_filter_chips.write() = Some((chips, Instant::now()));
        }
    }

    fn cached_home_filter_chip(&self, filter_idx: usize) -> Option<String> {
        let guard = self.home_filter_chips.read();
        let (map, ts) = guard.as_ref()?;
        if ts.elapsed() >= HOME_CHIPS_TTL {
            return None;
        }
        map.get(&filter_idx).cloned()
    }

    /// Fetch (and cache for 30 minutes) a fresh YouTube `visitorData` token from
    /// `/youtubei/v1/visitor_id`. Passing `force_refresh = true` clears and bypasses the cache.
    pub async fn ensure_visitor_data(&self, force_refresh: bool) -> Option<String> {
        if force_refresh {
            self.invalidate_visitor_data();
        } else {
            let guard = self.visitor_data_cache.read();
            if let Some((tok, fetched_at)) = guard.as_ref() {
                if fetched_at.elapsed() < VISITOR_DATA_TTL {
                    return Some(tok.clone());
                }
            }
        }

        let body = json!({ "context": self.web_context() });
        let fetched = match self
            .http
            .post(YT_VISITOR_ID_URL)
            .timeout(Duration::from_secs(6))
            .header("Origin", "https://www.youtube.com")
            .header("Referer", "https://www.youtube.com/")
            .json(&body)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                read_bounded_json::<Value>(resp, MAX_RESPONSE_BYTES)
                    .await
                    .ok()
                    .and_then(|v| parse_visitor_data_json(&v))
            }
            Ok(resp) => {
                debug!("InnerTube /visitor_id returned HTTP {}", resp.status());
                None
            }
            Err(err) => {
                debug!("InnerTube /visitor_id request failed: {err}");
                None
            }
        };

        if let Some(tok) = fetched {
            *self.visitor_data_cache.write() = Some((tok.clone(), Instant::now()));
            return Some(tok);
        }

        // Fall back to any previously cached token only when not force-refreshing a poisoned token.
        self.visitor_data_cache
            .read()
            .as_ref()
            .map(|(tok, _)| tok.clone())
    }

    fn inject_visitor_data(mut ctx: Value, visitor_data: Option<&str>) -> Value {
        if let Some(vd) = visitor_data.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(client) = ctx.get_mut("client").and_then(Value::as_object_mut) {
                client.insert("visitorData".to_string(), json!(vd));
            }
        }
        ctx
    }

    fn visionos_context(visitor_data: Option<&str>) -> Value {
        Self::inject_visitor_data(
            json!({
                "client": {
                    "clientName": "VISIONOS",
                    "clientVersion": VISIONOS_CLIENT_VERSION,
                    "deviceMake": "Apple",
                    "deviceModel": "RealityDevice17,1",
                    "osName": "visionOS",
                    "osVersion": "26.5.23O471",
                    "userAgent": VISIONOS_USER_AGENT,
                    "hl": "en",
                    "gl": "US"
                }
            }),
            visitor_data,
        )
    }

    fn android_vr_context_with_version(
        version: &str,
        user_agent: &str,
        visitor_data: Option<&str>,
    ) -> Value {
        Self::inject_visitor_data(
            json!({
                "client": {
                    "clientName": "ANDROID_VR",
                    "clientVersion": version,
                    "deviceMake": "Oculus",
                    "deviceModel": "Quest 3",
                    "androidSdkVersion": 32,
                    "osName": "Android",
                    "osVersion": "12L",
                    "userAgent": user_agent,
                    "hl": "en",
                    "gl": "US"
                }
            }),
            visitor_data,
        )
    }

    fn android_vr_context(visitor_data: Option<&str>) -> Value {
        Self::android_vr_context_with_version(
            ANDROID_VR_CLIENT_VERSION,
            ANDROID_VR_USER_AGENT,
            visitor_data,
        )
    }

    fn ios_context(visitor_data: Option<&str>) -> Value {
        Self::inject_visitor_data(
            json!({
                "client": {
                    "clientName": "IOS",
                    "clientVersion": IOS_CLIENT_VERSION,
                    "deviceMake": "Apple",
                    "deviceModel": "iPhone17,1",
                    "osName": "iPhone",
                    "osVersion": "18.3.0.22D63",
                    "hl": "en",
                    "gl": "US"
                }
            }),
            visitor_data,
        )
    }

    async fn probe_stream_url_range(
        &self,
        url: &str,
        range: &str,
        user_agent: Option<&str>,
    ) -> Option<u16> {
        let mut req = self
            .http
            .get(url)
            .timeout(GVS_REACHABILITY_PROBE_TIMEOUT)
            .header(reqwest::header::RANGE, range);
        if let Some(ua) = user_agent {
            req = req.header(reqwest::header::USER_AGENT, ua);
        }
        let mut resp = req.send().await.ok()?;
        let status = resp.status().as_u16();
        if status != 200 && status != 206 {
            debug!("GVS reachability probe rejected HTTP {status} for range {range}");
            return Some(status);
        }
        if matches!(resp.chunk().await, Ok(Some(chunk)) if !chunk.is_empty()) {
            Some(status)
        } else {
            None
        }
    }

    /// Probe a YouTube GVS stream URL using an **open-ended** HTTP `Range` request
    /// (`bytes=131072-` strictly past the 64 KiB init segment, or `bytes=0-` for tiny files
    /// `< 132 KB`) matching how `ffmpeg` opens remote streams.
    ///
    /// Catches BOTH classic post-64KB PO-token 403s AND YouTube's open-ended range 403 checks
    /// (which tiny bounded probes like `bytes=131072-131583` fail to detect), while dropping the
    /// response stream immediately after the first chunk so virtually zero data is transferred.
    pub async fn probe_stream_url_playable(&self, url: &str, user_agent: Option<&str>) -> bool {
        let range = build_gvs_reachability_range(url);
        match self.probe_stream_url_range(url, range, user_agent).await {
            Some(200 | 206) => true,
            // Tiny stream without `clen=` in query params: retry open-ended from byte 0 on 416.
            Some(416) if range != "bytes=0-" => {
                matches!(
                    self.probe_stream_url_range(url, "bytes=0-", user_agent)
                        .await,
                    Some(200 | 206)
                )
            }
            _ => false,
        }
    }

    async fn verify_resolved_media_playable(
        &self,
        resolved: &ResolvedMedia,
        is_tier1_visionos: bool,
        user_agent: Option<&str>,
    ) -> bool {
        let audio_url = resolved
            .audio_stream
            .as_ref()
            .filter(|s| s.container != "m3u8" && stream_url_needs_reachability_probe(&s.url, is_tier1_visionos))
            .map(|s| s.url.as_str());
        let video_url = resolved
            .video_stream
            .as_ref()
            .filter(|s| {
                s.container != "m3u8"
                    && stream_url_needs_reachability_probe(&s.url, is_tier1_visionos)
                    && audio_url != Some(s.url.as_str())
            })
            .map(|s| s.url.as_str());

        match (audio_url, video_url) {
            (Some(a), Some(v)) => {
                let (a_ok, v_ok) = tokio::join!(
                    self.probe_stream_url_playable(a, user_agent),
                    self.probe_stream_url_playable(v, user_agent),
                );
                a_ok && v_ok
            }
            (Some(a), None) => self.probe_stream_url_playable(a, user_agent).await,
            (None, Some(v)) => self.probe_stream_url_playable(v, user_agent).await,
            (None, None) => true,
        }
    }

    async fn fetch_player_with_client(
        &self,
        video_id: &str,
        max_video_height: Option<u32>,
        spec: PlayerClientSpec<'_>,
        visitor_data: Option<&str>,
        auth_headers: Option<&HeaderMap>,
    ) -> Result<ResolvedMedia> {
        let body = json!({
            "context": spec.context,
            "videoId": video_id,
            "contentCheckOk": true,
            "racyCheckOk": true
        });

        let mut req = self
            .http
            .post(YT_PLAYER_URL)
            .timeout(INNERTUBE_PLAYER_TIMEOUT);
        if let Some(ua) = spec.user_agent {
            req = req.header(reqwest::header::USER_AGENT, ua);
        }
        if let Some(cid) = spec.client_name_id {
            req = req.header("X-YouTube-Client-Name", cid);
        }
        if let Some(cver) = spec.client_version {
            req = req.header("X-YouTube-Client-Version", cver);
        }
        if let Some(vd) = visitor_data.map(str::trim).filter(|s| !s.is_empty()) {
            req = req.header("X-Goog-Visitor-Id", vd);
        }
        if let Some(headers) = auth_headers {
            if !headers.is_empty() {
                req = req
                    .header("Origin", "https://www.youtube.com")
                    .header("Referer", format!("https://www.youtube.com/watch?v={video_id}"))
                    .headers(headers.clone());
            }
        }

        let resp = req
            .json(&body)
            .send()
            .await
            .with_context(|| format!("InnerTube {} /player request failed", spec.label))?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube {} /player returned HTTP {}",
                spec.label,
                resp.status()
            ));
        }

        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .with_context(|| format!("InnerTube {} /player JSON decode failed", spec.label))?;
        parse_innertube_player_json(&val, video_id, max_video_height)
    }

    /// Native Rust fast-path stream resolver using the pure-Rust multi-client InnerTube cascade
    /// (`VISIONOS` + `visitorData` -> `ANDROID_VR` -> `IOS`, unauthenticated).
    pub async fn resolve_stream_innertube_fast(
        &self,
        video_id_or_url: &str,
        max_video_height: Option<u32>,
    ) -> Result<ResolvedMedia> {
        self.resolve_stream_innertube_cascade(video_id_or_url, max_video_height, &HeaderMap::new())
            .await
    }

    /// Resilient pure-Rust multi-client InnerTube `/youtubei/v1/player` cascade with GVS
    /// past-64KB reachability verification:
    /// 1. **`VISIONOS` (`1.02`, client `101`) + `visitorData`** — 0 PO-Token, 0 JS, handles VOD audio/4K
    ///    video and live HLS (retries once with force-refreshed `visitorData` on `LOGIN_REQUIRED`).
    /// 2. **`ANDROID_VR` (`1.65.10`, `osVersion: "12L"`, `eureka-user`) + `visitorData`** (probed past 64 KB).
    /// 3. **Authenticated clients** when `!auth_headers.is_empty()`: `ANDROID_VR(auth)` -> `WEB_REMIX(auth)` ->
    ///    `WEB(auth)` (probed past 64 KB).
    /// 4. **`IOS` (`20.10.4`) + `visitorData`** — accepted ONLY if live HLS OR after passing past-64KB probe!
    pub async fn resolve_stream_innertube_cascade(
        &self,
        video_id_or_url: &str,
        max_video_height: Option<u32>,
        auth_headers: &HeaderMap,
    ) -> Result<ResolvedMedia> {
        let trimmed = video_id_or_url.trim();
        let video_id = parse_youtube_url(trimmed)
            .and_then(|p| p.video_id)
            .unwrap_or_else(|| trimmed.to_string());
        if !is_valid_video_id(&video_id) {
            return Err(anyhow!(
                "Invalid YouTube video ID for InnerTube fast-path: '{trimmed}'"
            ));
        }

        let mut visitor_data = self.ensure_visitor_data(false).await;
        let mut primary_err: Option<String> = None;

        // Tier 1: VISIONOS + visitorData (0 PO-Token, handles VOD & live HLS cleanly).
        // Always verify direct streams with open-ended GVS probe using the exact same browser UA
        // that `ffmpeg` uses (`user_agent = None` -> `DEFAULT_USER_AGENT`), and automatically
        // rotate `visitorData` (up to 3 attempts) if YouTube bucketed this token into a 403
        // experiment!
        for attempt in 0..3 {
            let vd_ref = visitor_data.as_deref();
            match self
                .fetch_player_with_client(
                    &video_id,
                    max_video_height,
                    PlayerClientSpec {
                        label: "VISIONOS",
                        context: Self::visionos_context(vd_ref),
                        user_agent: Some(VISIONOS_USER_AGENT),
                        client_name_id: Some(VISIONOS_CLIENT_NAME_ID),
                        client_version: Some(VISIONOS_CLIENT_VERSION),
                    },
                    vd_ref,
                    None,
                )
                .await
            {
                Ok(resolved) => {
                    if self
                        .verify_resolved_media_playable(&resolved, true, None)
                        .await
                    {
                        return Ok(resolved);
                    }
                    debug!(
                        "InnerTube VISIONOS stream failed open-range GVS probe for '{video_id}' (attempt {}); rotating visitorData",
                        attempt + 1
                    );
                    primary_err = Some("VISIONOS stream URL returned HTTP 403".to_string());
                    if attempt < 2 {
                        visitor_data = self.ensure_visitor_data(true).await;
                        continue;
                    }
                    break;
                }
                Err(err) => {
                    let err_str = err.to_string();
                    let should_rotate = err_str.contains("LOGIN_REQUIRED")
                        || err_str.contains("status 5")
                        || err_str.contains("timed out");
                    debug!(
                        "InnerTube VISIONOS /player attempt {} failed for '{video_id}': {err}",
                        attempt + 1
                    );
                    primary_err = Some(err_str);
                    if attempt == 0 && should_rotate {
                        visitor_data = self.ensure_visitor_data(true).await;
                        continue;
                    }
                    break;
                }
            }
        }

        let vd_ref = visitor_data.as_deref();

        // Tier 2: ANDROID_VR (1.61.48 then 1.65.10) + visitorData (MUST pass open-range GVS probe!)
        let avr_attempts = [
            PlayerClientSpec {
                label: "ANDROID_VR(1.61)",
                context: Self::android_vr_context_with_version(
                    ANDROID_VR_LEGACY_CLIENT_VERSION,
                    ANDROID_VR_LEGACY_USER_AGENT,
                    vd_ref,
                ),
                user_agent: Some(ANDROID_VR_LEGACY_USER_AGENT),
                client_name_id: Some(ANDROID_VR_CLIENT_NAME_ID),
                client_version: Some(ANDROID_VR_LEGACY_CLIENT_VERSION),
            },
            PlayerClientSpec {
                label: "ANDROID_VR",
                context: Self::android_vr_context(vd_ref),
                user_agent: Some(ANDROID_VR_USER_AGENT),
                client_name_id: Some(ANDROID_VR_CLIENT_NAME_ID),
                client_version: Some(ANDROID_VR_CLIENT_VERSION),
            },
        ];
        for spec in avr_attempts {
            let label = spec.label;
            match self
                .fetch_player_with_client(&video_id, max_video_height, spec, vd_ref, None)
                .await
            {
                Ok(resolved) => {
                    if self
                        .verify_resolved_media_playable(&resolved, false, None)
                        .await
                    {
                        return Ok(resolved);
                    }
                    debug!("InnerTube {label} stream failed open-range GVS probe for '{video_id}'");
                }
                Err(err) => {
                    debug!("InnerTube {label} /player failed for '{video_id}': {err}");
                }
            }
        }

        // Tier 3: Authenticated pure-Rust clients (VISIONOS -> ANDROID_VR -> WEB_REMIX -> WEB;
        // MUST pass open-range GVS probe!)
        if !auth_headers.is_empty() {
            let auth_attempts = [
                PlayerClientSpec {
                    label: "VISIONOS(auth)",
                    context: Self::visionos_context(vd_ref),
                    user_agent: Some(VISIONOS_USER_AGENT),
                    client_name_id: Some(VISIONOS_CLIENT_NAME_ID),
                    client_version: Some(VISIONOS_CLIENT_VERSION),
                },
                PlayerClientSpec {
                    label: "ANDROID_VR(auth)",
                    context: Self::android_vr_context(vd_ref),
                    user_agent: Some(ANDROID_VR_USER_AGENT),
                    client_name_id: Some(ANDROID_VR_CLIENT_NAME_ID),
                    client_version: Some(ANDROID_VR_CLIENT_VERSION),
                },
                PlayerClientSpec {
                    label: "WEB_REMIX(auth)",
                    context: Self::inject_visitor_data(self.web_remix_context(), vd_ref),
                    user_agent: None,
                    client_name_id: Some(WEB_REMIX_CLIENT_NAME_ID),
                    client_version: Some(WEB_REMIX_CLIENT_VERSION),
                },
                PlayerClientSpec {
                    label: "WEB(auth)",
                    context: Self::inject_visitor_data(self.web_context(), vd_ref),
                    user_agent: None,
                    client_name_id: Some(WEB_CLIENT_NAME_ID),
                    client_version: Some(WEB_CLIENT_VERSION),
                },
            ];
            for spec in auth_attempts {
                let label = spec.label;
                match self
                    .fetch_player_with_client(
                        &video_id,
                        max_video_height,
                        spec,
                        vd_ref,
                        Some(auth_headers),
                    )
                    .await
                {
                    Ok(resolved) => {
                        if self
                            .verify_resolved_media_playable(&resolved, false, None)
                            .await
                        {
                            return Ok(resolved);
                        }
                        debug!("InnerTube {label} stream failed open-range GVS probe for '{video_id}'");
                    }
                    Err(err) => {
                        debug!("InnerTube {label} /player failed for '{video_id}': {err}");
                    }
                }
            }
        }

        // Tier 4: IOS (20.10.4) + visitorData — accepted ONLY if live HLS OR passing open-range probe!
        let final_err = match self
            .fetch_player_with_client(
                &video_id,
                max_video_height,
                PlayerClientSpec {
                    label: "IOS",
                    context: Self::ios_context(vd_ref),
                    user_agent: Some(IOS_USER_AGENT),
                    client_name_id: Some(IOS_CLIENT_NAME_ID),
                    client_version: Some(IOS_CLIENT_VERSION),
                },
                vd_ref,
                None,
            )
            .await
        {
            Ok(resolved) => {
                if self
                    .verify_resolved_media_playable(&resolved, false, None)
                    .await
                {
                    return Ok(resolved);
                }
                debug!("InnerTube IOS stream failed open-range PO-token probe for '{video_id}'");
                "IOS stream URL returned HTTP 403".to_string()
            }
            Err(err) => {
                debug!("InnerTube IOS /player failed for '{video_id}': {err}");
                err.to_string()
            }
        };

        if let Some(p_err) = primary_err {
            Err(anyhow!("{p_err} ({final_err})"))
        } else {
            Err(anyhow!("{final_err}"))
        }
    }

    fn web_context(&self) -> Value {
        json!({
            "client": {
                "clientName": "WEB",
                "clientVersion": WEB_CLIENT_VERSION,
                "hl": self.current_hl()
            }
        })
    }

    fn web_remix_context(&self) -> Value {
        json!({
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": WEB_REMIX_CLIENT_VERSION,
                "hl": self.current_hl()
            }
        })
    }

    /// Execute a `WEB` InnerTube POST with `AuthManager` session-health monitoring:
    /// applies rotated `Set-Cookie` headers, checks YouTube's `logged_in` signal, and if the
    /// active browser session rotated/expired (`logged_in == false`), automatically refreshes
    /// cookies once via `try_refresh_active_browser_session()` and retries the request!
    async fn post_web_json_with_auth(
        &self,
        url: &str,
        referer: &str,
        body: &Value,
        auth: Option<&AuthManager>,
    ) -> Result<(Value, Option<bool>)> {
        let mut headers = auth
            .map(|a| a.auth_headers_for_origin(YOUTUBE_ORIGIN))
            .unwrap_or_default();
        let had_auth = !headers.is_empty();

        for attempt in 0..2 {
            let resp = self
                .http
                .post(url)
                .header("Origin", YOUTUBE_ORIGIN)
                .header("Referer", referer)
                .header("X-YouTube-Client-Name", WEB_CLIENT_NAME_ID)
                .header("X-YouTube-Client-Version", WEB_CLIENT_VERSION)
                .headers(headers.clone())
                .json(body)
                .send()
                .await
                .with_context(|| format!("InnerTube WEB POST {url} failed"))?;

            if !resp.status().is_success() {
                return Err(anyhow!(
                    "InnerTube WEB POST returned status {}",
                    resp.status()
                ));
            }

            if let Some(a) = auth {
                if had_auth {
                    a.apply_response_set_cookies(YOUTUBE_ORIGIN, resp.headers());
                }
            }

            let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
                .await
                .context("InnerTube WEB JSON decode failed")?;
            let logged_in = is_response_logged_in(&val);

            if let Some(a) = auth {
                if had_auth {
                    match logged_in {
                        Some(true) => {
                            a.set_session_expired(false);
                            return Ok((val, logged_in));
                        }
                        Some(false) if attempt == 0 => {
                            debug!("InnerTube WEB reported logged_in=0; attempting automatic browser cookie refresh");
                            if matches!(a.try_refresh_active_browser_session().await, Ok(true)) {
                                self.invalidate_home_filter_chips();
                                headers = a.auth_headers_for_origin(YOUTUBE_ORIGIN);
                                if !headers.is_empty() {
                                    continue;
                                }
                            } else {
                                a.set_session_expired(true);
                            }
                        }
                        Some(false) => {
                            a.set_session_expired(true);
                        }
                        None => {}
                    }
                }
            }

            return Ok((val, logged_in));
        }

        unreachable!("post_web_json_with_auth loop always returns")
    }

    /// Execute a `WEB_REMIX` (`music.youtube.com`) InnerTube POST with `AuthManager`
    /// session-health monitoring, `Set-Cookie` rotation persistence, and 1 automatic retry
    /// after browser cookie refresh if YouTube Music reports `logged_in == false`.
    async fn post_music_json_with_auth(
        &self,
        url: &str,
        body: &Value,
        auth: Option<&AuthManager>,
    ) -> Result<(Value, Option<bool>)> {
        let mut headers = auth
            .map(|a| a.auth_headers_for_origin(YOUTUBE_MUSIC_ORIGIN))
            .unwrap_or_default();
        let had_auth = !headers.is_empty();

        for attempt in 0..2 {
            let resp = self
                .http
                .post(url)
                .header("Origin", YOUTUBE_MUSIC_ORIGIN)
                .header("Referer", "https://music.youtube.com/")
                .header("X-YouTube-Client-Name", WEB_REMIX_CLIENT_NAME_ID)
                .header("X-YouTube-Client-Version", WEB_REMIX_CLIENT_VERSION)
                .headers(headers.clone())
                .json(body)
                .send()
                .await
                .with_context(|| format!("InnerTube WEB_REMIX POST {url} failed"))?;

            if !resp.status().is_success() {
                return Err(anyhow!(
                    "InnerTube WEB_REMIX POST returned status {}",
                    resp.status()
                ));
            }

            if let Some(a) = auth {
                if had_auth {
                    a.apply_response_set_cookies(YOUTUBE_MUSIC_ORIGIN, resp.headers());
                }
            }

            let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
                .await
                .context("InnerTube WEB_REMIX JSON decode failed")?;
            let logged_in = is_response_logged_in(&val);

            if let Some(a) = auth {
                if had_auth {
                    match logged_in {
                        Some(true) => {
                            a.set_session_expired(false);
                            return Ok((val, logged_in));
                        }
                        Some(false) if attempt == 0 => {
                            debug!("InnerTube WEB_REMIX reported logged_in=0; attempting automatic browser cookie refresh");
                            if matches!(a.try_refresh_active_browser_session().await, Ok(true)) {
                                self.invalidate_home_filter_chips();
                                headers = a.auth_headers_for_origin(YOUTUBE_MUSIC_ORIGIN);
                                if !headers.is_empty() {
                                    continue;
                                }
                            } else {
                                a.set_session_expired(true);
                            }
                        }
                        Some(false) => {
                            a.set_session_expired(true);
                        }
                        None => {}
                    }
                }
            }

            return Ok((val, logged_in));
        }

        unreachable!("post_music_json_with_auth loop always returns")
    }

    /// Real-time YouTube or YouTube Music search.
    pub async fn search(&self, query: &str, music_only: bool) -> Result<Vec<MediaItem>> {
        self.search_with_headers(query, music_only, &HeaderMap::new())
            .await
    }

    /// Real-time YouTube or YouTube Music search with optional authentication headers.
    pub async fn search_with_headers(
        &self,
        query: &str,
        music_only: bool,
        auth_headers: &HeaderMap,
    ) -> Result<Vec<MediaItem>> {
        Ok(self
            .search_paged_with_sort_and_headers(
                query,
                music_only,
                SearchSort::Relevance,
                None,
                auth_headers,
            )
            .await?
            .items)
    }

    /// Real-time YouTube search with server-side `SearchSort` (`UploadDate`, `ViewCount`,
    /// `Relevance`) and immediate client-side duration ordering for `DurationDesc`/`DurationAsc`.
    pub async fn search_with_sort_and_headers(
        &self,
        query: &str,
        sort: SearchSort,
        auth_headers: &HeaderMap,
    ) -> Result<Vec<MediaItem>> {
        let mut items = self
            .search_paged_with_sort_and_headers(query, false, sort, None, auth_headers)
            .await?
            .items;
        if !sort.is_server_sort() {
            let order = sort_media_indices_by_search(&items, sort);
            reorder_media_items(&mut items, &order);
        }
        Ok(items)
    }

    /// Real-time YouTube or YouTube Music search with pagination (`PagedFeed`).
    pub async fn search_paged_with_headers(
        &self,
        query: &str,
        music_only: bool,
        continuation: Option<&str>,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        self.search_paged_with_sort_and_headers(
            query,
            music_only,
            SearchSort::Relevance,
            continuation,
            auth_headers,
        )
        .await
    }

    /// Real-time YouTube or YouTube Music search with pagination (`PagedFeed`) and server-side
    /// `SearchSort` (`UploadDate` -> `CAISAhAB`, `ViewCount` -> `CAMSAhAB`, others -> `EgIQAQ%3D%3D`).
    ///
    /// For client-only sorts (`DurationDesc`/`DurationAsc`), preserves canonical server item order
    /// so UI callers can non-destructively apply `sort_media_indices_by_search` across pages.
    pub async fn search_paged_with_sort_and_headers(
        &self,
        query: &str,
        music_only: bool,
        sort: SearchSort,
        continuation: Option<&str>,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            return if music_only {
                self.search_music_continuation(tok, auth_headers).await
            } else {
                self.search_web_continuation(tok, auth_headers).await
            };
        }

        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(PagedFeed::default());
        }

        let primary = if music_only {
            let mut feed = self
                .search_music_innertube_paged(trimmed, auth_headers)
                .await;
            if let Ok(ref mut ok_feed) = feed {
                if sort == SearchSort::ViewCount {
                    let order = sort_media_indices_by_feed(&ok_feed.items, FeedSort::ViewsDesc);
                    reorder_media_items(&mut ok_feed.items, &order);
                }
            }
            feed
        } else {
            self.search_web_innertube_with_params(trimmed, search_sort_params(sort), auth_headers)
                .await
        };

        match primary {
            Ok(feed) if !feed.items.is_empty() => Ok(feed),
            Ok(_) => {
                if zeflux_core::is_managed_tool_available("yt-dlp") {
                    debug!("InnerTube search returned empty for '{trimmed}', falling back to yt-dlp");
                    let items = self.ytdlp.search(trimmed, 12, music_only).await?;
                    Ok(PagedFeed {
                        items,
                        continuation: None,
                    })
                } else {
                    Ok(PagedFeed::default())
                }
            }
            Err(err) => {
                if zeflux_core::is_managed_tool_available("yt-dlp") {
                    debug!("InnerTube search failed ({err}), falling back to yt-dlp");
                    let items = self.ytdlp.search(trimmed, 12, music_only).await?;
                    Ok(PagedFeed {
                        items,
                        continuation: None,
                    })
                } else {
                    Err(err)
                }
            }
        }
    }

    async fn search_web_innertube_paged(
        &self,
        query: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        self.search_web_innertube_with_params(query, "EgIQAQ%3D%3D", auth_headers)
            .await
    }

    async fn search_web_innertube_with_params(
        &self,
        query: &str,
        params: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let body = json!({
            "context": self.web_context(),
            "query": query,
            "params": params
        });

        let resp = self
            .http
            .post(YT_WEB_SEARCH_URL)
            .header("Origin", "https://www.youtube.com")
            .header("Referer", "https://www.youtube.com/")
            .headers(auth_headers.clone())
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB search request failed")?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB search returned status {}",
                resp.status()
            ));
        }

        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB search JSON decode failed")?;
        Ok(PagedFeed {
            items: parse_web_response_json(&val),
            continuation: extract_continuation_token(&val),
        })
    }

    async fn search_web_continuation(
        &self,
        token: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let body = json!({
            "context": self.web_context(),
            "continuation": token
        });
        let resp = self
            .http
            .post(YT_WEB_SEARCH_URL)
            .header("Origin", "https://www.youtube.com")
            .header("Referer", "https://www.youtube.com/")
            .headers(auth_headers.clone())
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB search continuation request failed")?;
        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB search continuation returned status {}",
                resp.status()
            ));
        }
        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB search continuation JSON decode failed")?;
        Ok(PagedFeed {
            items: parse_web_response_json(&val),
            continuation: extract_continuation_token(&val),
        })
    }

    async fn browse_web_innertube_raw_with_params(
        &self,
        browse_id: &str,
        params: Option<&str>,
        auth_headers: &HeaderMap,
    ) -> Result<Value> {
        let mut body = json!({
            "context": self.web_context(),
            "browseId": browse_id
        });
        if let Some(p) = params {
            body["params"] = json!(p);
        }

        let resp = self
            .http
            .post(YT_WEB_BROWSE_URL)
            .header("Origin", "https://www.youtube.com")
            .header("Referer", "https://www.youtube.com/")
            .header("X-YouTube-Client-Name", WEB_CLIENT_NAME_ID)
            .header("X-YouTube-Client-Version", WEB_CLIENT_VERSION)
            .headers(auth_headers.clone())
            .json(&body)
            .send()
            .await
            .with_context(|| format!("InnerTube WEB browse {browse_id} failed"))?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB browse {browse_id} returned status {}",
                resp.status()
            ));
        }

        read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB browse JSON decode failed")
    }

    async fn browse_web_innertube_paged(
        &self,
        browse_id: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let val = self
            .browse_web_innertube_raw_with_params(browse_id, None, auth_headers)
            .await?;
        Ok(PagedFeed {
            items: parse_web_response_json(&val),
            continuation: extract_continuation_token(&val),
        })
    }

    /// Browse a WEB feed and automatically follow 1 lazy continuation hop if YouTube returned
    /// an empty shell carrying a `continuationItemRenderer`.
    async fn browse_web_innertube_paged_with_hop(
        &self,
        browse_id: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let page = self
            .browse_web_innertube_paged(browse_id, auth_headers)
            .await?;
        if let Some(tok) = should_follow_lazy_continuation(&page) {
            debug!(
                "InnerTube WEB browse {browse_id} returned empty shell with continuation; following 1 lazy hop"
            );
            if let Ok(hopped) = self.browse_web_continuation(tok, auth_headers).await {
                if !hopped.items.is_empty() {
                    return Ok(hopped);
                }
            }
        }
        Ok(page)
    }

    /// Fetch paginated videos uploaded by a YouTube channel (`browseId: UC...`, Videos tab
    /// `params: "EgZ2aWRlb3PyBgQKAjoA"`), falling back cleanly to channel-name search if needed.
    /// Automatically extracts and backfills `channel_avatar_url` from the channel header.
    pub async fn fetch_channel_videos_paged_with_headers(
        &self,
        channel_id: &str,
        channel_name: &str,
        continuation: Option<&str>,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        Ok(self
            .fetch_channel_videos_paged_with_sort_and_headers(
                channel_id,
                channel_name,
                ChannelVideoSort::Latest,
                continuation,
                auth_headers,
            )
            .await?
            .into_paged_feed())
    }

    /// Fetch paginated videos uploaded by a YouTube channel with server-side sort chips
    /// (`Latest`, `Popular`, `Oldest`), parsing both 2026 `chipBarViewModel` and legacy
    /// `feedFilterChipBarRenderer` tokens and falling back cleanly when chips are omitted.
    pub async fn fetch_channel_videos_paged_with_sort_and_headers(
        &self,
        channel_id: &str,
        channel_name: &str,
        sort: ChannelVideoSort,
        continuation: Option<&str>,
        auth_headers: &HeaderMap,
    ) -> Result<ChannelPageData> {
        self.fetch_channel_videos_paged_with_sort_hint(
            channel_id,
            channel_name,
            sort,
            continuation,
            ChannelSortHint::default(),
            auth_headers,
        )
        .await
    }

    pub(crate) async fn fetch_channel_videos_paged_with_sort_hint(
        &self,
        channel_id: &str,
        channel_name: &str,
        sort: ChannelVideoSort,
        continuation: Option<&str>,
        hint: ChannelSortHint<'_>,
        auth_headers: &HeaderMap,
    ) -> Result<ChannelPageData> {
        let clean_name = sanitize_display_text(channel_name);
        let backfill_channel = |items: &mut [MediaItem], header_avatar: Option<&str>| {
            for item in items.iter_mut() {
                if (item.channel.is_empty() || item.channel == "YouTube") && !clean_name.is_empty() {
                    item.channel = clean_name.clone();
                }
                if item.channel_id.is_none() && channel_id.starts_with("UC") {
                    item.channel_id = Some(channel_id.to_string());
                }
                if item.channel_avatar_url.is_none() {
                    if let Some(av) = header_avatar {
                        item.channel_avatar_url = Some(av.to_string());
                    }
                }
            }
        };

        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            let mut page = if let Some(raw) = tok.strip_prefix("search:") {
                let p = self.search_web_continuation(raw, auth_headers).await?;
                ChannelPageData {
                    items: p.items,
                    continuation: p.continuation.map(|t| format!("search:{t}")),
                    sort_tokens: hint.sort_tokens.cloned().unwrap_or_default(),
                }
            } else {
                let raw = tok.strip_prefix("browse:").unwrap_or(tok);
                let p = self.browse_web_continuation(raw, auth_headers).await?;
                ChannelPageData {
                    items: p.items,
                    continuation: p.continuation.map(|t| format!("browse:{t}")),
                    sort_tokens: hint.sort_tokens.cloned().unwrap_or_default(),
                }
            };
            backfill_channel(&mut page.items, hint.header_avatar);
            return Ok(page);
        }

        let cid = channel_id.trim();
        if is_valid_channel_id(cid) {
            // 1-RTT fast path when cached `Popular` / `Oldest` sort chip token is already available.
            if matches!(sort, ChannelVideoSort::Popular | ChannelVideoSort::Oldest) {
                if let Some(cached_tokens) = hint.sort_tokens {
                    if let Some(chip_tok) = cached_tokens.get(&sort) {
                        match self.browse_web_continuation(chip_tok, auth_headers).await {
                            Ok(mut sorted_page) if !sorted_page.items.is_empty() => {
                                backfill_channel(&mut sorted_page.items, hint.header_avatar);
                                return Ok(ChannelPageData {
                                    items: sorted_page.items,
                                    continuation: sorted_page
                                        .continuation
                                        .map(|t| format!("browse:{t}")),
                                    sort_tokens: cached_tokens.clone(),
                                });
                            }
                            Ok(_) => {
                                debug!(
                                    "Cached channel sort chip {sort:?} for {cid} returned 0 items; refreshing Videos tab"
                                );
                            }
                            Err(err) => {
                                debug!(
                                    "Cached channel sort chip {sort:?} for {cid} failed ({err}); refreshing Videos tab"
                                );
                            }
                        }
                    }
                }
            }

            match self
                .browse_web_innertube_raw_with_params(
                    cid,
                    Some("EgZ2aWRlb3PyBgQKAjoA"),
                    auth_headers,
                )
                .await
            {
                Ok(val) => {
                    let header_avatar = extract_channel_header_avatar(&val)
                        .or_else(|| hint.header_avatar.map(str::to_string));
                    let sort_tokens = extract_channel_sort_tokens(&val);

                    if matches!(sort, ChannelVideoSort::Popular | ChannelVideoSort::Oldest) {
                        if let Some(chip_tok) = sort_tokens.get(&sort) {
                            match self.browse_web_continuation(chip_tok, auth_headers).await {
                                Ok(mut sorted_page) if !sorted_page.items.is_empty() => {
                                    backfill_channel(
                                        &mut sorted_page.items,
                                        header_avatar.as_deref(),
                                    );
                                    return Ok(ChannelPageData {
                                        items: sorted_page.items,
                                        continuation: sorted_page
                                            .continuation
                                            .map(|t| format!("browse:{t}")),
                                        sort_tokens,
                                    });
                                }
                                Ok(_) => {
                                    debug!(
                                        "Channel sort chip {sort:?} for {cid} returned 0 items; falling back to client sort"
                                    );
                                }
                                Err(err) => {
                                    debug!(
                                        "Channel sort chip {sort:?} for {cid} failed ({err}); falling back to client sort"
                                    );
                                }
                            }
                        }
                    }

                    let mut items = parse_web_response_json(&val);
                    let next = extract_continuation_token(&val);
                    if !items.is_empty() {
                        if matches!(sort, ChannelVideoSort::Popular | ChannelVideoSort::Oldest) {
                            apply_channel_sort_fallback(&mut items, sort);
                        }
                        backfill_channel(&mut items, header_avatar.as_deref());
                        return Ok(ChannelPageData {
                            items,
                            continuation: next.map(|t| format!("browse:{t}")),
                            sort_tokens,
                        });
                    }
                    debug!("Channel Videos tab browse for {cid} returned 0 items, falling back to search");
                }
                Err(err) => {
                    debug!("Channel Videos tab browse for {cid} failed ({err}), falling back to search");
                }
            }
        }

        if clean_name.is_empty() {
            return Ok(ChannelPageData::default());
        }
        let fallback_search_sort = match sort {
            ChannelVideoSort::Popular => SearchSort::ViewCount,
            ChannelVideoSort::Latest => SearchSort::UploadDate,
            _ => SearchSort::Relevance,
        };
        let mut page = self
            .search_paged_with_sort_and_headers(
                &clean_name,
                false,
                fallback_search_sort,
                None,
                auth_headers,
            )
            .await?;
        if sort == ChannelVideoSort::Oldest {
            apply_channel_sort_fallback(&mut page.items, sort);
        }
        Ok(ChannelPageData {
            items: page.items,
            continuation: page.continuation.map(|t| format!("search:{t}")),
            sort_tokens: HashMap::new(),
        })
    }

    async fn browse_web_continuation(
        &self,
        token: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let body = json!({
            "context": self.web_context(),
            "continuation": token
        });
        let resp = self
            .http
            .post(YT_WEB_BROWSE_URL)
            .header("Origin", "https://www.youtube.com")
            .header("Referer", "https://www.youtube.com/")
            .headers(auth_headers.clone())
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB browse continuation request failed")?;
        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB browse continuation returned status {}",
                resp.status()
            ));
        }
        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB browse continuation JSON decode failed")?;
        Ok(PagedFeed {
            items: parse_web_response_json(&val),
            continuation: extract_continuation_token(&val),
        })
    }

    async fn search_music_innertube_paged(
        &self,
        query: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        // First request with YouTube Music Songs filter (`EgWKAQIIAWoKEAMQBBAJEAoQBQ%3D%3D`).
        let body = json!({
            "context": self.web_remix_context(),
            "query": query,
            "params": "EgWKAQIIAWoKEAMQBBAJEAoQBQ%3D%3D"
        });

        let resp = self
            .http
            .post(YT_MUSIC_SEARCH_URL)
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .headers(auth_headers.clone())
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB_REMIX search request failed")?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB_REMIX search returned status {}",
                resp.status()
            ));
        }

        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB_REMIX search JSON decode failed")?;
        let mut items = parse_music_response_json(&val);
        let mut continuation = extract_continuation_token(&val);

        // If the strict Songs filter yields too few hits, retry unfiltered YouTube Music search.
        if items.is_empty() {
            let fallback_body = json!({
                "context": self.web_remix_context(),
                "query": query
            });
            if let Ok(r2) = self
                .http
                .post(YT_MUSIC_SEARCH_URL)
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .headers(auth_headers.clone())
                .json(&fallback_body)
                .send()
                .await
            {
                if r2.status().is_success() {
                    if let Ok(val2) = read_bounded_json::<Value>(r2, MAX_RESPONSE_BYTES).await {
                        items = parse_music_response_json(&val2);
                        continuation = extract_continuation_token(&val2);
                    }
                }
            }
        }

        Ok(PagedFeed {
            items,
            continuation,
        })
    }

    async fn search_music_continuation(
        &self,
        token: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let body = json!({
            "context": self.web_remix_context(),
            "continuation": token
        });
        let resp = self
            .http
            .post(YT_MUSIC_SEARCH_URL)
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .headers(auth_headers.clone())
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB_REMIX search continuation request failed")?;
        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB_REMIX search continuation returned status {}",
                resp.status()
            ));
        }
        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB_REMIX search continuation JSON decode failed")?;
        Ok(PagedFeed {
            items: parse_music_response_json(&val),
            continuation: extract_continuation_token(&val),
        })
    }

    async fn browse_music_innertube_paged(
        &self,
        browse_id: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let body = json!({
            "context": self.web_remix_context(),
            "browseId": browse_id
        });

        let resp = self
            .http
            .post(YT_MUSIC_BROWSE_URL)
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .header("X-YouTube-Client-Name", WEB_REMIX_CLIENT_NAME_ID)
            .header("X-YouTube-Client-Version", WEB_REMIX_CLIENT_VERSION)
            .headers(auth_headers.clone())
            .json(&body)
            .send()
            .await
            .with_context(|| format!("InnerTube WEB_REMIX browse {browse_id} failed"))?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB_REMIX browse {browse_id} returned status {}",
                resp.status()
            ));
        }

        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB_REMIX browse JSON decode failed")?;
        Ok(PagedFeed {
            items: parse_music_response_json(&val),
            continuation: extract_continuation_token(&val),
        })
    }

    async fn browse_music_continuation(
        &self,
        token: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let body = json!({
            "context": self.web_remix_context(),
            "continuation": token
        });
        let resp = self
            .http
            .post(YT_MUSIC_BROWSE_URL)
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .headers(auth_headers.clone())
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB_REMIX browse continuation failed")?;
        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB_REMIX browse continuation returned status {}",
                resp.status()
            ));
        }
        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB_REMIX browse continuation JSON decode failed")?;
        Ok(PagedFeed {
            items: parse_music_response_json(&val),
            continuation: extract_continuation_token(&val),
        })
    }

    /// Authenticated Watch Next Up Next recommendations with automatic browser cookie refresh
    /// and `Set-Cookie` rotation persistence if YouTube reports `logged_in == 0`.
    pub async fn fetch_watch_next_up_next_with_auth(
        &self,
        video_id: &str,
        continuation: Option<&str>,
        limit: usize,
        auth: Option<&AuthManager>,
    ) -> Result<UpNextPage> {
        let effective_limit = limit.clamp(1, 50);
        let seed_vid = video_id.trim();

        let (body, referer) = match continuation.map(str::trim).filter(|s| !s.is_empty()) {
            Some(tok) => {
                if let Some(next_seed) = tok.strip_prefix("seed:") {
                    let clean_seed = next_seed.trim();
                    if !is_valid_video_id(clean_seed) {
                        return Ok(UpNextPage::default());
                    }
                    (
                        json!({
                            "context": self.web_context(),
                            "videoId": clean_seed
                        }),
                        format!("https://www.youtube.com/watch?v={clean_seed}"),
                    )
                } else {
                    (
                        json!({
                            "context": self.web_context(),
                            "continuation": tok
                        }),
                        "https://www.youtube.com/".to_string(),
                    )
                }
            }
            None => {
                if !is_valid_video_id(seed_vid) {
                    return Ok(UpNextPage::default());
                }
                (
                    json!({
                        "context": self.web_context(),
                        "videoId": seed_vid
                    }),
                    format!("https://www.youtube.com/watch?v={seed_vid}"),
                )
            }
        };

        let (val, _) = self
            .post_web_json_with_auth(YT_WEB_NEXT_URL, &referer, &body, auth)
            .await
            .context("InnerTube WEB /next Up Next request failed")?;
        Ok(parse_watch_next_up_next_json(&val, seed_vid, effective_limit))
    }

    /// Fetch Watch Next related video recommendations (`POST /youtubei/v1/next` with `videoId`
    /// or `continuation`), parsing both modern 2026 `lockupViewModel` and legacy
    /// `compactVideoRenderer` items plus trailing `continuationItemRenderer` for infinite scroll.
    pub async fn fetch_watch_next_up_next_with_headers(
        &self,
        video_id: &str,
        continuation: Option<&str>,
        limit: usize,
        auth_headers: &HeaderMap,
    ) -> Result<UpNextPage> {
        let effective_limit = limit.clamp(1, 50);
        let seed_vid = video_id.trim();

        let (body, referer) = match continuation.map(str::trim).filter(|s| !s.is_empty()) {
            Some(tok) => {
                if let Some(next_seed) = tok.strip_prefix("seed:") {
                    let clean_seed = next_seed.trim();
                    if !is_valid_video_id(clean_seed) {
                        return Ok(UpNextPage::default());
                    }
                    (
                        json!({
                            "context": self.web_context(),
                            "videoId": clean_seed
                        }),
                        format!("https://www.youtube.com/watch?v={clean_seed}"),
                    )
                } else {
                    (
                        json!({
                            "context": self.web_context(),
                            "continuation": tok
                        }),
                        "https://www.youtube.com/".to_string(),
                    )
                }
            }
            None => {
                if !is_valid_video_id(seed_vid) {
                    return Ok(UpNextPage::default());
                }
                (
                    json!({
                        "context": self.web_context(),
                        "videoId": seed_vid
                    }),
                    format!("https://www.youtube.com/watch?v={seed_vid}"),
                )
            }
        };

        let resp = self
            .http
            .post(YT_WEB_NEXT_URL)
            .header("Origin", "https://www.youtube.com")
            .header("Referer", &referer)
            .header("X-YouTube-Client-Name", WEB_CLIENT_NAME_ID)
            .header("X-YouTube-Client-Version", WEB_CLIENT_VERSION)
            .headers(auth_headers.clone())
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB /next Up Next request failed")?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB /next Up Next returned status {}",
                resp.status()
            ));
        }

        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB /next Up Next JSON decode failed")?;
        Ok(parse_watch_next_up_next_json(&val, seed_vid, effective_limit))
    }

    /// Fast InnerTube YouTube / YouTube Music playlist fetcher (`VL<playlist_id>` + continuation),
    /// trying `WEB` (`www.youtube.com`) then `WEB_REMIX` (`music.youtube.com`), honoring valid
    /// empty playlists cleanly, and falling back to optional `yt-dlp` only if installed.
    pub async fn fetch_youtube_playlist_page_with_headers(
        &self,
        playlist_id_or_url: &str,
        continuation: Option<&str>,
        max_items: usize,
        auth_headers: &HeaderMap,
    ) -> Result<ResolvedPlaylistPage> {
        self.fetch_youtube_playlist_page_with_auth_and_cookies(
            playlist_id_or_url,
            continuation,
            max_items,
            auth_headers,
            auth_headers,
            None,
        )
        .await
    }

    /// Pure-Rust InnerTube playlist fetcher (`WEB` + `WEB_REMIX`) returning
    /// `(page, has_valid_header, is_music_hint)` without spawning `yt-dlp`.
    pub async fn fetch_youtube_playlist_innertube(
        &self,
        playlist_id_or_url: &str,
        continuation: Option<&str>,
        max_items: usize,
        web_auth_headers: &HeaderMap,
        music_auth_headers: &HeaderMap,
    ) -> Result<(ResolvedPlaylistPage, bool, bool)> {
        let playlist_id = extract_playlist_id(playlist_id_or_url).ok_or_else(|| {
            anyhow!(
                "Invalid YouTube playlist URL or ID. Paste a youtube.com/playlist?list=... link or playlist ID (PL...)."
            )
        })?;
        let is_music_hint = playlist_id_or_url
            .to_ascii_lowercase()
            .contains("music.youtube.com")
            || playlist_id.starts_with("OLAK5uy_")
            || playlist_id.starts_with("RDCLAK")
            || playlist_id == "LM";

        let cap = max_items.clamp(1, 500);
        let initial_cont = continuation
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        const MAX_HOPS: usize = 3;
        let mut combined = ResolvedPlaylistPage {
            playlist_id: playlist_id.clone(),
            ..Default::default()
        };
        let mut seen = HashSet::new();
        let mut has_valid_header = false;
        let empty_headers = HeaderMap::new();

        // Route `ytm:` continuations directly to `WEB_REMIX` (`music.youtube.com/youtubei/v1/browse`).
        let is_music_cont = initial_cont
            .as_deref()
            .is_some_and(|tok| tok.starts_with("ytm:"));

        if !is_music_cont {
            let mut next_cont = initial_cont.clone();
            let mut active_headers: &HeaderMap = web_auth_headers;
            let mut tried_anon_fallback = false;
            let mut hops_used = 0usize;

            while hops_used < MAX_HOPS {
                let val_res = match next_cont.as_deref() {
                    Some(tok) => {
                        let body = json!({
                            "context": self.web_context(),
                            "continuation": tok
                        });
                        self.post_web_browse_raw(&body, active_headers).await
                    }
                    None if hops_used == 0 => {
                        let browse_id = format!("VL{playlist_id}");
                        self.browse_web_innertube_raw_with_params(&browse_id, None, active_headers)
                            .await
                    }
                    None => break,
                };

                let Ok(val) = val_res else {
                    if hops_used == 0
                        && initial_cont.is_none()
                        && !active_headers.is_empty()
                        && !tried_anon_fallback
                    {
                        tried_anon_fallback = true;
                        active_headers = &empty_headers;
                        continue;
                    }
                    break;
                };

                let has_error_alert = has_playlist_error_alert(&val);
                let parsed = parse_youtube_playlist_page_json(&playlist_id, &val, is_music_hint);
                let parsed_valid_header = !has_error_alert && !parsed.title.is_empty();

                if hops_used == 0
                    && initial_cont.is_none()
                    && parsed.items.is_empty()
                    && !parsed_valid_header
                    && !active_headers.is_empty()
                    && !tried_anon_fallback
                {
                    tried_anon_fallback = true;
                    active_headers = &empty_headers;
                    continue;
                }

                if parsed_valid_header {
                    has_valid_header = true;
                }
                hops_used += 1;
                let before = combined.items.len();
                merge_playlist_page(&mut combined, parsed, &mut seen, cap);
                next_cont = combined.continuation.clone();

                if combined.items.len() >= cap
                    || next_cont.is_none()
                    || combined.items.len() == before
                {
                    break;
                }
            }
        }

        // Tier 2: Try `WEB_REMIX` (`music.youtube.com/youtubei/v1/browse`) for YouTube Music
        // playlists, private YT Music mixes, or `ytm:` continuations!
        if is_music_cont || (initial_cont.is_none() && combined.items.is_empty()) {
            let mut next_cont = initial_cont
                .as_deref()
                .and_then(|t| t.strip_prefix("ytm:"))
                .map(ToString::to_string);
            let mut active_headers: &HeaderMap = music_auth_headers;
            let mut tried_anon_fallback = false;
            let mut hops_used = 0usize;

            while hops_used < MAX_HOPS {
                let val_res = match next_cont.as_deref() {
                    Some(tok) => {
                        let body = json!({
                            "context": self.web_remix_context(),
                            "continuation": tok
                        });
                        self.post_music_browse_raw(&body, active_headers).await
                    }
                    None if hops_used == 0 => {
                        let body = json!({
                            "context": self.web_remix_context(),
                            "browseId": format!("VL{playlist_id}")
                        });
                        self.post_music_browse_raw(&body, active_headers).await
                    }
                    None => break,
                };

                let Ok(val) = val_res else {
                    if hops_used == 0
                        && !is_music_cont
                        && !active_headers.is_empty()
                        && !tried_anon_fallback
                    {
                        tried_anon_fallback = true;
                        active_headers = &empty_headers;
                        continue;
                    }
                    break;
                };

                let has_error_alert = has_playlist_error_alert(&val);
                let parsed = parse_youtube_playlist_page_json(&playlist_id, &val, true);
                let parsed_valid_header = !has_error_alert && !parsed.title.is_empty();

                if hops_used == 0
                    && !is_music_cont
                    && parsed.items.is_empty()
                    && !parsed_valid_header
                    && !active_headers.is_empty()
                    && !tried_anon_fallback
                {
                    tried_anon_fallback = true;
                    active_headers = &empty_headers;
                    continue;
                }

                if parsed_valid_header {
                    has_valid_header = true;
                }
                hops_used += 1;
                let before = combined.items.len();
                let raw_next = parsed.continuation.clone();
                merge_playlist_page(&mut combined, parsed, &mut seen, cap);
                combined.continuation = raw_next.as_ref().map(|tok| format!("ytm:{tok}"));
                next_cont = raw_next;

                if combined.items.len() >= cap
                    || next_cont.is_none()
                    || combined.items.len() == before
                {
                    break;
                }
            }
        }

        if combined.thumbnail_url.is_none() {
            combined.thumbnail_url = combined.items.first().and_then(|i| i.thumbnail_url.clone());
        }

        Ok((combined, has_valid_header, is_music_hint))
    }

    /// Full playlist page fetcher combining `WEB` + `WEB_REMIX` InnerTube with valid-empty
    /// playlist preservation and authenticated `--cookies` `yt-dlp` fallback (only if installed).
    pub async fn fetch_youtube_playlist_page_with_auth_and_cookies(
        &self,
        playlist_id_or_url: &str,
        continuation: Option<&str>,
        max_items: usize,
        web_auth_headers: &HeaderMap,
        music_auth_headers: &HeaderMap,
        cookies_path: Option<&Path>,
    ) -> Result<ResolvedPlaylistPage> {
        let initial_is_none = continuation
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none();
        let cap = max_items.clamp(1, 500);

        let (mut combined, has_valid_header, is_music_hint) = self
            .fetch_youtube_playlist_innertube(
                playlist_id_or_url,
                continuation,
                cap,
                web_auth_headers,
                music_auth_headers,
            )
            .await?;

        // Valid empty playlist (real playlist header with 0 items) returns Ok cleanly without error!
        if initial_is_none && combined.items.is_empty() && !has_valid_header {
            if zeflux_core::is_managed_tool_available("yt-dlp") {
                let canonical_url = if is_music_hint {
                    format!("https://music.youtube.com/playlist?list={}", combined.playlist_id)
                } else {
                    format!("https://www.youtube.com/playlist?list={}", combined.playlist_id)
                };
                debug!(
                    "InnerTube WEB+WEB_REMIX VL{} returned 0 items with no header; falling back to yt-dlp (cookies={})",
                    combined.playlist_id,
                    cookies_path.is_some()
                );
                let fallback_items = self
                    .ytdlp
                    .resolve_playlist_with_cookies(
                        &canonical_url,
                        cap,
                        is_music_hint,
                        cookies_path,
                    )
                    .await?;
                if combined.thumbnail_url.is_none() {
                    combined.thumbnail_url = fallback_items
                        .first()
                        .and_then(|i| i.thumbnail_url.clone());
                }
                combined.items = fallback_items;
                combined.continuation = None;
            } else {
                return Err(anyhow!(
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

    async fn post_web_browse_raw(&self, body: &Value, auth_headers: &HeaderMap) -> Result<Value> {
        let resp = self
            .http
            .post(YT_WEB_BROWSE_URL)
            .header("Origin", "https://www.youtube.com")
            .header("Referer", "https://www.youtube.com/")
            .headers(auth_headers.clone())
            .json(body)
            .send()
            .await
            .context("InnerTube WEB browse continuation request failed")?;
        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB browse returned status {}",
                resp.status()
            ));
        }
        read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB browse JSON decode failed")
    }

    async fn post_music_browse_raw(
        &self,
        body: &Value,
        auth_headers: &HeaderMap,
    ) -> Result<Value> {
        let resp = self
            .http
            .post(YT_MUSIC_BROWSE_URL)
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .headers(auth_headers.clone())
            .json(body)
            .send()
            .await
            .context("InnerTube WEB_REMIX browse request failed")?;
        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB_REMIX browse returned status {}",
                resp.status()
            ));
        }
        read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB_REMIX browse JSON decode failed")
    }

    async fn browse_web_with_auth(
        &self,
        browse_id: &str,
        auth: Option<&AuthManager>,
    ) -> Result<(PagedFeed, Option<bool>, Value)> {
        let body = json!({
            "context": self.web_context(),
            "browseId": browse_id
        });
        let (val, logged_in) = self
            .post_web_json_with_auth(
                YT_WEB_BROWSE_URL,
                "https://www.youtube.com/",
                &body,
                auth,
            )
            .await
            .with_context(|| format!("InnerTube WEB browse {browse_id} failed"))?;
        let feed = PagedFeed {
            items: parse_web_response_json(&val),
            continuation: extract_continuation_token(&val),
        };
        Ok((feed, logged_in, val))
    }

    async fn browse_web_continuation_with_auth(
        &self,
        token: &str,
        auth: Option<&AuthManager>,
    ) -> Result<(PagedFeed, Option<bool>)> {
        let body = json!({
            "context": self.web_context(),
            "continuation": token
        });
        let (val, logged_in) = self
            .post_web_json_with_auth(
                YT_WEB_BROWSE_URL,
                "https://www.youtube.com/",
                &body,
                auth,
            )
            .await
            .context("InnerTube WEB browse continuation failed")?;
        Ok((
            PagedFeed {
                items: parse_web_response_json(&val),
                continuation: extract_continuation_token(&val),
            },
            logged_in,
        ))
    }

    async fn browse_web_with_hop_and_auth(
        &self,
        browse_id: &str,
        auth: Option<&AuthManager>,
    ) -> Result<(PagedFeed, Option<bool>, Value)> {
        let (page, logged_in, val) = self.browse_web_with_auth(browse_id, auth).await?;
        if browse_id == "FEwhat_to_watch" && logged_in != Some(false) {
            let chips = extract_home_filter_chips(&val);
            self.cache_home_filter_chips(chips);
        }
        if let Some(tok) = should_follow_lazy_continuation(&page) {
            debug!(
                "InnerTube WEB browse {browse_id} returned empty shell with continuation; following 1 lazy hop"
            );
            if let Ok((hopped, hop_logged_in)) =
                self.browse_web_continuation_with_auth(tok, auth).await
            {
                if !hopped.items.is_empty() {
                    return Ok((hopped, hop_logged_in.or(logged_in), val));
                }
            }
        }
        Ok((page, logged_in, val))
    }

    async fn browse_music_with_auth(
        &self,
        browse_id: &str,
        auth: Option<&AuthManager>,
    ) -> Result<(PagedFeed, Option<bool>)> {
        let body = json!({
            "context": self.web_remix_context(),
            "browseId": browse_id
        });
        let (val, logged_in) = self
            .post_music_json_with_auth(YT_MUSIC_BROWSE_URL, &body, auth)
            .await
            .with_context(|| format!("InnerTube WEB_REMIX browse {browse_id} failed"))?;
        Ok((
            PagedFeed {
                items: parse_music_response_json(&val),
                continuation: extract_continuation_token(&val),
            },
            logged_in,
        ))
    }

    async fn browse_music_continuation_with_auth(
        &self,
        token: &str,
        auth: Option<&AuthManager>,
    ) -> Result<(PagedFeed, Option<bool>)> {
        let body = json!({
            "context": self.web_remix_context(),
            "continuation": token
        });
        let (val, logged_in) = self
            .post_music_json_with_auth(YT_MUSIC_BROWSE_URL, &body, auth)
            .await
            .context("InnerTube WEB_REMIX browse continuation failed")?;
        Ok((
            PagedFeed {
                items: parse_music_response_json(&val),
                continuation: extract_continuation_token(&val),
            },
            logged_in,
        ))
    }

    /// Account-aware Watch Home feed with automatic browser cookie refresh if YouTube reports
    /// `logged_in == 0`, caching Watch Home filter chips (`Music`, `Live`) for personalized tabs.
    pub async fn fetch_watch_feed_paged_with_auth(
        &self,
        continuation: Option<&str>,
        auth: Option<&AuthManager>,
    ) -> Result<PagedFeed> {
        let has_auth_session = auth
            .is_some_and(|a| !a.is_incognito() && !a.auth_headers_for_origin(YOUTUBE_ORIGIN).is_empty());

        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(raw) = tok.strip_prefix("browse:") {
                let (page, logged_in) = self.browse_web_continuation_with_auth(raw, auth).await?;
                if !page.items.is_empty() {
                    return Ok(PagedFeed {
                        items: page.items,
                        continuation: page.continuation.map(|t| format!("browse:{t}")).or_else(
                            || {
                                if has_auth_session && logged_in != Some(false) {
                                    None
                                } else {
                                    Some("watch_page:1".to_string())
                                }
                            },
                        ),
                    });
                }
                if has_auth_session && logged_in != Some(false) {
                    return Ok(PagedFeed::default());
                }
                let empty = HeaderMap::new();
                return self.fetch_watch_discovery_page(1, &empty).await;
            }
            let headers = auth
                .map(|a| a.auth_headers_for_origin(YOUTUBE_ORIGIN))
                .unwrap_or_default();
            return self
                .fetch_watch_feed_paged_with_headers(Some(tok), &headers)
                .await;
        }

        if has_auth_session {
            match self
                .browse_web_with_hop_and_auth("FEwhat_to_watch", auth)
                .await
            {
                Ok((home, logged_in, _)) if !home.items.is_empty() && logged_in != Some(false) => {
                    return Ok(PagedFeed {
                        items: home.items.into_iter().take(24).collect(),
                        continuation: home.continuation.map(|t| format!("browse:{t}")),
                    });
                }
                Ok(_) => {
                    debug!("Authenticated FEwhat_to_watch returned 0 playable videos; falling back to FEsubscriptions");
                }
                Err(err) => {
                    debug!("Authenticated FEwhat_to_watch failed ({err}); falling back to FEsubscriptions");
                }
            }

            match self
                .browse_web_with_hop_and_auth("FEsubscriptions", auth)
                .await
            {
                Ok((subs, logged_in, _)) if !subs.items.is_empty() && logged_in != Some(false) => {
                    return Ok(PagedFeed {
                        items: subs.items.into_iter().take(24).collect(),
                        continuation: subs.continuation.map(|t| format!("browse:{t}")),
                    });
                }
                Ok(_) => {
                    debug!("Authenticated FEsubscriptions returned 0 videos; falling back to live Watch discovery");
                }
                Err(err) => {
                    debug!("Authenticated FEsubscriptions failed ({err}); falling back to live Watch discovery");
                }
            }
        }

        let empty = HeaderMap::new();
        self.fetch_watch_feed_paged_with_headers(None, &empty).await
    }

    /// Account-personalized Watch Filter feed (`0 = All`, `1 = Music`, `2 = Live`, `3 = Long`):
    /// - When signed in, uses the user's real `FEwhat_to_watch` personalized chip tokens (`Music` /
    ///   `Live`), personalized `FEmusic_home`, `FEsubscriptions` live streams, and long-form
    ///   filtering of the user's own `FEwhat_to_watch` BEFORE ever falling back to generic search!
    pub async fn fetch_watch_filter_feed_paged_with_auth(
        &self,
        filter_idx: usize,
        continuation: Option<&str>,
        auth: Option<&AuthManager>,
    ) -> Result<PagedFeed> {
        if filter_idx == 0 || filter_idx > 3 {
            return self
                .fetch_watch_feed_paged_with_auth(continuation, auth)
                .await;
        }

        let tag_items = |items: &mut [MediaItem]| match filter_idx {
            1 => {
                for item in items.iter_mut() {
                    item.is_music = true;
                }
            }
            2 => {
                for item in items.iter_mut() {
                    item.is_live = true;
                }
            }
            _ => {}
        };

        // Handle personalized filter continuations (`fchip:` / `flong:` / `fmusic:`)
        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(rest) = tok.strip_prefix("fchip:") {
                if let Some((idx_s, raw_tok)) = rest.split_once(':') {
                    let fidx = idx_s.parse::<usize>().unwrap_or(filter_idx);
                    if let Ok((mut page, logged_in)) =
                        self.browse_web_continuation_with_auth(raw_tok, auth).await
                    {
                        if !page.items.is_empty() && logged_in != Some(false) {
                            tag_items(&mut page.items);
                            return Ok(PagedFeed {
                                items: page.items,
                                continuation: page
                                    .continuation
                                    .map(|t| format!("fchip:{fidx}:{t}")),
                            });
                        }
                    }
                    return Ok(PagedFeed::default());
                }
            }
            if let Some(raw_tok) = tok.strip_prefix("fmusic:") {
                if let Ok(mut page) = self
                    .fetch_listen_feed_paged_with_auth(Some(raw_tok), auth)
                    .await
                {
                    tag_items(&mut page.items);
                    return Ok(PagedFeed {
                        items: page.items,
                        continuation: page.continuation.map(|t| format!("fmusic:{t}")),
                    });
                }
                return Ok(PagedFeed::default());
            }
            if let Some(raw_tok) = tok.strip_prefix("flong:") {
                return self.collect_personalized_long_watch_page(Some(raw_tok), auth).await;
            }
            let headers = auth
                .map(|a| a.auth_headers_for_origin(YOUTUBE_ORIGIN))
                .unwrap_or_default();
            return self
                .fetch_watch_filter_feed_paged_with_headers(filter_idx, Some(tok), &headers)
                .await;
        }

        let has_auth_session = auth
            .is_some_and(|a| !a.is_incognito() && !a.auth_headers_for_origin(YOUTUBE_ORIGIN).is_empty());

        if has_auth_session {
            match filter_idx {
                1 | 2 => {
                    // 1. Ensure we have cached Watch Home personalized chip tokens (`Music` / `Live`).
                    let mut chip_tok = self.cached_home_filter_chip(filter_idx);
                    let mut home_items_fallback = Vec::new();
                    let mut home_logged_in = None;
                    if chip_tok.is_none() {
                        if let Ok((home_page, li, _)) = self
                            .browse_web_with_hop_and_auth("FEwhat_to_watch", auth)
                            .await
                        {
                            home_logged_in = li;
                            home_items_fallback = home_page.items;
                            chip_tok = self.cached_home_filter_chip(filter_idx);
                        }
                    }

                    if let Some(tok) = chip_tok {
                        if let Ok((mut page, li)) =
                            self.browse_web_continuation_with_auth(&tok, auth).await
                        {
                            if !page.items.is_empty() && li != Some(false) {
                                tag_items(&mut page.items);
                                return Ok(PagedFeed {
                                    items: page.items.into_iter().take(24).collect(),
                                    continuation: page
                                        .continuation
                                        .map(|t| format!("fchip:{filter_idx}:{t}")),
                                });
                            }
                        }
                    }

                    if home_logged_in != Some(false) {
                        if filter_idx == 1 {
                            // Music tab fallback when chip absent: user's personalized YouTube Music Home!
                            if let Ok(mut music_page) =
                                self.fetch_listen_feed_paged_with_auth(None, auth).await
                            {
                                let session_still_valid = auth.is_none_or(|a| !a.is_session_expired());
                                if !music_page.items.is_empty() && session_still_valid {
                                    tag_items(&mut music_page.items);
                                    return Ok(PagedFeed {
                                        items: music_page.items,
                                        continuation: music_page
                                            .continuation
                                            .map(|t| format!("fmusic:{t}")),
                                    });
                                }
                            }
                        } else if filter_idx == 2 {
                            // Live tab fallback: gather live broadcasts from user's subscriptions + Watch Home
                            let mut live_items = Vec::new();
                            let mut seen = HashSet::new();
                            if let Ok((subs, li, _)) = self
                                .browse_web_with_hop_and_auth("FEsubscriptions", auth)
                                .await
                            {
                                if li != Some(false) {
                                    for mut item in subs.items {
                                        if item.is_live && seen.insert(item.id.clone()) {
                                            item.is_live = true;
                                            live_items.push(item);
                                        }
                                    }
                                }
                            }
                            for mut item in home_items_fallback {
                                if item.is_live && seen.insert(item.id.clone()) {
                                    item.is_live = true;
                                    live_items.push(item);
                                }
                            }
                            if live_items.len() >= 4 {
                                return Ok(PagedFeed {
                                    items: live_items,
                                    continuation: None,
                                });
                            }
                        }
                    }
                }
                3 => {
                    if let Ok(long_page) = self.collect_personalized_long_watch_page(None, auth).await
                    {
                        if !long_page.items.is_empty() {
                            return Ok(long_page);
                        }
                    }
                }
                _ => {}
            }
        }

        let headers = auth
            .map(|a| a.auth_headers_for_origin(YOUTUBE_ORIGIN))
            .unwrap_or_default();
        self.fetch_watch_filter_feed_paged_with_headers(filter_idx, None, &headers)
            .await
    }

    async fn collect_personalized_long_watch_page(
        &self,
        start_cont: Option<&str>,
        auth: Option<&AuthManager>,
    ) -> Result<PagedFeed> {
        let mut strict_long = Vec::new(); // >= 20 min
        let mut medium_long = Vec::new(); // >= 10 min
        let mut seen = HashSet::new();
        let mut next_cont = start_cont.map(ToString::to_string);

        for hop in 0..3 {
            let (page, logged_in) = match next_cont.as_deref() {
                Some(tok) => self.browse_web_continuation_with_auth(tok, auth).await?,
                None if hop == 0 => {
                    let (p, li, _) = self
                        .browse_web_with_hop_and_auth("FEwhat_to_watch", auth)
                        .await?;
                    (p, li)
                }
                None => break,
            };
            if logged_in == Some(false) {
                return Ok(PagedFeed::default());
            }
            next_cont = page.continuation;
            for item in page.items {
                if item.is_live || !seen.insert(item.id.clone()) {
                    continue;
                }
                if item.duration_sec >= 1200.0 {
                    strict_long.push(item);
                } else if item.duration_sec >= 600.0 {
                    medium_long.push(item);
                }
            }
            if strict_long.len() >= 12 || next_cont.is_none() {
                break;
            }
        }

        let mut items = strict_long;
        if items.len() < 6 {
            for item in medium_long {
                if items.len() >= 12 {
                    break;
                }
                items.push(item);
            }
        }

        Ok(PagedFeed {
            items,
            continuation: next_cont.map(|t| format!("flong:{t}")),
        })
    }

    /// Account-personalized Listen Home feed (`FEmusic_home`) with automatic browser cookie
    /// refresh if YouTube Music reports `logged_in == 0`, multi-hop Quick Picks / Listen Again
    /// collection, and Liked Music (`VLLM`) / Watch Music chip supplement BEFORE ever falling
    /// back to generic `FEmusic_explore` / `FEmusic_charts`.
    pub async fn fetch_listen_feed_paged_with_auth(
        &self,
        continuation: Option<&str>,
        auth: Option<&AuthManager>,
    ) -> Result<PagedFeed> {
        let has_auth_session = auth.is_some_and(|a| {
            !a.is_incognito() && !a.auth_headers_for_origin(YOUTUBE_MUSIC_ORIGIN).is_empty()
        });

        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(raw) = tok.strip_prefix("music_browse:") {
                if let Ok((page, logged_in)) =
                    self.browse_music_continuation_with_auth(raw, auth).await
                {
                    if !page.items.is_empty() && (!has_auth_session || logged_in != Some(false)) {
                        return Ok(PagedFeed {
                            items: page.items,
                            continuation: page.continuation.map(|t| format!("music_browse:{t}")).or_else(
                                || {
                                    if has_auth_session && logged_in != Some(false) {
                                        None
                                    } else {
                                        Some("listen_page:0".to_string())
                                    }
                                },
                            ),
                        });
                    }
                }
                if has_auth_session {
                    return Ok(PagedFeed::default());
                }
                let empty = HeaderMap::new();
                return self.fetch_listen_discovery_page(0, &empty).await;
            }
            let headers = auth
                .map(|a| a.auth_headers_for_origin(YOUTUBE_MUSIC_ORIGIN))
                .unwrap_or_default();
            return self
                .fetch_listen_feed_paged_with_headers(Some(tok), &headers)
                .await;
        }

        let mut combined = Vec::new();
        let mut seen = HashSet::new();
        let mut browse_cont: Option<String> = None;
        let mut authenticated_ok = false;

        if has_auth_session {
            if let Ok((home, logged_in)) = self.browse_music_with_auth("FEmusic_home", auth).await {
                if logged_in != Some(false) {
                    authenticated_ok = true;
                    browse_cont = home.continuation;
                    for item in home.items {
                        if seen.insert(item.id.clone()) {
                            combined.push(item);
                        }
                    }

                    // Follow 1 continuation hop on FEmusic_home if page 1 shelves were mostly
                    // playlists/albums so Quick Picks + Listen Again fill a rich personalized page.
                    if combined.len() < 16 {
                        if let Some(hop_tok) = browse_cont.clone() {
                            if let Ok((hop, hop_li)) = self
                                .browse_music_continuation_with_auth(&hop_tok, auth)
                                .await
                            {
                                if hop_li != Some(false) {
                                    browse_cont = hop.continuation;
                                    for item in hop.items {
                                        if seen.insert(item.id.clone()) {
                                            combined.push(item);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // If user mostly listens to music on youtube.com (sparse music.youtube.com history),
            // supplement with their real Liked Music (`VLLM`) + Watch Home Music chip BEFORE charts!
            if authenticated_ok && combined.len() < 8 {
                if let Ok((liked, li)) = self.browse_music_with_auth("VLLM", auth).await {
                    if li != Some(false) {
                        for item in liked.items {
                            if seen.insert(item.id.clone()) {
                                combined.push(item);
                            }
                        }
                    }
                }
            }
            if authenticated_ok && combined.len() < 8 {
                let mut music_chip = self.cached_home_filter_chip(1);
                if music_chip.is_none() {
                    if let Ok((_, li, _)) = self
                        .browse_web_with_hop_and_auth("FEwhat_to_watch", auth)
                        .await
                    {
                        if li != Some(false) {
                            music_chip = self.cached_home_filter_chip(1);
                        }
                    }
                }
                if let Some(tok) = music_chip {
                    if let Ok((chip_page, li)) =
                        self.browse_web_continuation_with_auth(&tok, auth).await
                    {
                        if li != Some(false) {
                            for mut item in chip_page.items {
                                item.is_music = true;
                                if seen.insert(item.id.clone()) {
                                    combined.push(item);
                                }
                            }
                        }
                    }
                }
            }

            if authenticated_ok && !combined.is_empty() {
                combined.truncate(24);
                return Ok(PagedFeed {
                    items: combined,
                    continuation: browse_cont.map(|t| format!("music_browse:{t}")),
                });
            }
        }

        // Anonymous / expired-session fallback (clean empty headers so stale cookies never poison)
        let empty = HeaderMap::new();
        self.fetch_listen_feed_paged_with_headers(None, &empty).await
    }

    /// Fetch a live YouTube video Watch Home feed directly from InnerTube (with `yt-dlp` fallback).
    pub async fn fetch_watch_feed(&self) -> Result<Vec<MediaItem>> {
        self.fetch_watch_feed_with_headers(&HeaderMap::new()).await
    }

    /// Fetch Watch Home feed — when `auth_headers` is non-empty, loads the signed-in user's
    /// personalized `FEwhat_to_watch` Home feed first, falling back gracefully to live discovery.
    pub async fn fetch_watch_feed_with_headers(
        &self,
        auth_headers: &HeaderMap,
    ) -> Result<Vec<MediaItem>> {
        Ok(self
            .fetch_watch_feed_paged_with_headers(None, auth_headers)
            .await?
            .items)
    }

    /// Paginated Watch Home feed supporting true InnerTube browse/search continuation tokens
    /// plus seamless topic rotation for anonymous infinite scroll.
    /// When signed in (`!auth_headers.is_empty()`), ALWAYS serves personalized `FEwhat_to_watch`
    /// (falling back to the user's own `FEsubscriptions` — NEVER unrelated anonymous 4K nature videos).
    pub async fn fetch_watch_feed_paged_with_headers(
        &self,
        continuation: Option<&str>,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let is_authenticated = !auth_headers.is_empty();

        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(raw) = tok.strip_prefix("browse:") {
                let page = self.browse_web_continuation(raw, auth_headers).await?;
                if !page.items.is_empty() {
                    return Ok(PagedFeed {
                        items: page.items,
                        continuation: page.continuation.map(|t| format!("browse:{t}")).or_else(
                            || {
                                if is_authenticated {
                                    None
                                } else {
                                    Some("watch_page:1".to_string())
                                }
                            },
                        ),
                    });
                }
                if is_authenticated {
                    return Ok(PagedFeed::default());
                }
                return self.fetch_watch_discovery_page(1, auth_headers).await;
            }
            if let Some(raw) = tok.strip_prefix("search:") {
                if let Ok(page) = self.search_web_continuation(raw, auth_headers).await {
                    if !page.items.is_empty() {
                        return Ok(PagedFeed {
                            items: page.items,
                            continuation: page
                                .continuation
                                .map(|t| format!("search:{t}"))
                                .or_else(|| Some("watch_page:2".to_string())),
                        });
                    }
                }
                return self.fetch_watch_discovery_page(2, auth_headers).await;
            }
            if let Some(idx_str) = tok.strip_prefix("watch_page:") {
                let idx = idx_str.parse::<usize>().unwrap_or(1);
                return self.fetch_watch_discovery_page(idx, auth_headers).await;
            }
            // Raw unprefixed InnerTube browse continuation token.
            let page = self.browse_web_continuation(tok, auth_headers).await?;
            return Ok(PagedFeed {
                items: page.items,
                continuation: page.continuation.map(|t| format!("browse:{t}")),
            });
        }

        // First page when signed in: real personalized `FEwhat_to_watch` Home feed (following
        // 1 lazy continuation hop if YouTube returned a skeleton shell), then `FEsubscriptions`
        // (with 1 lazy hop). If BOTH still return 0 items (e.g. rotated/expired cookies yielding
        // a 200 OK logged-out empty shell), NEVER return `Ok(items: [])` — fall cleanly through
        // to live anonymous Watch discovery using empty headers!
        if is_authenticated {
            match self
                .browse_web_innertube_paged_with_hop("FEwhat_to_watch", auth_headers)
                .await
            {
                Ok(home) if !home.items.is_empty() => {
                    return Ok(PagedFeed {
                        items: home.items.into_iter().take(24).collect(),
                        continuation: home.continuation.map(|t| format!("browse:{t}")),
                    });
                }
                Ok(_) => {
                    debug!("Authenticated FEwhat_to_watch returned 0 playable videos; falling back to FEsubscriptions");
                }
                Err(err) => {
                    debug!("Authenticated FEwhat_to_watch failed ({err}); falling back to FEsubscriptions");
                }
            }

            match self
                .browse_web_innertube_paged_with_hop("FEsubscriptions", auth_headers)
                .await
            {
                Ok(subs) if !subs.items.is_empty() => {
                    return Ok(PagedFeed {
                        items: subs.items.into_iter().take(24).collect(),
                        continuation: subs.continuation.map(|t| format!("browse:{t}")),
                    });
                }
                Ok(_) => {
                    debug!("Authenticated FEsubscriptions returned 0 videos (session may be expired or empty); falling back to live Watch discovery");
                }
                Err(err) => {
                    debug!("Authenticated FEsubscriptions failed ({err}); falling back to live Watch discovery");
                }
            }
        }

        // Anonymous / expired-session fallback first page: use empty headers when falling back
        // from an empty authenticated session so stale cookies never poison discovery search.
        let empty_headers = HeaderMap::new();
        let discovery_headers = if is_authenticated {
            &empty_headers
        } else {
            auth_headers
        };

        let (batch_a, batch_b) = tokio::join!(
            self.search_web_innertube_paged(WATCH_DISCOVERY_QUERIES[0], discovery_headers),
            self.search_web_innertube_paged(WATCH_DISCOVERY_QUERIES[1], discovery_headers)
        );

        let mut combined = Vec::new();
        let mut seen = HashSet::new();
        let mut search_cont: Option<String> = None;

        for page in [batch_a, batch_b].into_iter().flatten() {
            if search_cont.is_none() {
                search_cont = page.continuation;
            }
            for item in page.items {
                if seen.insert(item.id.clone()) {
                    combined.push(item);
                }
            }
        }

        if !combined.is_empty() {
            combined.truncate(24);
            let next = search_cont
                .map(|t| format!("search:{t}"))
                .or_else(|| Some("watch_page:2".to_string()));
            return Ok(PagedFeed {
                items: combined,
                continuation: next,
            });
        }

        debug!("InnerTube Watch feed returned empty, falling back to yt-dlp");
        let items = self
            .ytdlp
            .search("4k documentary film live session", 16, false)
            .await?;
        Ok(PagedFeed {
            items,
            continuation: None,
        })
    }

    /// Dedicated server-backed Watch Filter feed so every Watch tab (`All`, `Music`, `Live`,
    /// `Long`) always has rich live paginated videos instead of empty client-side filtering.
    pub async fn fetch_watch_filter_feed_paged_with_headers(
        &self,
        filter_idx: usize,
        continuation: Option<&str>,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        if filter_idx == 0 {
            return self
                .fetch_watch_feed_paged_with_headers(continuation, auth_headers)
                .await;
        }
        if filter_idx > 3 {
            return self
                .fetch_watch_feed_paged_with_headers(continuation, auth_headers)
                .await;
        }

        let tag_items = |items: &mut [MediaItem]| match filter_idx {
            1 => {
                for item in items.iter_mut() {
                    item.is_music = true;
                }
            }
            2 => {
                for item in items.iter_mut() {
                    item.is_live = true;
                }
            }
            _ => {}
        };

        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(rest) = tok.strip_prefix("fsearch:") {
                if let Some((idx_s, raw_tok)) = rest.split_once(':') {
                    let fidx = idx_s.parse::<usize>().unwrap_or(filter_idx);
                    if let Ok(mut page) = self.search_web_continuation(raw_tok, auth_headers).await {
                        if !page.items.is_empty() {
                            tag_items(&mut page.items);
                            return Ok(PagedFeed {
                                items: page.items,
                                continuation: page
                                    .continuation
                                    .map(|t| format!("fsearch:{fidx}:{t}"))
                                    .or_else(|| {
                                        watch_filter_search_spec(fidx, 1)
                                            .map(|_| format!("fquery:{fidx}:1"))
                                    }),
                            });
                        }
                    }
                    // Continuation exhausted or stale: rotate cleanly to next topic query.
                    return self
                        .fetch_watch_filter_query_page(fidx, 1, auth_headers)
                        .await;
                }
            }
            if let Some(rest) = tok.strip_prefix("fquery:") {
                if let Some((idx_s, page_s)) = rest.split_once(':') {
                    let fidx = idx_s.parse::<usize>().unwrap_or(filter_idx);
                    let pidx = page_s.parse::<usize>().unwrap_or(1);
                    return self
                        .fetch_watch_filter_query_page(fidx, pidx, auth_headers)
                        .await;
                }
            }
        }

        self.fetch_watch_filter_query_page(filter_idx, 0, auth_headers)
            .await
    }

    async fn fetch_watch_filter_query_page(
        &self,
        filter_idx: usize,
        page_idx: usize,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let Some((query, params)) = watch_filter_search_spec(filter_idx, page_idx) else {
            return Ok(PagedFeed::default());
        };

        let mut page = match self
            .search_web_innertube_with_params(query, params, auth_headers)
            .await
        {
            Ok(p) if !p.items.is_empty() => p,
            _ if !auth_headers.is_empty() => {
                // Retry cleanly without auth headers in case expired cookies caused an empty reply.
                let empty = HeaderMap::new();
                self.search_web_innertube_with_params(query, params, &empty)
                    .await
                    .unwrap_or_default()
            }
            Ok(p) => p,
            Err(err) => return Err(err),
        };

        match filter_idx {
            1 => {
                for item in &mut page.items {
                    item.is_music = true;
                }
            }
            2 => {
                for item in &mut page.items {
                    item.is_live = true;
                }
            }
            _ => {}
        }

        let next = page
            .continuation
            .map(|t| format!("fsearch:{filter_idx}:{t}"))
            .or_else(|| {
                watch_filter_search_spec(filter_idx, page_idx + 1)
                    .map(|_| format!("fquery:{filter_idx}:{}", page_idx + 1))
            });

        Ok(PagedFeed {
            items: page.items,
            continuation: next,
        })
    }

    async fn fetch_watch_discovery_page(
        &self,
        page_idx: usize,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let Some(&query) = WATCH_DISCOVERY_QUERIES.get(page_idx) else {
            return Ok(PagedFeed::default());
        };
        let page = self.search_web_innertube_paged(query, auth_headers).await?;
        let next = if page_idx + 1 < WATCH_DISCOVERY_QUERIES.len() {
            Some(format!("watch_page:{}", page_idx + 1))
        } else {
            page.continuation.map(|t| format!("search:{t}"))
        };
        Ok(PagedFeed {
            items: page.items,
            continuation: next,
        })
    }

    /// Fetch a live YouTube Music Listen Home feed via InnerTube `WEB_REMIX`
    /// (`FEmusic_explore` + `FEmusic_charts`), falling back to `yt-dlp` if needed.
    pub async fn fetch_listen_feed(&self) -> Result<Vec<MediaItem>> {
        self.fetch_listen_feed_with_headers(&HeaderMap::new()).await
    }

    /// Fetch Listen Home feed — when `auth_headers` is non-empty, loads the signed-in user's
    /// personalized YouTube Music `FEmusic_home` Supermix/Quick Picks first, supplementing with
    /// `FEmusic_explore` / `FEmusic_charts`.
    pub async fn fetch_listen_feed_with_headers(
        &self,
        auth_headers: &HeaderMap,
    ) -> Result<Vec<MediaItem>> {
        Ok(self
            .fetch_listen_feed_paged_with_headers(None, auth_headers)
            .await?
            .items)
    }

    /// Paginated Listen Home feed supporting `WEB_REMIX` `nextContinuationData` tokens plus
    /// seamless music discovery fallback pages.
    pub async fn fetch_listen_feed_paged_with_headers(
        &self,
        continuation: Option<&str>,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(raw) = tok.strip_prefix("music_browse:") {
                if let Ok(page) = self.browse_music_continuation(raw, auth_headers).await {
                    if !page.items.is_empty() {
                        return Ok(PagedFeed {
                            items: page.items,
                            continuation: page
                                .continuation
                                .map(|t| format!("music_browse:{t}"))
                                .or_else(|| Some("listen_page:0".to_string())),
                        });
                    }
                }
                return self.fetch_listen_discovery_page(0, auth_headers).await;
            }
            if let Some(raw) = tok.strip_prefix("music_search:") {
                if let Ok(page) = self.search_music_continuation(raw, auth_headers).await {
                    if !page.items.is_empty() {
                        return Ok(PagedFeed {
                            items: page.items,
                            continuation: page
                                .continuation
                                .map(|t| format!("music_search:{t}"))
                                .or_else(|| Some("listen_page:1".to_string())),
                        });
                    }
                }
                return self.fetch_listen_discovery_page(1, auth_headers).await;
            }
            if let Some(idx_str) = tok.strip_prefix("listen_page:") {
                let idx = idx_str.parse::<usize>().unwrap_or(0);
                return self.fetch_listen_discovery_page(idx, auth_headers).await;
            }
            let page = self.browse_music_continuation(tok, auth_headers).await?;
            return Ok(PagedFeed {
                items: page.items,
                continuation: page.continuation.map(|t| format!("music_browse:{t}")),
            });
        }

        let mut combined = Vec::new();
        let mut seen = HashSet::new();
        let mut browse_cont: Option<String> = None;
        let is_authenticated = !auth_headers.is_empty();

        if is_authenticated {
            if let Ok(home) = self
                .browse_music_innertube_paged("FEmusic_home", auth_headers)
                .await
            {
                browse_cont = home.continuation;
                for item in home.items {
                    if seen.insert(item.id.clone()) {
                        combined.push(item);
                    }
                }
            }
        }

        if combined.len() < if is_authenticated { 4 } else { 12 } {
            let (explore, charts) = tokio::join!(
                self.browse_music_innertube_paged("FEmusic_explore", auth_headers),
                self.browse_music_innertube_paged("FEmusic_charts", auth_headers)
            );

            for page in [explore, charts].into_iter().flatten() {
                if browse_cont.is_none() {
                    browse_cont = page.continuation;
                }
                for item in page.items {
                    if seen.insert(item.id.clone()) {
                        combined.push(item);
                    }
                }
            }
        }

        if !combined.is_empty() {
            combined.truncate(24);
            let next = browse_cont
                .map(|t| format!("music_browse:{t}"))
                .or_else(|| Some("listen_page:0".to_string()));
            return Ok(PagedFeed {
                items: combined,
                continuation: next,
            });
        }

        if let Ok(disc) = self.fetch_listen_discovery_page(0, &HeaderMap::new()).await {
            if !disc.items.is_empty() {
                return Ok(disc);
            }
        }
        if zeflux_core::is_managed_tool_available("yt-dlp") {
            debug!("InnerTube Listen feed returned empty, falling back to yt-dlp");
            let items = self.ytdlp.search("official audio music", 16, true).await?;
            return Ok(PagedFeed {
                items,
                continuation: None,
            });
        }
        Ok(PagedFeed::default())
    }

    async fn fetch_listen_discovery_page(
        &self,
        page_idx: usize,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let Some(&query) = LISTEN_DISCOVERY_QUERIES.get(page_idx) else {
            return Ok(PagedFeed::default());
        };
        let page = self
            .search_music_innertube_paged(query, auth_headers)
            .await?;
        let next = if page_idx + 1 < LISTEN_DISCOVERY_QUERIES.len() {
            Some(format!("listen_page:{}", page_idx + 1))
        } else {
            page.continuation.map(|t| format!("music_search:{t}"))
        };
        Ok(PagedFeed {
            items: page.items,
            continuation: next,
        })
    }
}

/// Extract `Vec<MediaItem>` from a YouTube InnerTube `WEB` JSON payload.
pub fn parse_web_response_json(root: &Value) -> Vec<MediaItem> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    collect_web_videos(root, &mut items, &mut seen);
    items
}

fn collect_web_videos(val: &Value, out: &mut Vec<MediaItem>, seen: &mut HashSet<String>) {
    match val {
        Value::Object(map) => {
            for key in [
                "videoRenderer",
                "gridVideoRenderer",
                "compactVideoRenderer",
                "playlistVideoRenderer",
            ] {
                if let Some(renderer) = map.get(key) {
                    if let Some(item) = extract_video_renderer(renderer) {
                        if seen.insert(item.id.clone()) {
                            out.push(item);
                        }
                    }
                }
            }
            if let Some(lvm) = map.get("lockupViewModel") {
                if let Some(item) = extract_lockup_view_model(lvm) {
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                }
            }
            for child in map.values() {
                collect_web_videos(child, out, seen);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_web_videos(child, out, seen);
            }
        }
        _ => {}
    }
}

fn extract_video_renderer(v: &Value) -> Option<MediaItem> {
    let video_id = v.get("videoId")?.as_str()?.trim();
    if !is_valid_video_id(video_id) {
        return None;
    }

    let title = extract_text(v.get("title")?)?;
    if title.is_empty() {
        return None;
    }

    let owner = v
        .get("ownerText")
        .or_else(|| v.get("longBylineText"))
        .or_else(|| v.get("shortBylineText"));

    let channel = owner
        .and_then(extract_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "YouTube".to_string());

    let channel_id = owner.and_then(extract_browse_id);

    let length_text = v
        .get("lengthText")
        .and_then(extract_text)
        .or_else(|| extract_overlay_time_status_text(v));
    let duration_sec = length_text
        .as_deref()
        .and_then(parse_duration_text)
        .unwrap_or(0.0);

    let view_text = v
        .get("viewCountText")
        .or_else(|| v.get("shortViewCountText"))
        .and_then(extract_text);
    let watching_live = view_text
        .as_deref()
        .is_some_and(is_live_watching_text);

    let is_live = length_text.as_deref().is_some_and(is_live_label)
        || watching_live
        || (length_text.is_none() && has_live_badge(v));

    let view_count = view_text.as_deref().and_then(parse_view_count);

    let published_text = v.get("publishedTimeText").and_then(extract_text);

    let thumbnail_url = Some(select_best_16_9_thumbnail_from_value(
        v.get("thumbnail"),
        video_id,
        false,
    ));

    let channel_avatar_url = extract_video_renderer_channel_avatar(v);

    let clean_title = sanitize_display_text(&title);
    let clean_channel = sanitize_display_text(&channel);
    let is_music = has_music_badge(v) || is_likely_music_video(&clean_title, &clean_channel);

    let mut item = MediaItem::from_youtube(video_id, clean_title, clean_channel);
    item.channel_id = channel_id;
    item.channel_avatar_url = channel_avatar_url;
    item.duration_sec = duration_sec;
    item.thumbnail_url = thumbnail_url;
    item.view_count = view_count;
    item.published_text = published_text.map(|s| sanitize_display_text(&s));
    item.is_music = is_music;
    item.is_live = is_live;
    Some(item)
}

/// Extract a playable video from YouTube's modern 2025/2026 `lockupViewModel` schema
/// (used in logged-in `FEwhat_to_watch` Home and `FEsubscriptions` feeds).
fn extract_lockup_view_model(lvm: &Value) -> Option<MediaItem> {
    if let Some(ct) = lvm.get("contentType").and_then(Value::as_str) {
        if ct != "LOCKUP_CONTENT_TYPE_VIDEO" {
            return None;
        }
    }

    let video_id = lvm.get("contentId")?.as_str()?.trim();
    if !is_valid_video_id(video_id) {
        return None;
    }

    let meta = lvm.pointer("/metadata/lockupMetadataViewModel")?;
    let title = meta
        .pointer("/title/content")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| meta.get("title").and_then(extract_text))?;

    let mut channel = String::new();
    let mut view_count: Option<u64> = None;
    let mut published_text: Option<String> = None;
    let mut is_live = meta.pointer("/image/decoratedAvatarViewModel/liveBadge").is_some();
    let mut is_music = false;

    if let Some(rows) = meta
        .pointer("/metadata/contentMetadataViewModel/metadataRows")
        .and_then(Value::as_array)
    {
        for row in rows {
            let Some(parts) = row.get("metadataParts").and_then(Value::as_array) else {
                continue;
            };
            for part in parts {
                let Some(text) = part
                    .pointer("/text/content")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if is_live_label(text) {
                    is_live = true;
                    continue;
                }
                let lower = text.to_lowercase();
                if is_live_watching_text(text) {
                    is_live = true;
                    if view_count.is_none() {
                        view_count = parse_view_count(text);
                    }
                    continue;
                }
                if view_count.is_none()
                    && (lower.contains("view") || lower.contains("lượt xem"))
                {
                    view_count = parse_view_count(text);
                    continue;
                }
                if published_text.is_none()
                    && (lower.contains("ago")
                        || lower.contains("streamed")
                        || lower.contains("premiered")
                        || lower.contains("trước"))
                {
                    published_text = Some(text.to_string());
                    continue;
                }
                if channel.is_empty() {
                    channel = text.to_string();
                } else if published_text.is_none() {
                    published_text = Some(text.to_string());
                }
            }
        }
    }

    if channel.is_empty() {
        if let Some(a11y) = meta
            .pointer("/image/decoratedAvatarViewModel/a11yLabel")
            .and_then(Value::as_str)
        {
            if let Some(name) = a11y
                .strip_prefix("Go to channel ")
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                channel = name.to_string();
            }
        }
    }
    if channel.is_empty() {
        channel = "YouTube".to_string();
    }

    let channel_id = find_first_uc_browse_id(meta);
    let channel_avatar_url = extract_lockup_channel_avatar(meta);

    let thumb_candidates: Vec<(u32, u32, &str)> = lvm
        .pointer("/contentImage/thumbnailViewModel/image/sources")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let url = s.get("url")?.as_str()?;
                    let w = s.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let h = s.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                    Some((w, h, url))
                })
                .collect()
        })
        .unwrap_or_default();

    let thumbnail_url = Some(select_best_16_9_thumbnail(
        &thumb_candidates,
        video_id,
        false,
    ));

    let mut duration_sec = 0.0_f64;
    if let Some(overlays) = lvm.pointer("/contentImage/thumbnailViewModel/overlays") {
        extract_lockup_overlay_badges(overlays, &mut duration_sec, &mut is_live, &mut is_music);
    }
    extract_lockup_overlay_badges(meta, &mut duration_sec, &mut is_live, &mut is_music);

    let clean_title = sanitize_display_text(&title);
    let clean_channel = sanitize_display_text(&channel);
    if !is_music {
        is_music = is_likely_music_video(&clean_title, &clean_channel);
    }

    let mut item = MediaItem::from_youtube(video_id, clean_title, clean_channel);
    item.channel_id = channel_id;
    item.channel_avatar_url = channel_avatar_url;
    item.duration_sec = duration_sec;
    item.thumbnail_url = thumbnail_url;
    item.view_count = view_count;
    item.published_text = published_text.map(|s| sanitize_display_text(&s));
    item.is_music = is_music;
    item.is_live = is_live;
    Some(item)
}

fn normalize_channel_avatar_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("//") {
        Some(format!("https:{trimmed}"))
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        Some(format!("https://{rest}"))
    } else if trimmed.starts_with("https://") {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn extract_best_avatar_from_array(arr: &[Value]) -> Option<String> {
    arr.iter()
        .filter_map(|t| {
            let url = t.get("url")?.as_str()?;
            let normalized = normalize_channel_avatar_url(url)?;
            let width = t.get("width").and_then(Value::as_u64).unwrap_or(0);
            Some((width, normalized))
        })
        .max_by_key(|(w, _)| *w)
        .map(|(_, url)| url)
}

fn extract_video_renderer_channel_avatar(v: &Value) -> Option<String> {
    for ptr in [
        "/channelThumbnailSupportedRenderers/channelThumbnailWithLinkRenderer/thumbnail/thumbnails",
        "/channelThumbnail/thumbnails",
        "/avatar/decoratedAvatarViewModel/avatar/avatarViewModel/image/sources",
    ] {
        if let Some(arr) = v.pointer(ptr).and_then(Value::as_array) {
            if let Some(url) = extract_best_avatar_from_array(arr) {
                return Some(url);
            }
        }
    }
    None
}

fn extract_lockup_channel_avatar(meta: &Value) -> Option<String> {
    for ptr in [
        "/image/decoratedAvatarViewModel/avatar/avatarViewModel/image/sources",
        "/image/avatarStackViewModel/avatars/0/avatarViewModel/image/sources",
    ] {
        if let Some(arr) = meta.pointer(ptr).and_then(Value::as_array) {
            if let Some(url) = extract_best_avatar_from_array(arr) {
                return Some(url);
            }
        }
    }
    None
}

fn extract_channel_header_avatar(root: &Value) -> Option<String> {
    for ptr in [
        "/header/pageHeaderRenderer/content/pageHeaderViewModel/image/decoratedAvatarViewModel/avatar/avatarViewModel/image/sources",
        "/header/c4TabbedHeaderRenderer/avatar/thumbnails",
        "/metadata/channelMetadataRenderer/avatar/thumbnails",
    ] {
        if let Some(arr) = root.pointer(ptr).and_then(Value::as_array) {
            if let Some(url) = extract_best_avatar_from_array(arr) {
                return Some(url);
            }
        }
    }
    None
}

fn extract_overlay_time_status_text(v: &Value) -> Option<String> {
    let overlays = v.get("thumbnailOverlays")?.as_array()?;
    for ov in overlays {
        if let Some(ts) = ov.get("thumbnailOverlayTimeStatusRenderer") {
            if let Some(txt) = ts.get("text").and_then(extract_text) {
                let trimmed = txt.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

/// Parse YouTube WEB `/youtubei/v1/next` Watch Next recommendations from either:
/// - Initial page: `contents.twoColumnWatchNextResults.secondaryResults.secondaryResults.results`
/// - Continuation page: `onResponseReceivedEndpoints[].appendContinuationItemsAction.continuationItems`
///
/// Supports both modern 2026 `lockupViewModel` and legacy `compactVideoRenderer`, excludes
/// `seed_video_id` and duplicates, and captures ONLY the Watch Next `continuationItemRenderer`
/// token (never colliding with comments continuation tokens).
pub fn parse_watch_next_up_next_json(
    root: &Value,
    seed_video_id: &str,
    limit: usize,
) -> UpNextPage {
    let cap = limit.max(1);
    let mut items = Vec::new();
    let mut continuation: Option<String> = None;
    let mut seen = HashSet::new();
    let seed = seed_video_id.trim();
    if !seed.is_empty() {
        seen.insert(seed.to_string());
    }

    let mut process_list = |arr: &[Value]| {
        for entry in arr {
            if let Some(cir) = entry.get("continuationItemRenderer") {
                if let Some(tok) = cir
                    .pointer("/continuationEndpoint/continuationCommand/token")
                    .or_else(|| cir.pointer("/button/buttonRenderer/command/continuationCommand/token"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    continuation = Some(tok.to_string());
                }
                continue;
            }

            if items.len() >= cap {
                continue;
            }

            let parsed = entry
                .get("lockupViewModel")
                .and_then(extract_lockup_view_model)
                .or_else(|| {
                    entry
                        .get("compactVideoRenderer")
                        .and_then(extract_video_renderer)
                })
                .or_else(|| entry.get("videoRenderer").and_then(extract_video_renderer));

            if let Some(item) = parsed {
                if seen.insert(item.id.clone()) {
                    items.push(item);
                }
            }
        }
    };

    if let Some(results) = root
        .pointer("/contents/twoColumnWatchNextResults/secondaryResults/secondaryResults/results")
        .and_then(Value::as_array)
    {
        process_list(results);
    }

    for key in ["onResponseReceivedEndpoints", "onResponseReceivedActions"] {
        if let Some(endpoints) = root.get(key).and_then(Value::as_array) {
            for ep in endpoints {
                let cmd = ep
                    .get("appendContinuationItemsAction")
                    .or_else(|| ep.get("reloadContinuationItemsCommand"));
                let Some(cmd) = cmd else {
                    continue;
                };
                if let Some(target_id) = cmd.get("targetId").and_then(Value::as_str) {
                    if target_id.contains("comment") {
                        continue;
                    }
                }
                if let Some(arr) = cmd.get("continuationItems").and_then(Value::as_array) {
                    process_list(arr);
                }
            }
        }
    }

    if continuation.is_none() {
        continuation = items.last().map(|m| format!("seed:{}", m.id));
    }

    UpNextPage {
        items,
        continuation,
    }
}

/// Parse an InnerTube `/youtubei/v1/browse` (`VL<playlist_id>` or continuation) JSON payload
/// into a `ResolvedPlaylistPage`, supporting BOTH modern 2026 (`pageHeaderViewModel` +
/// `lockupViewModel` + `continuationItemViewModel`) AND legacy (`playlistHeaderRenderer` +
/// `playlistVideoRenderer` + `continuationItemRenderer`), plus YT Music renderers.
pub fn parse_youtube_playlist_page_json(
    playlist_id: &str,
    root: &Value,
    is_music_hint: bool,
) -> ResolvedPlaylistPage {
    let mut page = ResolvedPlaylistPage {
        playlist_id: playlist_id.trim().to_string(),
        ..Default::default()
    };

    // 1. Metadata: 2026 `pageHeaderViewModel`, legacy `playlistHeaderRenderer`, `microformatDataRenderer`
    extract_playlist_header_metadata(root, &mut page);

    // 2. Track items (document order, deduplicated by video ID)
    let mut seen = HashSet::new();
    collect_playlist_tracks(root, is_music_hint, &mut page.items, &mut seen);

    // 3. First playlist track-list continuation token (`continuationItemViewModel` / `continuationItemRenderer` / `nextContinuationData`)
    page.continuation = root
        .get("contents")
        .and_then(extract_continuation_token)
        .or_else(|| {
            root.get("continuationContents")
                .and_then(extract_continuation_token)
        })
        .or_else(|| {
            root.get("onResponseReceivedActions")
                .and_then(extract_continuation_token)
        })
        .or_else(|| {
            root.get("onResponseReceivedEndpoints")
                .and_then(extract_continuation_token)
        });

    if page.thumbnail_url.is_none() {
        page.thumbnail_url = page.items.first().and_then(|i| i.thumbnail_url.clone());
    }

    page
}

/// Detect YouTube playlist error banners (`alerts[].alertRenderer.type == "ERROR"`, e.g.
/// `"The playlist does not exist."` or `"This playlist type is unviewable."`) so error pages
/// are never confused with genuinely empty playlists.
pub fn has_playlist_error_alert(root: &Value) -> bool {
    let Some(alerts) = root.get("alerts").and_then(Value::as_array) else {
        return false;
    };
    alerts.iter().any(|alert| {
        for key in ["alertRenderer", "alertWithButtonRenderer"] {
            if let Some(r) = alert.get(key) {
                if r.get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.eq_ignore_ascii_case("ERROR"))
                {
                    return true;
                }
            }
        }
        false
    })
}

fn merge_playlist_page(
    dst: &mut ResolvedPlaylistPage,
    src: ResolvedPlaylistPage,
    seen: &mut HashSet<String>,
    cap: usize,
) {
    if dst.title.is_empty() && !src.title.is_empty() {
        dst.title = src.title;
    }
    if dst.author.is_none() && src.author.is_some() {
        dst.author = src.author;
    }
    if dst.thumbnail_url.is_none() && src.thumbnail_url.is_some() {
        dst.thumbnail_url = src.thumbnail_url;
    }
    if dst.total_count_text.is_none() && src.total_count_text.is_some() {
        dst.total_count_text = src.total_count_text;
    }
    for item in src.items {
        if dst.items.len() >= cap {
            break;
        }
        if seen.insert(item.id.clone()) {
            dst.items.push(item);
        }
    }
    dst.continuation = src.continuation;
}

fn extract_playlist_header_metadata(val: &Value, page: &mut ResolvedPlaylistPage) {
    match val {
        Value::Object(map) => {
            if let Some(ph) = map.get("pageHeaderViewModel") {
                if page.title.is_empty() {
                    if let Some(t) = ph
                        .pointer("/title/dynamicTextViewModel/text/content")
                        .and_then(Value::as_str)
                        .map(sanitize_display_text)
                        .filter(|s| !s.is_empty())
                    {
                        page.title = t;
                    }
                }
                if page.thumbnail_url.is_none() {
                    if let Some(sources) = ph
                        .pointer("/heroImage/contentPreviewImageViewModel/image/sources")
                        .and_then(Value::as_array)
                    {
                        page.thumbnail_url = extract_best_avatar_from_array(sources);
                    }
                }
                if let Some(rows) = ph
                    .pointer("/metadata/contentMetadataViewModel/metadataRows")
                    .and_then(Value::as_array)
                {
                    for row in rows {
                        let Some(parts) = row.get("metadataParts").and_then(Value::as_array) else {
                            continue;
                        };
                        for part in parts {
                            if page.author.is_none() {
                                if let Some(a) = part
                                    .pointer("/avatarStack/avatarStackViewModel/text/content")
                                    .and_then(Value::as_str)
                                {
                                    let clean = sanitize_display_text(a);
                                    let stripped = clean
                                        .strip_prefix("by ")
                                        .or_else(|| clean.strip_prefix("By "))
                                        .unwrap_or(&clean)
                                        .trim();
                                    if !stripped.is_empty() {
                                        page.author = Some(stripped.to_string());
                                    }
                                }
                            }
                            if page.total_count_text.is_none() {
                                if let Some(txt) =
                                    part.pointer("/text/content").and_then(Value::as_str)
                                {
                                    let clean = sanitize_display_text(txt);
                                    let lower = clean.to_lowercase();
                                    if clean.chars().any(|c| c.is_ascii_digit())
                                        && (lower.contains("video")
                                            || lower.contains("track")
                                            || lower.contains("song")
                                            || lower.contains("bài"))
                                    {
                                        page.total_count_text = Some(clean);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if let Some(phr) = map.get("playlistHeaderRenderer") {
                if page.title.is_empty() {
                    if let Some(t) = phr.get("title").and_then(extract_text) {
                        page.title = sanitize_display_text(&t);
                    }
                }
                if page.author.is_none() {
                    if let Some(a) = phr.get("ownerText").and_then(extract_text) {
                        let clean = sanitize_display_text(&a);
                        if !clean.is_empty() {
                            page.author = Some(clean);
                        }
                    }
                }
                if page.thumbnail_url.is_none() {
                    if let Some(arr) = phr
                        .pointer("/playlistHeaderBanner/heroPlaylistThumbnailRenderer/thumbnail/thumbnails")
                        .and_then(Value::as_array)
                    {
                        page.thumbnail_url = extract_best_avatar_from_array(arr);
                    }
                }
                if page.total_count_text.is_none() {
                    let count = phr
                        .get("numVideosText")
                        .and_then(extract_text)
                        .or_else(|| phr.pointer("/stats/0").and_then(extract_text))
                        .map(|s| sanitize_display_text(&s))
                        .filter(|s| !s.is_empty());
                    if count.is_some() {
                        page.total_count_text = count;
                    }
                }
            }

            if let Some(mf) = map.get("microformatDataRenderer") {
                if page.title.is_empty() {
                    if let Some(t) = mf.get("title").and_then(Value::as_str) {
                        let clean = sanitize_display_text(t);
                        if !clean.is_empty() {
                            page.title = clean;
                        }
                    }
                }
                if page.thumbnail_url.is_none() {
                    if let Some(arr) = mf.pointer("/thumbnail/thumbnails").and_then(Value::as_array)
                    {
                        page.thumbnail_url = extract_best_avatar_from_array(arr);
                    }
                }
            }

            if let Some(pm) = map.get("playlistMetadataRenderer") {
                if page.title.is_empty() {
                    if let Some(t) = pm.get("title").and_then(Value::as_str) {
                        let clean = sanitize_display_text(t);
                        if !clean.is_empty() {
                            page.title = clean;
                        }
                    }
                }
            }

            for music_hdr_key in ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer"] {
                if let Some(mh) = map.get(music_hdr_key) {
                    if page.title.is_empty() {
                        if let Some(t) = mh.get("title").and_then(extract_text) {
                            let clean = sanitize_display_text(&t);
                            if !clean.is_empty() {
                                page.title = clean;
                            }
                        }
                    }
                    if page.author.is_none() {
                        if let Some(a) = mh
                            .get("straplineTextOne")
                            .or_else(|| mh.get("subtitle"))
                            .and_then(extract_text)
                        {
                            let clean = sanitize_display_text(&a);
                            let first = clean.split('•').next().unwrap_or(&clean).trim();
                            if !first.is_empty()
                                && !first.eq_ignore_ascii_case("playlist")
                                && !first.eq_ignore_ascii_case("album")
                            {
                                page.author = Some(first.to_string());
                            }
                        }
                    }
                    if page.total_count_text.is_none() {
                        if let Some(sub2) = mh.get("secondSubtitle").and_then(extract_text) {
                            let clean = sanitize_display_text(&sub2);
                            let first = clean.split('•').next().unwrap_or(&clean).trim();
                            if first.chars().any(|c| c.is_ascii_digit()) {
                                page.total_count_text = Some(first.to_string());
                            }
                        }
                    }
                    if page.thumbnail_url.is_none() {
                        let arr = mh
                            .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                            .or_else(|| {
                                mh.pointer(
                                    "/thumbnail/croppedSquareThumbnailRenderer/thumbnail/thumbnails",
                                )
                            })
                            .and_then(Value::as_array);
                        if let Some(thumbs) = arr {
                            page.thumbnail_url = extract_best_avatar_from_array(thumbs);
                        }
                    }
                }
            }

            for child in map.values() {
                extract_playlist_header_metadata(child, page);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                extract_playlist_header_metadata(child, page);
            }
        }
        _ => {}
    }
}

fn collect_playlist_tracks(
    val: &Value,
    is_music_hint: bool,
    out: &mut Vec<MediaItem>,
    seen: &mut HashSet<String>,
) {
    match val {
        Value::Object(map) => {
            // Skip unrelated recommendation carousels on WEB_REMIX playlist pages.
            if map.contains_key("musicCarouselShelfRenderer") {
                return;
            }
            if let Some(shelf) = map
                .get("musicPlaylistShelfRenderer")
                .or_else(|| map.get("musicPlaylistShelfContinuation"))
            {
                if let Some(contents) = shelf.get("contents") {
                    collect_playlist_tracks(contents, true, out, seen);
                }
                return;
            }
            if let Some(pvr) = map.get("playlistVideoRenderer") {
                if let Some(mut item) = extract_playlist_video_renderer(pvr) {
                    if is_music_hint {
                        item.is_music = true;
                    }
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                }
                return;
            }
            if let Some(lvm) = map.get("lockupViewModel") {
                if let Some(mut item) = extract_lockup_view_model(lvm) {
                    if is_music_hint {
                        item.is_music = true;
                    }
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                }
                return;
            }
            if let Some(mr) = map.get("musicResponsiveListItemRenderer") {
                if let Some(mut item) = extract_music_list_item(mr) {
                    item.is_music = true;
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                }
                return;
            }
            if let Some(ppvr) = map.get("playlistPanelVideoRenderer") {
                if let Some(mut item) = extract_playlist_video_renderer(ppvr) {
                    if is_music_hint {
                        item.is_music = true;
                    }
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                }
                return;
            }
            for child in map.values() {
                collect_playlist_tracks(child, is_music_hint, out, seen);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_playlist_tracks(child, is_music_hint, out, seen);
            }
        }
        _ => {}
    }
}

fn extract_playlist_video_renderer(v: &Value) -> Option<MediaItem> {
    if v.get("isPlayable").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let video_id = v.get("videoId")?.as_str()?.trim();
    if !is_valid_video_id(video_id) {
        return None;
    }
    let title = extract_text(v.get("title")?)?;
    if title.is_empty() {
        return None;
    }
    let owner = v
        .get("shortBylineText")
        .or_else(|| v.get("longBylineText"))
        .or_else(|| v.get("ownerText"));
    let channel = owner
        .and_then(extract_text)
        .map(|s| s.split('•').next().unwrap_or(&s).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "YouTube".to_string());
    let channel_id = owner.and_then(extract_browse_id);

    let duration_sec = v
        .get("lengthSeconds")
        .and_then(|n| match n {
            Value::String(s) => s.trim().parse::<f64>().ok(),
            Value::Number(num) => num.as_f64(),
            _ => None,
        })
        .or_else(|| {
            v.get("lengthText")
                .and_then(extract_text)
                .as_deref()
                .and_then(parse_duration_text)
        })
        .or_else(|| {
            extract_overlay_time_status_text(v)
                .as_deref()
                .and_then(parse_duration_text)
        })
        .unwrap_or(0.0);

    let is_live = v
        .get("lengthText")
        .and_then(extract_text)
        .as_deref()
        .is_some_and(is_live_label)
        || has_live_badge(v);

    let thumbnail_url = Some(select_best_16_9_thumbnail_from_value(
        v.get("thumbnail"),
        video_id,
        false,
    ));
    let clean_title = sanitize_display_text(&title);
    let clean_channel = sanitize_display_text(&channel);
    let is_music = has_music_badge(v) || is_likely_music_video(&clean_title, &clean_channel);

    let mut item = MediaItem::from_youtube(video_id, clean_title, clean_channel);
    item.channel_id = channel_id;
    item.duration_sec = duration_sec;
    item.thumbnail_url = thumbnail_url;
    item.is_music = is_music;
    item.is_live = is_live;
    Some(item)
}

fn find_first_uc_browse_id(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(bid) = val
                .pointer("/browseEndpoint/browseId")
                .and_then(Value::as_str)
            {
                if bid.starts_with("UC") && bid.len() >= 20 {
                    return Some(bid.to_string());
                }
            }
            map.values().find_map(find_first_uc_browse_id)
        }
        Value::Array(arr) => arr.iter().find_map(find_first_uc_browse_id),
        _ => None,
    }
}

fn is_live_label(raw: &str) -> bool {
    let lower = sanitize_display_text(raw).to_lowercase();
    matches!(
        lower.as_str(),
        "live" | "live now" | "trực tiếp" | "đang phát trực tiếp" | "en vivo" | "en direct"
    )
}

fn is_live_watching_text(raw: &str) -> bool {
    let lower = sanitize_display_text(raw).to_lowercase();
    lower.contains("watching") || lower.contains("đang xem")
}

fn is_likely_music_video(title: &str, channel: &str) -> bool {
    let ch_lower = channel.to_lowercase();
    if ch_lower.ends_with(" - topic") || ch_lower.ends_with("vevo") {
        return true;
    }
    let t_lower = title.to_lowercase();
    t_lower.contains("official music video")
        || t_lower.contains("official mv")
        || t_lower.contains("official audio")
        || t_lower.contains("(official video)")
        || t_lower.contains("[official video]")
        || t_lower.contains("lyric video")
        || t_lower.contains("music video")
}

fn has_music_badge(v: &Value) -> bool {
    if let Some(badges) = v.get("ownerBadges").and_then(Value::as_array) {
        for b in badges {
            if let Some(icon) = b
                .pointer("/metadataBadgeRenderer/icon/iconType")
                .and_then(Value::as_str)
            {
                if icon.contains("OFFICIAL_ARTIST") || icon == "MUSIC" {
                    return true;
                }
            }
        }
    }
    false
}

fn extract_lockup_overlay_badges(
    val: &Value,
    duration_sec: &mut f64,
    is_live: &mut bool,
    is_music: &mut bool,
) {
    match val {
        Value::Object(map) => {
            if let Some(badge) = map.get("thumbnailBadgeViewModel") {
                if let Some(style) = badge.get("badgeStyle").and_then(Value::as_str) {
                    if style.contains("LIVE") || style.contains("RED") {
                        *is_live = true;
                    }
                }
                if let Some(sources) = badge.pointer("/icon/sources").and_then(Value::as_array) {
                    for src in sources {
                        if let Some(name) = src
                            .pointer("/clientResource/imageName")
                            .and_then(Value::as_str)
                        {
                            let upper = name.to_ascii_uppercase();
                            if upper == "MUSIC" || upper.contains("AUDIO_BADGE") || upper.contains("MUSIC_NOTE") {
                                *is_music = true;
                            } else if upper.contains("LIVE") {
                                *is_live = true;
                            }
                        }
                    }
                }
                if let Some(text) = badge.get("text").and_then(Value::as_str) {
                    let trimmed = text.trim();
                    if is_live_label(trimmed) {
                        *is_live = true;
                    } else if *duration_sec <= 0.0 {
                        if let Some(d) = parse_duration_text(trimmed) {
                            *duration_sec = d;
                        }
                    }
                }
            }
            if let Some(bvm) = map.get("badgeViewModel") {
                if let Some(style) = bvm.get("badgeStyle").and_then(Value::as_str) {
                    if style.contains("LIVE") {
                        *is_live = true;
                    }
                }
                if let Some(label) = bvm.get("label").and_then(Value::as_str) {
                    if is_live_label(label) {
                        *is_live = true;
                    }
                }
            }
            if let Some(mbr) = map.get("metadataBadgeRenderer") {
                if let Some(style) = mbr.get("style").and_then(Value::as_str) {
                    if style.contains("LIVE") {
                        *is_live = true;
                    }
                }
                if let Some(label) = mbr.get("label").and_then(Value::as_str) {
                    if is_live_label(label) {
                        *is_live = true;
                    }
                }
                if let Some(icon) = mbr.pointer("/icon/iconType").and_then(Value::as_str) {
                    if icon.contains("OFFICIAL_ARTIST") || icon == "MUSIC" {
                        *is_music = true;
                    }
                }
            }
            if let Some(ts) = map.get("thumbnailOverlayTimeStatusRenderer") {
                if let Some(style) = ts.get("style").and_then(Value::as_str) {
                    if style.eq_ignore_ascii_case("LIVE") {
                        *is_live = true;
                    }
                }
                if let Some(txt) = ts.get("text").and_then(extract_text) {
                    if is_live_label(&txt) {
                        *is_live = true;
                    } else if *duration_sec <= 0.0 {
                        if let Some(d) = parse_duration_text(&txt) {
                            *duration_sec = d;
                        }
                    }
                }
            }
            for child in map.values() {
                extract_lockup_overlay_badges(child, duration_sec, is_live, is_music);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                extract_lockup_overlay_badges(child, duration_sec, is_live, is_music);
            }
        }
        _ => {}
    }
}

/// Extract playable `Vec<MediaItem>` tracks from a YouTube Music InnerTube `WEB_REMIX` JSON payload.
pub fn parse_music_response_json(root: &Value) -> Vec<MediaItem> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    collect_music_items(root, &mut items, &mut seen);
    items
}

fn collect_music_items(val: &Value, out: &mut Vec<MediaItem>, seen: &mut HashSet<String>) {
    match val {
        Value::Object(map) => {
            if let Some(renderer) = map.get("musicResponsiveListItemRenderer") {
                if let Some(item) = extract_music_list_item(renderer) {
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                }
            }
            if let Some(renderer) = map.get("musicTwoRowItemRenderer") {
                if let Some(item) = extract_music_two_row_item(renderer) {
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                }
            }
            for child in map.values() {
                collect_music_items(child, out, seen);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_music_items(child, out, seen);
            }
        }
        _ => {}
    }
}

fn extract_music_list_item(r: &Value) -> Option<MediaItem> {
    let video_id = r
        .pointer("/playlistItemData/videoId")
        .and_then(Value::as_str)
        .or_else(|| {
            r.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
        })
        .or_else(|| find_first_watch_video_id(r))?;

    if !is_valid_video_id(video_id) {
        return None;
    }

    let flex_cols = r.get("flexColumns").and_then(Value::as_array)?;
    let title = flex_cols
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .and_then(extract_text)?;

    if title.is_empty() {
        return None;
    }

    let mut channel = String::new();
    let mut channel_id: Option<String> = None;
    let mut duration_sec = 0.0_f64;
    let mut view_count: Option<u64> = None;

    for col in flex_cols.iter().skip(1) {
        if let Some(text_obj) = col.pointer("/musicResponsiveListItemFlexColumnRenderer/text") {
            if channel_id.is_none() {
                channel_id = extract_browse_id(text_obj);
            }
            parse_music_subtitle_runs(text_obj, &mut channel, &mut duration_sec, &mut view_count);
        }
    }

    if let Some(fixed_cols) = r.get("fixedColumns").and_then(Value::as_array) {
        for col in fixed_cols {
            if let Some(text) = col
                .pointer("/musicResponsiveListItemFixedColumnRenderer/text")
                .and_then(extract_text)
            {
                if let Some(d) = parse_duration_text(&text) {
                    duration_sec = d;
                }
            }
        }
    }

    if channel.is_empty() {
        channel = "YouTube Music".to_string();
    }

    let thumbnail_url = Some(select_best_16_9_thumbnail_from_value(
        r.pointer("/thumbnail/musicThumbnailRenderer/thumbnail"),
        video_id,
        true,
    ));

    let mut item = MediaItem::from_youtube(
        video_id,
        sanitize_display_text(&title),
        sanitize_display_text(&channel),
    );
    item.channel_id = channel_id;
    item.duration_sec = duration_sec;
    item.thumbnail_url = thumbnail_url;
    item.view_count = view_count;
    item.is_music = true;
    Some(item)
}

fn extract_music_two_row_item(r: &Value) -> Option<MediaItem> {
    let video_id = r
        .pointer("/navigationEndpoint/watchEndpoint/videoId")
        .and_then(Value::as_str)
        .or_else(|| {
            r.pointer("/thumbnailOverlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
        })
        .or_else(|| find_first_watch_video_id(r))?;

    if !is_valid_video_id(video_id) {
        return None;
    }

    let title = r.get("title").and_then(extract_text)?;
    if title.is_empty() {
        return None;
    }

    let mut channel = String::new();
    let mut duration_sec = 0.0_f64;
    let mut view_count: Option<u64> = None;
    let mut channel_id = None;

    if let Some(sub) = r.get("subtitle") {
        channel_id = extract_browse_id(sub);
        parse_music_subtitle_runs(sub, &mut channel, &mut duration_sec, &mut view_count);
    }

    if channel.is_empty() {
        channel = "YouTube Music".to_string();
    }

    let thumbnail_url = Some(select_best_16_9_thumbnail_from_value(
        r.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail"),
        video_id,
        true,
    ));

    let mut item = MediaItem::from_youtube(
        video_id,
        sanitize_display_text(&title),
        sanitize_display_text(&channel),
    );
    item.channel_id = channel_id;
    item.duration_sec = duration_sec;
    item.thumbnail_url = thumbnail_url;
    item.view_count = view_count;
    item.is_music = true;
    Some(item)
}

fn parse_music_subtitle_runs(
    text_obj: &Value,
    channel: &mut String,
    duration_sec: &mut f64,
    view_count: &mut Option<u64>,
) {
    let Some(full) = extract_text(text_obj) else {
        return;
    };
    for part in full.split('•') {
        let seg = part.trim();
        if seg.is_empty() {
            continue;
        }
        let lower = seg.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "song" | "video" | "single" | "album" | "ep" | "episode" | "podcast" | "explicit"
        ) {
            continue;
        }
        if let Some(d) = parse_duration_text(seg) {
            if *duration_sec <= 0.0 {
                *duration_sec = d;
            }
            continue;
        }
        if lower.contains("view") || lower.contains("play") {
            if view_count.is_none() {
                *view_count = parse_view_count(seg);
            }
            continue;
        }
        if channel.is_empty() {
            *channel = seg.to_string();
        }
    }
}

fn find_first_watch_video_id(val: &Value) -> Option<&str> {
    match val {
        Value::Object(map) => {
            if let Some(we) = map.get("watchEndpoint") {
                if let Some(id) = we.get("videoId").and_then(Value::as_str) {
                    if is_valid_video_id(id) {
                        return Some(id);
                    }
                }
            }
            for child in map.values() {
                if let Some(found) = find_first_watch_video_id(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(find_first_watch_video_id),
        _ => None,
    }
}

fn extract_text(val: &Value) -> Option<String> {
    if let Some(simple) = val.get("simpleText").and_then(Value::as_str) {
        let trimmed = simple.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(runs) = val.get("runs").and_then(Value::as_array) {
        let mut buf = String::new();
        for run in runs {
            if let Some(t) = run.get("text").and_then(Value::as_str) {
                buf.push_str(t);
            }
        }
        let trimmed = buf.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn extract_browse_id(val: &Value) -> Option<String> {
    let runs = val.get("runs").and_then(Value::as_array)?;
    for run in runs {
        if let Some(bid) = run
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(Value::as_str)
        {
            if bid.starts_with("UC") {
                return Some(bid.to_string());
            }
        }
    }
    None
}

/// Canonical true-16:9 YouTube fallback thumbnail (`320x180`, guaranteed to exist with zero baked-in black bars).
pub fn canonical_16_9_thumbnail(video_id: &str) -> String {
    format!("https://i.ytimg.com/vi/{video_id}/mqdefault.jpg")
}

/// Returns `true` when a `ytimg.com` thumbnail is a 4:3 letterboxed variant (baked-in black bars).
pub fn is_letterboxed_4_3_thumbnail(url: &str, width: u32, height: u32) -> bool {
    let lower = url.to_ascii_lowercase();
    if !lower.contains("ytimg.com") {
        return false;
    }

    if width > 0 && height > 0 {
        let ratio = width as f32 / height as f32;
        if ratio < 1.50 {
            return true;
        }
        if ratio >= 1.55 {
            // Explicit 16:9 dimensions (including server-cropped `?sqp=` thumbnails).
            return false;
        }
    }

    // Without explicit 16:9 dimensions, check known 4:3 letterboxed filenames (when no `sqp=` crop param).
    let path_part = lower.split('?').next().unwrap_or(&lower);
    let has_sqp = lower.contains("sqp=");
    !has_sqp
        && (path_part.ends_with("/hqdefault.jpg")
            || path_part.ends_with("/hqdefault.webp")
            || path_part.ends_with("/sddefault.jpg")
            || path_part.ends_with("/sddefault.webp")
            || path_part.ends_with("/default.jpg")
            || path_part.ends_with("/0.jpg")
            || path_part.ends_with("/1.jpg")
            || path_part.ends_with("/2.jpg")
            || path_part.ends_with("/3.jpg"))
}

/// Select the highest-quality true 16:9 thumbnail (or square Google Music album art when
/// `allow_square_music` is true), rejecting 4:3 letterboxed `hqdefault.jpg`/`sddefault.jpg`.
pub fn select_best_16_9_thumbnail(
    candidates: &[(u32, u32, &str)],
    video_id: &str,
    allow_square_music: bool,
) -> String {
    let mut best: Option<(i64, String)> = None;

    for &(width, height, raw_url) in candidates {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            continue;
        }
        let url = upgrade_thumbnail_url(trimmed);
        let lower = url.to_ascii_lowercase();

        // Square YouTube Music album artwork on lh3.googleusercontent.com has zero black bars.
        if allow_square_music && lower.contains("googleusercontent.com") {
            let score = 250_000 + (width.min(2048) as i64) * 10;
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, url));
            }
            continue;
        }

        if is_letterboxed_4_3_thumbnail(&url, width, height) {
            continue;
        }

        let path_part = lower.split('?').next().unwrap_or(&lower);
        let is_explicit_16_9 = (width > 0 && height > 0 && (width as f32 / height as f32) >= 1.55)
            || path_part.contains("maxresdefault")
            || path_part.contains("hq720")
            || path_part.contains("mqdefault");

        let mut score: i64 = if is_explicit_16_9 { 100_000 } else { 40_000 };
        score += (width.min(1920) as i64) * 10;

        if path_part.contains("maxresdefault") {
            score += 4_000;
        } else if path_part.contains("hq720") {
            score += 3_000;
        } else if path_part.contains("mqdefault") {
            score += 1_000;
        }

        // Prefer JPEG over WebP at identical resolution for universal fast decode.
        if path_part.ends_with(".jpg") || path_part.ends_with(".jpeg") {
            score += 500;
        }

        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, url));
        }
    }

    best.map(|(_, u)| u)
        .unwrap_or_else(|| canonical_16_9_thumbnail(video_id))
}

fn select_best_16_9_thumbnail_from_value(
    val: Option<&Value>,
    video_id: &str,
    allow_square_music: bool,
) -> String {
    let candidates: Vec<(u32, u32, &str)> = val
        .and_then(|v| v.get("thumbnails"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    let url = t.get("url")?.as_str()?;
                    let width = t.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let height = t.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                    Some((width, height, url))
                })
                .collect()
        })
        .unwrap_or_default();

    select_best_16_9_thumbnail(&candidates, video_id, allow_square_music)
}

fn has_live_badge(v: &Value) -> bool {
    if let Some(badges) = v.get("badges").and_then(Value::as_array) {
        for b in badges {
            if let Some(style) = b
                .pointer("/metadataBadgeRenderer/style")
                .and_then(Value::as_str)
            {
                if style.contains("LIVE") {
                    return true;
                }
            }
            if let Some(label) = b
                .pointer("/metadataBadgeRenderer/label")
                .and_then(Value::as_str)
            {
                if is_live_label(label) {
                    return true;
                }
            }
        }
    }
    if let Some(overlays) = v.get("thumbnailOverlays").and_then(Value::as_array) {
        for ov in overlays {
            if ov
                .pointer("/thumbnailOverlayTimeStatusRenderer/style")
                .and_then(Value::as_str)
                .is_some_and(|s| s.eq_ignore_ascii_case("LIVE"))
            {
                return true;
            }
        }
    }
    false
}

/// Upgrade protocol-relative or tiny square YouTube Music thumbnails (`w60-h60`) to crisp Retina sizes.
pub fn upgrade_thumbnail_url(url: &str) -> String {
    let normalized = if url.starts_with("//") {
        format!("https:{url}")
    } else {
        url.to_string()
    };

    if normalized.contains("googleusercontent.com") {
        if let Some(eq_idx) = normalized.rfind('=') {
            let suffix = &normalized[eq_idx + 1..];
            if suffix.starts_with('w') && suffix.contains("-h") {
                return format!("{}=w544-h544-l90-rj", &normalized[..eq_idx]);
            }
        }
    }
    normalized
}

/// Parse a human duration label (`"3:45"`, `"1:02:15"`) into seconds.
pub fn parse_duration_text(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    match parts.as_slice() {
        [m, s] => {
            let mins: u64 = m.parse().ok()?;
            let secs: u64 = s.parse().ok()?;
            if secs < 60 {
                Some((mins * 60 + secs) as f64)
            } else {
                None
            }
        }
        [h, m, s] => {
            let hrs: u64 = h.parse().ok()?;
            let mins: u64 = m.parse().ok()?;
            let secs: u64 = s.parse().ok()?;
            if mins < 60 && secs < 60 {
                Some((hrs * 3600 + mins * 60 + secs) as f64)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Parse view/play counts such as `"1,234,567 views"`, `"6.4M views"`, `"495K plays"`.
pub fn parse_view_count(text: &str) -> Option<u64> {
    let token = text
        .split_whitespace()
        .next()?
        .replace(',', "");
    if token.is_empty() {
        return None;
    }

    let last = token.chars().last()?;
    let (num_str, mult) = match last.to_ascii_uppercase() {
        'K' => (&token[..token.len() - 1], 1_000.0_f64),
        'M' => (&token[..token.len() - 1], 1_000_000.0_f64),
        'B' => (&token[..token.len() - 1], 1_000_000_000.0_f64),
        _ => (token.as_str(), 1.0_f64),
    };

    let value: f64 = num_str.parse().ok()?;
    if value.is_finite() && value >= 0.0 {
        Some((value * mult).round() as u64)
    } else {
        None
    }
}

/// Extract `responseContext.visitorData` from an InnerTube `/youtubei/v1/visitor_id` JSON response.
pub fn parse_visitor_data_json(root: &Value) -> Option<String> {
    root.pointer("/responseContext/visitorData")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

/// Choose the GVS reachability probe HTTP `Range` header:
/// - Default: `bytes=131072-` (**open-ended** strictly past YouTube's 64 KiB init segment).
///   Using an open-ended range matches `ffmpeg`'s exact HTTP request and catches BOTH classic
///   post-64KB PO-token 403s AND YouTube's range-span 403 enforcement (which tiny bounded probes
///   like `bytes=131072-131583` falsely pass with HTTP 206).
/// - Tiny streams (`clen < 132_000` bytes): `bytes=0-`.
pub fn build_gvs_reachability_range(url: &str) -> &'static str {
    if extract_clen_from_url(url).is_some_and(|clen| clen < 132_000) {
        "bytes=0-"
    } else {
        "bytes=131072-"
    }
}

/// Return `true` when a direct stream URL must pass the open-ended GVS reachability probe before
/// being handed to `ffmpeg`:
/// - HLS manifests (`.m3u8` / `/manifest/hls`) return `false`.
/// - ALL direct `googlevideo.com` URLs (including Tier 1 `VISIONOS`, because YouTube occasionally
///   buckets individual `visitorData` tokens into GVS 403 experiments) return `true`.
pub fn stream_url_needs_reachability_probe(url: &str, _is_tier1_visionos: bool) -> bool {
    !(url.contains(".m3u8") || url.contains("/manifest/hls"))
}

/// Extract YouTube's signed `expire=<unix_ts>` query parameter (or `/expire/<unix_ts>/`
/// path segment on HLS manifest URLs) from a resolved media stream URL.
pub fn extract_stream_url_expiry(url: &str) -> Option<u64> {
    if let Ok(parsed) = Url::parse(url) {
        if let Some(ts) = parsed
            .query_pairs()
            .find_map(|(k, v)| (k == "expire").then(|| v.trim().parse::<u64>().ok()).flatten())
        {
            return Some(ts);
        }
        if let Some(mut segs) = parsed.path_segments() {
            while let Some(seg) = segs.next() {
                if seg == "expire" {
                    if let Some(ts) = segs.next().and_then(|v| v.trim().parse::<u64>().ok()) {
                        return Some(ts);
                    }
                }
            }
        }
    }
    if let Some((_, query)) = url.split_once('?') {
        if let Some(ts) = query.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k == "expire").then(|| v.trim().parse::<u64>().ok()).flatten()
        }) {
            return Some(ts);
        }
    }
    if let Some((_, after)) = url.split_once("/expire/") {
        if let Some(ts) = after.split('/').next().and_then(|v| v.trim().parse::<u64>().ok()) {
            return Some(ts);
        }
    }
    None
}

/// Return `true` when `url` is either un-expiring (no `expire=` param) or still has more than
/// `min_remaining_sec` left before its YouTube `expire=` timestamp.
pub fn is_stream_url_fresh(url: &str, now_unix_sec: u64, min_remaining_sec: u64) -> bool {
    extract_stream_url_expiry(url)
        .is_none_or(|exp| exp > now_unix_sec.saturating_add(min_remaining_sec))
}

/// Return `true` when every resolved stream URL in `media` has at least `min_remaining_sec`
/// remaining before YouTube's `expire=` timestamp.
pub fn is_resolved_media_fresh(
    media: &ResolvedMedia,
    now_unix_sec: u64,
    min_remaining_sec: u64,
) -> bool {
    let audio_ok = media
        .audio_stream
        .as_ref()
        .is_none_or(|s| is_stream_url_fresh(&s.url, now_unix_sec, min_remaining_sec));
    let video_ok = media
        .video_stream
        .as_ref()
        .is_none_or(|s| is_stream_url_fresh(&s.url, now_unix_sec, min_remaining_sec));
    audio_ok && video_ok
}

#[derive(Debug)]
struct InnerTubeStreamCandidate {
    url: String,
    itag: Option<u32>,
    container: String,
    vcodec: Option<String>,
    acodec: Option<String>,
    bitrate_kbps: Option<u32>,
    sample_rate_hz: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<f32>,
    is_audio_only: bool,
    is_video_only: bool,
}

fn is_tvhtml5_url(url: &str) -> bool {
    if let Ok(parsed) = Url::parse(url) {
        return parsed
            .query_pairs()
            .any(|(k, v)| k == "c" && v.eq_ignore_ascii_case("TVHTML5"));
    }
    url.contains("c=TVHTML5")
}

fn parse_json_u64(val: Option<&Value>) -> Option<u64> {
    match val? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn parse_json_u32(val: Option<&Value>) -> Option<u32> {
    parse_json_u64(val).and_then(|v| u32::try_from(v).ok())
}

fn parse_json_f64(val: Option<&Value>) -> Option<f64> {
    match val? {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        _ => None,
    }
}

/// Parse an InnerTube `mimeType` such as `audio/webm; codecs="opus"` or
/// `video/mp4; codecs="avc1.640028"` into `(container, vcodec, acodec, is_audio_only, is_video_only)`.
fn parse_innertube_mime_type(
    mime_type: &str,
) -> (String, Option<String>, Option<String>, bool, bool) {
    let mut parts = mime_type.split(';');
    let mime_base = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let is_audio_mime = mime_base.starts_with("audio/");
    let is_video_mime = mime_base.starts_with("video/");

    let container = match mime_base.as_str() {
        "audio/webm" | "video/webm" => "webm".to_string(),
        "audio/mp4" => "m4a".to_string(),
        "video/mp4" => "mp4".to_string(),
        other => other.split('/').nth(1).unwrap_or("").to_string(),
    };

    let mut codecs: Vec<String> = Vec::new();
    for param in parts {
        let trimmed = param.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("codecs=") {
            let raw_val = trimmed[7..].trim().trim_matches('"').trim_matches('\'');
            for codec in raw_val.split(',') {
                let c = codec.trim();
                if !c.is_empty() {
                    codecs.push(c.to_string());
                }
            }
        }
    }

    if is_audio_mime {
        let acodec = codecs.into_iter().next();
        (container, None, acodec, true, false)
    } else if is_video_mime {
        let mut iter = codecs.into_iter();
        let vcodec = iter.next();
        let acodec = iter.next();
        let is_video_only = acodec.is_none();
        (container, vcodec, acodec, false, is_video_only)
    } else {
        (container, None, None, false, false)
    }
}

fn parse_innertube_format_candidate(raw: &Value) -> Option<InnerTubeStreamCandidate> {
    // Only accept direct un-ciphered HTTPS/HTTP URLs; ciphered formats fall back cleanly to yt-dlp.
    let url = raw
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| {
            (u.starts_with("https://") || u.starts_with("http://"))
                && !u.contains(".m3u8")
                && !u.contains("/manifest/")
                && !is_tvhtml5_url(u)
        })?;

    let mime_type = raw.get("mimeType").and_then(Value::as_str).unwrap_or("");
    let (container, vcodec, acodec, is_audio_only, is_video_only) =
        parse_innertube_mime_type(mime_type);
    if vcodec.is_none() && acodec.is_none() {
        return None;
    }

    let bps = parse_json_u64(raw.get("averageBitrate"))
        .filter(|&b| b > 0)
        .or_else(|| parse_json_u64(raw.get("bitrate")).filter(|&b| b > 0));
    let bitrate_kbps = bps.map(|b| ((b as f64) / 1000.0).round().max(1.0) as u32);

    let sample_rate_hz = parse_json_u32(raw.get("audioSampleRate"));
    let width = parse_json_u32(raw.get("width"));
    let height = parse_json_u32(raw.get("height"));
    let fps = parse_json_f64(raw.get("fps")).map(|f| f as f32);
    let itag = parse_json_u32(raw.get("itag"));

    Some(InnerTubeStreamCandidate {
        url: url.to_string(),
        itag,
        container,
        vcodec,
        acodec,
        bitrate_kbps,
        sample_rate_hz,
        width,
        height,
        fps,
        is_audio_only,
        is_video_only,
    })
}

fn candidate_to_stream(
    c: &InnerTubeStreamCandidate,
    as_audio_only: bool,
    as_video_only: bool,
) -> StreamFormat {
    let codec = if as_audio_only {
        c.acodec.clone().unwrap_or_default()
    } else {
        c.vcodec
            .clone()
            .or_else(|| c.acodec.clone())
            .unwrap_or_default()
    };

    StreamFormat {
        url: c.url.clone(),
        itag: c.itag,
        container: c.container.clone(),
        codec,
        bitrate_kbps: c.bitrate_kbps,
        sample_rate_hz: c.sample_rate_hz,
        width: if as_audio_only { None } else { c.width },
        height: if as_audio_only { None } else { c.height },
        fps: if as_audio_only { None } else { c.fps },
        is_audio_only: as_audio_only,
        is_video_only: as_video_only,
    }
}

fn select_best_innertube_audio(candidates: &[InnerTubeStreamCandidate]) -> Option<StreamFormat> {
    let mut best_audio_only: Option<(i64, &InnerTubeStreamCandidate)> = None;
    let mut best_muxed: Option<(i64, &InnerTubeStreamCandidate)> = None;

    for c in candidates {
        let Some(acodec_raw) = c.acodec.as_deref() else {
            continue;
        };
        let acodec = acodec_raw.to_ascii_lowercase();
        let kbps = c.bitrate_kbps.unwrap_or(0) as i64;
        let mut score: i64 = 50_000 + kbps;

        if c.is_audio_only {
            if c.itag == Some(141) {
                score += 22_000;
            } else if c.itag == Some(251) {
                score += 20_000;
            } else if acodec.contains("opus") && c.container == "webm" {
                score += 15_000;
            } else if acodec.contains("opus") {
                score += 12_000;
            } else if c.container == "m4a" || acodec.contains("mp4a") || acodec.contains("aac") {
                score += 8_000;
            }
            if best_audio_only.is_none_or(|(s, _)| score > s) {
                best_audio_only = Some((score, c));
            }
        } else if best_muxed.is_none_or(|(s, _)| score > s) {
            best_muxed = Some((score, c));
        }
    }

    if let Some((_, c)) = best_audio_only {
        Some(candidate_to_stream(c, true, false))
    } else {
        best_muxed.map(|(_, c)| candidate_to_stream(c, true, false))
    }
}

fn select_best_innertube_video(
    candidates: &[InnerTubeStreamCandidate],
    max_height: Option<u32>,
) -> Option<StreamFormat> {
    let mut best: Option<(i64, &InnerTubeStreamCandidate)> = None;
    let allow_explicit_4k = max_height.is_some_and(|h| h > 1080);
    let cap_height = max_height.unwrap_or(2160).clamp(144, 2160);

    for c in candidates {
        let Some(vcodec_raw) = c.vcodec.as_deref() else {
            continue;
        };
        let height = c.height.unwrap_or(0);
        if !(144..=cap_height).contains(&height) {
            continue;
        }

        let vcodec = vcodec_raw.to_ascii_lowercase();
        let fps = c.fps.unwrap_or(30.0);
        let kbps = (c.bitrate_kbps.unwrap_or(0) as i64).min(50_000);

        let is_h264 = vcodec.starts_with("avc1") || vcodec.contains("h264");
        let is_hevc = vcodec.starts_with("hvc1")
            || vcodec.starts_with("hev1")
            || vcodec.contains("hevc");
        let is_vp9 = vcodec.starts_with("vp9") || vcodec.starts_with("vp09");
        let is_av1 = vcodec.starts_with("av01") || vcodec.contains("av1");

        let mut score: i64 = 500_000;
        if allow_explicit_4k {
            score += (height as i64) * 30;
            if is_h264 {
                score += 6_000;
            } else if is_hevc {
                score += 5_500;
            } else if is_vp9 {
                score += 3_500;
            } else if is_av1 {
                score += 2_500;
            }
        } else if (720..=1080).contains(&height) {
            if is_h264 {
                score += 120_000;
            } else if is_hevc {
                score += 110_000;
            } else if is_vp9 {
                score += 60_000;
            } else if is_av1 {
                score += 35_000;
            } else {
                score += 20_000;
            }
            score += (height as i64) * 10;
        } else if height > 1080 {
            if is_h264 {
                score += 115_000;
            } else if is_hevc {
                score += 112_000;
            } else if is_vp9 {
                score += 25_000;
            } else if is_av1 {
                score += 15_000;
            } else {
                score += 10_000;
            }
            score += (height as i64) * 4;
        } else {
            if is_h264 {
                score += 30_000;
            } else if is_hevc {
                score += 28_000;
            } else if is_vp9 {
                score += 20_000;
            } else {
                score += 15_000;
            }
            score += (height as i64) * 10;
        }

        if c.container == "mp4" {
            score += 2_000;
        } else if c.container == "webm" {
            score += 400;
        }
        if fps >= 48.0 {
            score += 800;
        }
        score += kbps / 50;

        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, c));
        }
    }

    best.map(|(_, c)| candidate_to_stream(c, false, c.is_video_only))
}

/// Rewrite or append `fmt=json3` on a YouTube `timedtext` `baseUrl` without altering the
/// percent-encoding of signed `sparams`/`signature` query values.
fn normalize_timedtext_json3_url(base_url: &str) -> String {
    let trimmed = base_url.trim();
    if let Some((prefix, query)) = trimmed.split_once('?') {
        let mut kept: Vec<&str> = query
            .split('&')
            .filter(|part| !part.is_empty() && !part.starts_with("fmt="))
            .collect();
        kept.push("fmt=json3");
        format!("{prefix}?{}", kept.join("&"))
    } else {
        format!("{trimmed}?fmt=json3")
    }
}

fn parse_description_chapters(description: &str, duration_sec: f64) -> Vec<Chapter> {
    if !duration_sec.is_finite() || duration_sec <= 1.0 {
        return Vec::new();
    }
    let mut starts: Vec<(f64, String)> = Vec::new();
    for raw_line in description.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((first_tok, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let clean_ts = first_tok.trim_matches(['(', ')', '[', ']', '-', '•']);
        let Some(sec) = parse_duration_text(clean_ts) else {
            continue;
        };
        if sec >= duration_sec {
            continue;
        }
        let title = sanitize_display_text(
            rest.trim()
                .trim_start_matches(['-', '–', '—', ':', '|', '•'])
                .trim(),
        );
        if title.is_empty() {
            continue;
        }
        if let Some((last_sec, _)) = starts.last() {
            if sec <= *last_sec {
                continue;
            }
        }
        starts.push((sec, title));
    }

    if starts.len() < 2 || starts[0].0 > 10.0 {
        return Vec::new();
    }

    let mut chapters = Vec::with_capacity(starts.len());
    for (idx, (start_sec, title)) in starts.iter().enumerate() {
        let end_sec = starts
            .get(idx + 1)
            .map(|(next_s, _)| *next_s)
            .unwrap_or(duration_sec);
        if end_sec > *start_sec {
            chapters.push(Chapter {
                title: title.clone(),
                start_sec: *start_sec,
                end_sec,
            });
        }
    }
    chapters
}

/// Parse an InnerTube `ANDROID_VR` `/youtubei/v1/player` JSON payload into a full `ResolvedMedia`.
/// Returns `Err` when `playabilityStatus.status != "OK"`, the returned `videoId` mismatches, or
/// no direct un-ciphered playable streams exist (triggering clean fallback to `yt-dlp`).
pub fn parse_innertube_player_json(
    raw: &Value,
    expected_video_id: &str,
    max_video_height: Option<u32>,
) -> Result<ResolvedMedia> {
    let status = raw
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if status != "OK" {
        let reason = raw
            .pointer("/playabilityStatus/reason")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("unplayable");
        return Err(anyhow!(
            "InnerTube /player playabilityStatus={status}: {reason}"
        ));
    }

    let vd = raw.get("videoDetails");
    let returned_vid = vd
        .and_then(|v| v.get("videoId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if is_valid_video_id(expected_video_id)
        && !returned_vid.is_empty()
        && returned_vid != expected_video_id
    {
        return Err(anyhow!(
            "InnerTube /player returned mismatched videoId '{returned_vid}' (expected '{expected_video_id}')"
        ));
    }

    let video_id = if is_valid_video_id(returned_vid) {
        returned_vid.to_string()
    } else if is_valid_video_id(expected_video_id) {
        expected_video_id.to_string()
    } else {
        return Err(anyhow!("InnerTube /player JSON missing valid videoId"));
    };

    let title = sanitize_display_text(
        vd.and_then(|v| v.get("title"))
            .and_then(Value::as_str)
            .unwrap_or(""),
    );
    let channel = sanitize_display_text(
        vd.and_then(|v| v.get("author"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown Channel"),
    );
    let channel_id = vd
        .and_then(|v| v.get("channelId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let duration_sec = parse_json_f64(vd.and_then(|v| v.get("lengthSeconds")))
        .unwrap_or(0.0)
        .max(0.0);
    let view_count = parse_json_u64(vd.and_then(|v| v.get("viewCount")));
    let is_live = vd
        .and_then(|v| v.get("isLive"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || (vd
            .and_then(|v| v.get("isLiveContent"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && duration_sec <= 0.0);
    let is_music = raw
        .pointer("/microformat/playerMicroformatRenderer/category")
        .and_then(Value::as_str)
        .is_some_and(|c| c.eq_ignore_ascii_case("music"))
        || is_likely_music_video(&title, &channel);

    let mut candidates: Vec<InnerTubeStreamCandidate> = Vec::new();
    for ptr in ["/streamingData/adaptiveFormats", "/streamingData/formats"] {
        if let Some(arr) = raw.pointer(ptr).and_then(Value::as_array) {
            for entry in arr {
                if let Some(cand) = parse_innertube_format_candidate(entry) {
                    candidates.push(cand);
                }
            }
        }
    }

    let hls_manifest_url = raw
        .pointer("/streamingData/hlsManifestUrl")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| (u.starts_with("https://") || u.starts_with("http://")) && !is_tvhtml5_url(u))
        .map(ToString::to_string);

    let mut audio_stream = select_best_innertube_audio(&candidates);
    let mut video_stream = select_best_innertube_video(&candidates, max_video_height);

    // For live streams (or HLS-only IOS responses), route `hlsManifestUrl` directly to `ffmpeg`.
    if let Some(hls_url) = hls_manifest_url {
        if is_live || (audio_stream.is_none() && video_stream.is_none()) {
            let hls_stream = StreamFormat {
                url: hls_url,
                itag: None,
                container: "m3u8".to_string(),
                codec: "hls".to_string(),
                bitrate_kbps: None,
                sample_rate_hz: None,
                width: None,
                height: None,
                fps: None,
                is_audio_only: false,
                is_video_only: false,
            };
            if is_live || audio_stream.is_none() {
                audio_stream = Some(hls_stream.clone());
            }
            if is_live || video_stream.is_none() {
                video_stream = Some(hls_stream);
            }
        }
    }

    if audio_stream.is_none() && video_stream.is_none() {
        return Err(anyhow!(
            "InnerTube /player returned no direct un-ciphered playable streams for '{video_id}'"
        ));
    }

    let mut available_qualities: Vec<u32> = candidates
        .iter()
        .filter(|c| c.vcodec.is_some())
        .filter_map(|c| c.height.filter(|&h| (144..=4320).contains(&h)))
        .collect();
    available_qualities.sort_unstable();
    available_qualities.dedup();
    if available_qualities.is_empty() {
        if let Some(h) = video_stream.as_ref().and_then(|v| v.height).filter(|&h| h >= 144) {
            available_qualities.push(h);
        }
    }

    let thumb_candidates: Vec<(u32, u32, &str)> = vd
        .and_then(|v| v.pointer("/thumbnail/thumbnails"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    let u = t.get("url").and_then(Value::as_str).filter(|s| !s.is_empty())?;
                    let w = parse_json_u32(t.get("width")).unwrap_or(0);
                    let h = parse_json_u32(t.get("height")).unwrap_or(0);
                    Some((w, h, u))
                })
                .collect()
        })
        .unwrap_or_default();
    let thumbnail_url = Some(select_best_16_9_thumbnail(
        &thumb_candidates,
        &video_id,
        is_music,
    ));

    let chapters = vd
        .and_then(|v| v.get("shortDescription"))
        .and_then(Value::as_str)
        .map(|desc| parse_description_chapters(desc, duration_sec))
        .unwrap_or_default();

    let loudness_db = raw
        .pointer("/playerConfig/audioConfig/loudnessDb")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .or_else(|| {
            let selected_itag = audio_stream.as_ref().and_then(|s| s.itag);
            let formats = raw
                .pointer("/streamingData/adaptiveFormats")
                .and_then(Value::as_array)?;
            // Prefer exact per-format loudnessDb for selected audio itag (VISIONOS), else first audio entry.
            formats
                .iter()
                .find(|f| selected_itag.is_some() && parse_json_u32(f.get("itag")) == selected_itag)
                .and_then(|f| f.get("loudnessDb").and_then(Value::as_f64))
                .filter(|v| v.is_finite())
                .or_else(|| {
                    formats
                        .iter()
                        .find_map(|f| f.get("loudnessDb").and_then(Value::as_f64).filter(|v| v.is_finite()))
                })
        })
        .or_else(|| {
            let perceptual = raw
                .pointer("/playerConfig/audioConfig/perceptualLoudnessDb")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())?;
            let target = raw
                .pointer("/playerConfig/audioConfig/loudnessTargetLkfs")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .unwrap_or(-14.0);
            Some(perceptual - target)
        })
        .map(|v| v as f32);

    let mut caption_tracks = Vec::new();
    if let Some(tracks) = raw
        .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
        .and_then(Value::as_array)
    {
        for tr in tracks {
            let Some(base_url) = tr
                .get("baseUrl")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            else {
                continue;
            };
            let Some(lang) = tr
                .get("languageCode")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let is_auto = tr
                .get("kind")
                .and_then(Value::as_str)
                .is_some_and(|k| k.eq_ignore_ascii_case("asr"));
            caption_tracks.push(CaptionTrack {
                lang: lang.to_string(),
                ext: "json3".to_string(),
                url: normalize_timedtext_json3_url(base_url),
                is_auto,
            });
        }
    }

    let caption_tracks = prune_caption_tracks(caption_tracks);

    let mut item = MediaItem::from_youtube(&video_id, title, channel);
    item.channel_id = channel_id;
    item.duration_sec = duration_sec;
    item.thumbnail_url = thumbnail_url;
    item.view_count = view_count;
    item.is_music = is_music;
    item.is_live = is_live;
    item.chapters = chapters.clone();
    item.audio_stream = audio_stream.clone();
    item.video_stream = video_stream.clone();

    Ok(ResolvedMedia {
        item,
        audio_stream,
        video_stream,
        chapters,
        loudness_db,
        caption_tracks,
        available_qualities,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_youtube_url_variants() {
        let u1 = parse_youtube_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1m30s").unwrap();
        assert_eq!(u1.video_id.as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(u1.playlist_id, None);
        assert!(!u1.is_music);
        assert_eq!(u1.start_sec, Some(90));

        let u2 = parse_youtube_url("https://youtu.be/jNQXAC9IVRw?t=12").unwrap();
        assert_eq!(u2.video_id.as_deref(), Some("jNQXAC9IVRw"));
        assert_eq!(u2.start_sec, Some(12));

        let u3 = parse_youtube_url(
            "https://music.youtube.com/watch?v=luXZuPTJ3f8&list=RDAMVMluXZuPTJ3f8",
        )
        .unwrap();
        assert_eq!(u3.video_id.as_deref(), Some("luXZuPTJ3f8"));
        assert_eq!(u3.playlist_id.as_deref(), Some("RDAMVMluXZuPTJ3f8"));
        assert!(u3.is_music);

        let u4 = parse_youtube_url("https://www.youtube.com/playlist?list=PL1234567890abcdef")
            .unwrap();
        assert_eq!(u4.video_id, None);
        assert_eq!(u4.playlist_id.as_deref(), Some("PL1234567890abcdef"));

        let u5 = parse_youtube_url("https://www.youtube.com/shorts/Tr0dWseqmwk").unwrap();
        assert_eq!(u5.video_id.as_deref(), Some("Tr0dWseqmwk"));

        let u6 = parse_youtube_url("youtu.be/Tr0dWseqmwk").unwrap();
        assert_eq!(u6.video_id.as_deref(), Some("Tr0dWseqmwk"));

        // Non-URL search text must return None
        assert!(parse_youtube_url("ambient piano concert").is_none());
        assert!(parse_youtube_url("https://example.com/watch?v=dQw4w9WgXcQ").is_none());
    }

    #[test]
    fn parses_durations_and_views() {
        assert_eq!(parse_duration_text("3:45"), Some(225.0));
        assert_eq!(parse_duration_text("1:02:15"), Some(3735.0));
        assert_eq!(parse_duration_text("invalid"), None);

        assert_eq!(parse_view_count("6.4M views"), Some(6_400_000));
        assert_eq!(parse_view_count("495K plays"), Some(495_000));
        assert_eq!(parse_view_count("1,234,567 views"), Some(1_234_567));
    }

    #[test]
    fn upgrades_lh3_music_thumbnails() {
        let small = "https://lh3.googleusercontent.com/abc123=w60-h60-l90-rj";
        assert_eq!(
            upgrade_thumbnail_url(small),
            "https://lh3.googleusercontent.com/abc123=w544-h544-l90-rj"
        );
    }

    #[test]
    fn selects_true_16_9_thumbnails_and_rejects_4_3_letterbox() {
        // Rejects bare 4:3 hqdefault.jpg & sddefault.jpg when hq720.jpg exists.
        let picked = select_best_16_9_thumbnail(
            &[
                (480, 360, "https://i.ytimg.com/vi/abc12345678/hqdefault.jpg"),
                (640, 480, "https://i.ytimg.com/vi/abc12345678/sddefault.jpg"),
                (720, 404, "https://i.ytimg.com/vi/abc12345678/hq720.jpg"),
            ],
            "abc12345678",
            false,
        );
        assert_eq!(picked, "https://i.ytimg.com/vi/abc12345678/hq720.jpg");

        // Falls back to true 16:9 mqdefault.jpg when only 4:3 candidates exist.
        let fallback = select_best_16_9_thumbnail(
            &[(480, 360, "https://i.ytimg.com/vi/abc12345678/hqdefault.jpg")],
            "abc12345678",
            false,
        );
        assert_eq!(fallback, "https://i.ytimg.com/vi/abc12345678/mqdefault.jpg");

        // Accepts explicit 16:9 server-cropped `?sqp=` thumbnails (e.g. 400x225).
        let cropped = select_best_16_9_thumbnail(
            &[(
                400,
                225,
                "https://i.ytimg.com/vi/abc12345678/hqdefault.jpg?sqp=-oaymwEWCJADEOEB",
            )],
            "abc12345678",
            true,
        );
        assert!(cropped.contains("sqp="));

        // Prefers upgraded square lh3.googleusercontent.com artwork for music.
        let music = select_best_16_9_thumbnail(
            &[(
                120,
                120,
                "https://lh3.googleusercontent.com/xyz=w120-h120-l90-rj",
            )],
            "abc12345678",
            true,
        );
        assert_eq!(
            music,
            "https://lh3.googleusercontent.com/xyz=w544-h544-l90-rj"
        );
    }

    #[test]
    fn parses_web_and_music_innertube_renderers() {
        let web_json = json!({
            "contents": [{
                "videoRenderer": {
                    "videoId": "Tr0dWseqmwk",
                    "title": { "runs": [{ "text": "The Lighthouse | Architecture Film" }] },
                    "ownerText": { "runs": [{
                        "text": "Architecture Channel",
                        "navigationEndpoint": { "browseEndpoint": { "browseId": "UCZ9ctuXPvVOY5WoczvCkVZw" } }
                    }] },
                    "lengthText": { "simpleText": "4:12" },
                    "shortViewCountText": { "simpleText": "48K views" },
                    "publishedTimeText": { "simpleText": "2 months ago" },
                    "channelThumbnailSupportedRenderers": {
                        "channelThumbnailWithLinkRenderer": {
                            "thumbnail": {
                                "thumbnails": [
                                    { "url": "//yt3.ggpht.com/arch-avatar=s68", "width": 68, "height": 68 }
                                ]
                            }
                        }
                    },
                    "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/Tr0dWseqmwk/hq720.jpg", "width": 720 }] }
                }
            }]
        });
        let web_items = parse_web_response_json(&web_json);
        assert_eq!(web_items.len(), 1);
        assert_eq!(web_items[0].id, "Tr0dWseqmwk");
        assert_eq!(web_items[0].duration_sec, 252.0);
        assert_eq!(web_items[0].view_count, Some(48_000));
        assert_eq!(
            web_items[0].channel_avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/arch-avatar=s68")
        );
        assert!(!web_items[0].is_music);

        let music_json = json!({
            "contents": [{
                "musicResponsiveListItemRenderer": {
                    "playlistItemData": { "videoId": "luXZuPTJ3f8" },
                    "flexColumns": [
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Says" }] } } },
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Song • Nils Frahm • Spaces • 8:18" }] } } }
                    ],
                    "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                        { "url": "https://lh3.googleusercontent.com/xyz=w120-h120-l90-rj", "width": 120 }
                    ] } } }
                }
            }]
        });
        let music_items = parse_music_response_json(&music_json);
        assert_eq!(music_items.len(), 1);
        assert_eq!(music_items[0].id, "luXZuPTJ3f8");
        assert_eq!(music_items[0].title, "Says");
        assert_eq!(music_items[0].channel, "Nils Frahm");
        assert_eq!(music_items[0].duration_sec, 498.0);
        assert!(music_items[0].is_music);
        assert!(music_items[0]
            .thumbnail_url
            .as_deref()
            .unwrap()
            .ends_with("=w544-h544-l90-rj"));
    }

    #[test]
    fn extracts_continuation_tokens_from_web_and_web_remix_json() {
        let web_fixture = json!({
            "onResponseReceivedActions": [{
                "appendContinuationItemsAction": {
                    "continuationItems": [{
                        "continuationItemRenderer": {
                            "continuationEndpoint": {
                                "continuationCommand": {
                                    "token": "4qmFsgI_WEB_NEXT_PAGE_TOKEN"
                                }
                            }
                        }
                    }]
                }
            }]
        });
        assert_eq!(
            extract_continuation_token(&web_fixture).as_deref(),
            Some("4qmFsgI_WEB_NEXT_PAGE_TOKEN")
        );

        let remix_fixture = json!({
            "contents": {
                "sectionListRenderer": {
                    "continuations": [{
                        "nextContinuationData": {
                            "continuation": "4qmFsgJ_REMIX_NEXT_TOKEN"
                        }
                    }]
                }
            }
        });
        assert_eq!(
            extract_continuation_token(&remix_fixture).as_deref(),
            Some("4qmFsgJ_REMIX_NEXT_TOKEN")
        );

        assert_eq!(extract_continuation_token(&json!({"contents": []})), None);
    }

    #[test]
    fn parses_modern_lockup_view_model_video_and_skips_playlists() {
        let sample = json!({
            "contents": [
                {
                    "richItemRenderer": {
                        "content": {
                            "lockupViewModel": {
                                "contentId": "RD_PLAYLIST_123",
                                "contentType": "LOCKUP_CONTENT_TYPE_PLAYLIST",
                                "metadata": {
                                    "lockupMetadataViewModel": {
                                        "title": { "content": "Mix Playlist" }
                                    }
                                }
                            }
                        }
                    }
                },
                {
                    "richItemRenderer": {
                        "content": {
                            "lockupViewModel": {
                                "contentId": "gWKPQIDxGqc",
                                "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                                "contentImage": {
                                    "thumbnailViewModel": {
                                        "image": {
                                            "sources": [
                                                { "url": "https://i.ytimg.com/vi/gWKPQIDxGqc/hq720.jpg", "width": 720, "height": 404 }
                                            ]
                                        },
                                        "overlays": [{
                                            "thumbnailBottomOverlayViewModel": {
                                                "badges": [{
                                                    "thumbnailBadgeViewModel": {
                                                        "text": "44:18",
                                                        "badgeStyle": "THUMBNAIL_OVERLAY_BADGE_STYLE_DEFAULT"
                                                    }
                                                }]
                                            }
                                        }]
                                    }
                                },
                                "metadata": {
                                    "lockupMetadataViewModel": {
                                        "title": { "content": "Personalized Home Video" },
                                        "image": {
                                            "decoratedAvatarViewModel": {
                                                "avatar": {
                                                    "avatarViewModel": {
                                                        "image": {
                                                            "sources": [
                                                                { "url": "//yt3.ggpht.com/creator-s68", "width": 68, "height": 68 }
                                                            ]
                                                        }
                                                    }
                                                },
                                                "rendererContext": {
                                                    "commandContext": {
                                                        "onTap": {
                                                            "innertubeCommand": {
                                                                "browseEndpoint": { "browseId": "UC1234567890123456789012" }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        },
                                        "metadata": {
                                            "contentMetadataViewModel": {
                                                "metadataRows": [
                                                    { "metadataParts": [{ "text": { "content": "Creator Studio" } }] },
                                                    { "metadataParts": [
                                                        { "text": { "content": "240K views" } },
                                                        { "text": { "content": "2 days ago" } }
                                                    ] }
                                                ]
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            ]
        });

        let items = parse_web_response_json(&sample);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "gWKPQIDxGqc");
        assert_eq!(items[0].title, "Personalized Home Video");
        assert_eq!(items[0].channel, "Creator Studio");
        assert_eq!(
            items[0].channel_id.as_deref(),
            Some("UC1234567890123456789012")
        );
        assert_eq!(
            items[0].channel_avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/creator-s68")
        );
        assert_eq!(items[0].duration_sec, 2658.0);
        assert_eq!(items[0].view_count, Some(240_000));
        assert_eq!(items[0].published_text.as_deref(), Some("2 days ago"));
        assert_eq!(
            items[0].thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/gWKPQIDxGqc/hq720.jpg")
        );

        // Channel Videos tab lockupViewModel only has 1 metadataRow (`["257K views", "1 day ago"]`);
        // must classify views & published_text cleanly without stuffing "257K views" into `channel`.
        let channel_tab_sample = json!({
            "lockupViewModel": {
                "contentId": "abc12345678",
                "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                "metadata": {
                    "lockupMetadataViewModel": {
                        "title": { "content": "Channel Upload" },
                        "metadata": {
                            "contentMetadataViewModel": {
                                "metadataRows": [{
                                    "metadataParts": [
                                        { "text": { "content": "257K views" } },
                                        { "text": { "content": "1 day ago" } }
                                    ]
                                }]
                            }
                        }
                    }
                }
            }
        });
        let ch_items = parse_web_response_json(&channel_tab_sample);
        assert_eq!(ch_items.len(), 1);
        assert_eq!(ch_items[0].channel, "YouTube");
        assert_eq!(ch_items[0].view_count, Some(257_000));
        assert_eq!(ch_items[0].published_text.as_deref(), Some("1 day ago"));
    }

    #[test]
    fn parses_watch_next_up_next_lockup_compact_renderer_and_continuation() {
        let initial = json!({
            "contents": {
                "twoColumnWatchNextResults": {
                    "secondaryResults": {
                        "secondaryResults": {
                            "results": [
                                {
                                    "lockupViewModel": {
                                        "contentId": "dQw4w9WgXcQ",
                                        "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                                        "metadata": {
                                            "lockupMetadataViewModel": {
                                                "title": { "content": "Seed Video Must Be Excluded" }
                                            }
                                        }
                                    }
                                },
                                {
                                    "lockupViewModel": {
                                        "contentId": "izGwDsrQ1eQ",
                                        "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                                        "contentImage": {
                                            "thumbnailViewModel": {
                                                "image": {
                                                    "sources": [
                                                        { "url": "https://i.ytimg.com/vi/izGwDsrQ1eQ/hqdefault.jpg?sqp=16x9", "width": 336, "height": 188 }
                                                    ]
                                                },
                                                "overlays": [{
                                                    "thumbnailBottomOverlayViewModel": {
                                                        "badges": [{
                                                            "thumbnailBadgeViewModel": {
                                                                "text": "5:01",
                                                                "badgeStyle": "THUMBNAIL_OVERLAY_BADGE_STYLE_DEFAULT"
                                                            }
                                                        }]
                                                    }
                                                }]
                                            }
                                        },
                                        "metadata": {
                                            "lockupMetadataViewModel": {
                                                "title": { "content": "George Michael - Careless Whisper" },
                                                "image": {
                                                    "decoratedAvatarViewModel": {
                                                        "avatar": {
                                                            "avatarViewModel": {
                                                                "image": { "sources": [{ "url": "//yt3.ggpht.com/gm=s88", "width": 88 }] }
                                                            }
                                                        },
                                                        "a11yLabel": "Go to channel George Michael"
                                                    }
                                                },
                                                "metadata": {
                                                    "contentMetadataViewModel": {
                                                        "metadataRows": [
                                                            { "metadataParts": [{ "text": { "content": "George Michael" } }] },
                                                            { "metadataParts": [{ "text": { "content": "1.2B views" } }] }
                                                        ]
                                                    }
                                                }
                                            }
                                        }
                                    }
                                },
                                {
                                    "compactVideoRenderer": {
                                        "videoId": "yPYZpwSpKmA",
                                        "title": { "simpleText": "Rick Astley - Together Forever" },
                                        "longBylineText": { "runs": [{ "text": "Rick Astley" }] },
                                        "thumbnail": {
                                            "thumbnails": [{ "url": "https://i.ytimg.com/vi/yPYZpwSpKmA/hq720.jpg", "width": 720, "height": 404 }]
                                        },
                                        "thumbnailOverlays": [{
                                            "thumbnailOverlayTimeStatusRenderer": {
                                                "text": { "simpleText": "1:03:24" }
                                            }
                                        }],
                                        "viewCountText": { "simpleText": "250M views" }
                                    }
                                },
                                {
                                    "lockupViewModel": {
                                        "contentId": "RDizGwDsrQ1eQ",
                                        "contentType": "LOCKUP_CONTENT_TYPE_PLAYLIST",
                                        "metadata": {
                                            "lockupMetadataViewModel": { "title": { "content": "Mix Playlist Ignored" } }
                                        }
                                    }
                                },
                                {
                                    "continuationItemRenderer": {
                                        "continuationEndpoint": {
                                            "continuationCommand": { "token": "watch-next-cont-2" }
                                        }
                                    }
                                }
                            ]
                        }
                    }
                }
            },
            "engagementPanels": [{
                "engagementPanelSectionListRenderer": {
                    "panelIdentifier": "engagement-panel-comments-section",
                    "content": {
                        "continuationItemRenderer": {
                            "continuationEndpoint": {
                                "continuationCommand": { "token": "COMMENTS-MUST-NOT-LEAK" }
                            }
                        }
                    }
                }
            }]
        });

        let page = parse_watch_next_up_next_json(&initial, "dQw4w9WgXcQ", 20);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.continuation.as_deref(), Some("watch-next-cont-2"));

        assert_eq!(page.items[0].id, "izGwDsrQ1eQ");
        assert_eq!(page.items[0].title, "George Michael - Careless Whisper");
        assert_eq!(page.items[0].channel, "George Michael");
        assert_eq!(page.items[0].duration_sec, 301.0);
        assert_eq!(
            page.items[0].channel_avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/gm=s88")
        );

        assert_eq!(page.items[1].id, "yPYZpwSpKmA");
        assert_eq!(page.items[1].channel, "Rick Astley");
        assert_eq!(page.items[1].duration_sec, 3804.0);
        assert_eq!(page.items[1].view_count, Some(250_000_000));

        // Continuation page (`appendContinuationItemsAction`)
        let cont_page_json = json!({
            "onResponseReceivedEndpoints": [{
                "appendContinuationItemsAction": {
                    "targetId": "watch-next-feed",
                    "continuationItems": [
                        {
                            "compactVideoRenderer": {
                                "videoId": "btPJPFnesV4",
                                "title": { "simpleText": "Survivor - Eye Of The Tiger" },
                                "shortBylineText": { "runs": [{ "text": "Survivor Band" }] },
                                "lengthText": { "simpleText": "4:05" }
                            }
                        },
                        {
                            "continuationItemRenderer": {
                                "continuationEndpoint": {
                                    "continuationCommand": { "token": "watch-next-cont-3" }
                                }
                            }
                        }
                    ]
                }
            }]
        });

        let page2 = parse_watch_next_up_next_json(&cont_page_json, "dQw4w9WgXcQ", 20);
        assert_eq!(page2.items.len(), 1);
        assert_eq!(page2.items[0].id, "btPJPFnesV4");
        assert_eq!(page2.items[0].duration_sec, 245.0);
        assert_eq!(page2.continuation.as_deref(), Some("watch-next-cont-3"));
    }

    #[test]
    fn lazy_continuation_hop_and_watch_filter_params() {
        let empty_with_cont = PagedFeed {
            items: Vec::new(),
            continuation: Some("  cont-hop-1  ".into()),
        };
        assert_eq!(
            should_follow_lazy_continuation(&empty_with_cont),
            Some("cont-hop-1")
        );

        let populated = PagedFeed {
            items: vec![MediaItem::from_youtube("dQw4w9WgXcQ", "Title", "Ch")],
            continuation: Some("cont-page-2".into()),
        };
        assert_eq!(should_follow_lazy_continuation(&populated), None);
        assert_eq!(should_follow_lazy_continuation(&PagedFeed::default()), None);

        assert_eq!(watch_filter_search_spec(0, 0), None);
        assert_eq!(
            watch_filter_search_spec(1, 0).map(|(_, p)| p),
            Some("EgIQAQ%3D%3D")
        );
        assert_eq!(
            watch_filter_search_spec(2, 0).map(|(_, p)| p),
            Some("EgJAAQ%3D%3D")
        );
        assert_eq!(
            watch_filter_search_spec(3, 0).map(|(_, p)| p),
            Some("EgIYAg%3D%3D")
        );
    }

    #[test]
    fn detects_response_logged_in_status_and_extracts_home_filter_chips() {
        let logged_in_resp = json!({
            "responseContext": {
                "serviceTrackingParams": [
                    { "service": "GFEEDBACK", "params": [{ "key": "logged_in", "value": "1" }] }
                ]
            },
            "header": {
                "feedFilterChipBarRenderer": {
                    "contents": [
                        {
                            "chipCloudChipRenderer": {
                                "text": { "runs": [{ "text": "Tất cả" }] }
                            }
                        },
                        {
                            "chipCloudChipRenderer": {
                                "text": { "runs": [{ "text": "Âm nhạc" }] },
                                "navigationEndpoint": {
                                    "continuationCommand": { "token": "tok_music_vi" }
                                }
                            }
                        },
                        {
                            "chipCloudChipRenderer": {
                                "text": { "runs": [{ "text": "Trực tiếp" }] },
                                "navigationEndpoint": {
                                    "continuationCommand": { "token": "tok_live_vi" }
                                }
                            }
                        }
                    ]
                }
            }
        });
        assert_eq!(is_response_logged_in(&logged_in_resp), Some(true));
        let chips = extract_home_filter_chips(&logged_in_resp);
        assert_eq!(chips.get(&1).map(String::as_str), Some("tok_music_vi"));
        assert_eq!(chips.get(&2).map(String::as_str), Some("tok_live_vi"));

        let logged_out_resp = json!({
            "responseContext": {
                "serviceTrackingParams": [
                    { "service": "GFEEDBACK", "params": [{ "key": "logged_in", "value": "0" }] }
                ]
            }
        });
        assert_eq!(is_response_logged_in(&logged_out_resp), Some(false));

        let fallback_logged_out = json!({
            "responseContext": {
                "mainAppWebResponseContext": { "loggedOut": true }
            }
        });
        assert_eq!(is_response_logged_in(&fallback_logged_out), Some(false));
    }

    #[test]
    fn parses_lockup_live_vietnamese_and_music_badges_accurately() {
        let sample = json!({
            "contents": [
                {
                    "lockupViewModel": {
                        "contentId": "liveVid0001",
                        "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                        "contentImage": {
                            "thumbnailViewModel": {
                                "overlays": [{
                                    "thumbnailBottomOverlayViewModel": {
                                        "badges": [{
                                            "thumbnailBadgeViewModel": {
                                                "text": "Trực tiếp",
                                                "badgeStyle": "THUMBNAIL_OVERLAY_BADGE_STYLE_LIVE"
                                            }
                                        }]
                                    }
                                }]
                            }
                        },
                        "metadata": {
                            "lockupMetadataViewModel": {
                                "title": { "content": "Lofi Hip Hop Radio 24/7" },
                                "metadata": {
                                    "contentMetadataViewModel": {
                                        "metadataRows": [
                                            { "metadataParts": [{ "text": { "content": "Lofi Girl" } }] },
                                            { "metadataParts": [{ "text": { "content": "24K đang xem" } }] }
                                        ]
                                    }
                                }
                            }
                        }
                    }
                },
                {
                    "lockupViewModel": {
                        "contentId": "musicVid002",
                        "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                        "contentImage": {
                            "thumbnailViewModel": {
                                "overlays": [{
                                    "thumbnailBottomOverlayViewModel": {
                                        "badges": [{
                                            "thumbnailBadgeViewModel": {
                                                "icon": {
                                                    "sources": [{ "clientResource": { "imageName": "MUSIC" } }]
                                                },
                                                "text": "4:29",
                                                "badgeStyle": "THUMBNAIL_OVERLAY_BADGE_STYLE_DEFAULT"
                                            }
                                        }]
                                    }
                                }]
                            }
                        },
                        "metadata": {
                            "lockupMetadataViewModel": {
                                "title": { "content": "Acoustic Session" },
                                "metadata": {
                                    "contentMetadataViewModel": {
                                        "metadataRows": [
                                            { "metadataParts": [{ "text": { "content": "Studio Artist" } }] }
                                        ]
                                    }
                                }
                            }
                        }
                    }
                }
            ]
        });

        let items = parse_web_response_json(&sample);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "liveVid0001");
        assert!(items[0].is_live, "Vietnamese Trực tiếp + đang xem must set is_live=true");
        assert_eq!(items[0].view_count, Some(24_000));

        assert_eq!(items[1].id, "musicVid002");
        assert!(items[1].is_music, "MUSIC badge icon must set is_music=true");
        assert!(!items[1].is_live);
        assert_eq!(items[1].duration_sec, 269.0);
    }

    #[test]
    fn extracts_playlist_ids_from_all_url_and_bare_formats() {
        assert_eq!(
            extract_playlist_id("https://www.youtube.com/playlist?list=PL1234567890abcdef").as_deref(),
            Some("PL1234567890abcdef")
        );
        assert_eq!(
            extract_playlist_id("https://music.youtube.com/playlist?list=OLAK5uy_k1234567890").as_deref(),
            Some("OLAK5uy_k1234567890")
        );
        assert_eq!(
            extract_playlist_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PLHD44KRu8Ods&index=2").as_deref(),
            Some("PLHD44KRu8Ods")
        );
        assert_eq!(
            extract_playlist_id("https://youtu.be/dQw4w9WgXcQ?list=RDCLAK5uy_n9Fbdw7e6ap-98_A-8JYBmPv64v-Uaq1g").as_deref(),
            Some("RDCLAK5uy_n9Fbdw7e6ap-98_A-8JYBmPv64v-Uaq1g")
        );
        assert_eq!(extract_playlist_id("PLHD44KRu8Ods").as_deref(), Some("PLHD44KRu8Ods"));
        assert_eq!(extract_playlist_id("OLAK5uy_abc123").as_deref(), Some("OLAK5uy_abc123"));
        assert_eq!(extract_playlist_id("UUuAXFkgsw1L7xaCfnd5JJOw").as_deref(), Some("UUuAXFkgsw1L7xaCfnd5JJOw"));
        assert_eq!(extract_playlist_id("LL").as_deref(), Some("LL"));
        assert_eq!(extract_playlist_id("WL").as_deref(), Some("WL"));

        assert_eq!(extract_playlist_id("--exec=bad"), None);
        assert_eq!(extract_playlist_id("PL123 bad"), None);
        assert_eq!(extract_playlist_id("dQw4w9WgXcQ"), None);
        assert_eq!(extract_playlist_id("https://example.com/playlist?list=PL123"), None);
    }

    #[test]
    fn parses_modern_and_legacy_vl_playlist_json_with_continuation_and_cap() {
        let modern_vl = json!({
            "header": {
                "pageHeaderRenderer": {
                    "content": {
                        "pageHeaderViewModel": {
                            "title": { "dynamicTextViewModel": { "text": { "content": "Midnight Lofi &amp; Beats" } } },
                            "heroImage": {
                                "contentPreviewImageViewModel": {
                                    "image": {
                                        "sources": [
                                            { "url": "//i.ytimg.com/pl_c/PLtest/s1.jpg", "width": 240 },
                                            { "url": "https://i.ytimg.com/pl_c/PLtest/s2.jpg", "width": 720 }
                                        ]
                                    }
                                }
                            },
                            "metadata": {
                                "contentMetadataViewModel": {
                                    "metadataRows": [
                                        {
                                            "metadataParts": [{
                                                "avatarStack": {
                                                    "avatarStackViewModel": {
                                                        "text": { "content": "by Lofi Girl" }
                                                    }
                                                }
                                            }]
                                        },
                                        {
                                            "metadataParts": [
                                                { "text": { "content": "Playlist" } },
                                                { "text": { "content": "4,749 videos" } }
                                            ]
                                        }
                                    ]
                                }
                            }
                        }
                    }
                }
            },
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "itemSectionRenderer": {
                                            "contents": [
                                                {
                                                    "lockupViewModel": {
                                                        "contentId": "trackOne001",
                                                        "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                                                        "contentImage": {
                                                            "thumbnailViewModel": {
                                                                "overlays": [{
                                                                    "thumbnailBottomOverlayViewModel": {
                                                                        "badges": [{
                                                                            "thumbnailBadgeViewModel": { "text": "3:42" }
                                                                        }]
                                                                    }
                                                                }]
                                                            }
                                                        },
                                                        "metadata": {
                                                            "lockupMetadataViewModel": {
                                                                "title": { "content": "Track One" },
                                                                "metadata": {
                                                                    "contentMetadataViewModel": {
                                                                        "metadataRows": [{
                                                                            "metadataParts": [{ "text": { "content": "Chillhop" } }]
                                                                        }]
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                },
                                                {
                                                    "playlistVideoRenderer": {
                                                        "videoId": "trackTwo002",
                                                        "title": { "runs": [{ "text": "Track Two" }] },
                                                        "shortBylineText": { "runs": [{ "text": "Nils Frahm" }] },
                                                        "lengthSeconds": "265"
                                                    }
                                                },
                                                {
                                                    "continuationItemViewModel": {
                                                        "continuationCommand": {
                                                            "innertubeCommand": {
                                                                "continuationCommand": { "token": "vl-cont-page-2" }
                                                            }
                                                        }
                                                    }
                                                }
                                            ]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });

        let page = parse_youtube_playlist_page_json("PLtest", &modern_vl, true);
        assert_eq!(page.playlist_id, "PLtest");
        assert_eq!(page.title, "Midnight Lofi & Beats");
        assert_eq!(page.author.as_deref(), Some("Lofi Girl"));
        assert_eq!(
            page.thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/pl_c/PLtest/s2.jpg")
        );
        assert_eq!(page.total_count_text.as_deref(), Some("4,749 videos"));
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].id, "trackOne001");
        assert_eq!(page.items[0].duration_sec, 222.0);
        assert!(page.items[0].is_music);
        assert_eq!(page.items[1].id, "trackTwo002");
        assert_eq!(page.items[1].duration_sec, 265.0);
        assert_eq!(page.continuation.as_deref(), Some("vl-cont-page-2"));

        // Verify cap enforcement in merge_playlist_page (e.g. cap = 1)
        let mut capped = ResolvedPlaylistPage {
            playlist_id: "PLtest".into(),
            ..Default::default()
        };
        let mut seen = HashSet::new();
        merge_playlist_page(&mut capped, page, &mut seen, 1);
        assert_eq!(capped.items.len(), 1);
        assert_eq!(capped.continuation.as_deref(), Some("vl-cont-page-2"));
    }

    #[test]
    fn parses_android_vr_player_json_formats_qualities_loudness_and_captions() {
        let sample = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": {
                "videoId": "dQw4w9WgXcQ",
                "title": "Rick Astley - Never Gonna Give You Up (Official Video)",
                "author": "Rick Astley",
                "channelId": "UCuAXFkgsw1L7xaCfnd5JJOw",
                "lengthSeconds": "213",
                "viewCount": "1844573124",
                "shortDescription": "0:00 Intro\n0:42 Chorus\n2:15 Bridge",
                "thumbnail": {
                    "thumbnails": [
                        { "url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg", "width": 480, "height": 360 },
                        { "url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg", "width": 1280, "height": 720 }
                    ]
                }
            },
            "playerConfig": {
                "audioConfig": { "loudnessDb": 0.99 }
            },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 313,
                        "url": "https://rr1.googlevideo.com/videoplayback?expire=1900000000&c=ANDROID_VR&id=313",
                        "mimeType": "video/webm; codecs=\"vp9\"",
                        "bitrate": 18076636,
                        "averageBitrate": 13466333,
                        "width": 3840,
                        "height": 2160,
                        "fps": 25
                    },
                    {
                        "itag": 137,
                        "url": "https://rr1.googlevideo.com/videoplayback?expire=1900000000&c=ANDROID_VR&id=137",
                        "mimeType": "video/mp4; codecs=\"avc1.640028\"",
                        "bitrate": 4334157,
                        "averageBitrate": 3038377,
                        "width": 1920,
                        "height": 1080,
                        "fps": 60
                    },
                    {
                        "itag": 399,
                        "url": "https://rr1.googlevideo.com/videoplayback?expire=1900000000&c=ANDROID_VR&id=399",
                        "mimeType": "video/mp4; codecs=\"av01.0.08M.08\"",
                        "bitrate": 1594543,
                        "width": 1920,
                        "height": 1080,
                        "fps": 60
                    },
                    {
                        "itag": 136,
                        "url": "https://rr1.googlevideo.com/videoplayback?expire=1900000000&c=ANDROID_VR&id=136",
                        "mimeType": "video/mp4; codecs=\"avc1.4D401F\"",
                        "bitrate": 1058310,
                        "width": 1280,
                        "height": 720,
                        "fps": 30
                    },
                    {
                        "itag": 134,
                        "signatureCipher": "s=encrypted&url=https%3A%2F%2Fexample.com",
                        "mimeType": "video/mp4; codecs=\"avc1.4D401E\"",
                        "width": 640,
                        "height": 360
                    },
                    {
                        "itag": 140,
                        "url": "https://rr1.googlevideo.com/videoplayback?expire=1900000000&c=ANDROID_VR&id=140",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 130677,
                        "averageBitrate": 129502,
                        "audioSampleRate": "44100"
                    },
                    {
                        "itag": 251,
                        "url": "https://rr1.googlevideo.com/videoplayback?expire=1900000000&c=ANDROID_VR&id=251",
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "bitrate": 136544,
                        "averageBitrate": 128930,
                        "audioSampleRate": "48000"
                    },
                    {
                        "itag": 251,
                        "url": "https://rr1.googlevideo.com/videoplayback?expire=1900000000&c=TVHTML5&id=bad",
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "bitrate": 500000,
                        "audioSampleRate": "48000"
                    }
                ],
                "formats": [
                    {
                        "itag": 18,
                        "url": "https://rr1.googlevideo.com/videoplayback?expire=1900000000&c=ANDROID_VR&id=18",
                        "mimeType": "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
                        "bitrate": 500000,
                        "width": 640,
                        "height": 360,
                        "fps": 25
                    }
                ]
            },
            "captions": {
                "playerCaptionsTracklistRenderer": {
                    "captionTracks": [
                        {
                            "baseUrl": "https://www.youtube.com/api/timedtext?v=dQw4w9WgXcQ&sparams=ip,ipbits,expire&lang=en&fmt=srv3",
                            "languageCode": "en"
                        },
                        {
                            "baseUrl": "https://www.youtube.com/api/timedtext?v=dQw4w9WgXcQ&lang=en&kind=asr",
                            "languageCode": "en",
                            "kind": "asr"
                        }
                    ]
                }
            }
        });

        // Default auto (1080p H.264 preferred over 4K VP9 / 1080p AV1 for hardware decode)
        let resolved = parse_innertube_player_json(&sample, "dQw4w9WgXcQ", Some(1080)).unwrap();
        assert_eq!(resolved.item.id, "dQw4w9WgXcQ");
        assert_eq!(resolved.item.channel, "Rick Astley");
        assert_eq!(resolved.item.duration_sec, 213.0);
        assert_eq!(resolved.item.view_count, Some(1_844_573_124));
        assert!(resolved.item.is_music);
        assert_eq!(resolved.loudness_db, Some(0.99));
        assert_eq!(resolved.available_qualities, vec![360, 720, 1080, 2160]);
        assert_eq!(resolved.chapters.len(), 3);
        assert_eq!(resolved.chapters[0].title, "Intro");
        assert_eq!(resolved.chapters[2].end_sec, 213.0);

        // Best audio must be Opus itag 251 (and never the c=TVHTML5 URL!)
        let audio = resolved.audio_stream.as_ref().unwrap();
        assert_eq!(audio.itag, Some(251));
        assert_eq!(audio.codec, "opus");
        assert_eq!(audio.container, "webm");
        assert_eq!(audio.bitrate_kbps, Some(129));
        assert_eq!(audio.sample_rate_hz, Some(48_000));
        assert!(!audio.url.contains("c=TVHTML5"));

        // Best video at 1080p cap must be H.264 itag 137
        let video = resolved.video_stream.as_ref().unwrap();
        assert_eq!(video.itag, Some(137));
        assert_eq!(video.codec, "avc1.640028");
        assert_eq!(video.width, Some(1920));
        assert_eq!(video.height, Some(1080));
        assert_eq!(video.fps, Some(60.0));

        // Explicit 720p cap selects 720p H.264 itag 136
        let hd720 = parse_innertube_player_json(&sample, "dQw4w9WgXcQ", Some(720)).unwrap();
        assert_eq!(hd720.video_stream.as_ref().unwrap().itag, Some(136));
        assert_eq!(hd720.video_stream.as_ref().unwrap().height, Some(720));

        // Explicit 4K (2160p) selects 4K itag 313
        let uhd4k = parse_innertube_player_json(&sample, "dQw4w9WgXcQ", Some(2160)).unwrap();
        assert_eq!(uhd4k.video_stream.as_ref().unwrap().itag, Some(313));
        assert_eq!(uhd4k.video_stream.as_ref().unwrap().height, Some(2160));

        // Captions normalized to fmt=json3 without disturbing signed sparams commas
        assert_eq!(resolved.caption_tracks.len(), 2);
        assert_eq!(resolved.caption_tracks[0].ext, "json3");
        assert!(!resolved.caption_tracks[0].is_auto);
        assert!(resolved.caption_tracks[0].url.contains("sparams=ip,ipbits,expire"));
        assert!(resolved.caption_tracks[0].url.ends_with("&fmt=json3"));
        assert!(!resolved.caption_tracks[0].url.contains("fmt=srv3"));
        assert!(resolved.caption_tracks[1].is_auto);
        assert!(resolved.caption_tracks[1].url.ends_with("&fmt=json3"));
    }

    #[test]
    fn innertube_player_rejects_non_ok_status_cipher_only_and_stale_expiry() {
        for status in ["LOGIN_REQUIRED", "AGE_CHECK_REQUIRED", "UNPLAYABLE", "ERROR"] {
            let payload = json!({
                "playabilityStatus": { "status": status, "reason": "Sign in to confirm your age" }
            });
            assert!(
                parse_innertube_player_json(&payload, "dQw4w9WgXcQ", Some(1080)).is_err(),
                "status {status} must trigger yt-dlp fallback"
            );
        }

        // Cipher-only streams (no direct url) must also trigger fallback
        let cipher_only = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "videoId": "dQw4w9WgXcQ", "title": "Test", "author": "Ch" },
            "streamingData": {
                "adaptiveFormats": [{
                    "itag": 251,
                    "signatureCipher": "s=abc&sp=sig&url=https%3A%2F%2Fexample.com",
                    "mimeType": "audio/webm; codecs=\"opus\""
                }]
            }
        });
        assert!(parse_innertube_player_json(&cipher_only, "dQw4w9WgXcQ", Some(1080)).is_err());

        // URL expire= extraction & 5-minute safety margin freshness check
        let u = "https://rr1.googlevideo.com/videoplayback?id=1&expire=1796668657&c=ANDROID_VR";
        assert_eq!(extract_stream_url_expiry(u), Some(1_796_668_657));
        assert!(is_stream_url_fresh(u, 1_796_668_000, 300)); // 657s left > 300s
        assert!(!is_stream_url_fresh(u, 1_796_668_400, 300)); // 257s left <= 300s
        assert!(!is_stream_url_fresh(u, 1_796_668_657, 300)); // exact expiry
        assert!(is_stream_url_fresh("https://example.com/static.mp3", 1_796_668_657, 300));

        // HLS manifest `/expire/<ts>/` path extraction & IOS live HLS parsing
        let hls = "https://manifest.googlevideo.com/api/manifest/hls_variant/expire/1796673545/id/abc/file/index.m3u8";
        assert_eq!(extract_stream_url_expiry(hls), Some(1_796_673_545));
        let live_ios = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": {
                "videoId": "liveVid0001",
                "title": "Lofi 24/7 Live Radio",
                "author": "Lofi Girl",
                "lengthSeconds": "0",
                "isLive": true,
                "isLiveContent": true
            },
            "streamingData": {
                "hlsManifestUrl": hls
            }
        });
        let live_res = parse_innertube_player_json(&live_ios, "liveVid0001", Some(1080)).unwrap();
        assert!(live_res.item.is_live);
        assert_eq!(live_res.audio_stream.as_ref().unwrap().url, hls);
        assert_eq!(live_res.audio_stream.as_ref().unwrap().container, "m3u8");
        assert_eq!(live_res.video_stream.as_ref().unwrap().url, hls);
    }

    #[test]
    fn parses_web_remix_music_playlist_shelf_and_handles_empty_vs_error_playlists() {
        let ytm_pl = json!({
            "header": {
                "musicResponsiveHeaderRenderer": {
                    "title": { "runs": [{ "text": "Midnight Acoustic Mix" }] },
                    "straplineTextOne": { "runs": [{ "text": "My Library" }] },
                    "secondSubtitle": { "runs": [{ "text": "18 songs • 1 hour" }] },
                    "thumbnail": {
                        "musicThumbnailRenderer": {
                            "thumbnail": {
                                "thumbnails": [{ "url": "https://lh3.googleusercontent.com/pl-cover", "width": 544, "height": 544 }]
                            }
                        }
                    }
                }
            },
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "secondaryContents": {
                        "sectionListRenderer": {
                            "contents": [
                                {
                                    "musicPlaylistShelfRenderer": {
                                        "contents": [{
                                            "musicResponsiveListItemRenderer": {
                                                "playlistItemData": { "videoId": "ytmSong0001" },
                                                "flexColumns": [
                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Nuvole Bianche" }] } } },
                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Ludovico Einaudi" }] } } }
                                                ],
                                                "fixedColumns": [
                                                    { "musicResponsiveListItemFixedColumnRenderer": { "text": { "runs": [{ "text": "5:57" }] } } }
                                                ]
                                            }
                                        }],
                                        "continuations": [{
                                            "nextContinuationData": { "continuation": "ytm-next-tok" }
                                        }]
                                    }
                                },
                                {
                                    "musicCarouselShelfRenderer": {
                                        "contents": [{
                                            "musicResponsiveListItemRenderer": {
                                                "playlistItemData": { "videoId": "recIgnore01" },
                                                "flexColumns": [
                                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Unrelated Suggestion" }] } } }
                                                ]
                                            }
                                        }]
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });

        let parsed = parse_youtube_playlist_page_json("PLytm123", &ytm_pl, true);
        assert!(!has_playlist_error_alert(&ytm_pl));
        assert_eq!(parsed.title, "Midnight Acoustic Mix");
        assert_eq!(parsed.author.as_deref(), Some("My Library"));
        assert_eq!(parsed.total_count_text.as_deref(), Some("18 songs"));
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].id, "ytmSong0001");
        assert_eq!(parsed.items[0].title, "Nuvole Bianche");
        assert_eq!(parsed.items[0].duration_sec, 357.0);
        assert!(parsed.items[0].is_music);
        assert_eq!(parsed.continuation.as_deref(), Some("ytm-next-tok"));

        // Valid empty playlist (real header, 0 items, no error alert) vs non-existent error alert
        let empty_ok = json!({
            "header": {
                "pageHeaderRenderer": {
                    "content": {
                        "pageHeaderViewModel": {
                            "title": { "dynamicTextViewModel": { "text": { "content": "Empty Saved Queue" } } }
                        }
                    }
                }
            }
        });
        assert!(!has_playlist_error_alert(&empty_ok));
        let empty_parsed = parse_youtube_playlist_page_json("PLempty", &empty_ok, false);
        assert_eq!(empty_parsed.title, "Empty Saved Queue");
        assert!(empty_parsed.items.is_empty());

        let err_pl = json!({
            "alerts": [{
                "alertRenderer": {
                    "type": "ERROR",
                    "text": { "simpleText": "The playlist does not exist." }
                }
            }]
        });
        assert!(has_playlist_error_alert(&err_pl));
    }

    #[test]
    fn parses_visitor_data_and_gvs_past_64kb_reachability_probe_rules() {
        let vd_json = json!({
            "responseContext": {
                "visitorData": "Cgszb09qVFpjQVFhNCiB5r25BjIKCgJWTiIEGgAgHA%3D%3D"
            }
        });
        assert_eq!(
            parse_visitor_data_json(&vd_json).as_deref(),
            Some("Cgszb09qVFpjQVFhNCiB5r25BjIKCgJWTiIEGgAgHA%3D%3D")
        );
        assert_eq!(parse_visitor_data_json(&json!({})), None);

        // Normal audio/video stream (>132KB or unknown clen) MUST probe open-ended strictly past 64 KB
        let big_url = "https://rr1.googlevideo.com/videoplayback?clen=4605080&c=IOS&itag=251";
        assert_eq!(build_gvs_reachability_range(big_url), "bytes=131072-");
        let unknown_url = "https://rr1.googlevideo.com/videoplayback?c=ANDROID_VR&itag=251";
        assert_eq!(build_gvs_reachability_range(unknown_url), "bytes=131072-");
        // Tiny stream (<132KB) uses open-ended bytes=0- fallback
        let tiny_url = "https://rr1.googlevideo.com/videoplayback?clen=42000&c=IOS&itag=251";
        assert_eq!(build_gvs_reachability_range(tiny_url), "bytes=0-");

        // Probe gating rules: ALL direct streams (including Tier-1 VISIONOS) MUST be probed; HLS skips
        let visionos_url = "https://rr1.googlevideo.com/videoplayback?clen=4605080&c=VISIONOS&itag=251";
        let hls_url = "https://manifest.googlevideo.com/api/manifest/hls_variant/expire/1796673545/index.m3u8";
        assert!(stream_url_needs_reachability_probe(visionos_url, true));
        assert!(stream_url_needs_reachability_probe(visionos_url, false));
        assert!(stream_url_needs_reachability_probe(big_url, true));
        assert!(stream_url_needs_reachability_probe(unknown_url, true));
        assert!(!stream_url_needs_reachability_probe(hls_url, false));
        assert!(!stream_url_needs_reachability_probe(hls_url, true));

        // Verify VISIONOS client context embeds visitorData cleanly
        let ctx = InnerTubeClient::visionos_context(Some("vd_tok_123"));
        assert_eq!(ctx.pointer("/client/clientName").and_then(Value::as_str), Some("VISIONOS"));
        assert_eq!(ctx.pointer("/client/clientVersion").and_then(Value::as_str), Some("1.02"));
        assert_eq!(ctx.pointer("/client/visitorData").and_then(Value::as_str), Some("vd_tok_123"));

        // Verify invalidate_visitor_data clears cached token synchronously
        let client = InnerTubeClient::new();
        *client.visitor_data_cache.write() = Some(("poisoned_vd".to_string(), Instant::now()));
        assert!(client.visitor_data_cache.read().is_some());
        client.invalidate_visitor_data();
        assert!(client.visitor_data_cache.read().is_none());
    }

    #[test]
    fn search_sort_params_maps_server_and_client_sorts() {
        assert_eq!(search_sort_params(SearchSort::Relevance), "EgIQAQ%3D%3D");
        assert_eq!(search_sort_params(SearchSort::UploadDate), "CAISAhAB");
        assert_eq!(search_sort_params(SearchSort::ViewCount), "CAMSAhAB");
        assert_eq!(search_sort_params(SearchSort::DurationDesc), "EgIQAQ%3D%3D");
        assert_eq!(search_sort_params(SearchSort::DurationAsc), "EgIQAQ%3D%3D");
    }

    #[test]
    fn extracts_channel_sort_tokens_from_2026_chip_bar_and_legacy_feed_filter_bar() {
        // 1. Modern 2026 YouTube `chipBarViewModel.chips[].chipViewModel`
        let modern_2026 = json!({
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "selected": true,
                            "content": {
                                "richGridRenderer": {
                                    "header": {
                                        "chipBarViewModel": {
                                            "chips": [
                                                {
                                                    "chipViewModel": {
                                                        "text": "Latest",
                                                        "selected": true,
                                                        "tapCommand": {
                                                            "innertubeCommand": {
                                                                "continuationCommand": { "token": "tok-latest-2026" }
                                                            }
                                                        }
                                                    }
                                                },
                                                {
                                                    "chipViewModel": {
                                                        "text": "Popular",
                                                        "selected": false,
                                                        "tapCommand": {
                                                            "innertubeCommand": {
                                                                "continuationCommand": { "token": "tok-popular-2026" }
                                                            }
                                                        }
                                                    }
                                                },
                                                {
                                                    "chipViewModel": {
                                                        "text": "Oldest",
                                                        "selected": false,
                                                        "tapCommand": {
                                                            "innertubeCommand": {
                                                                "continuationCommand": { "token": "tok-oldest-2026" }
                                                            }
                                                        }
                                                    }
                                                }
                                            ]
                                        }
                                    }
                                }
                            }
                        }
                    }]
                }
            }
        });
        let tokens = extract_channel_sort_tokens(&modern_2026);
        assert_eq!(
            tokens.get(&ChannelVideoSort::Latest).map(String::as_str),
            Some("tok-latest-2026")
        );
        assert_eq!(
            tokens.get(&ChannelVideoSort::Popular).map(String::as_str),
            Some("tok-popular-2026")
        );
        assert_eq!(
            tokens.get(&ChannelVideoSort::Oldest).map(String::as_str),
            Some("tok-oldest-2026")
        );

        // 2. Legacy `feedFilterChipBarRenderer.contents[].chipCloudChipRenderer`
        let legacy = json!({
            "richGridRenderer": {
                "header": {
                    "feedFilterChipBarRenderer": {
                        "contents": [
                            {
                                "chipCloudChipRenderer": {
                                    "text": { "simpleText": "Latest" },
                                    "isSelected": true
                                }
                            },
                            {
                                "chipCloudChipRenderer": {
                                    "text": { "runs": [{ "text": "Popular" }] },
                                    "navigationEndpoint": {
                                        "continuationCommand": { "token": "tok-popular-legacy" }
                                    }
                                }
                            },
                            {
                                "chipCloudChipRenderer": {
                                    "text": { "simpleText": "Oldest" },
                                    "navigationEndpoint": {
                                        "continuationCommand": { "token": "tok-oldest-legacy" }
                                    }
                                }
                            }
                        ]
                    }
                }
            }
        });
        let legacy_tokens = extract_channel_sort_tokens(&legacy);
        assert_eq!(legacy_tokens.get(&ChannelVideoSort::Latest), None);
        assert_eq!(
            legacy_tokens.get(&ChannelVideoSort::Popular).map(String::as_str),
            Some("tok-popular-legacy")
        );
        assert_eq!(
            legacy_tokens.get(&ChannelVideoSort::Oldest).map(String::as_str),
            Some("tok-oldest-legacy")
        );

        // 3. Vietnamese labels
        let vi = json!({
            "chipBarViewModel": {
                "chips": [
                    {
                        "chipViewModel": {
                            "text": "Mới nhất",
                            "tapCommand": { "innertubeCommand": { "continuationCommand": { "token": "tok-vi-latest" } } }
                        }
                    },
                    {
                        "chipViewModel": {
                            "text": "Phổ biến",
                            "tapCommand": { "innertubeCommand": { "continuationCommand": { "token": "tok-vi-popular" } } }
                        }
                    },
                    {
                        "chipViewModel": {
                            "text": "Cũ nhất",
                            "tapCommand": { "innertubeCommand": { "continuationCommand": { "token": "tok-vi-oldest" } } }
                        }
                    }
                ]
            }
        });
        let vi_tokens = extract_channel_sort_tokens(&vi);
        assert_eq!(
            vi_tokens.get(&ChannelVideoSort::Popular).map(String::as_str),
            Some("tok-vi-popular")
        );
        assert_eq!(
            vi_tokens.get(&ChannelVideoSort::Oldest).map(String::as_str),
            Some("tok-vi-oldest")
        );

        // 4. Localized non-EN/VI 3-chip positional fallback inside `richGridRenderer`
        let jp = json!({
            "richGridRenderer": {
                "header": {
                    "chipBarViewModel": {
                        "chips": [
                            { "chipViewModel": { "text": "最新", "selected": true } },
                            {
                                "chipViewModel": {
                                    "text": "人気",
                                    "tapCommand": { "innertubeCommand": { "continuationCommand": { "token": "tok-jp-pop" } } }
                                }
                            },
                            {
                                "chipViewModel": {
                                    "text": "古い順",
                                    "tapCommand": { "innertubeCommand": { "continuationCommand": { "token": "tok-jp-old" } } }
                                }
                            }
                        ]
                    }
                }
            }
        });
        let jp_tokens = extract_channel_sort_tokens(&jp);
        assert_eq!(
            jp_tokens.get(&ChannelVideoSort::Popular).map(String::as_str),
            Some("tok-jp-pop")
        );
        assert_eq!(
            jp_tokens.get(&ChannelVideoSort::Oldest).map(String::as_str),
            Some("tok-jp-old")
        );

        // 5. Category bar (`All`, `Shorts`, `Live`) must NOT be misclassified as sort chips
        let categories = json!({
            "chipBarViewModel": {
                "chips": [
                    { "chipViewModel": { "text": "All", "tapCommand": { "continuationCommand": { "token": "cat-all" } } } },
                    { "chipViewModel": { "text": "Shorts", "tapCommand": { "continuationCommand": { "token": "cat-shorts" } } } },
                    { "chipViewModel": { "text": "Live", "tapCommand": { "continuationCommand": { "token": "cat-live" } } } }
                ]
            }
        });
        assert!(extract_channel_sort_tokens(&categories).is_empty());

        // 6. Tiny channel without chips
        assert!(extract_channel_sort_tokens(&json!({})).is_empty());
    }

    #[test]
    fn channel_sort_fallback_orders_popular_by_views_and_oldest_by_reverse() {
        let mut a = MediaItem::from_youtube("aaaaaaaaaaa", "Newest Low", "Ch");
        a.view_count = Some(1_200);
        let mut b = MediaItem::from_youtube("bbbbbbbbbbb", "Mid Viral", "Ch");
        b.view_count = Some(9_500_000);
        let mut c = MediaItem::from_youtube("ccccccccccc", "Oldest Unknown", "Ch");
        c.view_count = None;

        let mut popular = vec![a.clone(), b.clone(), c.clone()];
        apply_channel_sort_fallback(&mut popular, ChannelVideoSort::Popular);
        let pop_ids: Vec<&str> = popular.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(pop_ids, vec!["bbbbbbbbbbb", "aaaaaaaaaaa", "ccccccccccc"]);

        let mut oldest = vec![a.clone(), b.clone(), c.clone()];
        apply_channel_sort_fallback(&mut oldest, ChannelVideoSort::Oldest);
        let old_ids: Vec<&str> = oldest.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(old_ids, vec!["ccccccccccc", "bbbbbbbbbbb", "aaaaaaaaaaa"]);

        let mut latest = vec![a, b, c];
        apply_channel_sort_fallback(&mut latest, ChannelVideoSort::Latest);
        let lat_ids: Vec<&str> = latest.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(lat_ids, vec!["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"]);
    }
}
