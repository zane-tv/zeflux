use crate::auth::{AuthManager, YOUTUBE_ORIGIN};
use crate::http::{read_bounded_bytes, read_bounded_json, MAX_RESPONSE_BYTES};
use crate::innertube::is_valid_video_id;
use crate::text::{sanitize_display_text, sanitize_multiline_text};
use anyhow::{anyhow, bail, Context, Result};
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use tracing::debug;
use uuid::Uuid;
use zeflux_core::{AccountProfile, PagedComments, VideoComment, VideoDetails};

const YT_WEB_NEXT_URL: &str = "https://www.youtube.com/youtubei/v1/next?prettyPrint=false";
const YT_WEB_PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const YT_CREATE_COMMENT_URL: &str =
    "https://www.youtube.com/youtubei/v1/comment/create_comment?prettyPrint=false";

/// Minimum payload size (bytes) to accept a YouTube thumbnail as a real HD image rather than
/// YouTube's 120x90 ~1 KB grey placeholder JPEG.
const MIN_HD_THUMBNAIL_BYTES: usize = 5_000;

/// Client for YouTube Video Details (`/youtubei/v1/next` + `/player`), paged Comments & Replies,
/// authenticated Comment Posting (`/comment/create_comment`), and HD Thumbnail downloads.
#[derive(Clone)]
pub struct VideoDetailsClient {
    http: Client,
}

impl VideoDetailsClient {
    pub fn new(http: Client) -> Self {
        Self { http }
    }

    fn web_context() -> Value {
        json!({
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20251201.00.00",
                "hl": "en",
                "gl": "US"
            }
        })
    }

    /// Fetch full video details (title, channel, avatar, subscriber count, views, likes,
    /// publish date, multiline description, tags/keywords, HD thumbnail URL, and comments
    /// continuation + Top/Newest sort tokens).
    pub async fn fetch_video_details(
        &self,
        video_id: &str,
        auth: Option<&AuthManager>,
    ) -> Result<VideoDetails> {
        let vid = video_id.trim();
        if !is_valid_video_id(vid) {
            bail!("Invalid YouTube video ID: '{vid}'");
        }

        let headers = auth
            .map(|a| a.auth_headers_for_origin(YOUTUBE_ORIGIN))
            .unwrap_or_default();
        let referer = format!("https://www.youtube.com/watch?v={vid}");

        let next_body = json!({
            "context": Self::web_context(),
            "videoId": vid
        });
        let player_body = json!({
            "context": Self::web_context(),
            "videoId": vid
        });

        let next_headers = headers.clone();
        let next_fut = async {
            let resp = self
                .http
                .post(YT_WEB_NEXT_URL)
                .header("Origin", YOUTUBE_ORIGIN)
                .header("Referer", &referer)
                .headers(next_headers)
                .json(&next_body)
                .send()
                .await
                .context("InnerTube WEB /next video details request failed")?;
            if !resp.status().is_success() {
                bail!("InnerTube WEB /next returned status {}", resp.status());
            }
            read_bounded_json::<Value>(resp, MAX_RESPONSE_BYTES)
                .await
                .context("InnerTube WEB /next JSON decode failed")
        };

        let player_fut = async {
            let resp = self
                .http
                .post(YT_WEB_PLAYER_URL)
                .header("Origin", YOUTUBE_ORIGIN)
                .header("Referer", &referer)
                .headers(headers)
                .json(&player_body)
                .send()
                .await
                .context("InnerTube WEB /player metadata request failed")?;
            if !resp.status().is_success() {
                bail!("InnerTube WEB /player returned status {}", resp.status());
            }
            read_bounded_json::<Value>(resp, MAX_RESPONSE_BYTES)
                .await
                .context("InnerTube WEB /player JSON decode failed")
        };

        let (next_res, player_res) = tokio::join!(next_fut, player_fut);
        let next_json = next_res?;
        let mut details = parse_video_details_json(vid, &next_json);

        match player_res {
            Ok(player_json) => merge_player_details_json(&mut details, &player_json),
            Err(err) => debug!("InnerTube /player tags lookup skipped for {vid}: {err}"),
        }

        Ok(details)
    }

    /// Fetch a page of YouTube comments using a continuation token (initial comments load,
    /// `Top` / `Newest` sort switch, or next-page pagination).
    pub async fn fetch_comments_paged(
        &self,
        continuation: &str,
        auth: Option<&AuthManager>,
    ) -> Result<PagedComments> {
        let token = continuation.trim();
        if token.is_empty() {
            return Ok(PagedComments::default());
        }

        let headers = auth
            .map(|a| a.auth_headers_for_origin(YOUTUBE_ORIGIN))
            .unwrap_or_default();

        let body = json!({
            "context": Self::web_context(),
            "continuation": token
        });

        let resp = self
            .http
            .post(YT_WEB_NEXT_URL)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .headers(headers)
            .json(&body)
            .send()
            .await
            .context("InnerTube WEB comments continuation request failed")?;

        if !resp.status().is_success() {
            bail!(
                "InnerTube WEB comments continuation returned status {}",
                resp.status()
            );
        }

        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube WEB comments JSON decode failed")?;
        Ok(parse_comments_page_json(&val))
    }

    /// Fetch replies for a specific comment thread using its `replies_continuation` token
    /// (and subsequent "Show more replies" continuation tokens).
    pub async fn fetch_comment_replies(
        &self,
        replies_continuation: &str,
        auth: Option<&AuthManager>,
    ) -> Result<PagedComments> {
        self.fetch_comments_paged(replies_continuation, auth).await
    }

    /// Post a new top-level comment on a video via InnerTube `/youtubei/v1/comment/create_comment`.
    /// Strictly refuses when signed out, when Incognito mode is active, or when text/params are empty.
    pub async fn post_comment(
        &self,
        auth: Option<&AuthManager>,
        create_comment_params: &str,
        text: &str,
    ) -> Result<VideoComment> {
        let Some(auth) = auth else {
            bail!("Sign in to your YouTube account to post a comment.");
        };
        if auth.is_incognito() {
            bail!("Cannot post comments while Incognito mode is enabled.");
        }
        let headers = auth.auth_headers_for_origin(YOUTUBE_ORIGIN);
        if headers.is_empty() {
            bail!("Sign in to your YouTube account to post a comment.");
        }

        let trimmed_text = text.trim();
        if trimmed_text.is_empty() {
            bail!("Comment text cannot be empty.");
        }
        let params = create_comment_params.trim();
        if params.is_empty() {
            bail!("Comment posting is unavailable for this video (missing createCommentParams).");
        }

        let body = json!({
            "context": Self::web_context(),
            "createCommentParams": params,
            "commentText": trimmed_text
        });

        let resp = self
            .http
            .post(YT_CREATE_COMMENT_URL)
            .header("Origin", YOUTUBE_ORIGIN)
            .header("Referer", "https://www.youtube.com/")
            .headers(headers)
            .json(&body)
            .send()
            .await
            .context("InnerTube comment/create_comment request failed")?;

        if !resp.status().is_success() {
            bail!(
                "YouTube rejected comment submission (HTTP {})",
                resp.status()
            );
        }

        let val: Value = read_bounded_json(resp, MAX_RESPONSE_BYTES)
            .await
            .context("InnerTube comment/create_comment JSON decode failed")?;
        let active_account = auth.active_account();
        parse_create_comment_response_json(&val, trimmed_text, active_account.as_ref())
    }

    /// Download the highest-resolution YouTube thumbnail available for `video_id`,
    /// probing `maxresdefault.jpg` -> `sddefault.jpg` -> `hq720.jpg` -> `fallback_url` -> `hqdefault.jpg`,
    /// rejecting HTTP errors and YouTube's tiny 120x90 grey placeholder (`<= 5 KB`), and saving to `dest`.
    pub async fn download_thumbnail_hd(
        &self,
        video_id: &str,
        fallback_url: Option<&str>,
        dest: &Path,
    ) -> Result<PathBuf> {
        let candidates = build_thumbnail_hd_candidates(video_id, fallback_url);
        if candidates.is_empty() {
            bail!("No valid video ID or fallback URL provided for thumbnail download");
        }

        let mut last_reason = String::new();
        for url in &candidates {
            match self.http.get(url).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if !status.is_success() {
                        last_reason = format!("{url} returned HTTP {status}");
                        continue;
                    }
                    match read_bounded_bytes(resp, MAX_RESPONSE_BYTES).await {
                        Ok(bytes) => {
                            if bytes.len() <= MIN_HD_THUMBNAIL_BYTES {
                                last_reason = format!(
                                    "{url} returned placeholder ({} bytes)",
                                    bytes.len()
                                );
                                continue;
                            }
                            if !is_valid_image_bytes(&bytes) {
                                last_reason = format!("{url} did not return valid image bytes");
                                continue;
                            }
                            if let Some(parent) = dest.parent() {
                                if !parent.as_os_str().is_empty() {
                                    tokio::fs::create_dir_all(parent).await.with_context(|| {
                                        format!(
                                            "Failed to create directory {}",
                                            parent.display()
                                        )
                                    })?;
                                }
                            }
                            tokio::fs::write(dest, &bytes).await.with_context(|| {
                                format!("Failed to write thumbnail to {}", dest.display())
                            })?;
                            debug!(
                                "Downloaded HD thumbnail ({} bytes) from {url} -> {}",
                                bytes.len(),
                                dest.display()
                            );
                            return Ok(dest.to_path_buf());
                        }
                        Err(err) => {
                            last_reason = format!("reading bytes from {url}: {err}");
                        }
                    }
                }
                Err(err) => {
                    last_reason = format!("requesting {url}: {err}");
                }
            }
        }

        Err(anyhow!(
            "Failed to download HD thumbnail for '{}': {}",
            video_id.trim(),
            if last_reason.is_empty() {
                "no high-resolution image available".to_string()
            } else {
                last_reason
            }
        ))
    }
}

