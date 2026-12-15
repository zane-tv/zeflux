use crate::auth::{AuthManager, YOUTUBE_MUSIC_ORIGIN, YOUTUBE_ORIGIN};
use crate::http::{
    is_valid_channel_id, is_valid_playlist_id, read_bounded_json, MAX_RESPONSE_BYTES,
};
use crate::innertube::{
    extract_continuation_token, is_response_logged_in, is_valid_video_id, parse_duration_text,
    parse_music_response_json, parse_web_response_json, select_best_16_9_thumbnail, UpNextPage,
};
use crate::text::sanitize_display_text;
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use parking_lot::RwLock as SyncRwLock;
use reqwest::header::HeaderMap;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tracing::debug;
use zeflux_core::{ChannelSubscription, MediaItem};

const YT_WEB_BROWSE_URL: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YT_GUIDE_URL: &str = "https://www.youtube.com/youtubei/v1/guide?prettyPrint=false";
const YT_MUSIC_BROWSE_URL: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YT_MUSIC_NEXT_URL: &str = "https://music.youtube.com/youtubei/v1/next?prettyPrint=false";
const YT_LIKE_URL: &str = "https://www.youtube.com/youtubei/v1/like/like?prettyPrint=false";
const YT_REMOVELIKE_URL: &str =
    "https://www.youtube.com/youtubei/v1/like/removelike?prettyPrint=false";
const YT_SUBSCRIBE_URL: &str =
    "https://www.youtube.com/youtubei/v1/subscription/subscribe?prettyPrint=false";
const YT_UNSUBSCRIBE_URL: &str =
    "https://www.youtube.com/youtubei/v1/subscription/unsubscribe?prettyPrint=false";
const YT_EDIT_PLAYLIST_URL: &str =
    "https://www.youtube.com/youtubei/v1/browse/edit_playlist?prettyPrint=false";
const YT_PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";

/// Item inside the Smart Subscription Inbox with local seen status and Shorts classification.
#[derive(Clone, Debug, PartialEq)]
pub struct InboxItem {
    pub item: MediaItem,
    pub is_seen: bool,
    pub is_short: bool,
}

/// Remote YouTube / YouTube Music playlist summary synced from the user's account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemotePlaylist {
    pub id: String,
    pub title: String,
    pub item_count: Option<usize>,
    pub thumbnail_url: Option<String>,
    pub is_music: bool,
}

/// Detect whether a YouTube item is a Short (`duration <= 61s` when non-live, `#shorts` tag,
/// or a `/shorts/` URL hint).
pub fn is_youtube_short(item: &MediaItem, url_hint: Option<&str>) -> bool {
    if let Some(url) = url_hint {
        if url.to_ascii_lowercase().contains("/shorts/") {
            return true;
        }
    }
    if item.title.to_ascii_lowercase().contains("#shorts") {
        return true;
    }
    !item.is_live && item.duration_sec > 0.0 && item.duration_sec <= 61.0
}

/// Classify raw subscription items into `InboxItem`s, filtering Shorts when `filter_shorts == true`
/// and attaching per-account `is_seen` state.
pub fn filter_inbox_items(
    items: Vec<MediaItem>,
    seen_ids: &HashSet<String>,
    filter_shorts: bool,
) -> Vec<InboxItem> {
    items
        .into_iter()
        .filter_map(|item| {
            let is_short = is_youtube_short(&item, None);
            if filter_shorts && is_short {
                return None;
            }
            let is_seen = seen_ids.contains(&item.id);
            Some(InboxItem {
                item,
                is_seen,
                is_short,
            })
        })
        .collect()
}

/// Parse YouTube Music `/youtubei/v1/next` (`playlistId = RDAMVM<video_id>` or continuation)
/// into a paginated `UpNextPage` with `nextRadioContinuationData` / `nextContinuationData`
/// (falling back to `seed:<last_id>` if items exist so infinite scroll never stalls).
pub fn parse_music_radio_up_next_json(
    root: &Value,
    seed_video_id: &str,
    limit: usize,
) -> UpNextPage {
    let items = parse_radio_next_json(root, seed_video_id, limit);
    let continuation = extract_radio_continuation_token(root)
        .or_else(|| items.last().map(|m| format!("seed:{}", m.id)));
    UpNextPage {
        items,
        continuation,
    }
}

fn extract_radio_continuation_token(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            for ptr in [
                "/nextRadioContinuationData/continuation",
                "/nextContinuationData/continuation",
                "/continuationItemRenderer/continuationEndpoint/continuationCommand/token",
            ] {
                if let Some(tok) = val
                    .pointer(ptr)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return Some(tok.to_string());
                }
            }
            map.values().find_map(extract_radio_continuation_token)
        }
        Value::Array(arr) => arr.iter().find_map(extract_radio_continuation_token),
        _ => None,
    }
}

/// Parse YouTube Music `/youtubei/v1/next` (`playlistId = RDAMVM<video_id>`) JSON
/// into an auto-mix radio queue of `MediaItem`s (excluding the seed video itself).
pub fn parse_radio_next_json(root: &Value, seed_video_id: &str, limit: usize) -> Vec<MediaItem> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(seed_video_id.to_string());
    collect_radio_panel_items(root, &mut items, &mut seen, limit.max(1));
    items
}

fn collect_radio_panel_items(
    val: &Value,
    out: &mut Vec<MediaItem>,
    seen: &mut HashSet<String>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(renderer) = map.get("playlistPanelVideoRenderer") {
                if let Some(item) = extract_panel_video_renderer(renderer) {
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                        if out.len() >= limit {
                            return;
                        }
                    }
                }
            }
            for child in map.values() {
                collect_radio_panel_items(child, out, seen, limit);
                if out.len() >= limit {
                    return;
                }
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_radio_panel_items(child, out, seen, limit);
                if out.len() >= limit {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn extract_panel_video_renderer(r: &Value) -> Option<MediaItem> {
    let video_id = r.get("videoId")?.as_str()?.trim();
    if !is_valid_video_id(video_id) {
        return None;
    }

    let title = extract_runs_text(r.get("title")?)?;
    if title.is_empty() {
        return None;
    }

    let byline = r
        .get("shortBylineText")
        .or_else(|| r.get("longBylineText"));
    let raw_channel = byline
        .and_then(extract_runs_text)
        .map(|s| s.split('•').next().unwrap_or(&s).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "YouTube Music".to_string());

    let channel_id = byline.and_then(extract_channel_id);
    let duration_sec = r
        .get("lengthText")
        .and_then(extract_runs_text)
        .and_then(|s| parse_duration_text(&s))
        .unwrap_or(0.0);

    let thumb_candidates: Vec<(u32, u32, &str)> = r
        .pointer("/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    let url = t.get("url")?.as_str()?;
                    let w = t.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let h = t.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                    Some((w, h, url))
                })
                .collect()
        })
        .unwrap_or_default();

    let thumbnail_url = Some(select_best_16_9_thumbnail(
        &thumb_candidates,
        video_id,
        true,
    ));

    let mut item = MediaItem::from_youtube(
        video_id,
        sanitize_display_text(&title),
        sanitize_display_text(&raw_channel),
    );
    item.channel_id = channel_id;
    item.duration_sec = duration_sec;
    item.thumbnail_url = thumbnail_url;
    item.is_music = true;
    Some(item)
}

