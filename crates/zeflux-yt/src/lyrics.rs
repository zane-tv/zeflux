use crate::http::{read_bounded_json, read_bounded_text, shared_http_client, MAX_RESPONSE_BYTES};
use crate::text::sanitize_display_text;
use crate::ytdlp::CaptionTrack;
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;
use tracing::debug;
use zeflux_core::LyricLine;

const LRCLIB_GET_URL: &str = "https://lrclib.net/api/get";
const LRCLIB_SEARCH_URL: &str = "https://lrclib.net/api/search";

/// Maximum allowed duration difference (seconds) between a YouTube video and an LRCLIB
/// synced track before rejecting the match (prevents wrong-duration mashup/remix mismatches).
pub const LRCLIB_MAX_DURATION_DRIFT_SEC: f64 = 12.0;

#[derive(Debug, Deserialize)]
struct LrcLibResponse {
    #[serde(default)]
    duration: Option<f64>,
    #[serde(rename = "syncedLyrics", default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
}

const NOISE_BRACKET_PATTERNS: &[&str] = &[
    "official music video",
    "official lyric video",
    "official video",
    "official audio",
    "official visualizer",
    "official mv",
    "official m/v",
    "music video",
    "lyric video",
    "lyrics",
    "visualizer",
    "audio",
    "remastered",
    "remaster",
    "4k",
    "hd",
    "hq",
    "full hd",
    "mv",
    "m/v",
    "explicit",
    "clean version",
    "live performance",
    "live session",
];

/// Strip common YouTube video suffixes such as `(Official Music Video)` or `[4K Remaster]`
/// to improve LRCLIB lookup accuracy.
pub fn clean_track_title(raw: &str) -> String {
    let mut s = raw.trim().to_string();

    // Trim trailing metadata separated by pipe `|` when it looks like a video tag.
    if let Some((head, tail)) = s.split_once('|') {
        let lower_tail = tail.to_ascii_lowercase();
        if NOISE_BRACKET_PATTERNS
            .iter()
            .any(|p| lower_tail.contains(p))
            || tail.trim().len() <= 28
        {
            s = head.trim().to_string();
        }
    }

    // Strip noisy parenthetical (...) and bracketed [...] segments.
    s = strip_noise_enclosures(&s, '(', ')');
    s = strip_noise_enclosures(&s, '[', ']');
    s = strip_noise_enclosures(&s, '【', '】');

    // Collapse whitespace and trim trailing punctuation.
    let collapsed: Vec<&str> = s.split_whitespace().collect();
    collapsed
        .join(" ")
        .trim_matches(|c: char| c == '-' || c == '|' || c == '—' || c == '–' || c.is_whitespace())
        .to_string()
}

fn strip_noise_enclosures(input: &str, open: char, close: char) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if ch == open {
            let start_content = idx + ch.len_utf8();
            let mut depth = 1usize;
            let mut end_content = None;
            for (j, c2) in chars.by_ref() {
                if c2 == open {
                    depth += 1;
                } else if c2 == close {
                    depth -= 1;
                    if depth == 0 {
                        end_content = Some(j);
                        break;
                    }
                }
            }
            if let Some(end_idx) = end_content {
                let inner = &input[start_content..end_idx];
                let lower = inner.trim().to_ascii_lowercase();
                let is_noise = NOISE_BRACKET_PATTERNS.iter().any(|p| lower.contains(p))
                    || lower.starts_with("feat.")
                    || lower.starts_with("ft.")
                    || lower.starts_with("prod.");
                if !is_noise {
                    out.push(open);
                    out.push_str(inner);
                    out.push(close);
                }
            } else {
                out.push_str(&input[idx..]);
            }
        } else {
            out.push(ch);
        }
    }

    out
}

/// Clean a YouTube channel name into an artist name (strips `- Topic`, `VEVO`, `Official`).
pub fn clean_artist_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for suffix in [" - Topic", " – Topic", " — Topic", " Official", " Music"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim().to_string();
        }
    }
    if s.len() > 4 && s.ends_with("VEVO") {
        let candidate = s.trim_end_matches("VEVO").trim();
        if !candidate.is_empty() {
            s = candidate.to_string();
        }
    }
    s
}