/// Build the ordered, deduplicated HD thumbnail candidate URL list for a YouTube video.
pub fn build_thumbnail_hd_candidates(video_id: &str, fallback_url: Option<&str>) -> Vec<String> {
    let vid = video_id.trim();
    let mut urls = Vec::with_capacity(5);
    let mut seen = HashSet::new();

    let mut push_unique = |raw: String| {
        if let Some(norm) = normalize_url(&raw) {
            if seen.insert(norm.clone()) {
                urls.push(norm);
            }
        }
    };

    if is_valid_video_id(vid) {
        push_unique(format!("https://i.ytimg.com/vi/{vid}/maxresdefault.jpg"));
        push_unique(format!("https://i.ytimg.com/vi/{vid}/sddefault.jpg"));
        push_unique(format!("https://i.ytimg.com/vi/{vid}/hq720.jpg"));
    }
    if let Some(fb) = fallback_url {
        push_unique(fb.to_string());
    }
    if is_valid_video_id(vid) {
        push_unique(format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"));
    }

    urls
}

/// Quick magic-byte check verifying JPEG, PNG, or WebP image content.
pub fn is_valid_image_bytes(bytes: &[u8]) -> bool {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return true; // JPEG
    }
    if bytes.len() >= 8 && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return true; // PNG
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return true; // WebP
    }
    false
}

