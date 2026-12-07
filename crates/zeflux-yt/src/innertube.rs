use crate::http::{
    build_http_client, is_valid_channel_id, read_bounded_json, MAX_RESPONSE_BYTES,
};
use crate::text::sanitize_display_text;
use crate::ytdlp::YtDlpResolver;
use anyhow::{anyhow, Context, Result};
use reqwest::header::HeaderMap;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashSet;
use tracing::debug;
use url::Url;
use zeflux_core::MediaItem;

const YT_WEB_SEARCH_URL: &str = "https://www.youtube.com/youtubei/v1/search?prettyPrint=false";
const YT_WEB_BROWSE_URL: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YT_WEB_NEXT_URL: &str = "https://www.youtube.com/youtubei/v1/next?prettyPrint=false";
const YT_MUSIC_SEARCH_URL: &str = "https://music.youtube.com/youtubei/v1/search?prettyPrint=false";
const YT_MUSIC_BROWSE_URL: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";

/// Paginated InnerTube result batch returned by Watch, Listen, and Search infinite scroll.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PagedFeed {
    pub items: Vec<MediaItem>,
    pub continuation: Option<String>,
}

/// Paginated Smart Up Next / Autoplay recommendations for Music Auto-Mix or Watch Next feeds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpNextPage {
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