/// Parse remote user playlists from InnerTube `FEplaylist_aggregation` or `FEmusic_liked_playlists`.
pub fn parse_remote_playlists_json(root: &Value, is_music: bool) -> Vec<RemotePlaylist> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    collect_remote_playlists(root, is_music, &mut out, &mut seen);
    out
}

fn collect_remote_playlists(
    val: &Value,
    is_music: bool,
    out: &mut Vec<RemotePlaylist>,
    seen: &mut HashSet<String>,
) {
    match val {
        Value::Object(map) => {
            for key in ["gridPlaylistRenderer", "playlistRenderer"] {
                if let Some(r) = map.get(key) {
                    if let Some(pl) = extract_web_playlist(r, is_music) {
                        if seen.insert(pl.id.clone()) {
                            out.push(pl);
                        }
                    }
                }
            }
            if let Some(lvm) = map.get("lockupViewModel") {
                if let Some(pl) = extract_lockup_playlist(lvm, is_music) {
                    if seen.insert(pl.id.clone()) {
                        out.push(pl);
                    }
                }
            }
            if let Some(r) = map.get("musicTwoRowItemRenderer") {
                if let Some(pl) = extract_music_playlist(r) {
                    if seen.insert(pl.id.clone()) {
                        out.push(pl);
                    }
                }
            }
            for child in map.values() {
                collect_remote_playlists(child, is_music, out, seen);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_remote_playlists(child, is_music, out, seen);
            }
        }
        _ => {}
    }
}

fn extract_web_playlist(r: &Value, is_music: bool) -> Option<RemotePlaylist> {
    let id = r.get("playlistId")?.as_str()?.trim().to_string();
    if id.is_empty() {
        return None;
    }
    let title = sanitize_display_text(&extract_runs_text(r.get("title")?)?);
    if title.is_empty() {
        return None;
    }
    let item_count = r
        .get("videoCountText")
        .or_else(|| r.get("videoCountShortText"))
        .and_then(extract_runs_text)
        .and_then(|s| {
            s.split_whitespace()
                .next()
                .and_then(|tok| tok.replace(',', "").parse::<usize>().ok())
        });
    let thumbnail_url = r
        .pointer("/thumbnail/thumbnails")
        .or_else(|| r.pointer("/thumbnails/0/thumbnails"))
        .and_then(Value::as_array)
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .and_then(normalize_https_url);

    Some(RemotePlaylist {
        id,
        title,
        item_count,
        thumbnail_url,
        is_music,
    })
}

fn clean_playlist_browse_id(raw: &str, require_vl_or_prefix: bool) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("UC") || trimmed.starts_with("FE") {
        return None;
    }
    let has_vl = trimmed.starts_with("VL");
    let stripped = trimmed.strip_prefix("VL").unwrap_or(trimmed).trim();
    if !is_valid_playlist_id(stripped) {
        return None;
    }
    if require_vl_or_prefix && !has_vl {
        let is_known = stripped.starts_with("PL")
            || stripped.starts_with("OLAK5uy_")
            || stripped.starts_with("RD")
            || stripped.starts_with("UU")
            || stripped.starts_with("FL")
            || stripped.starts_with("LP")
            || stripped.starts_with("EL")
            || matches!(stripped, "LL" | "WL" | "LM" | "SE");
        if !is_known {
            return None;
        }
    }
    Some(stripped.to_string())
}

fn find_playlist_id_in_commands(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(pid) = val
                .pointer("/watchEndpoint/playlistId")
                .and_then(Value::as_str)
                .and_then(|s| clean_playlist_browse_id(s, false))
            {
                return Some(pid);
            }
            if let Some(bid) = val
                .pointer("/browseEndpoint/browseId")
                .and_then(Value::as_str)
                .and_then(|s| clean_playlist_browse_id(s, true))
            {
                return Some(bid);
            }
            map.values().find_map(find_playlist_id_in_commands)
        }
        Value::Array(arr) => arr.iter().find_map(find_playlist_id_in_commands),
        _ => None,
    }
}

fn extract_lockup_playlist_id(lvm: &Value) -> Option<String> {
    // 1. Direct tap command on the lockup card (watchEndpoint.playlistId -> browseEndpoint.browseId)
    if let Some(pid) = lvm
        .pointer("/rendererContext/commandContext/onTap/innertubeCommand/watchEndpoint/playlistId")
        .and_then(Value::as_str)
        .and_then(|s| clean_playlist_browse_id(s, false))
    {
        return Some(pid);
    }
    if let Some(bid) = lvm
        .pointer("/rendererContext/commandContext/onTap/innertubeCommand/browseEndpoint/browseId")
        .and_then(Value::as_str)
        .and_then(|s| clean_playlist_browse_id(s, true))
    {
        return Some(bid);
    }

    // 2. Metadata commandRuns ("View full playlist" -> browseEndpoint.browseId "VL..." or watchEndpoint.playlistId)
    if let Some(meta) = lvm.pointer("/metadata/lockupMetadataViewModel") {
        if let Some(found) = find_playlist_id_in_commands(meta) {
            return Some(found);
        }
    }

    // 3. Any nested command under rendererContext
    if let Some(ctx) = lvm.get("rendererContext") {
        if let Some(found) = find_playlist_id_in_commands(ctx) {
            return Some(found);
        }
    }

    // 4. Fallback to contentId (stripped of "VL")
    lvm.get("contentId")
        .and_then(Value::as_str)
        .and_then(|s| clean_playlist_browse_id(s, false))
}

/// Extract a modern 2026 `lockupViewModel` playlist card from `FEplaylist_aggregation`
/// (`contentType == "LOCKUP_CONTENT_TYPE_PLAYLIST"` or `collectionThumbnailViewModel`).
fn extract_lockup_playlist(lvm: &Value, is_music: bool) -> Option<RemotePlaylist> {
    let is_playlist_type = lvm
        .get("contentType")
        .and_then(Value::as_str)
        .is_some_and(|ct| ct == "LOCKUP_CONTENT_TYPE_PLAYLIST")
        || lvm.pointer("/contentImage/collectionThumbnailViewModel").is_some();
    if !is_playlist_type {
        return None;
    }

    let id = extract_lockup_playlist_id(lvm)?;

    let meta = lvm.pointer("/metadata/lockupMetadataViewModel")?;
    let title = meta
        .pointer("/title/content")
        .and_then(Value::as_str)
        .map(sanitize_display_text)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            meta.get("title")
                .and_then(extract_runs_text)
                .map(|s| sanitize_display_text(&s))
                .filter(|s| !s.is_empty())
        })?;

    let thumbnail_url = lvm
        .pointer("/contentImage/collectionThumbnailViewModel/primaryThumbnail/thumbnailViewModel/image/sources")
        .or_else(|| lvm.pointer("/contentImage/thumbnailViewModel/image/sources"))
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let url = s.get("url").and_then(Value::as_str).and_then(normalize_https_url)?;
                    let w = s.get("width").and_then(Value::as_u64).unwrap_or(0);
                    Some((w, url))
                })
                .max_by_key(|(w, _)| *w)
                .map(|(_, url)| url)
        });

    let item_count = lvm
        .pointer("/contentImage")
        .and_then(extract_lockup_playlist_item_count);

    let effective_music = is_music
        || id.starts_with("OLAK5uy_")
        || id.starts_with("RDCLAK")
        || id == "LM";

    Some(RemotePlaylist {
        id,
        title,
        item_count,
        thumbnail_url,
        is_music: effective_music,
    })
}