/// Parse InnerTube `/youtubei/v1/next` (`videoId`) JSON into `VideoDetails`.
pub fn parse_video_details_json(video_id: &str, next_json: &Value) -> VideoDetails {
    let vid = video_id.trim().to_string();
    let mut details = VideoDetails {
        video_id: vid.clone(),
        thumbnail_hd_url: is_valid_video_id(&vid)
            .then(|| format!("https://i.ytimg.com/vi/{vid}/maxresdefault.jpg")),
        ..Default::default()
    };

    if let Some(primary) = find_object_by_key(next_json, "videoPrimaryInfoRenderer") {
        if let Some(title) = extract_single_line_text(primary.get("title")) {
            details.title = title;
        }
        details.view_count_text = primary
            .pointer("/viewCount/videoViewCountRenderer/viewCount")
            .and_then(|v| extract_single_line_text(Some(v)))
            .or_else(|| {
                primary
                    .pointer("/viewCount/videoViewCountRenderer/shortViewCount")
                    .and_then(|v| extract_single_line_text(Some(v)))
            })
            .or_else(|| {
                primary
                    .pointer("/viewCount/videoViewCountRenderer/extraShortViewCount")
                    .and_then(|v| extract_single_line_text(Some(v)))
            });

        details.publish_date_text = extract_single_line_text(primary.get("dateText"))
            .or_else(|| extract_single_line_text(primary.get("relativeDateText")));

        if let Some(buttons) = primary
            .pointer("/videoActions/menuRenderer/topLevelButtons")
            .and_then(Value::as_array)
        {
            details.like_count_text = extract_like_count_from_buttons(buttons);
        }
    }

    if let Some(secondary) = find_object_by_key(next_json, "videoSecondaryInfoRenderer") {
        if let Some(owner) = secondary.pointer("/owner/videoOwnerRenderer") {
            if let Some(ch) = extract_single_line_text(owner.get("title")) {
                details.channel = ch;
            }
            details.channel_id = owner
                .pointer("/title/runs/0/navigationEndpoint/browseEndpoint/browseId")
                .or_else(|| owner.pointer("/navigationEndpoint/browseEndpoint/browseId"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);

            details.channel_avatar_url =
                extract_largest_thumbnail_url(owner.pointer("/thumbnail/thumbnails"));
            details.subscriber_count_text =
                extract_single_line_text(owner.get("subscriberCountText"));
        }

        if let Some(desc) = secondary
            .pointer("/attributedDescription/content")
            .and_then(Value::as_str)
            .map(sanitize_multiline_text)
            .filter(|s| !s.is_empty())
            .or_else(|| extract_multiline_text(secondary.get("description")))
        {
            details.description = desc;
        }
    }

    // 1. Prefer watch-page `itemSectionRenderer` ("comment-item-section") continuation token
    //    because it loads BOTH the full `commentsHeaderRenderer` (countText, sortMenu,
    //    authenticated `createCommentParams`) AND the initial comments body.
    if let Some(section) = find_comments_item_section(next_json) {
        if details.comments_continuation.is_none() {
            details.comments_continuation = extract_first_continuation_token(section);
        }
        if let Some(hdr) = find_object_by_key(section, "commentsHeaderRenderer") {
            apply_comments_header_to_details(hdr, &mut details);
        }
    }

    // 2. Modern 2024-2026: engagementPanelSectionListRenderer ("engagement-panel-comments-section")
    //    carries immediate comment count + Top/Newest sort tokens + fallback initial continuation.
    if let Some(panel) = find_comments_engagement_panel(next_json) {
        if details.comment_count_text.is_none() {
            details.comment_count_text = panel
                .pointer("/header/engagementPanelTitleHeaderRenderer/contextualInfo")
                .and_then(|v| extract_single_line_text(Some(v)))
                .filter(|s| s.chars().any(|c| c.is_ascii_digit()));
        }
        if let Some(sub_items) = panel
            .pointer("/header/engagementPanelTitleHeaderRenderer/menu/sortFilterSubMenuRenderer/subMenuItems")
            .and_then(Value::as_array)
        {
            let (top_tok, newest_tok) = extract_sort_menu_tokens(sub_items);
            if details.top_comments_continuation.is_none() {
                details.top_comments_continuation = top_tok;
            }
            if details.newest_comments_continuation.is_none() {
                details.newest_comments_continuation = newest_tok;
            }
        }
        if details.comments_continuation.is_none() {
            details.comments_continuation = panel
                .get("content")
                .and_then(extract_first_continuation_token);
        }
        if details.create_comment_params.is_none() {
            details.create_comment_params = find_create_comment_params(panel);
        }
    }

    // 3. Final fallback: if initial continuation wasn't found separately, reuse Top sort token.
    if details.comments_continuation.is_none() {
        details.comments_continuation = details.top_comments_continuation.clone();
    }

    details
}

/// Extract sanitized, deduplicated `keywords` / tags from InnerTube `/youtubei/v1/player` JSON.
pub fn parse_player_tags_json(player_json: &Value) -> Vec<String> {
    let mut tags = Vec::new();
    let mut seen = HashSet::new();
    if let Some(arr) = player_json
        .pointer("/videoDetails/keywords")
        .and_then(Value::as_array)
    {
        for raw in arr {
            if let Some(s) = raw.as_str() {
                let clean = sanitize_display_text(s);
                if !clean.is_empty() && seen.insert(clean.to_lowercase()) {
                    tags.push(clean);
                    if tags.len() >= 50 {
                        break;
                    }
                }
            }
        }
    }
    tags
}

/// Merge tags and backfill any missing fields in `VideoDetails` from `/youtubei/v1/player` JSON.
pub fn merge_player_details_json(details: &mut VideoDetails, player_json: &Value) {
    let tags = parse_player_tags_json(player_json);
    if !tags.is_empty() {
        details.tags = tags;
    }

    if let Some(vd) = player_json.get("videoDetails") {
        if details.title.is_empty() {
            if let Some(t) = vd.get("title").and_then(Value::as_str) {
                details.title = sanitize_display_text(t);
            }
        }
        if details.channel.is_empty() {
            if let Some(ch) = vd.get("author").and_then(Value::as_str) {
                details.channel = sanitize_display_text(ch);
            }
        }
        if details.channel_id.is_none() {
            details.channel_id = vd
                .get("channelId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
        }
        if details.description.is_empty() {
            if let Some(desc) = vd.get("shortDescription").and_then(Value::as_str) {
                details.description = sanitize_multiline_text(desc);
            }
        }
        if details.view_count_text.is_none() {
            if let Some(vc) = vd
                .get("viewCount")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u64>().ok())
            {
                details.view_count_text = Some(format!("{} views", format_with_commas(vc)));
            }
        }
    }

    if details.publish_date_text.is_none() {
        details.publish_date_text = player_json
            .pointer("/microformat/playerMicroformatRenderer/publishDate")
            .and_then(Value::as_str)
            .map(sanitize_display_text)
            .filter(|s| !s.is_empty());
    }
}

/// Parse an InnerTube `/youtubei/v1/next` comments or replies continuation response into
/// `PagedComments`, supporting BOTH modern 2026 `commentViewModel` + `frameworkUpdates` entity
/// payloads AND legacy `commentRenderer` responses.
pub fn parse_comments_page_json(root: &Value) -> PagedComments {
    let mut page = PagedComments::default();
    let entity_index = EntityIndex::from_response(root);
    let mut seen_ids = HashSet::new();

    for key in ["onResponseReceivedEndpoints", "onResponseReceivedActions"] {
        let Some(endpoints) = root.get(key).and_then(Value::as_array) else {
            continue;
        };
        for ep in endpoints {
            let items_arr = ep
                .pointer("/reloadContinuationItemsCommand/continuationItems")
                .or_else(|| ep.pointer("/appendContinuationItemsAction/continuationItems"))
                .and_then(Value::as_array);

            let Some(continuation_items) = items_arr else {
                continue;
            };

            let mut endpoint_continuation: Option<String> = None;
            let mut endpoint_added_comments = false;

            for item in continuation_items {
                if let Some(hdr) = item.get("commentsHeaderRenderer") {
                    apply_comments_header_to_page(hdr, &mut page);
                    continue;
                }

                if let Some(thread) = item.get("commentThreadRenderer") {
                    if let Some(comment) = parse_comment_thread(thread, &entity_index) {
                        if seen_ids.insert(comment.id.clone()) {
                            page.items.push(comment);
                            endpoint_added_comments = true;
                        }
                    }
                    continue;
                }

                // 2026 replies arrive directly as top-level `commentViewModel` items!
                if let Some(vm_node) = item.get("commentViewModel") {
                    if let Some(comment) =
                        parse_comment_view_model(unwrap_comment_view_model(vm_node), &entity_index)
                    {
                        if seen_ids.insert(comment.id.clone()) {
                            page.items.push(comment);
                            endpoint_added_comments = true;
                        }
                    }
                    continue;
                }

                // Legacy replies arrive directly as top-level `commentRenderer` items.
                if let Some(cr) = item.get("commentRenderer") {
                    if let Some(comment) = parse_legacy_comment_renderer(cr) {
                        if seen_ids.insert(comment.id.clone()) {
                            page.items.push(comment);
                            endpoint_added_comments = true;
                        }
                    }
                    continue;
                }

                // ONLY read top-level `continuationItemRenderer` here so nested per-thread
                // `replies.commentRepliesRenderer` tokens NEVER overwrite the page continuation!
                if let Some(cir) = item.get("continuationItemRenderer") {
                    if let Some(tok) = extract_continuation_item_token(cir) {
                        endpoint_continuation = Some(tok);
                    }
                }
            }

            if let Some(tok) = endpoint_continuation {
                if endpoint_added_comments || page.continuation.is_none() {
                    page.continuation = Some(tok);
                }
            }
        }
    }

    page
}

/// Parse the JSON returned by `/youtubei/v1/comment/create_comment` into the newly created
/// `VideoComment`, falling back cleanly on HTTP 200 to the active account metadata + submitted text.
pub fn parse_create_comment_response_json(
    root: &Value,
    fallback_text: &str,
    active_account: Option<&AccountProfile>,
) -> Result<VideoComment> {
    if let Some(err_msg) = root
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(sanitize_display_text)
        .filter(|s| !s.is_empty())
    {
        bail!("YouTube comment error: {err_msg}");
    }

    if let Some(results) = root.get("actionResults").and_then(Value::as_array) {
        for r in results {
            if r.get("status").and_then(Value::as_str) == Some("STATUS_FAILED") {
                let reason = r
                    .pointer("/feedbackText")
                    .and_then(|v| extract_single_line_text(Some(v)))
                    .unwrap_or_else(|| "YouTube declined to post this comment.".to_string());
                bail!("{reason}");
            }
        }
    }

    let entity_index = EntityIndex::from_response(root);

    // Try modern `commentThreadRenderer` / `commentViewModel` / `commentEntityPayload` in `actions`.
    if let Some(thread) = find_object_by_key(root, "commentThreadRenderer") {
        if let Some(c) = parse_comment_thread(thread, &entity_index) {
            return Ok(c);
        }
    }
    if let Some(vm_node) = find_object_by_key(root, "commentViewModel") {
        if let Some(c) = parse_comment_view_model(unwrap_comment_view_model(vm_node), &entity_index)
        {
            return Ok(c);
        }
    }
    if let Some(cr) = find_object_by_key(root, "commentRenderer") {
        if let Some(c) = parse_legacy_comment_renderer(cr) {
            return Ok(c);
        }
    }
    if let Some(payload) = entity_index.first_comment_payload() {
        if let Some(c) = parse_comment_entity_payload(payload, None, false) {
            return Ok(c);
        }
    }

    // Fallback: HTTP 200 succeeded without an error; return a clean optimistic comment record.
    let author = active_account
        .and_then(|a| {
            a.handle
                .as_deref()
                .filter(|h| !h.trim().is_empty())
                .or(Some(a.display_name.as_str()))
        })
        .map(sanitize_display_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "You".to_string());

    Ok(VideoComment {
        id: format!("posted-{}", Uuid::new_v4()),
        author,
        author_avatar_url: active_account.and_then(|a| a.avatar_url.clone()),
        author_channel_id: active_account.and_then(|a| a.channel_id.clone()),
        is_channel_owner: false,
        is_pinned: false,
        is_hearted: false,
        text: sanitize_multiline_text(fallback_text),
        published_text: "Just now".to_string(),
        like_count_text: String::new(),
        reply_count: 0,
        replies_continuation: None,
        replies: Vec::new(),
    })
}

/// Parse compact numeric strings such as `"763"`, `"1,234"`, `"1.2K"`, `"2.5M"`, or `"3 replies"`
/// into a `u32`.
pub fn parse_compact_count_u32(raw: &str) -> u32 {
    let cleaned = sanitize_display_text(raw).to_ascii_uppercase();
    if cleaned.is_empty() {
        return 0;
    }

    // Find the first token starting with a digit (handles "3 replies", "1.2K replies", "763").
    let token = cleaned
        .split_whitespace()
        .find(|tok| tok.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .unwrap_or(&cleaned);

    let token = token.replace(',', "");
    if let Some(num) = token.strip_suffix('K') {
        return num
            .parse::<f64>()
            .ok()
            .map(|v| (v * 1_000.0).round() as u32)
            .unwrap_or(0);
    }
    if let Some(num) = token.strip_suffix('M') {
        return num
            .parse::<f64>()
            .ok()
            .map(|v| (v * 1_000_000.0).round() as u32)
            .unwrap_or(0);
    }
    if let Some(num) = token.strip_suffix('B') {
        return num
            .parse::<f64>()
            .ok()
            .map(|v| (v * 1_000_000_000.0).min(u32::MAX as f64).round() as u32)
            .unwrap_or(0);
    }

    token
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse::<u32>()
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Internal Entity Index & Comment Parsers
// ---------------------------------------------------------------------------

struct EntityIndex<'a> {
    by_key: HashMap<String, &'a Value>,
    by_comment_id: HashMap<String, &'a Value>,
    toolbar_states: HashMap<String, &'a Value>,
    first_payload: Option<&'a Value>,
}

impl<'a> EntityIndex<'a> {
    fn from_response(root: &'a Value) -> Self {
        let mut by_key = HashMap::new();
        let mut by_comment_id = HashMap::new();
        let mut toolbar_states = HashMap::new();
        let mut first_payload = None;

        if let Some(mutations) = root
            .pointer("/frameworkUpdates/entityBatchUpdate/mutations")
            .and_then(Value::as_array)
        {
            for m in mutations {
                let entity_key = m.get("entityKey").and_then(Value::as_str);

                if let Some(payload) = m.pointer("/payload/commentEntityPayload") {
                    if first_payload.is_none() {
                        first_payload = Some(payload);
                    }
                    if let Some(k) = entity_key.or_else(|| payload.get("key").and_then(Value::as_str))
                    {
                        by_key.insert(k.to_string(), payload);
                    }
                    if let Some(cid) = payload
                        .pointer("/properties/commentId")
                        .and_then(Value::as_str)
                    {
                        by_comment_id.insert(cid.to_string(), payload);
                    }
                }

                if let Some(tb) = m.pointer("/payload/engagementToolbarStateEntityPayload") {
                    if let Some(k) = entity_key.or_else(|| tb.get("key").and_then(Value::as_str)) {
                        toolbar_states.insert(k.to_string(), tb);
                    }
                }
            }
        }

        Self {
            by_key,
            by_comment_id,
            toolbar_states,
            first_payload,
        }
    }

    fn get_comment(&self, key: Option<&str>, comment_id: Option<&str>) -> Option<&'a Value> {
        key.and_then(|k| self.by_key.get(k).copied())
            .or_else(|| comment_id.and_then(|cid| self.by_comment_id.get(cid).copied()))
    }

    fn get_toolbar_state(&self, key: Option<&str>) -> Option<&'a Value> {
        key.and_then(|k| self.toolbar_states.get(k).copied())
    }

    fn first_comment_payload(&self) -> Option<&'a Value> {
        self.first_payload
    }
}