/// Infer `(artist, track_title)` from a YouTube video title and channel name.
/// When the title follows `"Artist - Track Name"`, prefers the embedded artist.
pub fn split_artist_title(raw_title: &str, raw_channel: &str) -> (String, String) {
    let cleaned_full = clean_track_title(raw_title);
    for sep in [" - ", " — ", " – "] {
        if let Some((left, right)) = cleaned_full.split_once(sep) {
            let artist = clean_artist_name(left);
            let title = clean_track_title(right);
            if !artist.is_empty() && !title.is_empty() {
                return (artist, title);
            }
        }
    }
    (clean_artist_name(raw_channel), cleaned_full)
}

/// Parse LRC timestamped lyrics (`[mm:ss.xx]`, `[mm:ss.xxx]`, `[mm:ss]`, multi-tag lines,
/// `[offset:ms]`, and stripping inline `<mm:ss.xx>` enhanced word tags) into sorted `Vec<LyricLine>`.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut offset_sec = 0.0_f64;
    let mut lines: Vec<LyricLine> = Vec::new();

    for raw_line in lrc.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        // Handle optional [offset:+/-ms] tag.
        if let Some(rest) = line.strip_prefix("[offset:") {
            if let Some(val_str) = rest.strip_suffix(']') {
                if let Ok(ms) = val_str.trim().parse::<f64>() {
                    offset_sec = ms / 1000.0;
                }
            }
            continue;
        }

        let mut timestamps = Vec::new();
        let mut cursor = line;

        while cursor.starts_with('[') {
            if let Some(close_idx) = cursor.find(']') {
                let tag = &cursor[1..close_idx];
                if let Some(secs) = parse_lrc_timestamp(tag) {
                    timestamps.push(secs);
                    cursor = &cursor[close_idx + 1..];
                } else {
                    // Metadata tag such as [ar:...], [ti:...], etc.
                    timestamps.clear();
                    cursor = "";
                    break;
                }
            } else {
                break;
            }
        }

        if timestamps.is_empty() {
            continue;
        }

        let cleaned_text = sanitize_display_text(&strip_inline_word_tags(cursor));
        if cleaned_text.is_empty() {
            continue;
        }

        for ts in timestamps {
            let adjusted = (ts - offset_sec).max(0.0);
            lines.push(LyricLine {
                time_sec: adjusted,
                text: cleaned_text.clone(),
            });
        }
    }

    lines.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));
    lines
}