fn extract_lockup_playlist_item_count(val: &Value) -> Option<usize> {
    match val {
        Value::Object(map) => {
            if let Some(txt) = map
                .get("thumbnailBadgeViewModel")
                .and_then(|b| b.get("text"))
                .and_then(Value::as_str)
            {
                let parsed = txt
                    .split_whitespace()
                    .next()
                    .and_then(|tok| tok.replace(',', "").parse::<usize>().ok());
                if parsed.is_some() {
                    return parsed;
                }
            }
            map.values().find_map(extract_lockup_playlist_item_count)
        }
        Value::Array(arr) => arr.iter().find_map(extract_lockup_playlist_item_count),
        _ => None,
    }
}

fn normalize_https_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("//") {
        Some(format!("https:{trimmed}"))
    } else if trimmed.starts_with("https://") {
        Some(trimmed.to_string())
    } else {
        trimmed
            .strip_prefix("http://")
            .map(|rest| format!("https://{rest}"))
    }
}

fn extract_music_playlist(r: &Value) -> Option<RemotePlaylist> {
    let bid = r
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)?;
    let id = bid.strip_prefix("VL").unwrap_or(bid).trim().to_string();
    if id.is_empty() || (!bid.starts_with("VL") && !id.starts_with("PL") && !id.starts_with("LM")) {
        return None;
    }
    let title = sanitize_display_text(&extract_runs_text(r.get("title")?)?);
    if title.is_empty() {
        return None;
    }
    let thumbnail_url = r
        .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .map(str::to_string);

    Some(RemotePlaylist {
        id,
        title,
        item_count: None,
        thumbnail_url,
        is_music: true,
    })
}

fn normalize_avatar_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("https://{rest}")
    } else if trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        return None;
    };
    Some(normalized)
}

/// Parse subscribed channels from InnerTube `/youtubei/v1/guide` JSON
/// (`guideSubscriptionsSectionRenderer` -> `guideEntryRenderer`), preserving YouTube's
/// live/activity order, real `https://` avatars, and `unread` / live badges while excluding
/// non-subscription Explore topic channels (Music/Gaming/Sports).
pub fn parse_guide_subscriptions_json(root: &Value) -> Vec<ChannelSubscription> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let now = Utc::now().timestamp();
    collect_guide_subscriptions_sections(root, now, &mut out, &mut seen);
    out
}

fn collect_guide_subscriptions_sections(
    val: &Value,
    now: i64,
    out: &mut Vec<ChannelSubscription>,
    seen: &mut HashSet<String>,
) {
    match val {
        Value::Object(map) => {
            if let Some(section) = map.get("guideSubscriptionsSectionRenderer") {
                collect_guide_subscriptions(section, now, out, seen);
                return;
            }
            for child in map.values() {
                collect_guide_subscriptions_sections(child, now, out, seen);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_guide_subscriptions_sections(child, now, out, seen);
            }
        }
        _ => {}
    }
}

fn collect_guide_subscriptions(
    val: &Value,
    now: i64,
    out: &mut Vec<ChannelSubscription>,
    seen: &mut HashSet<String>,
) {
    match val {
        Value::Object(map) => {
            if let Some(r) = map.get("guideEntryRenderer") {
                if let Some(sub) = extract_guide_subscription(r, now) {
                    if seen.insert(sub.channel_id.clone()) {
                        out.push(sub);
                    }
                }
            }
            for child in map.values() {
                collect_guide_subscriptions(child, now, out, seen);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_guide_subscriptions(child, now, out, seen);
            }
        }
        _ => {}
    }
}

fn extract_guide_subscription(r: &Value, now: i64) -> Option<ChannelSubscription> {
    let channel_id = r
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    if !channel_id.starts_with("UC") || channel_id.len() < 12 {
        return None;
    }

    let name = r
        .get("formattedTitle")
        .and_then(extract_runs_text)
        .map(|s| sanitize_display_text(&s))
        .filter(|s| !s.is_empty())?;

    let handle = r
        .pointer("/navigationEndpoint/browseEndpoint/canonicalBaseUrl")
        .and_then(Value::as_str)
        .map(|s| s.trim_start_matches('/').to_string())
        .filter(|s| s.starts_with('@'));

    let avatar_url = r
        .pointer("/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .and_then(normalize_avatar_url);

    let is_new_content = r
        .get("presentationStyle")
        .and_then(Value::as_str)
        .is_some_and(|s| s.contains("NEW_CONTENT"));
    let is_live = r
        .pointer("/badges/liveBroadcasting")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    Some(ChannelSubscription {
        channel_id,
        name,
        handle,
        avatar_url,
        subscribed_at: now,
        unread: is_new_content || is_live,
    })
}

/// Merge `/guide` subscriptions (activity/live-ordered with `unread` flags) with `FEchannels`
/// (complete list), placing `unread == true` & active guide channels FIRST and normalizing
/// `subscribed_at` descending so SQLite persistence preserves activity-first order.
pub fn merge_guide_and_channel_subscriptions(
    guide: Vec<ChannelSubscription>,
    all: Vec<ChannelSubscription>,
) -> Vec<ChannelSubscription> {
    use std::collections::HashMap;

    let mut by_id_all: HashMap<String, ChannelSubscription> = HashMap::with_capacity(all.len());
    for sub in &all {
        by_id_all.insert(sub.channel_id.clone(), sub.clone());
    }

    let mut unread_first = Vec::new();
    let mut guide_rest = Vec::new();
    let mut seen = HashSet::new();

    for mut sub in guide {
        if !seen.insert(sub.channel_id.clone()) {
            continue;
        }
        if let Some(extra) = by_id_all.get(&sub.channel_id) {
            if sub.avatar_url.is_none() {
                sub.avatar_url = extra.avatar_url.clone();
            }
            if sub.handle.is_none() {
                sub.handle = extra.handle.clone();
            }
        }
        if sub.unread {
            unread_first.push(sub);
        } else {
            guide_rest.push(sub);
        }
    }

    let mut remaining = Vec::new();
    for sub in all {
        if seen.insert(sub.channel_id.clone()) {
            remaining.push(sub);
        }
    }

    let mut merged = Vec::with_capacity(unread_first.len() + guide_rest.len() + remaining.len());
    merged.extend(unread_first);
    merged.extend(guide_rest);
    merged.extend(remaining);

    // Assign descending timestamps so SQLite queries ordered by `subscribed_at DESC`
    // preserve exact activity-first ordering across restarts.
    let base_ts = Utc::now().timestamp();
    for (idx, sub) in merged.iter_mut().enumerate() {
        sub.subscribed_at = base_ts.saturating_sub(idx as i64);
    }

    merged
}

/// Parse subscribed channels from InnerTube `FEchannels` JSON into `Vec<ChannelSubscription>`.
pub fn parse_account_subscriptions_json(root: &Value) -> Vec<ChannelSubscription> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let now = Utc::now().timestamp();
    collect_channel_subscriptions(root, now, &mut out, &mut seen);
    out
}

fn collect_channel_subscriptions(
    val: &Value,
    now: i64,
    out: &mut Vec<ChannelSubscription>,
    seen: &mut HashSet<String>,
) {
    match val {
        Value::Object(map) => {
            for key in ["channelRenderer", "gridChannelRenderer"] {
                if let Some(r) = map.get(key) {
                    if let Some(sub) = extract_channel_subscription(r, now) {
                        if seen.insert(sub.channel_id.clone()) {
                            out.push(sub);
                        }
                    }
                }
            }
            for child in map.values() {
                collect_channel_subscriptions(child, now, out, seen);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_channel_subscriptions(child, now, out, seen);
            }
        }
        _ => {}
    }
}