fn unwrap_comment_view_model(node: &Value) -> &Value {
    node.get("commentViewModel").unwrap_or(node)
}

fn parse_comment_thread(thread: &Value, index: &EntityIndex<'_>) -> Option<VideoComment> {
    let mut comment = if let Some(vm_node) = thread.get("commentViewModel") {
        parse_comment_view_model(unwrap_comment_view_model(vm_node), index)?
    } else if let Some(cr) = thread.pointer("/comment/commentRenderer") {
        parse_legacy_comment_renderer(cr)?
    } else {
        return None;
    };

    if let Some(replies_renderer) = thread.pointer("/replies/commentRepliesRenderer") {
        // Extract replies continuation token (either in `contents[]` or `viewReplies.buttonRenderer`).
        let mut replies_cont = None;
        if let Some(contents) = replies_renderer.get("contents").and_then(Value::as_array) {
            for entry in contents {
                if let Some(cir) = entry.get("continuationItemRenderer") {
                    if replies_cont.is_none() {
                        replies_cont = extract_continuation_item_token(cir);
                    }
                } else if let Some(vm_node) = entry.get("commentViewModel") {
                    if let Some(reply) =
                        parse_comment_view_model(unwrap_comment_view_model(vm_node), index)
                    {
                        comment.replies.push(reply);
                    }
                } else if let Some(cr) = entry.get("commentRenderer") {
                    if let Some(reply) = parse_legacy_comment_renderer(cr) {
                        comment.replies.push(reply);
                    }
                }
            }
        }
        if replies_cont.is_none() {
            replies_cont = replies_renderer
                .pointer("/viewReplies/buttonRenderer/command/continuationCommand/token")
                .or_else(|| {
                    replies_renderer.pointer(
                        "/viewReplies/buttonRenderer/navigationEndpoint/continuationCommand/token",
                    )
                })
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
        }

        comment.replies_continuation = replies_cont;

        if comment.reply_count == 0 {
            if let Some(label) = replies_renderer
                .pointer("/viewReplies/buttonRenderer/text")
                .and_then(|v| extract_single_line_text(Some(v)))
            {
                let parsed = parse_compact_count_u32(&label);
                if parsed > 0 {
                    comment.reply_count = parsed;
                }
            }
            if comment.reply_count == 0 && !comment.replies.is_empty() {
                comment.reply_count = comment.replies.len() as u32;
            }
        }
    }

    Some(comment)
}

fn parse_comment_view_model(vm: &Value, index: &EntityIndex<'_>) -> Option<VideoComment> {
    let comment_key = vm.get("commentKey").and_then(Value::as_str);
    let comment_id = vm.get("commentId").and_then(Value::as_str);
    let toolbar_state_key = vm.get("toolbarStateKey").and_then(Value::as_str);

    let payload = index.get_comment(comment_key, comment_id)?;
    let toolbar_state = index.get_toolbar_state(toolbar_state_key);
    let is_pinned = vm
        .get("pinnedText")
        .and_then(|v| extract_single_line_text(Some(v)))
        .is_some()
        || vm.get("pinnedCommentBadge").is_some();

    parse_comment_entity_payload(payload, toolbar_state, is_pinned)
}

