use crate::http::{read_bounded_text, shared_http_client, MAX_RESPONSE_BYTES};
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::time::Duration;
use tracing::debug;
use zeflux_core::{SponsorCategory, SponsorSegment};

const SPONSORBLOCK_API_BASE: &str = "https://sponsor.ajay.app/api/skipSegments";
const DEFAULT_CATEGORIES_PARAM: &str =
    "%5B%22sponsor%22,%22selfpromo%22,%22interaction%22,%22intro%22,%22outro%22,%22music_offtopic%22%5D";

/// One of the many videos sharing the queried hash prefix; its text is borrowed because all
/// but one entry is thrown away.
#[derive(Debug, Deserialize)]
struct SbVideoEntry<'a> {
    #[serde(borrow, rename = "videoID")]
    video_id: Cow<'a, str>,
    #[serde(borrow, default)]
    segments: Vec<SbRawSegment<'a>>,
}

#[derive(Debug, Deserialize)]
struct SbRawSegment<'a> {
    #[serde(borrow, rename = "UUID", default)]
    uuid: Cow<'a, str>,
    #[serde(borrow, default)]
    category: Cow<'a, str>,
    #[serde(borrow, rename = "actionType", default)]
    action_type: Cow<'a, str>,
    #[serde(default)]
    segment: Vec<f64>,
}

/// Compute the 4-hex-character lowercase SHA-256 hash prefix for privacy-preserving
/// SponsorBlock k-anonymity lookups.
pub fn sha256_prefix_4(video_id: &str) -> String {
    let digest = Sha256::digest(video_id.as_bytes());
    format!("{:02x}{:02x}", digest[0], digest[1])
}

/// Build the privacy-preserving SponsorBlock API URL for a given `video_id`.
pub fn build_skip_segments_url(video_id: &str) -> String {
    let prefix = sha256_prefix_4(video_id);
    format!("{SPONSORBLOCK_API_BASE}/{prefix}?categories={DEFAULT_CATEGORIES_PARAM}")
}

/// Parse a SponsorBlock prefix response JSON and extract only skip segments matching
/// `video_id`, sorted by `start_sec`.
pub fn parse_sponsorblock_response(video_id: &str, body: &str) -> Vec<SponsorSegment> {
    let entries: Vec<SbVideoEntry> = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(err) => {
            debug!("SponsorBlock JSON parse error for {video_id}: {err}");
            return Vec::new();
        }
    };

    let mut result = Vec::new();
    for entry in entries {
        if entry.video_id != video_id {
            continue;
        }
        for seg in entry.segments {
            if !seg.action_type.is_empty() && seg.action_type != "skip" {
                continue;
            }
            if seg.segment.len() < 2 {
                continue;
            }
            let start_sec = seg.segment[0];
            let end_sec = seg.segment[1];
            if !start_sec.is_finite() || !end_sec.is_finite() || end_sec <= start_sec {
                continue;
            }
            result.push(SponsorSegment {
                uuid: seg.uuid.into_owned(),
                category: SponsorCategory::from_api_str(&seg.category),
                start_sec: start_sec.max(0.0),
                end_sec,
            });
        }
    }

    result.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
    result
}

/// Privacy-preserving SponsorBlock client (k-anonymity 4-hex-char SHA-256 prefix).
#[derive(Clone, Debug)]
pub struct SponsorBlockClient {
    http: Client,
}

impl Default for SponsorBlockClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SponsorBlockClient {
    pub fn new() -> Self {
        Self {
            http: shared_http_client(),
        }
    }

    pub fn with_client(http: Client) -> Self {
        Self { http }
    }

    /// Fetch skip segments for a YouTube `video_id`.
    /// Gracefully returns an empty `Vec` on 404, offline state, timeout, or parse failure.
    pub async fn fetch_segments(&self, video_id: &str) -> Vec<SponsorSegment> {
        let trimmed = video_id.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }

        let url = build_skip_segments_url(trimmed);
        let resp = match self.http.get(&url).timeout(Duration::from_secs(5)).send().await {
            Ok(r) => r,
            Err(err) => {
                debug!("SponsorBlock request failed for {trimmed}: {err}");
                return Vec::new();
            }
        };

        if !resp.status().is_success() {
            debug!(
                "SponsorBlock returned status {} for {trimmed}",
                resp.status()
            );
            return Vec::new();
        }

        match read_bounded_text(resp, MAX_RESPONSE_BYTES).await {
            Ok(body) => parse_sponsorblock_response(trimmed, &body),
            Err(err) => {
                debug!("SponsorBlock body read failed for {trimmed}: {err}");
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_prefix_matches_known_digest() {
        // SHA-256("dQw4w9WgXcQ") = 5f6b0b4e201f2a7e66927abb5cadeec81624dcc8efe6644b78aa182213f653a2
        let prefix = sha256_prefix_4("dQw4w9WgXcQ");
        assert_eq!(prefix.len(), 4);
        assert!(prefix.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(prefix, "5f6b");

        let url = build_skip_segments_url("dQw4w9WgXcQ");
        assert!(url.starts_with("https://sponsor.ajay.app/api/skipSegments/5f6b?"));
    }

    #[test]
    fn parses_matching_video_and_ignores_others_and_non_skip() {
        let payload = r#"[
            {
                "videoID": "otherVideo1",
                "segments": [
                    { "UUID": "u0", "category": "sponsor", "actionType": "skip", "segment": [10.0, 25.0] }
                ]
            },
            {
                "videoID": "targetVid11",
                "segments": [
                    { "UUID": "u2", "category": "outro", "actionType": "skip", "segment": [180.5, 200.0] },
                    { "UUID": "u1", "category": "sponsor", "actionType": "skip", "segment": [32.0, 68.4] },
                    { "UUID": "u3", "category": "poi_highlight", "actionType": "poi", "segment": [12.0, 12.0] },
                    { "UUID": "u4", "category": "intro", "actionType": "skip", "segment": [0.0, 8.2] },
                    { "UUID": "u5", "category": "selfpromo", "actionType": "skip", "segment": [90.0, 85.0] }
                ]
            }
        ]"#;

        let segments = parse_sponsorblock_response("targetVid11", payload);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].uuid, "u4");
        assert_eq!(segments[0].category, SponsorCategory::Intro);
        assert!((segments[0].start_sec - 0.0).abs() < 1e-6);
        assert!((segments[0].end_sec - 8.2).abs() < 1e-6);

        assert_eq!(segments[1].uuid, "u1");
        assert_eq!(segments[1].category, SponsorCategory::Sponsor);
        assert!((segments[1].start_sec - 32.0).abs() < 1e-6);

        assert_eq!(segments[2].uuid, "u2");
        assert_eq!(segments[2].category, SponsorCategory::Outro);
    }

    #[test]
    fn invalid_json_returns_empty() {
        assert!(parse_sponsorblock_response("abc12345678", "not json").is_empty());
        assert!(parse_sponsorblock_response("abc12345678", "[]").is_empty());
    }
}