fn extract_channel_subscription(r: &Value, now: i64) -> Option<ChannelSubscription> {
    let channel_id = r
        .get("channelId")
        .and_then(Value::as_str)
        .or_else(|| {
            r.pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(Value::as_str)
        })?
        .trim()
        .to_string();
    if channel_id.is_empty() {
        return None;
    }
    let name = sanitize_display_text(&extract_runs_text(r.get("title")?)?);
    if name.is_empty() {
        return None;
    }
    let handle = r
        .pointer("/navigationEndpoint/browseEndpoint/canonicalBaseUrl")
        .and_then(Value::as_str)
        .map(|s| s.trim_start_matches('/').to_string())
        .filter(|s| s.starts_with('@'));
    let avatar_url = r
        .pointer("/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .and_then(normalize_avatar_url);

    Some(ChannelSubscription {
        channel_id,
        name,
        handle,
        avatar_url,
        subscribed_at: now,
        unread: false,
    })
}

fn extract_runs_text(val: &Value) -> Option<String> {
    if let Some(s) = val.get("simpleText").and_then(Value::as_str) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(runs) = val.get("runs").and_then(Value::as_array) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(Value::as_str))
            .collect();
        let trimmed = joined.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn extract_channel_id(val: &Value) -> Option<String> {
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

const SYNC_WEB_CLIENT_NAME_ID: &str = "1";
const SYNC_WEB_CLIENT_VERSION: &str = "2.20260401.00.00";
const SYNC_WEB_REMIX_CLIENT_NAME_ID: &str = "67";
const SYNC_WEB_REMIX_CLIENT_VERSION: &str = "1.20260401.01.00";

/// Authenticated YouTube / YouTube Music Two-Way Sync, Auto-Radio & Smart Inbox client.
#[derive(Clone)]
pub struct AccountSyncClient {
    http: Client,
    locale_hl: Arc<SyncRwLock<String>>,
}

impl AccountSyncClient {
    pub fn new(http: Client) -> Self {
        Self {
            http,
            locale_hl: Arc::new(SyncRwLock::new("en".to_string())),
        }
    }

    pub fn set_locale_hl(&self, hl: &str) {
        let clean = hl.trim();
        if !clean.is_empty() {
            *self.locale_hl.write() = clean.to_string();
        }
    }

    fn web_context(&self) -> Value {
        json!({
            "client": {
                "clientName": "WEB",
                "clientVersion": SYNC_WEB_CLIENT_VERSION,
                "hl": self.locale_hl.read().as_str()
            }
        })
    }

    fn web_remix_context(&self) -> Value {
        json!({
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": SYNC_WEB_REMIX_CLIENT_VERSION,
                "hl": self.locale_hl.read().as_str()
            }
        })
    }

    /// Fetch a curated YouTube Music Auto-Mix / Start Radio queue (`RDAMVM<video_id>`).
    /// Works both signed-in (personalized) and anonymous.
    pub async fn fetch_radio_queue(
        &self,
        video_id: &str,
        limit: usize,
        auth: Option<&AuthManager>,
    ) -> Result<Vec<MediaItem>> {
        Ok(self
            .fetch_radio_up_next(video_id, None, limit, auth)
            .await?
            .items)
    }

    /// Fetch paginated YouTube Music Auto-Mix recommendations (`RDAMVM<video_id>` or
    /// `nextRadioContinuationData` / `seed:<vid>` continuation).
    pub async fn fetch_radio_up_next(
        &self,
        video_id: &str,
        continuation: Option<&str>,
        limit: usize,
        auth: Option<&AuthManager>,
    ) -> Result<UpNextPage> {
        let effective_limit = limit.clamp(1, 50);
        let seed_vid = video_id.trim();

        let (body, exclude_id) = match continuation.map(str::trim).filter(|s| !s.is_empty()) {
            Some(tok) => {
                if let Some(next_seed) = tok.strip_prefix("seed:") {
                    let clean_seed = next_seed.trim();
                    if !is_valid_video_id(clean_seed) {
                        return Ok(UpNextPage::default());
                    }
                    (
                        json!({
                            "context": self.web_remix_context(),
                            "videoId": clean_seed,
                            "playlistId": format!("RDAMVM{clean_seed}"),
                            "isAudioOnly": true
                        }),
                        clean_seed.to_string(),
                    )
                } else {
                    (
                        json!({
                            "context": self.web_remix_context(),
                            "continuation": tok,
                            "isAudioOnly": true
                        }),
                        seed_vid.to_string(),
                    )
                }
            }
            None => {
                if !is_valid_video_id(seed_vid) {
                    return Ok(UpNextPage::default());
                }
                (
                    json!({
                        "context": self.web_remix_context(),
                        "videoId": seed_vid,
                        "playlistId": format!("RDAMVM{seed_vid}"),
                        "isAudioOnly": true
                    }),
                    seed_vid.to_string(),
                )
            }
        };

        let mut headers = auth
            .map(|a| a.auth_headers_for_origin(YOUTUBE_MUSIC_ORIGIN))
            .unwrap_or_default();
        let had_auth = !headers.is_empty();

        for attempt in 0..2 {
            let resp = self
                .http
                .post(YT_MUSIC_NEXT_URL)
                .header("Origin", YOUTUBE_MUSIC_ORIGIN)
                .header("Referer", "https://music.youtube.com/")
                .header("X-YouTube-Client-Name", SYNC_WEB_REMIX_CLIENT_NAME_ID)
                .header("X-YouTube-Client-Version", SYNC_WEB_REMIX_CLIENT_VERSION)
                .headers(headers.clone())
                .json(&body)
                .send()
                .await
                .context("InnerTube WEB_REMIX next radio request failed")?;

            if !resp.status().is_success() {
                return Err(anyhow!(
                    "InnerTube WEB_REMIX next radio returned status {}",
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
                .context("InnerTube WEB_REMIX next radio JSON decode failed")?;

            if let Some(a) = auth {
                if had_auth {
                    match is_response_logged_in(&val) {
                        Some(true) => a.set_session_expired(false),
                        Some(false) if attempt == 0 => {
                            if matches!(a.try_refresh_active_browser_session().await, Ok(true)) {
                                headers = a.auth_headers_for_origin(YOUTUBE_MUSIC_ORIGIN);
                                if !headers.is_empty() {
                                    continue;
                                }
                            } else {
                                a.set_session_expired(true);
                            }
                        }
                        Some(false) => a.set_session_expired(true),
                        None => {}
                    }
                }
            }

            return Ok(parse_music_radio_up_next_json(
                &val,
                &exclude_id,
                effective_limit,
            ));
        }

        unreachable!("fetch_radio_up_next loop always returns")
    }

    async fn browse_web_auth(
        &self,
        browse_id: &str,
        headers: HeaderMap,
    ) -> Result<Value> {
        let body = json!({
            "context": self.web_context(),
            "browseId": browse_id
        });
        let resp = self
            .http
            .post(YT_WEB_BROWSE_URL)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .header("X-YouTube-Client-Name", SYNC_WEB_CLIENT_NAME_ID)
            .header("X-YouTube-Client-Version", SYNC_WEB_CLIENT_VERSION)
            .headers(headers)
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
            .with_context(|| format!("InnerTube WEB browse {browse_id} JSON decode failed"))
    }

    async fn browse_music_auth(
        &self,
        browse_id: &str,
        headers: HeaderMap,
    ) -> Result<Value> {
        let body = json!({
            "context": self.web_remix_context(),
            "browseId": browse_id
        });
        let resp = self
            .http
            .post(YT_MUSIC_BROWSE_URL)
            .header("Origin", YOUTUBE_MUSIC_ORIGIN)
            .header("Referer", "https://music.youtube.com/")
            .header("X-YouTube-Client-Name", SYNC_WEB_REMIX_CLIENT_NAME_ID)
            .header("X-YouTube-Client-Version", SYNC_WEB_REMIX_CLIENT_VERSION)
            .headers(headers)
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

        read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .with_context(|| format!("InnerTube WEB_REMIX browse {browse_id} JSON decode failed"))
    }

    async fn browse_web_continuation_auth(
        &self,
        continuation: &str,
        headers: HeaderMap,
    ) -> Result<Value> {
        let body = json!({
            "context": self.web_context(),
            "continuation": continuation
        });
        let resp = self
            .http
            .post(YT_WEB_BROWSE_URL)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .header("X-YouTube-Client-Name", SYNC_WEB_CLIENT_NAME_ID)
            .header("X-YouTube-Client-Version", SYNC_WEB_CLIENT_VERSION)
            .headers(headers)
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB continuation browse failed")?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB continuation browse returned status {}",
                resp.status()
            ));
        }

        read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB continuation browse JSON decode failed")
    }

    /// Fetch chronological uploads from subscribed channels (`FEsubscriptions`),
    /// optionally filtering out Shorts (`duration <= 61s` or `/shorts/`), and tagging
    /// local mark-as-watched state from `ZefluxStore::list_seen_video_ids`.
    pub async fn fetch_subscription_inbox(
        &self,
        auth: &AuthManager,
        filter_shorts: bool,
    ) -> Result<Vec<InboxItem>> {
        Ok(self
            .fetch_subscription_inbox_paged(auth, filter_shorts, None)
            .await?
            .0)
    }

    /// Paginated Smart Subscription Inbox (`FEsubscriptions` + InnerTube continuation token).
    pub async fn fetch_subscription_inbox_paged(
        &self,
        auth: &AuthManager,
        filter_shorts: bool,
        continuation: Option<&str>,
    ) -> Result<(Vec<InboxItem>, Option<String>)> {
        let headers = auth.auth_headers_for_origin(YOUTUBE_ORIGIN);
        if headers.is_empty() {
            return Ok((Vec::new(), None));
        }

        let val = match continuation.map(str::trim).filter(|s| !s.is_empty()) {
            Some(tok) => self.browse_web_continuation_auth(tok, headers).await?,
            None => self.browse_web_auth("FEsubscriptions", headers).await?,
        };
        let next_token = extract_continuation_token(&val);
        let raw_items = parse_web_response_json(&val);

        let seen_ids: HashSet<String> = auth
            .active_account()
            .and_then(|a| auth.store().list_seen_video_ids(&a.id).ok())
            .unwrap_or_default()
            .into_iter()
            .collect();

        Ok((
            filter_inbox_items(raw_items, &seen_ids, filter_shorts),
            next_token,
        ))
    }

    /// Fetch the user's YouTube Watch Later playlist (`VLWL`).
    pub async fn fetch_watch_later(&self, auth: &AuthManager) -> Result<Vec<MediaItem>> {
        let headers = auth.auth_headers_for_origin(YOUTUBE_ORIGIN);
        if headers.is_empty() {
            return Ok(Vec::new());
        }
        let val = self.browse_web_auth("VLWL", headers).await?;
        Ok(parse_web_response_json(&val))
    }

    /// Fetch the user's YouTube Music Liked Songs (`VLLM`).
    pub async fn fetch_liked_music(&self, auth: &AuthManager) -> Result<Vec<MediaItem>> {
        let headers = auth.auth_headers_for_origin(YOUTUBE_MUSIC_ORIGIN);
        if headers.is_empty() {
            return Ok(Vec::new());
        }
        let val = self.browse_music_auth("VLLM", headers).await?;
        Ok(parse_music_response_json(&val))
    }

    /// Fetch the user's YouTube and YouTube Music playlists.
    pub async fn fetch_user_playlists(&self, auth: &AuthManager) -> Result<Vec<RemotePlaylist>> {
        let web_headers = auth.auth_headers_for_origin(YOUTUBE_ORIGIN);
        let music_headers = auth.auth_headers_for_origin(YOUTUBE_MUSIC_ORIGIN);
        if web_headers.is_empty() && music_headers.is_empty() {
            return Ok(Vec::new());
        }

        let (web_res, music_res) = tokio::join!(
            self.browse_web_auth("FEplaylist_aggregation", web_headers),
            self.browse_music_auth("FEmusic_liked_playlists", music_headers)
        );

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        if let Ok(val) = web_res {
            for pl in parse_remote_playlists_json(&val, false) {
                if seen.insert(pl.id.clone()) {
                    out.push(pl);
                }
            }
        }
        if let Ok(val) = music_res {
            for pl in parse_remote_playlists_json(&val, true) {
                if seen.insert(pl.id.clone()) {
                    out.push(pl);
                }
            }
        }
        Ok(out)
    }

    async fn fetch_guide_auth(&self, headers: HeaderMap) -> Result<Value> {
        let body = json!({
            "context": self.web_context()
        });
        let resp = self
            .http
            .post(YT_GUIDE_URL)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .headers(headers)
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB /guide request failed")?;
        if !resp.status().is_success() {
            return Err(anyhow!(
                "InnerTube WEB /guide returned status {}",
                resp.status()
            ));
        }
        read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB /guide JSON decode failed")
    }

    /// Fetch the signed-in account's YouTube channel subscriptions by merging `/youtubei/v1/guide`
    /// (activity/live-ordered with real `https://` avatars and `unread` badges) with `FEchannels`
    /// (complete list).
    pub async fn fetch_account_subscriptions(
        &self,
        auth: &AuthManager,
    ) -> Result<Vec<ChannelSubscription>> {
        let headers = auth.auth_headers_for_origin(YOUTUBE_ORIGIN);
        if headers.is_empty() {
            return Ok(Vec::new());
        }

        let (guide_res, channels_res) = tokio::join!(
            self.fetch_guide_auth(headers.clone()),
            self.browse_web_auth("FEchannels", headers)
        );

        let guide_subs = guide_res
            .map(|v| parse_guide_subscriptions_json(&v))
            .unwrap_or_default();
        let all_subs = channels_res
            .map(|v| parse_account_subscriptions_json(&v))
            .unwrap_or_default();

        Ok(merge_guide_and_channel_subscriptions(guide_subs, all_subs))
    }

    /// Two-way like / remove-like action. Clean no-op (`Ok(false)`) when Incognito or signed out.
    pub async fn set_like_status(
        &self,
        auth: &AuthManager,
        video_id: &str,
        liked: bool,
    ) -> Result<bool> {
        if auth.is_incognito() || !is_valid_video_id(video_id) {
            return Ok(false);
        }
        let headers = auth.auth_headers_for_origin(YOUTUBE_ORIGIN);
        if headers.is_empty() {
            return Ok(false);
        }
        let endpoint = if liked { YT_LIKE_URL } else { YT_REMOVELIKE_URL };
        let body = json!({
            "context": self.web_context(),
            "target": { "videoId": video_id }
        });

        let resp = self
            .http
            .post(endpoint)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .headers(headers)
            .json(&body)
            .send()
            .await
            .context("InnerTube like status request failed")?;
        Ok(resp.status().is_success())
    }

    /// Two-way subscribe / unsubscribe action. Clean no-op (`Ok(false)`) when Incognito or signed out.
    pub async fn set_subscription(
        &self,
        auth: &AuthManager,
        channel_id: &str,
        subscribed: bool,
    ) -> Result<bool> {
        let cid = channel_id.trim();
        if auth.is_incognito() || !is_valid_channel_id(cid) {
            return Ok(false);
        }
        let headers = auth.auth_headers_for_origin(YOUTUBE_ORIGIN);
        if headers.is_empty() {
            return Ok(false);
        }
        let endpoint = if subscribed {
            YT_SUBSCRIBE_URL
        } else {
            YT_UNSUBSCRIBE_URL
        };
        let body = json!({
            "context": self.web_context(),
            "channelIds": [cid]
        });

        let resp = self
            .http
            .post(endpoint)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .headers(headers)
            .json(&body)
            .send()
            .await
            .context("InnerTube subscription request failed")?;
        Ok(resp.status().is_success())
    }

    /// Two-way add video to a YouTube playlist. Clean no-op (`Ok(false)`) when Incognito or signed out.
    pub async fn add_to_youtube_playlist(
        &self,
        auth: &AuthManager,
        playlist_id: &str,
        video_id: &str,
    ) -> Result<bool> {
        let pid = playlist_id.trim();
        if auth.is_incognito() || !is_valid_playlist_id(pid) || !is_valid_video_id(video_id) {
            return Ok(false);
        }
        let headers = auth.auth_headers_for_origin(YOUTUBE_ORIGIN);
        if headers.is_empty() {
            return Ok(false);
        }
        let body = json!({
            "context": self.web_context(),
            "playlistId": pid,
            "actions": [{
                "addedVideoId": video_id,
                "action": "ACTION_ADD_VIDEO"
            }]
        });

        let resp = self
            .http
            .post(YT_EDIT_PLAYLIST_URL)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .headers(headers)
            .json(&body)
            .send()
            .await
            .context("InnerTube edit_playlist request failed")?;
        Ok(resp.status().is_success())
    }

    /// Cross-Device Resume watchtime report. Strictly no-op (`Ok(false)`) when Incognito,
    /// signed out, or `AppSettings.two_way_sync_history == false`.
    pub async fn report_playback_progress(
        &self,
        auth: &AuthManager,
        video_id: &str,
        position_sec: f64,
        duration_sec: f64,
    ) -> Result<bool> {
        if auth.is_incognito() || !is_valid_video_id(video_id) || position_sec < 1.0 {
            return Ok(false);
        }
        if let Ok(settings) = auth.store().load_app_settings() {
            if !settings.two_way_sync_history {
                return Ok(false);
            }
        }
        let headers = auth.auth_headers_for_origin(YOUTUBE_ORIGIN);
        if headers.is_empty() {
            return Ok(false);
        }

        // Fetch playbackTracking.videostatsWatchtimeUrl via authenticated player endpoint.
        let player_body = json!({
            "context": self.web_context(),
            "videoId": video_id
        });
        let player_resp = self
            .http
            .post(YT_PLAYER_URL)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .headers(headers.clone())
            .timeout(Duration::from_secs(6))
            .json(&player_body)
            .send()
            .await
            .context("InnerTube player tracking fetch failed")?;

        if !player_resp.status().is_success() {
            return Ok(false);
        }

        let val: Value = read_bounded_json(player_resp, MAX_RESPONSE_BYTES)
            .await
            .unwrap_or(Value::Null);
        let Some(base_url) = val
            .pointer("/playbackTracking/videostatsWatchtimeUrl/baseUrl")
            .and_then(Value::as_str)
        else {
            debug!("No videostatsWatchtimeUrl present for {video_id}");
            return Ok(false);
        };

        let clamped_pos = if duration_sec > 0.0 {
            position_sec.clamp(0.0, duration_sec)
        } else {
            position_sec.max(0.0)
        };
        let sep = if base_url.contains('?') { '&' } else { '?' };
        let ping_url = format!(
            "{base_url}{sep}st={clamped_pos:.1}&et={clamped_pos:.1}&cmt={clamped_pos:.1}&len={:.1}&state=paused&final=1",
            duration_sec.max(clamped_pos)
        );

        let ping = self
            .http
            .get(&ping_url)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .headers(headers)
            .timeout(Duration::from_secs(5))
            .send()
            .await;

        Ok(ping.map(|r| r.status().is_success()).unwrap_or(false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_youtube_shorts_and_tracks_seen_state() {
        let mut short_item = MediaItem::from_youtube("shortVid001", "Quick Clip", "Creator");
        short_item.duration_sec = 45.0;

        let mut tagged_short = MediaItem::from_youtube("shortVid002", "Demo #Shorts", "Creator");
        tagged_short.duration_sec = 0.0;

        let mut full_video =
            MediaItem::from_youtube("longVid0001", "Full Documentary", "Documentary Channel");
        full_video.duration_sec = 1820.0;

        let mut live_stream = MediaItem::from_youtube("liveVid0001", "Live Concert", "Studio");
        live_stream.is_live = true;
        live_stream.duration_sec = 0.0;

        assert!(is_youtube_short(&short_item, None));
        assert!(is_youtube_short(&tagged_short, None));
        assert!(is_youtube_short(
            &full_video,
            Some("https://www.youtube.com/shorts/longVid0001")
        ));
        assert!(!is_youtube_short(&full_video, None));
        assert!(!is_youtube_short(&live_stream, None));

        let mut seen = HashSet::new();
        seen.insert("longVid0001".to_string());

        let filtered = filter_inbox_items(
            vec![
                short_item.clone(),
                tagged_short.clone(),
                full_video.clone(),
                live_stream.clone(),
            ],
            &seen,
            true,
        );
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].item.id, "longVid0001");
        assert!(filtered[0].is_seen);
        assert!(!filtered[0].is_short);
        assert_eq!(filtered[1].item.id, "liveVid0001");
        assert!(!filtered[1].is_seen);

        let unfiltered = filter_inbox_items(
            vec![short_item, tagged_short, full_video, live_stream],
            &seen,
            false,
        );
        assert_eq!(unfiltered.len(), 4);
        assert!(unfiltered[0].is_short);
    }

    #[test]
    fn parses_radio_next_queue_excluding_seed_video() {
        let sample = json!({
            "contents": {
                "singleColumnMusicWatchNextResultsRenderer": {
                    "playlistPanelRenderer": {
                        "contents": [
                            {
                                "playlistPanelVideoRenderer": {
                                    "videoId": "luXZuPTJ3f8",
                                    "title": { "runs": [{ "text": "Says" }] },
                                    "shortBylineText": { "runs": [{ "text": "Nils Frahm" }] },
                                    "lengthText": { "runs": [{ "text": "8:18" }] },
                                    "thumbnail": { "thumbnails": [{ "url": "https://yt3.googleusercontent.com/seed=w544-h544-l90-rj", "width": 544, "height": 544 }] }
                                }
                            },
                            {
                                "playlistPanelVideoRenderer": {
                                    "videoId": "JZq7NaICfH4",
                                    "title": { "runs": [{ "text": "Four" }] },
                                    "longBylineText": { "runs": [{ "text": "Ólafur Arnalds & Nils Frahm • Loon" }] },
                                    "lengthText": { "runs": [{ "text": "3:07" }] },
                                    "thumbnail": { "thumbnails": [{ "url": "https://yt3.googleusercontent.com/next=w544-h544-l90-rj", "width": 544, "height": 544 }] }
                                }
                            }
                        ]
                    }
                }
            }
        });

        let queue = parse_radio_next_json(&sample, "luXZuPTJ3f8", 10);
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].id, "JZq7NaICfH4");
        assert_eq!(queue[0].title, "Four");
        assert_eq!(queue[0].channel, "Ólafur Arnalds & Nils Frahm");
        assert_eq!(queue[0].duration_sec, 187.0);
        assert!(queue[0].is_music);
    }

    #[test]
    fn parses_account_subscriptions_and_playlists() {
        let subs_json = json!({
            "items": [{
                "channelRenderer": {
                    "channelId": "UC1234567890123456789012",
                    "title": { "simpleText": "Studio Archive" },
                    "navigationEndpoint": {
                        "browseEndpoint": {
                            "browseId": "UC1234567890123456789012",
                            "canonicalBaseUrl": "/@studioarchive"
                        }
                    },
                    "thumbnail": { "thumbnails": [{ "url": "//yt3.ggpht.com/avatar=s176" }] }
                }
            }]
        });
        let subs = parse_account_subscriptions_json(&subs_json);
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].channel_id, "UC1234567890123456789012");
        assert_eq!(subs[0].handle.as_deref(), Some("@studioarchive"));
        assert_eq!(
            subs[0].avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/avatar=s176")
        );

        let pl_json = json!({
            "items": [{
                "gridPlaylistRenderer": {
                    "playlistId": "PLabcdef123456",
                    "title": { "runs": [{ "text": "Late Night Ambient" }] },
                    "videoCountShortText": { "simpleText": "42" },
                    "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/abc12345678/hq720.jpg" }] }
                }
            }]
        });
        let pls = parse_remote_playlists_json(&pl_json, false);
        assert_eq!(pls.len(), 1);
        assert_eq!(pls[0].id, "PLabcdef123456");
        assert_eq!(pls[0].title, "Late Night Ambient");
        assert_eq!(pls[0].item_count, Some(42));
    }

    #[test]
    fn merges_guide_and_fechannels_with_unread_first_and_https_avatars() {
        let guide_json = json!({
            "items": [{
                "guideSubscriptionsSectionRenderer": {
                    "items": [
                        {
                            "guideEntryRenderer": {
                                "formattedTitle": { "simpleText": "Quiet Channel" },
                                "navigationEndpoint": {
                                    "browseEndpoint": { "browseId": "UCquiet0000000000000001" }
                                },
                                "thumbnail": { "thumbnails": [{ "url": "//yt3.ggpht.com/quiet=s88" }] },
                                "presentationStyle": "GUIDE_ENTRY_PRESENTATION_STYLE_NONE"
                            }
                        },
                        {
                            "guideEntryRenderer": {
                                "formattedTitle": { "simpleText": "Active Live Channel" },
                                "navigationEndpoint": {
                                    "browseEndpoint": { "browseId": "UCactive000000000000002", "canonicalBaseUrl": "/@activelive" }
                                },
                                "thumbnail": { "thumbnails": [{ "url": "https://yt3.ggpht.com/active=s88" }] },
                                "badges": { "liveBroadcasting": true },
                                "presentationStyle": "GUIDE_ENTRY_PRESENTATION_STYLE_NEW_CONTENT"
                            }
                        }
                    ]
                }
            }]
        });

        let fechannels_json = json!({
            "items": [
                {
                    "channelRenderer": {
                        "channelId": "UCquiet0000000000000001",
                        "title": { "simpleText": "Quiet Channel" },
                        "navigationEndpoint": {
                            "browseEndpoint": { "browseId": "UCquiet0000000000000001", "canonicalBaseUrl": "/@quiet" }
                        },
                        "thumbnail": { "thumbnails": [{ "url": "//yt3.googleusercontent.com/quiet=s176" }] }
                    }
                },
                {
                    "channelRenderer": {
                        "channelId": "UCextra0000000000000003",
                        "title": { "simpleText": "1988s Entertainment" },
                        "thumbnail": { "thumbnails": [{ "url": "//yt3.googleusercontent.com/1988=s176" }] }
                    }
                }
            ]
        });

        let guide_subs = parse_guide_subscriptions_json(&guide_json);
        let all_subs = parse_account_subscriptions_json(&fechannels_json);
        let merged = merge_guide_and_channel_subscriptions(guide_subs, all_subs);

        assert_eq!(merged.len(), 3);
        // Unread/live channel floats to #1 ahead of alphabetical 1988s!
        assert_eq!(merged[0].channel_id, "UCactive000000000000002");
        assert!(merged[0].unread);
        assert_eq!(
            merged[0].avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/active=s88")
        );

        // Quiet guide channel inherits @quiet handle from FEchannels and has https:// avatar.
        assert_eq!(merged[1].channel_id, "UCquiet0000000000000001");
        assert_eq!(merged[1].handle.as_deref(), Some("@quiet"));
        assert!(merged[1]
            .avatar_url
            .as_deref()
            .unwrap()
            .starts_with("https://"));

        // Extra FEchannels entry has https:// avatar normalized from `//...`.
        assert_eq!(merged[2].channel_id, "UCextra0000000000000003");
        assert_eq!(
            merged[2].avatar_url.as_deref(),
            Some("https://yt3.googleusercontent.com/1988=s176")
        );
        // Descending subscribed_at preserves activity-first order.
        assert!(merged[0].subscribed_at > merged[1].subscribed_at);
        assert!(merged[1].subscribed_at > merged[2].subscribed_at);
    }

    #[tokio::test]
    async fn incognito_blocks_all_mutating_sync_endpoints() {
        let auth = AuthManager::in_memory().unwrap();
        let acct = zeflux_core::AccountProfile {
            id: "acct-incog-1".into(),
            display_name: "Demo Listener".into(),
            handle: Some("@demo".into()),
            email: None,
            avatar_url: None,
            channel_id: Some("UCdemo000000000000000001".into()),
            is_premium: false,
            auth_method: zeflux_core::AuthMethod::BrowserSession(zeflux_core::BrowserKind::Chrome),
            keychain_key: "acct-incog-1-key".into(),
            is_active: true,
            added_at: Utc::now().timestamp(),
            last_synced_at: None,
        };
        auth.store().upsert_account(&acct).unwrap();
        auth.keychain()
            .save_secrets(
                &acct.keychain_key,
                &zeflux_core::AuthSecrets {
                    cookie_header: Some("SID=demo; SAPISID=demo_sapisid".into()),
                    sapisid: Some("demo_sapisid".into()),
                    netscape_cookies_txt: None,
                    oauth_access_token: None,
                    oauth_refresh_token: None,
                    oauth_expires_at: None,
                    browser_source: Some(zeflux_core::BrowserKind::Chrome),
                },
            )
            .unwrap();

        auth.set_incognito(true);
        let sync = AccountSyncClient::new(crate::http::build_http_client());

        assert!(!sync.set_like_status(&auth, "dQw4w9WgXcQ", true).await.unwrap());
        assert!(!sync
            .set_subscription(&auth, "UCuAXFkgsw1L7xaCfnd5JJOw", true)
            .await
            .unwrap());
        assert!(!sync
            .add_to_youtube_playlist(&auth, "PL1234567890", "dQw4w9WgXcQ")
            .await
            .unwrap());
        assert!(!sync
            .report_playback_progress(&auth, "dQw4w9WgXcQ", 42.0, 213.0)
            .await
            .unwrap());

        // Also reject flag/invalid IDs even when not Incognito (without hitting network).
        auth.set_incognito(false);
        assert!(!sync.set_subscription(&auth, "-bad-channel", true).await.unwrap());
        assert!(!sync
            .add_to_youtube_playlist(&auth, "-bad-playlist", "dQw4w9WgXcQ")
            .await
            .unwrap());
    }

    #[test]
    fn parses_music_radio_up_next_continuation_and_seed_fallback() {
        let with_cont = json!({
            "contents": {
                "playlistPanelRenderer": {
                    "contents": [
                        {
                            "playlistPanelVideoRenderer": {
                                "videoId": "seedTrack01",
                                "title": { "runs": [{ "text": "Seed Track" }] },
                                "lengthText": { "runs": [{ "text": "3:00" }] }
                            }
                        },
                        {
                            "playlistPanelVideoRenderer": {
                                "videoId": "nextTrack02",
                                "title": { "runs": [{ "text": "Midnight Echo" }] },
                                "shortBylineText": { "runs": [{ "text": "Nils Frahm • 2024" }] },
                                "lengthText": { "runs": [{ "text": "4:12" }] },
                                "thumbnail": {
                                    "thumbnails": [{ "url": "https://lh3.googleusercontent.com/art=w120-h120", "width": 120, "height": 120 }]
                                }
                            }
                        }
                    ],
                    "continuations": [{
                        "nextRadioContinuationData": {
                            "continuation": "radio-cont-page-2"
                        }
                    }]
                }
            }
        });

        let p1 = parse_music_radio_up_next_json(&with_cont, "seedTrack01", 20);
        assert_eq!(p1.items.len(), 1);
        assert_eq!(p1.items[0].id, "nextTrack02");
        assert_eq!(p1.items[0].channel, "Nils Frahm");
        assert_eq!(p1.items[0].duration_sec, 252.0);
        assert!(p1.items[0].is_music);
        assert_eq!(p1.continuation.as_deref(), Some("radio-cont-page-2"));

        // Without explicit continuation, falls back cleanly to `seed:<last_id>`.
        let no_cont = json!({
            "contents": {
                "playlistPanelRenderer": {
                    "contents": [
                        {
                            "playlistPanelVideoRenderer": {
                                "videoId": "nextTrack03",
                                "title": { "runs": [{ "text": "Dawn Theme" }] },
                                "lengthText": { "runs": [{ "text": "2:05" }] }
                            }
                        }
                    ]
                }
            }
        });
        let p2 = parse_music_radio_up_next_json(&no_cont, "seedTrack01", 20);
        assert_eq!(p2.items.len(), 1);
        assert_eq!(p2.items[0].duration_sec, 125.0);
        assert_eq!(p2.continuation.as_deref(), Some("seed:nextTrack03"));
    }

    #[test]
    fn parses_modern_2026_lockup_view_model_remote_playlists() {
        let fe_pl = json!({
            "contents": [
                {
                    "lockupViewModel": {
                        "contentId": "PLmodern2026abc",
                        "contentType": "LOCKUP_CONTENT_TYPE_PLAYLIST",
                        "contentImage": {
                            "collectionThumbnailViewModel": {
                                "primaryThumbnail": {
                                    "thumbnailViewModel": {
                                        "image": {
                                            "sources": [
                                                { "url": "//i.ytimg.com/vi/abc/hqdefault.jpg", "width": 360 },
                                                { "url": "https://i.ytimg.com/vi/abc/hq720.jpg", "width": 720 }
                                            ]
                                        },
                                        "overlays": [{
                                            "thumbnailOverlayBadgeViewModel": {
                                                "thumbnailBadges": [{
                                                    "thumbnailBadgeViewModel": {
                                                        "text": "1,248 videos"
                                                    }
                                                }]
                                            }
                                        }]
                                    }
                                }
                            }
                        },
                        "metadata": {
                            "lockupMetadataViewModel": {
                                "title": { "content": "Late Night Coding &amp; Piano" }
                            }
                        }
                    }
                },
                {
                    "lockupViewModel": {
                        "contentId": "dQw4w9WgXcQ",
                        "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                        "metadata": {
                            "lockupMetadataViewModel": { "title": { "content": "Not a playlist" } }
                        }
                    }
                }
            ]
        });

        let pls = parse_remote_playlists_json(&fe_pl, false);
        assert_eq!(pls.len(), 1);
        assert_eq!(pls[0].id, "PLmodern2026abc");
        assert_eq!(pls[0].title, "Late Night Coding & Piano");
        assert_eq!(pls[0].item_count, Some(1248));
        assert_eq!(
            pls[0].thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/abc/hq720.jpg")
        );
    }

    #[test]
    fn lockup_playlist_prefers_watch_or_browse_endpoint_id_over_mismatched_content_id() {
        let fe_pl = json!({
            "contents": [
                {
                    "lockupViewModel": {
                        "contentId": "PLshortWrong1",
                        "contentType": "LOCKUP_CONTENT_TYPE_PLAYLIST",
                        "rendererContext": {
                            "commandContext": {
                                "onTap": {
                                    "innertubeCommand": {
                                        "watchEndpoint": {
                                            "videoId": "dQw4w9WgXcQ",
                                            "playlistId": "PLrealFullPlaylistId1234567890abcdef"
                                        }
                                    }
                                }
                            }
                        },
                        "metadata": {
                            "lockupMetadataViewModel": {
                                "title": { "content": "WatchEndpoint Playlist" }
                            }
                        }
                    }
                },
                {
                    "lockupViewModel": {
                        "contentId": "PLshortWrong2",
                        "contentType": "LOCKUP_CONTENT_TYPE_PLAYLIST",
                        "metadata": {
                            "lockupMetadataViewModel": {
                                "title": { "content": "Metadata CommandRuns Playlist" },
                                "metadata": {
                                    "contentMetadataViewModel": {
                                        "metadataRows": [
                                            {
                                                "metadataParts": [{
                                                    "text": {
                                                        "content": "Channel Name",
                                                        "commandRuns": [{
                                                            "onTap": {
                                                                "innertubeCommand": {
                                                                    "browseEndpoint": { "browseId": "UCchannelShouldNotWin123" }
                                                                }
                                                            }
                                                        }]
                                                    }
                                                }]
                                            },
                                            {
                                                "metadataParts": [{
                                                    "text": {
                                                        "content": "View full playlist",
                                                        "commandRuns": [{
                                                            "onTap": {
                                                                "innertubeCommand": {
                                                                    "browseEndpoint": { "browseId": "VLOLAK5uy_realMusicAlbum999" }
                                                                }
                                                            }
                                                        }]
                                                    }
                                                }]
                                            }
                                        ]
                                    }
                                }
                            }
                        }
                    }
                }
            ]
        });

        let pls = parse_remote_playlists_json(&fe_pl, false);
        assert_eq!(pls.len(), 2);
        assert_eq!(pls[0].id, "PLrealFullPlaylistId1234567890abcdef");
        assert!(!pls[0].is_music);
        assert_eq!(pls[1].id, "OLAK5uy_realMusicAlbum999");
        assert!(pls[1].is_music);
    }
}