fn parse_lrc_timestamp(tag: &str) -> Option<f64> {
    let trimmed = tag.trim();
    let parts: Vec<&str> = trimmed.split(':').collect();
    match parts.as_slice() {
        [mm, ss] => {
            let minutes: f64 = mm.parse().ok()?;
            let seconds: f64 = ss.parse().ok()?;
            if minutes.is_finite() && seconds.is_finite() && minutes >= 0.0 && seconds >= 0.0 {
                Some(minutes * 60.0 + seconds)
            } else {
                None
            }
        }
        [hh, mm, ss] => {
            let hours: f64 = hh.parse().ok()?;
            let minutes: f64 = mm.parse().ok()?;
            let seconds: f64 = ss.parse().ok()?;
            if hours.is_finite()
                && minutes.is_finite()
                && seconds.is_finite()
                && hours >= 0.0
                && minutes >= 0.0
                && seconds >= 0.0
            {
                Some(hours * 3600.0 + minutes * 60.0 + seconds)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Remove inline Enhanced LRC syllable timestamps like `<00:12.45>` while preserving text.
fn strip_inline_word_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('>') {
            let inner = &after[..end];
            if parse_lrc_timestamp(inner).is_some() {
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push('<');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// LRCLIB synced lyrics client.
#[derive(Clone, Debug)]
pub struct LyricsClient {
    http: Client,
}

impl Default for LyricsClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LyricsClient {
    pub fn new() -> Self {
        Self {
            http: shared_http_client(),
        }
    }

    pub fn with_client(http: Client) -> Self {
        Self { http }
    }

    /// Fetch synced LRC lyrics from LRCLIB (`/api/get`, falling back to `/api/search`).
    /// Gracefully returns an empty `Vec` if unavailable, instrumental, or offline.
    pub async fn fetch_synced_lyrics(
        &self,
        raw_title: &str,
        raw_artist: &str,
        duration_sec: Option<f64>,
    ) -> Vec<LyricLine> {
        let (artist, track) = split_artist_title(raw_title, raw_artist);
        if track.is_empty() {
            return Vec::new();
        }

        // 1. Exact lookup via /api/get
        if let Some(lines) = self.query_get(&track, &artist, duration_sec).await {
            if !lines.is_empty() {
                return lines;
            }
        }

        // 2. Fuzzy search via /api/search
        if let Some(lines) = self.query_search(&track, &artist, duration_sec).await {
            if !lines.is_empty() {
                return lines;
            }
        }

        Vec::new()
    }

    async fn query_get(
        &self,
        track: &str,
        artist: &str,
        duration_sec: Option<f64>,
    ) -> Option<Vec<LyricLine>> {
        let mut params: Vec<(&str, String)> = vec![("track_name", track.to_string())];
        if !artist.is_empty() {
            params.push(("artist_name", artist.to_string()));
        }
        if let Some(dur) = duration_sec.filter(|d| d.is_finite() && *d >= 5.0) {
            params.push(("duration", format!("{}", dur.round() as u64)));
        }

        let resp = self
            .http
            .get(LRCLIB_GET_URL)
            .query(&params)
            .timeout(Duration::from_secs(6))
            .send()
            .await
            .ok()?;

        if !resp.status().is_success() {
            return None;
        }

        let data: LrcLibResponse = read_bounded_json(resp, MAX_RESPONSE_BYTES).await.ok()?;
        if data.instrumental {
            return Some(Vec::new());
        }
        if !duration_matches_guard(duration_sec, data.duration) {
            debug!(
                "Rejecting LRCLIB /api/get mismatch: target={:?}s vs cand={:?}s",
                duration_sec, data.duration
            );
            return None;
        }
        extract_lines(&data)
    }

    async fn query_search(
        &self,
        track: &str,
        artist: &str,
        duration_sec: Option<f64>,
    ) -> Option<Vec<LyricLine>> {
        let query = if artist.is_empty() {
            track.to_string()
        } else {
            format!("{track} {artist}")
        };

        let resp = match self
            .http
            .get(LRCLIB_SEARCH_URL)
            .query(&[("q", query.as_str())])
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) => r,
            Err(err) => {
                debug!("LRCLIB search failed: {err}");
                return None;
            }
        };

        if !resp.status().is_success() {
            return None;
        }

        let candidates: Vec<LrcLibResponse> =
            read_bounded_json(resp, MAX_RESPONSE_BYTES).await.ok()?;
        pick_best_candidate(&candidates, duration_sec)
    }

    /// Fetch and parse real timed YouTube subtitles/captions (`json3` or `vtt`) as a fallback
    /// when LRCLIB has no duration-matched synced lyrics (e.g. Vietnamese remixes, mashups, live sets).
    pub async fn fetch_youtube_captions(
        &self,
        tracks: &[CaptionTrack],
        title_hint: &str,
    ) -> Vec<LyricLine> {
        let ranked = rank_caption_tracks(tracks, title_hint);
        for track in ranked.into_iter().take(3) {
            let resp = match self
                .http
                .get(&track.url)
                .timeout(Duration::from_secs(6))
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => r,
                Ok(r) => {
                    debug!(
                        "YouTube caption track {} ({}) returned {}",
                        track.lang,
                        track.ext,
                        r.status()
                    );
                    continue;
                }
                Err(err) => {
                    debug!("YouTube caption fetch failed for {}: {err}", track.lang);
                    continue;
                }
            };

            let Ok(body) = read_bounded_text(resp, MAX_RESPONSE_BYTES).await else {
                continue;
            };
            let parsed = if track.ext == "json3" {
                parse_youtube_json3(&body)
            } else {
                parse_webvtt(&body)
            };
            if !parsed.is_empty() {
                return parsed;
            }
        }
        Vec::new()
    }
}

/// Strict duration compatibility check (`±12s`) so wrong-length LRCLIB studio singles
/// are never attached to mashups, remixes, or extended live recordings.
pub fn duration_matches_guard(target_duration: Option<f64>, cand_duration: Option<f64>) -> bool {
    match (target_duration, cand_duration) {
        (Some(t), Some(d)) if t.is_finite() && d.is_finite() && t >= 10.0 => {
            (t - d).abs() <= LRCLIB_MAX_DURATION_DRIFT_SEC
        }
        (Some(t), None) if t.is_finite() && t >= 10.0 => false,
        _ => true,
    }
}

fn extract_lines(resp: &LrcLibResponse) -> Option<Vec<LyricLine>> {
    if let Some(synced) = resp.synced_lyrics.as_deref() {
        let parsed = parse_lrc(synced);
        if !parsed.is_empty() {
            return Some(parsed);
        }
    }
    None
}

fn pick_best_candidate(
    candidates: &[LrcLibResponse],
    target_duration: Option<f64>,
) -> Option<Vec<LyricLine>> {
    let mut best: Option<(f64, Vec<LyricLine>)> = None;

    for cand in candidates {
        if cand.instrumental {
            continue;
        }
        if !duration_matches_guard(target_duration, cand.duration) {
            continue;
        }
        let Some(lines) = extract_lines(cand) else {
            continue;
        };

        let score = match (target_duration, cand.duration) {
            (Some(t), Some(d)) if t > 0.0 => (t - d).abs(),
            _ => 10.0,
        };

        if best.as_ref().is_none_or(|(best_score, _)| score < *best_score) {
            best = Some((score, lines));
        }
    }

    best.map(|(_, lines)| lines)
}

fn contains_vietnamese_diacritics(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            'ă' | 'â' | 'đ' | 'ê' | 'ô' | 'ơ' | 'ư'
                | 'Ă' | 'Â' | 'Đ' | 'Ê' | 'Ô' | 'Ơ' | 'Ư'
                | 'ả' | 'ã' | 'ạ' | 'ấ' | 'ầ' | 'ẩ' | 'ẫ' | 'ậ'
                | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'ẻ' | 'ẽ' | 'ẹ'
                | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' | 'ỉ' | 'ĩ' | 'ị'
                | 'ỏ' | 'õ' | 'ọ' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ'
                | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ' | 'ủ' | 'ũ' | 'ụ'
                | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ'
        )
    })
}