fn parse_comment_entity_payload(
    payload: &Value,
    toolbar_state: Option<&Value>,
    vm_pinned: bool,
) -> Option<VideoComment> {
    let id = payload
        .pointer("/properties/commentId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)?;

    let text = payload
        .pointer("/properties/content/content")
        .and_then(Value::as_str)
        .map(sanitize_multiline_text)
        .unwrap_or_default();

    let published_text = payload
        .pointer("/properties/publishedTime")
        .and_then(Value::as_str)
        .map(sanitize_display_text)
        .unwrap_or_default();

    let author = payload
        .pointer("/author/displayName")
        .and_then(Value::as_str)
        .map(sanitize_display_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "YouTube User".to_string());

    let author_avatar_url = payload
        .pointer("/author/avatarThumbnailUrl")
        .and_then(Value::as_str)
        .and_then(normalize_url)
        .or_else(|| {
            payload
                .pointer("/avatar/image/sources")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .filter_map(|s| s.get("url").and_then(Value::as_str))
                        .next_back()
                        .and_then(normalize_url)
                })
        });

    let author_channel_id = payload
        .pointer("/author/channelId")
        .or_else(|| {
            payload.pointer("/author/channelCommand/innertubeCommand/browseEndpoint/browseId")
        })
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let is_channel_owner = payload
        .pointer("/author/isCreator")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let is_pinned = vm_pinned
        || payload
            .pointer("/properties/pinnedText")
            .and_then(|v| extract_single_line_text(Some(v)))
            .is_some();

    let is_hearted = toolbar_state
        .and_then(|ts| ts.get("heartState"))
        .and_then(Value::as_str)
        == Some("TOOLBAR_HEART_STATE_HEARTED");

    let is_liked = toolbar_state
        .and_then(|ts| ts.get("likeState"))
        .and_then(Value::as_str)
        == Some("TOOLBAR_LIKE_STATE_LIKED");

    let like_raw = if is_liked {
        payload
            .pointer("/toolbar/likeCountLiked")
            .or_else(|| payload.pointer("/toolbar/likeCountNotliked"))
    } else {
        payload
            .pointer("/toolbar/likeCountNotliked")
            .or_else(|| payload.pointer("/toolbar/likeCountLiked"))
    };
    let like_count_text = like_raw
        .and_then(Value::as_str)
        .map(sanitize_display_text)
        .unwrap_or_default();

    let reply_count = payload
        .pointer("/toolbar/replyCount")
        .map(|v| match v {
            Value::Number(n) => n.as_u64().unwrap_or(0) as u32,
            Value::String(s) => parse_compact_count_u32(s),
            _ => 0,
        })
        .unwrap_or(0);

    Some(VideoComment {
        id,
        author,
        author_avatar_url,
        author_channel_id,
        is_channel_owner,
        is_pinned,
        is_hearted,
        text,
        published_text,
        like_count_text,
        reply_count,
        replies_continuation: None,
        replies: Vec::new(),
    })
}