/// Recursively extract the next InnerTube pagination continuation token from a `WEB`
/// (`continuationItemRenderer.continuationEndpoint.continuationCommand.token`) or `WEB_REMIX`
/// (`nextContinuationData.continuation`) JSON response.
pub fn extract_continuation_token(root: &Value) -> Option<String> {
    match root {
        Value::Object(map) => {
            if let Some(tok) = root
                .pointer(
                    "/continuationItemRenderer/continuationEndpoint/continuationCommand/token",
                )
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(tok.to_string());
            }
            if let Some(tok) = root
                .pointer("/nextContinuationData/continuation")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(tok.to_string());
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
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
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

/// Direct YouTube & YouTube Music InnerTube HTTP client (`WEB` and `WEB_REMIX` contexts)
/// with graceful `yt-dlp` fallback.
#[derive(Clone, Debug)]
pub struct InnerTubeClient {
    http: Client,
    ytdlp: YtDlpResolver,
}

impl Default for InnerTubeClient {
    fn default() -> Self {
        Self::new()
    }
}

impl InnerTubeClient {
    pub fn new() -> Self {
        Self {
            http: build_http_client(),
            ytdlp: YtDlpResolver::new(),
        }
    }

    pub fn with_components(http: Client, ytdlp: YtDlpResolver) -> Self {
        Self { http, ytdlp }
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

    fn web_remix_context() -> Value {
        json!({
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20251201.01.00",
                "hl": "en",
                "gl": "US"
            }
        })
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
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        let primary = if music_only {
            self.search_music_innertube(trimmed, auth_headers).await
        } else {
            self.search_web_innertube(trimmed, auth_headers).await
        };

        match primary {
            Ok(items) if !items.is_empty() => Ok(items),
            Ok(_) => {
                debug!("InnerTube search returned empty for '{trimmed}', falling back to yt-dlp");
                self.ytdlp.search(trimmed, 12, music_only).await
            }
            Err(err) => {
                debug!("InnerTube search failed ({err}), falling back to yt-dlp");
                self.ytdlp.search(trimmed, 12, music_only).await
            }
        }
    }

    /// Real-time YouTube or YouTube Music search with pagination (`PagedFeed`).
    pub async fn search_paged_with_headers(
        &self,
        query: &str,
        music_only: bool,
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
            self.search_music_innertube_paged(trimmed, auth_headers)
                .await
        } else {
            self.search_web_innertube_paged(trimmed, auth_headers).await
        };

        match primary {
            Ok(feed) if !feed.items.is_empty() => Ok(feed),
            Ok(_) => {
                debug!("InnerTube search returned empty for '{trimmed}', falling back to yt-dlp");
                let items = self.ytdlp.search(trimmed, 12, music_only).await?;
                Ok(PagedFeed {
                    items,
                    continuation: None,
                })
            }
            Err(err) => {
                debug!("InnerTube search failed ({err}), falling back to yt-dlp");
                let items = self.ytdlp.search(trimmed, 12, music_only).await?;
                Ok(PagedFeed {
                    items,
                    continuation: None,
                })
            }
        }
    }

    async fn search_web_innertube(
        &self,
        query: &str,
        auth_headers: &HeaderMap,
    ) -> Result<Vec<MediaItem>> {
        Ok(self
            .search_web_innertube_paged(query, auth_headers)
            .await?
            .items)
    }

    async fn search_web_innertube_paged(
        &self,
        query: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let body = json!({
            "context": Self::web_context(),
            "query": query,
            "params": "EgIQAQ%3D%3D"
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
            "context": Self::web_context(),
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
            "context": Self::web_context(),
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
                PagedFeed {
                    items: p.items,
                    continuation: p.continuation.map(|t| format!("search:{t}")),
                }
            } else {
                let raw = tok.strip_prefix("browse:").unwrap_or(tok);
                let p = self.browse_web_continuation(raw, auth_headers).await?;
                PagedFeed {
                    items: p.items,
                    continuation: p.continuation.map(|t| format!("browse:{t}")),
                }
            };
            backfill_channel(&mut page.items, None);
            return Ok(page);
        }

        let cid = channel_id.trim();
        if is_valid_channel_id(cid) {
            match self
                .browse_web_innertube_raw_with_params(
                    cid,
                    Some("EgZ2aWRlb3PyBgQKAjoA"),
                    auth_headers,
                )
                .await
            {
                Ok(val) => {
                    let mut items = parse_web_response_json(&val);
                    let next = extract_continuation_token(&val);
                    if !items.is_empty() {
                        let header_avatar = extract_channel_header_avatar(&val);
                        backfill_channel(&mut items, header_avatar.as_deref());
                        return Ok(PagedFeed {
                            items,
                            continuation: next.map(|t| format!("browse:{t}")),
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
            return Ok(PagedFeed::default());
        }
        let page = self
            .search_paged_with_headers(&clean_name, false, None, auth_headers)
            .await?;
        Ok(PagedFeed {
            items: page.items,
            continuation: page.continuation.map(|t| format!("search:{t}")),
        })
    }

    async fn browse_web_continuation(
        &self,
        token: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        let body = json!({
            "context": Self::web_context(),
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

    async fn search_music_innertube(
        &self,
        query: &str,
        auth_headers: &HeaderMap,
    ) -> Result<Vec<MediaItem>> {
        Ok(self
            .search_music_innertube_paged(query, auth_headers)
            .await?
            .items)
    }

    async fn search_music_innertube_paged(
        &self,
        query: &str,
        auth_headers: &HeaderMap,
    ) -> Result<PagedFeed> {
        // First request with YouTube Music Songs filter (`EgWKAQIIAWoKEAMQBBAJEAoQBQ%3D%3D`).
        let body = json!({
            "context": Self::web_remix_context(),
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
                "context": Self::web_remix_context(),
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
            "context": Self::web_remix_context(),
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
            "context": Self::web_remix_context(),
            "browseId": browse_id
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
            "context": Self::web_remix_context(),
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
                            "context": Self::web_context(),
                            "videoId": clean_seed
                        }),
                        format!("https://www.youtube.com/watch?v={clean_seed}"),
                    )
                } else {
                    (
                        json!({
                            "context": Self::web_context(),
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
                        "context": Self::web_context(),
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

        // First page when signed in: real personalized `FEwhat_to_watch` Home feed,
        // falling back ONLY to the user's own `FEsubscriptions` (never anonymous wildlife search!).
        if is_authenticated {
            match self
                .browse_web_innertube_paged("FEwhat_to_watch", auth_headers)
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

            let subs = self
                .browse_web_innertube_paged("FEsubscriptions", auth_headers)
                .await
                .context("Failed to load personalized YouTube Home and Subscriptions feed")?;
            return Ok(PagedFeed {
                items: subs.items.into_iter().take(24).collect(),
                continuation: subs.continuation.map(|t| format!("browse:{t}")),
            });
        }

        // Anonymous first page: merge first two live discovery topics and expose continuation.
        let (batch_a, batch_b) = tokio::join!(
            self.search_web_innertube_paged(WATCH_DISCOVERY_QUERIES[0], auth_headers),
            self.search_web_innertube_paged(WATCH_DISCOVERY_QUERIES[1], auth_headers)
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

        debug!("InnerTube Listen feed returned empty, falling back to yt-dlp");
        let items = self.ytdlp.search("official audio music", 16, true).await?;
        Ok(PagedFeed {
            items,
            continuation: None,
        })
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

    let is_live = (length_text
        .as_deref()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("live")))
        || (length_text.is_none() && has_live_badge(v));

    let view_count = v
        .get("viewCountText")
        .or_else(|| v.get("shortViewCountText"))
        .and_then(extract_text)
        .and_then(|s| parse_view_count(&s));

    let published_text = v.get("publishedTimeText").and_then(extract_text);

    let thumbnail_url = Some(select_best_16_9_thumbnail_from_value(
        v.get("thumbnail"),
        video_id,
        false,
    ));

    let channel_avatar_url = extract_video_renderer_channel_avatar(v);

    let mut item = MediaItem::from_youtube(
        video_id,
        sanitize_display_text(&title),
        sanitize_display_text(&channel),
    );
    item.channel_id = channel_id;
    item.channel_avatar_url = channel_avatar_url;
    item.duration_sec = duration_sec;
    item.thumbnail_url = thumbnail_url;
    item.view_count = view_count;
    item.published_text = published_text.map(|s| sanitize_display_text(&s));
    item.is_music = false;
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
                let lower = text.to_ascii_lowercase();
                if view_count.is_none()
                    && (lower.contains("view")
                        || lower.contains("watching")
                        || lower.contains("lượt xem"))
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
    let mut is_live = false;
    if let Some(overlays) = lvm.pointer("/contentImage/thumbnailViewModel/overlays") {
        extract_lockup_overlay_badges(overlays, &mut duration_sec, &mut is_live);
    }

    let mut item = MediaItem::from_youtube(
        video_id,
        sanitize_display_text(&title),
        sanitize_display_text(&channel),
    );
    item.channel_id = channel_id;
    item.channel_avatar_url = channel_avatar_url;
    item.duration_sec = duration_sec;
    item.thumbnail_url = thumbnail_url;
    item.view_count = view_count;
    item.published_text = published_text.map(|s| sanitize_display_text(&s));
    item.is_music = false;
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

fn extract_lockup_overlay_badges(val: &Value, duration_sec: &mut f64, is_live: &mut bool) {
    match val {
        Value::Object(map) => {
            if let Some(badge) = map.get("thumbnailBadgeViewModel") {
                if let Some(style) = badge.get("badgeStyle").and_then(Value::as_str) {
                    if style.contains("LIVE") {
                        *is_live = true;
                    }
                }
                if let Some(text) = badge.get("text").and_then(Value::as_str) {
                    let trimmed = text.trim();
                    if trimmed.eq_ignore_ascii_case("live") {
                        *is_live = true;
                    } else if *duration_sec <= 0.0 {
                        if let Some(d) = parse_duration_text(trimmed) {
                            *duration_sec = d;
                        }
                    }
                }
            }
            for child in map.values() {
                extract_lockup_overlay_badges(child, duration_sec, is_live);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                extract_lockup_overlay_badges(child, duration_sec, is_live);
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
        })?;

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
                if label.eq_ignore_ascii_case("live") {
                    return true;
                }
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
}