/// Rank YouTube caption tracks: manual `subtitles` before `automatic_captions`, prioritizing
/// the track's likely language (`vi` / `en` / `*-orig`), and `json3` before `vtt`.
pub fn rank_caption_tracks(tracks: &[CaptionTrack], title_hint: &str) -> Vec<CaptionTrack> {
    let prefer_vi = contains_vietnamese_diacritics(title_hint);
    let mut scored: Vec<(i32, CaptionTrack)> = tracks
        .iter()
        .filter(|t| matches!(t.ext.as_str(), "json3" | "vtt") && !t.url.trim().is_empty())
        .map(|t| {
            let lang = t.lang.to_ascii_lowercase();
            let mut score: i32 = 0;

            // Manual subtitles strongly preferred over ASR automatic captions.
            if !t.is_auto {
                score += 10_000;
            }
            // Original track language (`vi-orig`, `en-orig`, etc.) gets high priority.
            if lang.ends_with("-orig") {
                score += 4_000;
            }
            let is_vi = lang == "vi" || lang.starts_with("vi-") || lang.starts_with("vi_");
            let is_en = lang == "en" || lang.starts_with("en-") || lang.starts_with("en_");
            if prefer_vi {
                if is_vi {
                    score += 3_000;
                } else if is_en {
                    score += 1_500;
                }
            } else if is_en {
                score += 3_000;
            } else if is_vi {
                score += 2_000;
            }
            if t.ext == "json3" {
                score += 500;
            }
            (score, t.clone())
        })
        .collect();

    scored.sort_by_key(|b| std::cmp::Reverse(b.0));
    scored.into_iter().map(|(_, t)| t).collect()
}

#[derive(Debug, Deserialize)]
struct Json3CaptionDoc {
    #[serde(default)]
    events: Vec<Json3Event>,
}

#[derive(Debug, Deserialize)]
struct Json3Event {
    #[serde(rename = "tStartMs", default)]
    t_start_ms: Option<u64>,
    #[serde(default)]
    segs: Vec<Json3Seg>,
}

#[derive(Debug, Deserialize)]
struct Json3Seg {
    #[serde(default)]
    utf8: String,
}

fn is_caption_noise_line(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_lowercase();
    matches!(
        lower.as_str(),
        "[music]"
            | "[âm nhạc]"
            | "[applause]"
            | "[vỗ tay]"
            | "[laughter]"
            | "[tiếng cười]"
            | "(music)"
            | "♪"
            | "♫"
            | "♪♪"
    )
}