fn parse_legacy_comment_renderer(r: &Value) -> Option<VideoComment> {
    let id = r
        .get("commentId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)?;

    let author = extract_single_line_text(r.get("authorText"))
        .unwrap_or_else(|| "YouTube User".to_string());
    let author_avatar_url =
        extract_largest_thumbnail_url(r.pointer("/authorThumbnail/thumbnails"));
    let author_channel_id = r
        .pointer("/authorEndpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let is_channel_owner = r
        .get("authorIsChannelOwner")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let is_pinned = r.get("pinnedCommentBadge").is_some();
    let is_hearted = r
        .pointer("/actionButtons/commentActionButtonsRenderer/creatorHeart/creatorHeartRenderer/isHearted")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let text = extract_multiline_text(r.get("contentText")).unwrap_or_default();
    let published_text =
        extract_single_line_text(r.get("publishedTimeText")).unwrap_or_default();
    let like_count_text = extract_single_line_text(r.get("voteCount")).unwrap_or_default();

    let reply_count = r
        .get("replyCount")
        .map(|v| match v {
            Value::Number(n) => n.as_u64().unwrap_or(0) as u32,
            Value::String(s) => parse_compact_count_u32(s),
            _ => 0,
        })
        .unwrap_or(0);

    Some(VideoComment {
        id,
        author,
        author_avatar_url,
        author_channel_id,
        is_channel_owner,
        is_pinned,
        is_hearted,
        text,
        published_text,
        like_count_text,
        reply_count,
        replies_continuation: None,
        replies: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// Header, Sort Menu, Buttons, Continuation & Text Helpers
// ---------------------------------------------------------------------------

fn extract_numeric_count_text(hdr: &Value) -> Option<String> {
    extract_single_line_text(hdr.get("countText"))
        .or_else(|| extract_single_line_text(hdr.get("commentsCount")))
        .or_else(|| extract_single_line_text(hdr.get("titleText")))
        .filter(|s| s.chars().any(|c| c.is_ascii_digit()))
}

fn apply_comments_header_to_page(hdr: &Value, page: &mut PagedComments) {
    if page.total_count_text.is_none() {
        page.total_count_text = extract_numeric_count_text(hdr);
    }
    if let Some(sub_items) = hdr
        .pointer("/sortMenu/sortFilterSubMenuRenderer/subMenuItems")
        .and_then(Value::as_array)
    {
        let (top_tok, newest_tok) = extract_sort_menu_tokens(sub_items);
        if page.sort_top_continuation.is_none() {
            page.sort_top_continuation = top_tok;
        }
        if page.sort_newest_continuation.is_none() {
            page.sort_newest_continuation = newest_tok;
        }
    }
    if page.create_comment_params.is_none() {
        page.create_comment_params = hdr
            .get("createRenderer")
            .and_then(find_create_comment_params)
            .or_else(|| find_create_comment_params(hdr));
    }
}

fn apply_comments_header_to_details(hdr: &Value, details: &mut VideoDetails) {
    if details.comment_count_text.is_none() {
        details.comment_count_text = extract_numeric_count_text(hdr);
    }
    if let Some(sub_items) = hdr
        .pointer("/sortMenu/sortFilterSubMenuRenderer/subMenuItems")
        .and_then(Value::as_array)
    {
        let (top_tok, newest_tok) = extract_sort_menu_tokens(sub_items);
        if details.top_comments_continuation.is_none() {
            details.top_comments_continuation = top_tok;
        }
        if details.newest_comments_continuation.is_none() {
            details.newest_comments_continuation = newest_tok;
        }
    }
    if details.create_comment_params.is_none() {
        details.create_comment_params = hdr
            .get("createRenderer")
            .and_then(find_create_comment_params)
            .or_else(|| find_create_comment_params(hdr));
    }
}

fn extract_sort_menu_tokens(sub_items: &[Value]) -> (Option<String>, Option<String>) {
    let mut top = None;
    let mut newest = None;
    let mut positional: Vec<String> = Vec::new();

    for item in sub_items {
        let token = item
            .pointer("/serviceEndpoint/continuationCommand/token")
            .or_else(|| item.pointer("/continuation/reloadContinuationData/continuation"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let Some(tok) = token else {
            continue;
        };
        positional.push(tok.clone());

        let title = item
            .get("title")
            .and_then(|v| extract_single_line_text(Some(v)))
            .unwrap_or_default()
            .to_ascii_lowercase();

        if title.contains("newest") || title.contains("recent") || title.contains("mới nhất") {
            if newest.is_none() {
                newest = Some(tok);
            }
        } else if (title.contains("top") || title.contains("hàng đầu")) && top.is_none() {
            top = Some(tok);
        }
    }

    if top.is_none() {
        top = positional.first().cloned();
    }
    if newest.is_none() {
        newest = positional.get(1).cloned();
    }

    (top, newest)
}

fn extract_like_count_from_buttons(buttons: &[Value]) -> Option<String> {
    let accept_count = |raw: Option<String>| -> Option<String> {
        raw.filter(|s| !s.is_empty() && s.chars().any(|c| c.is_ascii_digit()))
    };

    for btn in buttons {
        // 2024-2026 segmentedLikeDislikeButtonViewModel
        if let Some(like_vm) = btn.pointer(
            "/segmentedLikeDislikeButtonViewModel/likeButtonViewModel/likeButtonViewModel/toggleButtonViewModel/toggleButtonViewModel",
        ) {
            let default_title = like_vm
                .pointer("/defaultButtonViewModel/buttonViewModel/title")
                .and_then(|v| extract_single_line_text(Some(v)));
            if let Some(c) = accept_count(default_title) {
                return Some(c);
            }
            let toggled_title = like_vm
                .pointer("/toggledButtonViewModel/buttonViewModel/title")
                .and_then(|v| extract_single_line_text(Some(v)));
            if let Some(c) = accept_count(toggled_title) {
                return Some(c);
            }
        }

        // Legacy segmentedLikeDislikeButtonRenderer
        if let Some(tbr) =
            btn.pointer("/segmentedLikeDislikeButtonRenderer/likeButton/toggleButtonRenderer")
        {
            if let Some(c) = accept_count(extract_single_line_text(tbr.get("defaultText")))
                .or_else(|| accept_count(extract_single_line_text(tbr.get("toggledText"))))
            {
                return Some(c);
            }
        }

        // Legacy standalone toggleButtonRenderer with LIKE icon
        if let Some(tbr) = btn.get("toggleButtonRenderer") {
            let is_like = tbr
                .pointer("/defaultIcon/iconType")
                .and_then(Value::as_str)
                .is_some_and(|ic| ic.eq_ignore_ascii_case("LIKE"));
            if is_like {
                if let Some(c) = accept_count(extract_single_line_text(tbr.get("defaultText")))
                    .or_else(|| accept_count(extract_single_line_text(tbr.get("toggledText"))))
                {
                    return Some(c);
                }
            }
        }
    }

    None
}

fn extract_continuation_item_token(cir: &Value) -> Option<String> {
    cir.pointer("/continuationEndpoint/continuationCommand/token")
        .or_else(|| cir.pointer("/button/buttonRenderer/command/continuationCommand/token"))
        .or_else(|| {
            cir.pointer("/button/buttonViewModel/onTap/innertubeCommand/continuationCommand/token")
        })
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn extract_first_continuation_token(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(cir) = map.get("continuationItemRenderer") {
                if let Some(tok) = extract_continuation_item_token(cir) {
                    return Some(tok);
                }
            }
            if let Some(tok) = val
                .pointer("/nextContinuationData/continuation")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(tok.to_string());
            }
            for child in map.values() {
                if let Some(found) = extract_first_continuation_token(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(extract_first_continuation_token),
        _ => None,
    }
}

fn find_create_comment_params(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(p) = val
                .pointer("/createCommentEndpoint/createCommentParams")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(p.to_string());
            }
            if let Some(p) = map
                .get("createCommentParams")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(p.to_string());
            }
            for child in map.values() {
                if let Some(found) = find_create_comment_params(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(find_create_comment_params),
        _ => None,
    }
}

fn find_comments_engagement_panel(val: &Value) -> Option<&Value> {
    match val {
        Value::Object(map) => {
            if let Some(panel) = map.get("engagementPanelSectionListRenderer") {
                let is_comments = panel
                    .get("panelIdentifier")
                    .or_else(|| panel.get("targetId"))
                    .and_then(Value::as_str)
                    .is_some_and(|id| id == "engagement-panel-comments-section");
                if is_comments {
                    return Some(panel);
                }
            }
            for child in map.values() {
                if let Some(found) = find_comments_engagement_panel(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(find_comments_engagement_panel),
        _ => None,
    }
}

fn find_comments_item_section(val: &Value) -> Option<&Value> {
    match val {
        Value::Object(map) => {
            if let Some(section) = map.get("itemSectionRenderer") {
                let is_comments = section
                    .get("sectionIdentifier")
                    .or_else(|| section.get("targetId"))
                    .and_then(Value::as_str)
                    .is_some_and(|id| {
                        id == "comment-item-section" || id == "comments-section"
                    });
                if is_comments {
                    return Some(section);
                }
            }
            for child in map.values() {
                if let Some(found) = find_comments_item_section(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(find_comments_item_section),
        _ => None,
    }
}

fn find_object_by_key<'a>(val: &'a Value, target_key: &str) -> Option<&'a Value> {
    match val {
        Value::Object(map) => {
            if let Some(found) = map.get(target_key) {
                return Some(found);
            }
            for child in map.values() {
                if let Some(found) = find_object_by_key(child, target_key) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr
            .iter()
            .find_map(|child| find_object_by_key(child, target_key)),
        _ => None,
    }
}

fn extract_raw_text(node: Option<&Value>) -> Option<String> {
    let val = node?;
    if let Some(s) = val.as_str() {
        return Some(s.to_string());
    }
    if let Some(simple) = val.get("simpleText").and_then(Value::as_str) {
        return Some(simple.to_string());
    }
    if let Some(content) = val.get("content").and_then(Value::as_str) {
        return Some(content.to_string());
    }
    if let Some(runs) = val.get("runs").and_then(Value::as_array) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(Value::as_str))
            .collect();
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    None
}

fn extract_single_line_text(node: Option<&Value>) -> Option<String> {
    extract_raw_text(node)
        .map(|s| sanitize_display_text(&s))
        .filter(|s| !s.is_empty())
}

fn extract_multiline_text(node: Option<&Value>) -> Option<String> {
    extract_raw_text(node)
        .map(|s| sanitize_multiline_text(&s))
        .filter(|s| !s.is_empty())
}

fn normalize_url(raw: &str) -> Option<String> {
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

fn extract_largest_thumbnail_url(node: Option<&Value>) -> Option<String> {
    let arr = node?.as_array()?;
    let best = arr
        .iter()
        .filter_map(|t| {
            let url = t.get("url").and_then(Value::as_str)?;
            let w = t.get("width").and_then(Value::as_u64).unwrap_or(0);
            Some((w, url))
        })
        .max_by_key(|(w, _)| *w)
        .map(|(_, url)| url)?;
    normalize_url(best)
}

fn format_with_commas(n: u64) -> String {
    let digits = n.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use zeflux_core::{AccountProfile, AuthMethod, AuthSecrets, BrowserKind};

    #[test]
    fn parses_modern_video_details_and_player_tags() {
        let next_json = json!({
            "contents": {
                "twoColumnWatchNextResults": {
                    "results": {
                        "results": {
                            "contents": [
                                {
                                    "videoPrimaryInfoRenderer": {
                                        "title": { "runs": [{ "text": "Rick Astley - Never Gonna Give You Up &amp; Live" }] },
                                        "viewCount": {
                                            "videoViewCountRenderer": {
                                                "viewCount": { "simpleText": "1,844,480,936 views" }
                                            }
                                        },
                                        "dateText": { "simpleText": "Oct 24, 2009" },
                                        "videoActions": {
                                            "menuRenderer": {
                                                "topLevelButtons": [
                                                    {
                                                        "segmentedLikeDislikeButtonViewModel": {
                                                            "likeButtonViewModel": {
                                                                "likeButtonViewModel": {
                                                                    "toggleButtonViewModel": {
                                                                        "toggleButtonViewModel": {
                                                                            "defaultButtonViewModel": {
                                                                                "buttonViewModel": { "title": "19M" }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                ]
                                            }
                                        }
                                    }
                                },
                                {
                                    "videoSecondaryInfoRenderer": {
                                        "owner": {
                                            "videoOwnerRenderer": {
                                                "title": {
                                                    "runs": [{
                                                        "text": "Rick Astley",
                                                        "navigationEndpoint": {
                                                            "browseEndpoint": { "browseId": "UCuAXFkgsw1L7xaCfnd5JJOw" }
                                                        }
                                                    }]
                                                },
                                                "thumbnail": {
                                                    "thumbnails": [
                                                        { "url": "//yt3.ggpht.com/s48.jpg", "width": 48 },
                                                        { "url": "//yt3.ggpht.com/s176.jpg", "width": 176 }
                                                    ]
                                                },
                                                "subscriberCountText": { "simpleText": "4.56M subscribers" }
                                            }
                                        },
                                        "attributedDescription": {
                                            "content": "00:00 Intro &amp; Credits\n00:18 Verse 1\nhttps://example.com"
                                        }
                                    }
                                }
                            ]
                        }
                    }
                }
            },
            "engagementPanels": [
                {
                    "engagementPanelSectionListRenderer": {
                        "panelIdentifier": "engagement-panel-comments-section",
                        "header": {
                            "engagementPanelTitleHeaderRenderer": {
                                "contextualInfo": { "runs": [{ "text": "2.4M" }] },
                                "menu": {
                                    "sortFilterSubMenuRenderer": {
                                        "subMenuItems": [
                                            {
                                                "title": "Top comments",
                                                "serviceEndpoint": {
                                                    "continuationCommand": { "token": "tok-sort-top" }
                                                }
                                            },
                                            {
                                                "title": "Newest first",
                                                "serviceEndpoint": {
                                                    "continuationCommand": { "token": "tok-sort-newest" }
                                                }
                                            }
                                        ]
                                    }
                                }
                            }
                        },
                        "content": {
                            "sectionListRenderer": {
                                "contents": [
                                    {
                                        "itemSectionRenderer": {
                                            "contents": [
                                                {
                                                    "continuationItemRenderer": {
                                                        "continuationEndpoint": {
                                                            "continuationCommand": { "token": "tok-comments-init" }
                                                        }
                                                    }
                                                }
                                            ]
                                        }
                                    }
                                ]
                            }
                        }
                    }
                }
            ]
        });

        let player_json = json!({
            "videoDetails": {
                "keywords": ["rick astley", "80s pop", "Rick Astley", "music video"]
            }
        });

        let mut details = parse_video_details_json("dQw4w9WgXcQ", &next_json);
        merge_player_details_json(&mut details, &player_json);

        assert_eq!(details.video_id, "dQw4w9WgXcQ");
        assert_eq!(details.title, "Rick Astley - Never Gonna Give You Up & Live");
        assert_eq!(details.channel, "Rick Astley");
        assert_eq!(
            details.channel_id.as_deref(),
            Some("UCuAXFkgsw1L7xaCfnd5JJOw")
        );
        assert_eq!(
            details.channel_avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/s176.jpg")
        );
        assert_eq!(
            details.subscriber_count_text.as_deref(),
            Some("4.56M subscribers")
        );
        assert_eq!(
            details.view_count_text.as_deref(),
            Some("1,844,480,936 views")
        );
        assert_eq!(details.like_count_text.as_deref(), Some("19M"));
        assert_eq!(details.publish_date_text.as_deref(), Some("Oct 24, 2009"));
        assert_eq!(
            details.description,
            "00:00 Intro & Credits\n00:18 Verse 1\nhttps://example.com"
        );
        assert_eq!(details.tags, vec!["rick astley", "80s pop", "music video"]);
        assert_eq!(
            details.thumbnail_hd_url.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg")
        );
        assert_eq!(
            details.comments_continuation.as_deref(),
            Some("tok-comments-init")
        );
        assert_eq!(
            details.top_comments_continuation.as_deref(),
            Some("tok-sort-top")
        );
        assert_eq!(
            details.newest_comments_continuation.as_deref(),
            Some("tok-sort-newest")
        );
        assert_eq!(details.comment_count_text.as_deref(), Some("2.4M"));
    }

    #[test]
    fn parses_modern_comment_entity_payload_header_replies_and_next_page() {
        let comments_json = json!({
            "onResponseReceivedEndpoints": [
                {
                    "reloadContinuationItemsCommand": {
                        "targetId": "comments-section",
                        "continuationItems": [
                            {
                                "commentsHeaderRenderer": {
                                    "countText": { "runs": [{ "text": "2,400,123 Comments" }] },
                                    "sortMenu": {
                                        "sortFilterSubMenuRenderer": {
                                            "subMenuItems": [
                                                {
                                                    "title": "Top comments",
                                                    "serviceEndpoint": {
                                                        "continuationCommand": { "token": "hdr-top-tok" }
                                                    }
                                                },
                                                {
                                                    "title": "Newest first",
                                                    "serviceEndpoint": {
                                                        "continuationCommand": { "token": "hdr-newest-tok" }
                                                    }
                                                }
                                            ]
                                        }
                                    },
                                    "createRenderer": {
                                        "commentSimpleboxRenderer": {
                                            "submitButton": {
                                                "buttonRenderer": {
                                                    "serviceEndpoint": {
                                                        "createCommentEndpoint": {
                                                            "createCommentParams": "EgtkUXc0dzlXZ1hjUSoCCABQ"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        ]
                    }
                },
                {
                    "reloadContinuationItemsCommand": {
                        "targetId": "comment-item-section",
                        "continuationItems": [
                            {
                                "commentThreadRenderer": {
                                    "commentViewModel": {
                                        "commentViewModel": {
                                            "commentKey": "key-c1",
                                            "commentId": "UgxPinned1",
                                            "toolbarStateKey": "tb-c1",
                                            "pinnedText": "Pinned by Rick Astley"
                                        }
                                    },
                                    "replies": {
                                        "commentRepliesRenderer": {
                                            "contents": [
                                                {
                                                    "continuationItemRenderer": {
                                                        "continuationEndpoint": {
                                                            "continuationCommand": {
                                                                "token": "tok-replies-for-c1"
                                                            }
                                                        }
                                                    }
                                                }
                                            ]
                                        }
                                    }
                                }
                            },
                            {
                                "continuationItemRenderer": {
                                    "continuationEndpoint": {
                                        "continuationCommand": {
                                            "token": "tok-comments-page-2"
                                        }
                                    }
                                }
                            }
                        ]
                    }
                }
            ],
            "frameworkUpdates": {
                "entityBatchUpdate": {
                    "mutations": [
                        {
                            "entityKey": "key-c1",
                            "payload": {
                                "commentEntityPayload": {
                                    "key": "key-c1",
                                    "properties": {
                                        "commentId": "UgxPinned1",
                                        "content": { "content": "Line 1 &amp; 01:23\nCha\u{0302}\u{0301}p Nie\u{0302}\u{0323}m" },
                                        "publishedTime": "1 year ago"
                                    },
                                    "author": {
                                        "channelId": "UCuAXFkgsw1L7xaCfnd5JJOw",
                                        "displayName": "@RickAstleyYT",
                                        "avatarThumbnailUrl": "//yt3.ggpht.com/rick-avatar.jpg",
                                        "isCreator": true
                                    },
                                    "toolbar": {
                                        "likeCountLiked": "142K",
                                        "likeCountNotliked": "141K",
                                        "replyCount": "763"
                                    }
                                }
                            }
                        },
                        {
                            "entityKey": "tb-c1",
                            "payload": {
                                "engagementToolbarStateEntityPayload": {
                                    "key": "tb-c1",
                                    "likeState": "TOOLBAR_LIKE_STATE_INDIFFERENT",
                                    "heartState": "TOOLBAR_HEART_STATE_HEARTED"
                                }
                            }
                        }
                    ]
                }
            }
        });

        let page = parse_comments_page_json(&comments_json);
        assert_eq!(page.total_count_text.as_deref(), Some("2,400,123 Comments"));
        assert_eq!(page.sort_top_continuation.as_deref(), Some("hdr-top-tok"));
        assert_eq!(
            page.sort_newest_continuation.as_deref(),
            Some("hdr-newest-tok")
        );
        assert_eq!(
            page.create_comment_params.as_deref(),
            Some("EgtkUXc0dzlXZ1hjUSoCCABQ")
        );
        // Critical: next-page continuation must NOT be overwritten by thread's replies token!
        assert_eq!(page.continuation.as_deref(), Some("tok-comments-page-2"));
        assert_eq!(page.items.len(), 1);

        let c = &page.items[0];
        assert_eq!(c.id, "UgxPinned1");
        assert_eq!(c.author, "@RickAstleyYT");
        assert_eq!(
            c.author_avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/rick-avatar.jpg")
        );
        assert_eq!(
            c.author_channel_id.as_deref(),
            Some("UCuAXFkgsw1L7xaCfnd5JJOw")
        );
        assert!(c.is_channel_owner);
        assert!(c.is_pinned);
        assert!(c.is_hearted);
        assert_eq!(c.text, "Line 1 & 01:23\nChấp Niệm");
        assert_eq!(c.published_text, "1 year ago");
        assert_eq!(c.like_count_text, "141K");
        assert_eq!(c.reply_count, 763);
        assert_eq!(
            c.replies_continuation.as_deref(),
            Some("tok-replies-for-c1")
        );
    }

    #[test]
    fn parses_legacy_comment_renderer_and_modern_replies_page() {
        let legacy_json = json!({
            "onResponseReceivedEndpoints": [
                {
                    "appendContinuationItemsAction": {
                        "continuationItems": [
                            {
                                "commentThreadRenderer": {
                                    "comment": {
                                        "commentRenderer": {
                                            "commentId": "UgzLegacy99",
                                            "authorText": { "simpleText": "Classic Listener" },
                                            "authorThumbnail": {
                                                "thumbnails": [
                                                    { "url": "https://yt3.ggpht.com/s48.jpg", "width": 48 },
                                                    { "url": "https://yt3.ggpht.com/s88.jpg", "width": 88 }
                                                ]
                                            },
                                            "authorEndpoint": {
                                                "browseEndpoint": { "browseId": "UClegacy123" }
                                            },
                                            "authorIsChannelOwner": false,
                                            "pinnedCommentBadge": { "pinnedCommentBadgeRenderer": {} },
                                            "actionButtons": {
                                                "commentActionButtonsRenderer": {
                                                    "creatorHeart": {
                                                        "creatorHeartRenderer": { "isHearted": true }
                                                    }
                                                }
                                            },
                                            "contentText": {
                                                "runs": [
                                                    { "text": "Great solo at " },
                                                    { "text": "02:14" },
                                                    { "text": "\nBest version!" }
                                                ]
                                            },
                                            "publishedTimeText": { "runs": [{ "text": "3 weeks ago" }] },
                                            "voteCount": { "simpleText": "420" },
                                            "replyCount": 4
                                        }
                                    },
                                    "replies": {
                                        "commentRepliesRenderer": {
                                            "viewReplies": {
                                                "buttonRenderer": {
                                                    "command": {
                                                        "continuationCommand": { "token": "legacy-replies-tok" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        ]
                    }
                }
            ]
        });

        let legacy_page = parse_comments_page_json(&legacy_json);
        assert_eq!(legacy_page.items.len(), 1);
        let c = &legacy_page.items[0];
        assert_eq!(c.id, "UgzLegacy99");
        assert_eq!(c.author, "Classic Listener");
        assert_eq!(
            c.author_avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/s88.jpg")
        );
        assert_eq!(c.author_channel_id.as_deref(), Some("UClegacy123"));
        assert!(!c.is_channel_owner);
        assert!(c.is_pinned);
        assert!(c.is_hearted);
        assert_eq!(c.text, "Great solo at 02:14\nBest version!");
        assert_eq!(c.published_text, "3 weeks ago");
        assert_eq!(c.like_count_text, "420");
        assert_eq!(c.reply_count, 4);
        assert_eq!(
            c.replies_continuation.as_deref(),
            Some("legacy-replies-tok")
        );

        // Modern 2026 replies page (top-level `commentViewModel` + "Show more replies" button token)
        let replies_json = json!({
            "onResponseReceivedEndpoints": [
                {
                    "appendContinuationItemsAction": {
                        "continuationItems": [
                            {
                                "commentViewModel": {
                                    "commentKey": "reply-key-1",
                                    "commentId": "UgxReply1",
                                    "toolbarStateKey": "reply-tb-1"
                                }
                            },
                            {
                                "continuationItemRenderer": {
                                    "button": {
                                        "buttonRenderer": {
                                            "command": {
                                                "continuationCommand": {
                                                    "token": "tok-more-replies"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        ]
                    }
                }
            ],
            "frameworkUpdates": {
                "entityBatchUpdate": {
                    "mutations": [
                        {
                            "entityKey": "reply-key-1",
                            "payload": {
                                "commentEntityPayload": {
                                    "key": "reply-key-1",
                                    "properties": {
                                        "commentId": "UgxReply1",
                                        "content": { "content": "Totally agree!" },
                                        "publishedTime": "4 hours ago"
                                    },
                                    "author": {
                                        "channelId": "UCreplier1",
                                        "displayName": "@listener",
                                        "avatarThumbnailUrl": "https://yt3.ggpht.com/replier.jpg",
                                        "isCreator": false
                                    },
                                    "toolbar": {
                                        "likeCountNotliked": "19"
                                    }
                                }
                            }
                        }
                    ]
                }
            }
        });

        let replies_page = parse_comments_page_json(&replies_json);
        assert_eq!(replies_page.items.len(), 1);
        assert_eq!(replies_page.items[0].id, "UgxReply1");
        assert_eq!(replies_page.items[0].author, "@listener");
        assert_eq!(replies_page.items[0].text, "Totally agree!");
        assert_eq!(replies_page.items[0].like_count_text, "19");
        assert_eq!(
            replies_page.continuation.as_deref(),
            Some("tok-more-replies")
        );
    }

    #[tokio::test]
    async fn post_comment_strictly_refuses_signed_out_incognito_and_empty_inputs() {
        let client = VideoDetailsClient::new(Client::new());

        // 1. No AuthManager attached
        let err_none = client
            .post_comment(None, "params-123", "Hello!")
            .await
            .expect_err("must refuse without auth");
        assert!(err_none.to_string().contains("Sign in"));

        // 2. AuthManager attached, but no active account
        let auth = AuthManager::in_memory().unwrap();
        let err_signed_out = client
            .post_comment(Some(&auth), "params-123", "Hello!")
            .await
            .expect_err("must refuse when signed out");
        assert!(err_signed_out.to_string().contains("Sign in"));

        // Populate an active account + secrets inside isolated in-memory store/keychain
        let acct = AccountProfile {
            id: "acct-test-1".into(),
            display_name: "Demo Listener".into(),
            handle: Some("@demolistener".into()),
            email: Some("demo@example.com".into()),
            avatar_url: Some("https://yt3.ggpht.com/demo.jpg".into()),
            channel_id: Some("UCdemo123".into()),
            is_premium: false,
            auth_method: AuthMethod::BrowserSession(BrowserKind::Chrome),
            keychain_key: "acct-test-1-key".into(),
            is_active: true,
            added_at: Utc::now().timestamp(),
            last_synced_at: None,
        };
        auth.store().upsert_account(&acct).unwrap();
        auth.keychain()
            .save_secrets(
                &acct.keychain_key,
                &AuthSecrets {
                    cookie_header: Some("SID=demo; SAPISID=demo_sapisid".into()),
                    sapisid: Some("demo_sapisid".into()),
                    netscape_cookies_txt: None,
                    oauth_access_token: None,
                    oauth_refresh_token: None,
                    oauth_expires_at: None,
                    browser_source: Some(BrowserKind::Chrome),
                },
            )
            .unwrap();

        // 3. Incognito mode enabled -> MUST refuse before touching network!
        auth.set_incognito(true);
        let err_incog = client
            .post_comment(Some(&auth), "params-123", "Hello!")
            .await
            .expect_err("must refuse in Incognito mode");
        assert!(err_incog.to_string().contains("Incognito"));

        // 4. Signed in (not Incognito) with empty/whitespace text or missing params -> refuse!
        auth.set_incognito(false);
        let err_blank = client
            .post_comment(Some(&auth), "params-123", "   \n\t  ")
            .await
            .expect_err("must refuse blank comment");
        assert!(err_blank.to_string().contains("empty"));

        let err_no_params = client
            .post_comment(Some(&auth), "   ", "Great track!")
            .await
            .expect_err("must refuse empty params");
        assert!(err_no_params.to_string().contains("unavailable"));
    }

    #[test]
    fn compact_counts_thumbnail_candidates_and_image_magic_helpers() {
        assert_eq!(parse_compact_count_u32("763"), 763);
        assert_eq!(parse_compact_count_u32("1,234"), 1234);
        assert_eq!(parse_compact_count_u32("1.2K"), 1200);
        assert_eq!(parse_compact_count_u32("2.5M"), 2_500_000);
        assert_eq!(parse_compact_count_u32("3 replies"), 3);
        assert_eq!(parse_compact_count_u32(""), 0);

        let urls = build_thumbnail_hd_candidates(
            "dQw4w9WgXcQ",
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hq720.jpg"),
        );
        assert_eq!(
            urls,
            vec![
                "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg",
                "https://i.ytimg.com/vi/dQw4w9WgXcQ/sddefault.jpg",
                "https://i.ytimg.com/vi/dQw4w9WgXcQ/hq720.jpg",
                "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
            ]
        );

        assert!(is_valid_image_bytes(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(is_valid_image_bytes(&[
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A
        ]));
        assert!(is_valid_image_bytes(b"RIFF\x00\x00\x00\x00WEBP"));
        assert!(!is_valid_image_bytes(b"<html>404</html>"));
    }
}