/// Parse YouTube's native `json3` timedtext caption payload into sorted `Vec<LyricLine>`.
pub fn parse_youtube_json3(raw: &str) -> Vec<LyricLine> {
    let Ok(doc) = serde_json::from_str::<Json3CaptionDoc>(raw) else {
        return Vec::new();
    };

    let mut lines: Vec<LyricLine> = Vec::new();
    for ev in doc.events {
        let Some(start_ms) = ev.t_start_ms else {
            continue;
        };
        if ev.segs.is_empty() {
            continue;
        }
        let mut raw_text = String::new();
        for seg in &ev.segs {
            raw_text.push_str(&seg.utf8);
        }
        let clean = sanitize_display_text(&raw_text);
        if is_caption_noise_line(&clean) {
            continue;
        }
        let time_sec = start_ms as f64 / 1000.0;
        if let Some(prev) = lines.last() {
            if prev.text == clean && (time_sec - prev.time_sec).abs() < 4.0 {
                continue;
            }
        }
        lines.push(LyricLine {
            time_sec,
            text: clean,
        });
    }

    lines.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));
    lines
}

/// Parse WebVTT (`.vtt`) subtitles/captions (including YouTube's rolling inline `<c>` /
/// `<00:12.345>` cues) into deduplicated, sorted `Vec<LyricLine>`.
pub fn parse_webvtt(raw: &str) -> Vec<LyricLine> {
    let mut lines: Vec<LyricLine> = Vec::new();
    let mut current_start: Option<f64> = None;
    let mut cue_buf: Vec<String> = Vec::new();

    let flush_cue = |start_opt: &mut Option<f64>, buf: &mut Vec<String>, out: &mut Vec<LyricLine>| {
        if let Some(start_sec) = start_opt.take() {
            let joined = buf.join(" ");
            let stripped = strip_vtt_markup(&joined);
            let clean = sanitize_display_text(&stripped);
            if !is_caption_noise_line(&clean) {
                let duplicate = out
                    .last()
                    .is_some_and(|prev| prev.text == clean || (prev.text.ends_with(&clean) && (start_sec - prev.time_sec).abs() < 3.0));
                if !duplicate {
                    out.push(LyricLine {
                        time_sec: start_sec,
                        text: clean,
                    });
                }
            }
        }
        buf.clear();
    };

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            flush_cue(&mut current_start, &mut cue_buf, &mut lines);
            continue;
        }
        if line.starts_with("WEBVTT")
            || line.starts_with("Kind:")
            || line.starts_with("Language:")
            || line.starts_with("NOTE")
            || line.starts_with("STYLE")
        {
            continue;
        }
        if let Some((left, _right)) = line.split_once("-->") {
            flush_cue(&mut current_start, &mut cue_buf, &mut lines);
            let start_token = left.split_whitespace().next().unwrap_or("");
            current_start = parse_lrc_timestamp(start_token);
            continue;
        }
        if current_start.is_some() {
            // Skip pure cue index numbers if encountered before text.
            cue_buf.push(line.to_string());
        }
    }
    flush_cue(&mut current_start, &mut cue_buf, &mut lines);

    lines.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));
    lines
}

fn strip_vtt_markup(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut inside_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => inside_tag = true,
            '>' if inside_tag => inside_tag = false,
            _ if !inside_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_enhanced_lrc_sorted() {
        let sample = r#"
[ar:Example Artist]
[ti:Example Song]
[00:25.50]Second verse line
[00:10.25][01:05.00]Repeated chorus line
[00:15.100]<00:15.10>Enhanced <00:15.60>word <00:16.10>timing
[00:05]No fraction timestamp
[00:30.00]
"#;
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 5);

        assert!((lines[0].time_sec - 5.0).abs() < 1e-6);
        assert_eq!(lines[0].text, "No fraction timestamp");

        assert!((lines[1].time_sec - 10.25).abs() < 1e-6);
        assert_eq!(lines[1].text, "Repeated chorus line");

        assert!((lines[2].time_sec - 15.1).abs() < 1e-6);
        assert_eq!(lines[2].text, "Enhanced word timing");

        assert!((lines[3].time_sec - 25.5).abs() < 1e-6);
        assert_eq!(lines[3].text, "Second verse line");

        assert!((lines[4].time_sec - 65.0).abs() < 1e-6);
        assert_eq!(lines[4].text, "Repeated chorus line");
    }

    #[test]
    fn cleans_youtube_noise_from_titles_and_artists() {
        assert_eq!(
            clean_track_title("Midnight City (Official Music Video) [4K Remaster]"),
            "Midnight City"
        );
        assert_eq!(
            clean_track_title("Acoustic Session (Unplugged) | Official Audio"),
            "Acoustic Session (Unplugged)"
        );
        assert_eq!(clean_artist_name("Nils Frahm - Topic"), "Nils Frahm");
        assert_eq!(clean_artist_name("M83VEVO"), "M83");

        let (artist, title) =
            split_artist_title("Bonobo - Kerala (Official Video)", "Ninja Tune");
        assert_eq!(artist, "Bonobo");
        assert_eq!(title, "Kerala");
    }

    #[test]
    fn handles_lrc_offset_tag() {
        let sample = "[offset:500]\n[00:10.00]Line one\n";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 1);
        assert!((lines[0].time_sec - 9.5).abs() < 1e-6);
    }

    #[test]
    fn rejects_lrclib_duration_mismatch_for_mashups_and_remixes() {
        // 5:52 mashup (352s) must reject a 3:30 (210s) studio track and missing-duration entries.
        let candidates = vec![
            LrcLibResponse {
                duration: Some(210.0),
                synced_lyrics: Some("[00:10.00]Wrong duration single".into()),
                instrumental: false,
            },
            LrcLibResponse {
                duration: None,
                synced_lyrics: Some("[00:12.00]Unknown duration".into()),
                instrumental: false,
            },
        ];
        assert!(pick_best_candidate(&candidates, Some(352.0)).is_none());

        // Accepts match strictly within ±12 seconds.
        let good = vec![LrcLibResponse {
            duration: Some(344.0),
            synced_lyrics: Some("[00:15.00]Exact mashup sync".into()),
            instrumental: false,
        }];
        let picked = pick_best_candidate(&good, Some(352.0)).expect("within ±12s should match");
        assert_eq!(picked[0].text, "Exact mashup sync");
    }

    #[test]
    fn parses_youtube_json3_and_webvtt_captions() {
        let json3 = r#"{
            "events": [
                { "tStartMs": 1000, "segs": [{ "utf8": "[Âm nhạc]" }] },
                { "tStartMs": 14500, "segs": [{ "utf8": "Trả cho anh " }, { "utf8": "những ngày qua" }] },
                { "tStartMs": 21250, "segs": [{ "utf8": "Hai người hai hướng" }] }
            ]
        }"#;
        let j_lines = parse_youtube_json3(json3);
        assert_eq!(j_lines.len(), 2);
        assert!((j_lines[0].time_sec - 14.5).abs() < 1e-6);
        assert_eq!(j_lines[0].text, "Trả cho anh những ngày qua");
        assert!((j_lines[1].time_sec - 21.25).abs() < 1e-6);

        let vtt = r#"WEBVTT
Kind: captions
Language: vi

00:00:05.000 --> 00:00:08.000
[Music]

00:00:12.500 --> 00:00:16.000 align:start position:0%
<c>Chấp</c><00:00:13.200><c> niệm trong em</c>

00:00:16.100 --> 00:00:19.000
Chấp niệm trong em

00:18.500 --> 00:22.000
<i>Vẫn còn đây</i>
"#;
        let v_lines = parse_webvtt(vtt);
        assert_eq!(v_lines.len(), 2);
        assert!((v_lines[0].time_sec - 12.5).abs() < 1e-6);
        assert_eq!(v_lines[0].text, "Chấp niệm trong em");
        assert!((v_lines[1].time_sec - 18.5).abs() < 1e-6);
        assert_eq!(v_lines[1].text, "Vẫn còn đây");
    }

    #[test]
    fn ranks_manual_subtitles_and_matching_language_first() {
        let tracks = vec![
            CaptionTrack {
                lang: "en".into(),
                ext: "vtt".into(),
                url: "https://example.invalid/auto_en.vtt".into(),
                is_auto: true,
            },
            CaptionTrack {
                lang: "vi".into(),
                ext: "json3".into(),
                url: "https://example.invalid/auto_vi.json3".into(),
                is_auto: true,
            },
            CaptionTrack {
                lang: "vi".into(),
                ext: "json3".into(),
                url: "https://example.invalid/manual_vi.json3".into(),
                is_auto: false,
            },
        ];
        let ranked = rank_caption_tracks(&tracks, "Trả Cho Anh Remix");
        assert_eq!(ranked[0].url, "https://example.invalid/manual_vi.json3");
        assert_eq!(ranked[1].url, "https://example.invalid/auto_vi.json3");
    }
}
