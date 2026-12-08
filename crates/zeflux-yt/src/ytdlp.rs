use crate::innertube::select_best_16_9_thumbnail;
use crate::http::{
    run_command_with_timeout, sanitize_ytdlp_search_query, validate_ytdlp_playlist_url,
    validate_ytdlp_target, MAX_SUBPROCESS_STDERR_BYTES, MAX_SUBPROCESS_STDOUT_BYTES,
};
use crate::text::sanitize_display_text;
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;
use tracing::debug;
use zeflux_core::{Chapter, MediaItem, StreamFormat};

fn null_to_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Check whether a tool binary is available on disk (either via an explicit executable path
/// or via `zeflux_core::is_managed_tool_available` when given a bare tool name).
pub fn is_tool_available(binary: &Path) -> bool {
    if binary.components().count() == 1 {
        let name = binary.to_string_lossy();
        let trimmed = name
            .strip_suffix(".exe")
            .or_else(|| name.strip_suffix(".EXE"))
            .unwrap_or(&name);
        return zeflux_core::is_managed_tool_available(trimmed);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(binary)
            .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        binary.is_file()
    }
}

/// Return the parent directory of `ffmpeg_path` (or `ffmpeg_path` itself if it is already a
/// directory) whenever it resolves to a real path on disk, suitable for passing to
/// `yt-dlp --ffmpeg-location <dir>` so standalone `yt-dlp` finds both `ffmpeg` and `ffprobe`.
pub fn ffmpeg_location_dir(ffmpeg_path: &Path) -> Option<PathBuf> {
    if ffmpeg_path.is_dir() {
        return Some(ffmpeg_path.to_path_buf());
    }
    if ffmpeg_path.is_file() {
        return ffmpeg_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf);
    }
    None
}

/// Resolve the parent directory of the managed `ffmpeg` binary if it exists on disk.
pub fn resolved_ffmpeg_location() -> Option<PathBuf> {
    ffmpeg_location_dir(&find_ffmpeg_binary())
}

/// Locate the `yt-dlp` binary via `zeflux_core::resolve_managed_tool("yt-dlp")`
/// (priority: user override dir -> app bundle `bin/` -> system `PATH`/standard dirs -> bare fallback).
pub fn find_ytdlp_binary() -> PathBuf {
    zeflux_core::resolve_managed_tool("yt-dlp")
}

/// Locate the `ffmpeg` binary via `zeflux_core::resolve_managed_tool("ffmpeg")`.
pub fn find_ffmpeg_binary() -> PathBuf {
    zeflux_core::resolve_managed_tool("ffmpeg")
}

/// Locate the `ffprobe` binary via `zeflux_core::resolve_managed_tool("ffprobe")`.
pub fn find_ffprobe_binary() -> PathBuf {
    zeflux_core::resolve_managed_tool("ffprobe")
}

/// A timed subtitle or automatic caption track exposed by YouTube (`json3` or `vtt`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptionTrack {
    pub lang: String,
    pub ext: String,
    pub url: String,
    pub is_auto: bool,
}

/// Cap retained caption tracks per resolved video to avoid storing 150–200+ auto-translated
/// subtitle URLs (~70–100 KB each) inside the in-memory stream cache.
/// Prioritizes manual subtitles, English/Vietnamese tracks, and `json3` format (`<= 16` total).
pub fn prune_caption_tracks(mut tracks: Vec<CaptionTrack>) -> Vec<CaptionTrack> {
    const MAX_RETAINED_CAPTION_TRACKS: usize = 16;
    if tracks.len() <= MAX_RETAINED_CAPTION_TRACKS {
        return tracks;
    }
    tracks.sort_by_key(|t| {
        let lower = t.lang.to_ascii_lowercase();
        let is_priority_lang = lower.starts_with("en") || lower.starts_with("vi");
        let is_json3 = t.ext == "json3";
        (t.is_auto, !is_priority_lang, !is_json3)
    });
    tracks.truncate(MAX_RETAINED_CAPTION_TRACKS);
    tracks.shrink_to_fit();
    tracks
}

/// Fully resolved YouTube stream bundle produced by InnerTube `/player` fast-path or `yt-dlp`.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMedia {
    pub item: MediaItem,
    pub audio_stream: Option<StreamFormat>,
    pub video_stream: Option<StreamFormat>,
    pub chapters: Vec<Chapter>,
    pub loudness_db: Option<f32>,
    pub caption_tracks: Vec<CaptionTrack>,
    pub available_qualities: Vec<u32>,
}

#[derive(Debug, Deserialize)]
struct YtDlpInfo {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    channel_id: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    thumbnails: Vec<YtDlpThumbnail>,
    #[serde(default)]
    view_count: Option<u64>,
    #[serde(default)]
    is_live: Option<bool>,
    #[serde(default, deserialize_with = "null_to_default")]
    categories: Vec<String>,
    #[serde(default)]
    chapters: Option<Vec<YtDlpChapter>>,
    #[serde(default, deserialize_with = "null_to_default")]
    formats: Vec<YtDlpFormat>,
    #[serde(default, deserialize_with = "null_to_default")]
    subtitles: HashMap<String, Vec<YtDlpSubtitleTrack>>,
    #[serde(default, deserialize_with = "null_to_default")]
    automatic_captions: HashMap<String, Vec<YtDlpSubtitleTrack>>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    ext: Option<String>,
    #[serde(default)]
    acodec: Option<String>,
    #[serde(default)]
    vcodec: Option<String>,
    #[serde(default)]
    abr: Option<f64>,
    #[serde(default)]
    tbr: Option<f64>,
    #[serde(default)]
    asr: Option<u32>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    fps: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct YtDlpSubtitleTrack {
    #[serde(default)]
    ext: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct YtDlpThumbnail {
    #[serde(default)]
    url: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct YtDlpChapter {
    #[serde(default)]
    title: String,
    #[serde(default)]
    start_time: f64,
    #[serde(default)]
    end_time: f64,
}

#[derive(Debug, Deserialize)]
struct YtDlpFormat {
    #[serde(default)]
    format_id: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    ext: Option<String>,
    #[serde(default)]
    acodec: Option<String>,
    #[serde(default)]
    vcodec: Option<String>,
    #[serde(default)]
    abr: Option<f64>,
    #[serde(default)]
    vbr: Option<f64>,
    #[serde(default)]
    tbr: Option<f64>,
    #[serde(default)]
    asr: Option<u32>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    fps: Option<f32>,
    #[serde(default)]
    protocol: Option<String>,
}

#[derive(Debug, Deserialize)]
struct YtDlpFlatPlaylist {
    #[serde(default, deserialize_with = "null_to_default")]
    entries: Vec<YtDlpFlatEntry>,
}

#[derive(Debug, Deserialize)]
struct YtDlpFlatEntry {
    #[serde(default, deserialize_with = "null_to_default")]
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    channel_id: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    view_count: Option<u64>,
    #[serde(default, deserialize_with = "null_to_default")]
    thumbnails: Vec<YtDlpThumbnail>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    live_status: Option<String>,
}

fn is_codec_present(codec: Option<&str>) -> bool {
    matches!(codec.map(str::trim), Some(c) if !c.is_empty() && !c.eq_ignore_ascii_case("none"))
}

fn is_direct_http_protocol(protocol: Option<&str>, url: &str) -> bool {
    if let Some(p) = protocol {
        let lower = p.to_ascii_lowercase();
        if lower == "https" || lower == "http" {
            return true;
        }
        if lower.contains("m3u8") || lower.contains("mhtml") || lower.contains("dash") {
            return false;
        }
    }
    !url.contains(".m3u8") && !url.contains("manifest")
}

fn parse_itag(format_id: &str) -> Option<u32> {
    format_id
        .split('-')
        .next()
        .and_then(|s| s.parse::<u32>().ok())
}

fn format_to_stream(fmt: &YtDlpFormat, is_audio_only: bool, is_video_only: bool) -> StreamFormat {
    let codec = if is_audio_only {
        fmt.acodec.clone().unwrap_or_default()
    } else {
        fmt.vcodec
            .clone()
            .filter(|c| !c.eq_ignore_ascii_case("none"))
            .or_else(|| fmt.acodec.clone())
            .unwrap_or_default()
    };

    let bitrate = if is_audio_only {
        fmt.abr.or(fmt.tbr)
    } else {
        fmt.vbr.or(fmt.tbr)
    }
    .filter(|b| b.is_finite() && *b > 0.0)
    .map(|b| b.round() as u32);

    StreamFormat {
        url: fmt.url.clone().unwrap_or_default(),
        itag: parse_itag(&fmt.format_id),
        container: fmt.ext.clone().unwrap_or_default(),
        codec,
        bitrate_kbps: bitrate,
        sample_rate_hz: fmt.asr,
        width: if is_audio_only { None } else { fmt.width },
        height: if is_audio_only { None } else { fmt.height },
        fps: if is_audio_only { None } else { fmt.fps },
        is_audio_only,
        is_video_only,
    }
}

/// Select the best audio-only stream from `yt-dlp` formats, preferring Opus `itag 251`
/// and `webm/opus`, then high-bitrate `m4a/aac`, then any direct audio stream.
fn select_best_audio_format(formats: &[YtDlpFormat]) -> Option<StreamFormat> {
    let mut best_audio_only: Option<(i64, &YtDlpFormat)> = None;
    let mut best_muxed: Option<(i64, &YtDlpFormat)> = None;

    for fmt in formats {
        let Some(url) = fmt.url.as_deref().filter(|u| !u.is_empty()) else {
            continue;
        };
        if fmt.ext.as_deref() == Some("mhtml") {
            continue;
        }
        let has_audio = is_codec_present(fmt.acodec.as_deref());
        if !has_audio {
            continue;
        }
        let has_video = is_codec_present(fmt.vcodec.as_deref());
        let itag = parse_itag(&fmt.format_id);
        let acodec = fmt.acodec.as_deref().unwrap_or("").to_ascii_lowercase();
        let ext = fmt.ext.as_deref().unwrap_or("").to_ascii_lowercase();
        let direct = is_direct_http_protocol(fmt.protocol.as_deref(), url);
        let kbps = fmt.abr.or(fmt.tbr).unwrap_or(0.0).round() as i64;

        let mut score: i64 = kbps;
        if direct {
            score += 50_000;
        }
        if !has_video {
            if itag == Some(141) {
                // YouTube Music Premium 256kbps AAC
                score += 22_000;
            } else if itag == Some(251) {
                score += 20_000;
            } else if acodec.contains("opus") && ext == "webm" {
                score += 15_000;
            } else if acodec.contains("opus") {
                score += 12_000;
            } else if ext == "m4a" || acodec.contains("mp4a") || acodec.contains("aac") {
                score += 8_000;
            }
            if best_audio_only.is_none_or(|(s, _)| score > s) {
                best_audio_only = Some((score, fmt));
            }
        } else if best_muxed.is_none_or(|(s, _)| score > s) {
            best_muxed = Some((score, fmt));
        }
    }

    if let Some((_, fmt)) = best_audio_only {
        Some(format_to_stream(fmt, true, false))
    } else {
        best_muxed.map(|(_, fmt)| format_to_stream(fmt, true, false))
    }
}

/// Select the best video stream for smooth native playback on Apple Silicon macOS.
/// Honors an optional `max_height` cap (`720` / `1080` / `2160`):
/// - When `max_height` is `None` or `<= 1080`, strictly prefers direct HTTPS hardware-decodable
///   MP4 H.264 (`avc1`) / HEVC (`hvc1`/`hev1`) up to `max_height` (avoiding 4K AV1/VP9 stalls on M1).
/// - When `max_height > 1080` (user explicitly chose 4K), prefers highest resolution up to `max_height`
///   with MP4 / H.264 / HEVC / VP9 / AV1 preference.
fn select_best_video_format(
    formats: &[YtDlpFormat],
    max_height: Option<u32>,
) -> Option<StreamFormat> {
    let mut best: Option<(i64, &YtDlpFormat)> = None;
    let allow_explicit_4k = max_height.is_some_and(|h| h > 1080);
    let cap_height = max_height.unwrap_or(2160).clamp(360, 2160);

    for fmt in formats {
        let Some(url) = fmt.url.as_deref().filter(|u| !u.is_empty()) else {
            continue;
        };
        if fmt.ext.as_deref() == Some("mhtml") {
            continue;
        }
        if !is_codec_present(fmt.vcodec.as_deref()) {
            continue;
        }
        let height = fmt.height.unwrap_or(0);
        if !(144..=cap_height).contains(&height) {
            continue;
        }

        let vcodec = fmt.vcodec.as_deref().unwrap_or("").to_ascii_lowercase();
        let ext = fmt.ext.as_deref().unwrap_or("").to_ascii_lowercase();
        let direct = is_direct_http_protocol(fmt.protocol.as_deref(), url);
        let fps = fmt.fps.unwrap_or(30.0);
        let kbps = fmt.vbr.or(fmt.tbr).unwrap_or(0.0).min(50_000.0) as i64;

        let is_h264 = vcodec.starts_with("avc1") || vcodec.contains("h264");
        let is_hevc = vcodec.starts_with("hvc1")
            || vcodec.starts_with("hev1")
            || vcodec.contains("hevc");
        let is_vp9 = vcodec.starts_with("vp9") || vcodec.starts_with("vp09");
        let is_av1 = vcodec.starts_with("av01") || vcodec.contains("av1");

        let mut score: i64 = 0;
        if direct {
            score += 500_000;
        }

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

        if ext == "mp4" {
            score += 2_000;
        } else if ext == "webm" {
            score += 400;
        }

        if fps >= 48.0 {
            score += 800;
        }
        score += kbps / 50;

        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, fmt));
        }
    }

    best.map(|(_, fmt)| {
        let is_video_only = !is_codec_present(fmt.acodec.as_deref());
        format_to_stream(fmt, false, is_video_only)
    })
}

/// Parse the JSON output from `yt-dlp -J --no-playlist --no-warnings` into a `ResolvedMedia`.
pub fn parse_ytdlp_info_json(raw_json: &str) -> Result<ResolvedMedia> {
    parse_ytdlp_info_json_with_max_height(raw_json, None)
}

/// Parse `yt-dlp -J` JSON while honoring an optional maximum video height (`720` / `1080` / `2160`).
pub fn parse_ytdlp_info_json_with_max_height(
    raw_json: &str,
    max_video_height: Option<u32>,
) -> Result<ResolvedMedia> {
    let info: YtDlpInfo =
        serde_json::from_str(raw_json).context("failed to parse yt-dlp info JSON")?;

    if info.id.trim().is_empty() {
        return Err(anyhow!("yt-dlp JSON missing video id"));
    }

    let channel = sanitize_display_text(
        info.artist
            .as_deref()
            .or(info.channel.as_deref())
            .or(info.uploader.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown Channel"),
    );

    let is_music = info
        .categories
        .iter()
        .any(|c| c.eq_ignore_ascii_case("music"));

    let mut thumb_candidates: Vec<(u32, u32, &str)> = info
        .thumbnails
        .iter()
        .filter(|t| !t.url.is_empty())
        .map(|t| (t.width.unwrap_or(0), t.height.unwrap_or(0), t.url.as_str()))
        .collect();
    if let Some(primary) = info.thumbnail.as_deref().filter(|u| !u.is_empty()) {
        thumb_candidates.push((0, 0, primary));
    }
    let thumbnail_url = Some(select_best_16_9_thumbnail(
        &thumb_candidates,
        &info.id,
        is_music,
    ));

    let chapters: Vec<Chapter> = info
        .chapters
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| {
            let clean = sanitize_display_text(&c.title);
            if c.end_time > c.start_time && !clean.is_empty() {
                Some(Chapter {
                    title: clean,
                    start_sec: c.start_time.max(0.0),
                    end_sec: c.end_time,
                })
            } else {
                None
            }
        })
        .collect();

    let mut audio_stream = select_best_audio_format(&info.formats);
    let mut video_stream = select_best_video_format(&info.formats, max_video_height);

    // Fallback for single-URL JSON responses without a `formats` array.
    if audio_stream.is_none() && video_stream.is_none() {
        if let Some(url) = info.url.filter(|u| !u.is_empty()) {
            let has_video = is_codec_present(info.vcodec.as_deref()) || info.height.is_some();
            let stream = StreamFormat {
                url,
                itag: None,
                container: info.ext.unwrap_or_default(),
                codec: info
                    .acodec
                    .or(info.vcodec)
                    .unwrap_or_default(),
                bitrate_kbps: info.abr.or(info.tbr).map(|b| b.round() as u32),
                sample_rate_hz: info.asr,
                width: info.width,
                height: info.height,
                fps: info.fps,
                is_audio_only: !has_video,
                is_video_only: false,
            };
            audio_stream = Some(stream.clone());
            if has_video {
                video_stream = Some(stream);
            }
        }
    }

    let mut item = MediaItem::from_youtube(&info.id, sanitize_display_text(&info.title), channel);
    item.channel_id = info.channel_id;
    item.duration_sec = info.duration.unwrap_or(0.0).max(0.0);
    item.thumbnail_url = thumbnail_url;
    item.view_count = info.view_count;
    item.is_music = is_music;
    item.is_live = info.is_live.unwrap_or(false);
    item.chapters = chapters.clone();
    item.audio_stream = audio_stream.clone();
    item.video_stream = video_stream.clone();

    let mut caption_tracks = Vec::new();
    for (lang, tracks) in info.subtitles {
        for tr in tracks {
            let ext = tr.ext.unwrap_or_default().to_ascii_lowercase();
            if matches!(ext.as_str(), "json3" | "vtt") {
                if let Some(url) = tr.url.filter(|u| !u.trim().is_empty()) {
                    caption_tracks.push(CaptionTrack {
                        lang: lang.clone(),
                        ext,
                        url,
                        is_auto: false,
                    });
                }
            }
        }
    }
    for (lang, tracks) in info.automatic_captions {
        for tr in tracks {
            let ext = tr.ext.unwrap_or_default().to_ascii_lowercase();
            if matches!(ext.as_str(), "json3" | "vtt") {
                if let Some(url) = tr.url.filter(|u| !u.trim().is_empty()) {
                    caption_tracks.push(CaptionTrack {
                        lang: lang.clone(),
                        ext,
                        url,
                        is_auto: true,
                    });
                }
            }
        }
    }

    let mut available_qualities: Vec<u32> = info
        .formats
        .iter()
        .filter(|fmt| {
            fmt.url.as_deref().is_some_and(|u| !u.is_empty())
                && fmt.ext.as_deref() != Some("mhtml")
                && is_codec_present(fmt.vcodec.as_deref())
                && is_direct_http_protocol(
                    fmt.protocol.as_deref(),
                    fmt.url.as_deref().unwrap_or(""),
                )
        })
        .filter_map(|fmt| fmt.height.filter(|&h| (144..=4320).contains(&h)))
        .collect();
    available_qualities.sort_unstable();
    available_qualities.dedup();
    if available_qualities.is_empty() {
        if let Some(h) = video_stream.as_ref().and_then(|v| v.height).filter(|&h| h >= 144) {
            available_qualities.push(h);
        }
    }

    let caption_tracks = prune_caption_tracks(caption_tracks);

    Ok(ResolvedMedia {
        item,
        audio_stream,
        video_stream,
        chapters,
        loudness_db: None,
        caption_tracks,
        available_qualities,
    })
}

/// Parse `yt-dlp --flat-playlist -J` JSON output into `Vec<MediaItem>`.
pub fn parse_ytdlp_flat_playlist_json(raw_json: &str, is_music: bool) -> Result<Vec<MediaItem>> {
    let playlist: YtDlpFlatPlaylist =
        serde_json::from_str(raw_json).context("failed to parse yt-dlp flat playlist JSON")?;

    let mut items = Vec::new();
    for entry in playlist.entries {
        if entry.id.trim().is_empty() {
            continue;
        }
        let title = entry
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty() && *t != "[Deleted video]" && *t != "[Private video]")
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }

        let channel = entry
            .channel
            .as_deref()
            .or(entry.uploader.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("YouTube");

        let mut thumb_candidates: Vec<(u32, u32, &str)> = entry
            .thumbnails
            .iter()
            .filter(|t| !t.url.is_empty())
            .map(|t| (t.width.unwrap_or(0), t.height.unwrap_or(0), t.url.as_str()))
            .collect();
        if let Some(primary) = entry.thumbnail.as_deref().filter(|u| !u.is_empty()) {
            thumb_candidates.push((0, 0, primary));
        }
        let thumbnail_url = Some(select_best_16_9_thumbnail(
            &thumb_candidates,
            &entry.id,
            is_music,
        ));

        let mut item = MediaItem::from_youtube(
            &entry.id,
            sanitize_display_text(title),
            sanitize_display_text(channel),
        );
        item.channel_id = entry.channel_id;
        item.duration_sec = entry.duration.unwrap_or(0.0).max(0.0);
        item.view_count = entry.view_count;
        item.thumbnail_url = thumbnail_url;
        item.is_music = is_music;
        item.is_live = matches!(entry.live_status.as_deref(), Some("is_live"));
        items.push(item);
    }

    Ok(items)
}

/// Normalize a bare 11-char video ID or full URL into a canonical YouTube watch URL.
pub fn normalize_target_url(video_id_or_url: &str) -> String {
    let trimmed = video_id_or_url.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://www.youtube.com/watch?v={trimmed}")
    }
}

/// A single `yt-dlp` stream-resolution strategy attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YtDlpAttempt {
    pub use_cookies: bool,
    pub player_client: Option<&'static str>,
}

/// Safe YouTube player_client list avoiding `tv_samsung`/`tv` (`c=TVHTML5`) streams, which
/// return HTTP 403 Forbidden to `ffmpeg` when `yt-dlp >= 2026` runs with a JS runtime (`deno`).
const CLIENT_SAFE_DEFAULT: &str = "default,-tv_samsung,-tv";
const CLIENT_WEB_SAFARI_SAFE: &str = "web_safari,default,-tv_samsung,-tv";
const CLIENT_MOBILE_FALLBACK: &str = "android_vr,ios,tv_simply";
const CLIENT_AUTH_LAST_RESORT: &str = "tv,web_safari,default";

/// Build an ordered resilient multi-tier fallback plan for `yt-dlp` stream resolution.
///
/// Primary tiers explicitly exclude `tv_samsung` and `tv` (`default,-tv_samsung,-tv` /
/// `web_safari,default,-tv_samsung,-tv`) so `yt-dlp 2026+` with JS runtimes never selects
/// `c=TVHTML5` URLs that 403 in `ffmpeg`.
/// - When `has_cookies && prefer_cookies_first` (YouTube Premium): tries authenticated safe
///   `web_safari,default,-tv_samsung,-tv`, then cookie-free `default,-tv_samsung,-tv`,
///   then mobile fallback, and keeps `tv,web_safari,default` strictly as last-resort auth fallback.
/// - When `has_cookies && !prefer_cookies_first` (standard signed-in): tries fast cookie-free
///   `default,-tv_samsung,-tv` first, then authenticated `web_safari,default,-tv_samsung,-tv`
///   for age-gated/private videos, then mobile fallback, then last-resort auth fallback.
/// - When `!has_cookies` (signed-out / Incognito): tries `default,-tv_samsung,-tv`, then
///   `web_safari,default,-tv_samsung,-tv`, then `android_vr,ios,tv_simply`.
pub fn build_resolve_attempt_plan(
    has_cookies: bool,
    prefer_cookies_first: bool,
) -> Vec<YtDlpAttempt> {
    if has_cookies && prefer_cookies_first {
        vec![
            YtDlpAttempt {
                use_cookies: true,
                player_client: Some(CLIENT_WEB_SAFARI_SAFE),
            },
            YtDlpAttempt {
                use_cookies: false,
                player_client: Some(CLIENT_SAFE_DEFAULT),
            },
            YtDlpAttempt {
                use_cookies: false,
                player_client: Some(CLIENT_MOBILE_FALLBACK),
            },
            YtDlpAttempt {
                use_cookies: true,
                player_client: Some(CLIENT_AUTH_LAST_RESORT),
            },
        ]
    } else if has_cookies {
        vec![
            YtDlpAttempt {
                use_cookies: false,
                player_client: Some(CLIENT_SAFE_DEFAULT),
            },
            YtDlpAttempt {
                use_cookies: true,
                player_client: Some(CLIENT_WEB_SAFARI_SAFE),
            },
            YtDlpAttempt {
                use_cookies: false,
                player_client: Some(CLIENT_MOBILE_FALLBACK),
            },
            YtDlpAttempt {
                use_cookies: true,
                player_client: Some(CLIENT_AUTH_LAST_RESORT),
            },
        ]
    } else {
        vec![
            YtDlpAttempt {
                use_cookies: false,
                player_client: Some(CLIENT_SAFE_DEFAULT),
            },
            YtDlpAttempt {
                use_cookies: false,
                player_client: Some(CLIENT_WEB_SAFARI_SAFE),
            },
            YtDlpAttempt {
                use_cookies: false,
                player_client: Some(CLIENT_MOBILE_FALLBACK),
            },
        ]
    }
}

/// Returns `true` if a `yt-dlp` stderr failure is likely transient or player-client/cookie
/// specific and should be retried with the next fallback tier.
pub fn should_retry_ytdlp_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    // Permanent unrecoverable video errors: don't waste seconds retrying.
    if lower.contains("video unavailable")
        || lower.contains("has been removed")
        || lower.contains("this video is no longer available")
        || lower.contains("account associated with this video has been terminated")
        || lower.contains("copyright claim")
        || lower.contains("not available in your country")
    {
        return false;
    }

    lower.contains("the page needs to be reloaded")
        || lower.contains("sign in to confirm")
        || lower.contains("age-restricted")
        || lower.contains("private video")
        || lower.contains("members-only")
        || lower.contains("login_required")
        || lower.contains("http error 403")
        || lower.contains("http error 429")
        || lower.contains("requested format is not available")
        || lower.contains("failed to extract")
        || lower.contains("unable to extract")
        || lower.contains("player response")
        || lower.contains("po token")
        || lower.contains("cookies")
        || lower.trim().is_empty()
}

/// Translate raw `yt-dlp` stderr failures into concise, user-facing messages.
pub fn format_ytdlp_error(raw_stderr: &str) -> String {
    let lower = raw_stderr.to_ascii_lowercase();

    if lower.contains("the page needs to be reloaded") {
        return "YouTube temporarily rejected this stream request. Please try playing again."
            .to_string();
    }
    if lower.contains("private video") {
        return "This video is private. Sign in with an authorized YouTube account to play it."
            .to_string();
    }
    if lower.contains("sign in to confirm your age") || lower.contains("age-restricted") {
        return "This video is age-restricted. Sign in with a YouTube account to play it."
            .to_string();
    }
    if lower.contains("members-only") || lower.contains("join this channel") {
        return "This video is restricted to channel members.".to_string();
    }
    if lower.contains("not available in your country") || lower.contains("uploader has not made this video available") {
        return "This video is not available in your region.".to_string();
    }
    if lower.contains("video unavailable")
        || lower.contains("has been removed")
        || lower.contains("this video is no longer available")
    {
        return "This YouTube video is unavailable or has been removed.".to_string();
    }
    if lower.contains("sign in to confirm you") || lower.contains("not a bot") {
        return "YouTube requested session verification. Try signing in or retrying in a moment."
            .to_string();
    }
    if lower.contains("timed out") {
        return "Stream resolution timed out. Check your internet connection and try again."
            .to_string();
    }

    // Fallback: extract the cleanest ERROR line without noisy `yt-dlp exited with...` prefix.
    let line = raw_stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Could not resolve YouTube stream.");

    let stripped = line
        .strip_prefix("ERROR:")
        .unwrap_or(line)
        .trim();
    let cleaned = if let Some(rest) = stripped.strip_prefix("[youtube]") {
        match rest.split_once(':') {
            Some((_, msg)) if !msg.trim().is_empty() => msg.trim(),
            _ => rest.trim(),
        }
    } else {
        stripped
    };

    if cleaned.is_empty() {
        "Could not resolve YouTube stream.".to_string()
    } else {
        format!("Playback error: {cleaned}")
    }
}

/// Convert raw `yt-dlp` playlist stderr (e.g. `ERROR: [youtube:tab] PL...: YouTube said: The playlist does not exist.`)
/// into a clean, actionable user-facing message.
pub fn format_playlist_ytdlp_error(raw_stderr: &str) -> String {
    let lower = raw_stderr.to_ascii_lowercase();
    if lower.contains("playlist does not exist")
        || lower.contains("this playlist type is unviewable")
        || lower.contains("playlist is private")
        || lower.contains("private playlist")
        || lower.contains("http error 404")
        || lower.contains("sign in to view")
    {
        return "This playlist is private, empty, or unavailable. If it's a private playlist, try refreshing your YouTube sign-in.".to_string();
    }
    if lower.contains("timed out") {
        return "Playlist loading timed out. Check your internet connection and try again."
            .to_string();
    }
    if lower.contains("sign in to confirm you") || lower.contains("not a bot") {
        return "YouTube requested session verification. Try refreshing your YouTube sign-in or retrying in a moment.".to_string();
    }

    let line = raw_stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Could not load this YouTube playlist.");
    let stripped = line.strip_prefix("ERROR:").unwrap_or(line).trim();
    let cleaned = if let Some(rest) = stripped
        .strip_prefix("[youtube:tab]")
        .or_else(|| stripped.strip_prefix("[youtube]"))
    {
        match rest.split_once(':') {
            Some((_, msg)) if !msg.trim().is_empty() => msg.trim(),
            _ => rest.trim(),
        }
    } else {
        stripped
    };

    if cleaned.is_empty() {
        "Could not load this YouTube playlist.".to_string()
    } else {
        cleaned.to_string()
    }
}

/// Build the `yt-dlp --flat-playlist -J` argument list with optional `--cookies` and `--ffmpeg-location`.
pub fn build_playlist_ytdlp_args(
    validated_url: &str,
    max_items: usize,
    cookies_path: Option<&Path>,
) -> Vec<String> {
    let limit = max_items.clamp(1, 200).to_string();
    let mut args = vec![
        "--flat-playlist".to_string(),
        "-J".to_string(),
        "--no-warnings".to_string(),
        "--playlist-end".to_string(),
        limit,
    ];
    if let Some(ff_dir) = resolved_ffmpeg_location() {
        args.push("--ffmpeg-location".to_string());
        args.push(ff_dir.to_string_lossy().to_string());
    }
    if let Some(p) = cookies_path {
        args.push("--cookies".to_string());
        args.push(p.to_string_lossy().to_string());
    }
    args.push("--".to_string());
    args.push(validated_url.to_string());
    args
}

/// Subprocess resolver backed by `yt-dlp`.
#[derive(Clone, Debug)]
pub struct YtDlpResolver {
    binary: PathBuf,
}

impl Default for YtDlpResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl YtDlpResolver {
    pub fn new() -> Self {
        Self {
            binary: find_ytdlp_binary(),
        }
    }

    pub fn with_binary(binary: PathBuf) -> Self {
        Self { binary }
    }

    pub fn binary_path(&self) -> &Path {
        &self.binary
    }

    /// Resolve adaptive audio-only stream, best video stream, chapters, and full metadata
    /// for a YouTube video ID or URL.
    pub async fn resolve_stream(&self, video_id_or_url: &str) -> Result<ResolvedMedia> {
        self.resolve_stream_with_policy(video_id_or_url, None, false, None)
            .await
    }

    /// Resolve streams with optional transient `cookies_path` (trying cookies first for Premium
    /// bitrate / private videos, then falling back cleanly to cookie-free clients if YouTube
    /// rejects the cookie session with `"The page needs to be reloaded."`).
    pub async fn resolve_stream_with_options(
        &self,
        video_id_or_url: &str,
        cookies_path: Option<&Path>,
        max_video_height: Option<u32>,
    ) -> Result<ResolvedMedia> {
        self.resolve_stream_with_policy(
            video_id_or_url,
            cookies_path,
            cookies_path.is_some(),
            max_video_height,
        )
        .await
    }

    /// Resolve streams with full multi-tier resilient fallback across player clients & cookie policy.
    pub async fn resolve_stream_with_policy(
        &self,
        video_id_or_url: &str,
        cookies_path: Option<&Path>,
        prefer_cookies_first: bool,
        max_video_height: Option<u32>,
    ) -> Result<ResolvedMedia> {
        let target = validate_ytdlp_target(video_id_or_url)?;
        let plan = build_resolve_attempt_plan(cookies_path.is_some(), prefer_cookies_first);
        let mut last_stderr = String::new();

        for (idx, attempt) in plan.iter().enumerate() {
            let ck = if attempt.use_cookies {
                cookies_path
            } else {
                None
            };
            debug!(
                "Resolving {target} attempt {}/{} (cookies={}, client={:?}, max_h={:?})",
                idx + 1,
                plan.len(),
                ck.is_some(),
                attempt.player_client,
                max_video_height
            );

            let mut args = vec![
                "-J".to_string(),
                "--no-playlist".to_string(),
                "--no-warnings".to_string(),
            ];
            if let Some(ff_dir) = resolved_ffmpeg_location() {
                args.push("--ffmpeg-location".to_string());
                args.push(ff_dir.to_string_lossy().to_string());
            }
            if let Some(p) = ck {
                args.push("--cookies".to_string());
                args.push(p.to_string_lossy().to_string());
            }
            if let Some(client) = attempt.player_client {
                args.push("--extractor-args".to_string());
                args.push(format!("youtube:player_client={client}"));
            }
            args.push("--".to_string());
            args.push(target.clone());

            let mut cmd = Command::new(&self.binary);
            cmd.args(&args);

            let run = run_command_with_timeout(
                cmd,
                Duration::from_secs(25),
                MAX_SUBPROCESS_STDOUT_BYTES,
                MAX_SUBPROCESS_STDERR_BYTES,
            )
            .await;

            match run {
                Ok(output) if output.status.success() => {
                    if let Ok(stdout) = String::from_utf8(output.stdout) {
                        match parse_ytdlp_info_json_with_max_height(&stdout, max_video_height) {
                            Ok(resolved)
                                if resolved.audio_stream.is_some()
                                    || resolved.video_stream.is_some() =>
                            {
                                return Ok(resolved);
                            }
                            Ok(_) => {
                                last_stderr = "requested format is not available".to_string();
                                debug!(
                                    "Attempt {} returned no playable streams for {target}, trying next fallback",
                                    idx + 1
                                );
                            }
                            Err(err) => {
                                last_stderr = err.to_string();
                                debug!("Attempt {} JSON parse failed: {err}", idx + 1);
                            }
                        }
                    }
                }
                Ok(output) => {
                    last_stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    debug!(
                        "Attempt {} failed for {target}: {}",
                        idx + 1,
                        last_stderr
                    );
                    if !should_retry_ytdlp_error(&last_stderr) {
                        break;
                    }
                }
                Err(err) => {
                    let msg = err.to_string();
                    if msg.contains("timed out") {
                        last_stderr = "timed out".to_string();
                        debug!("Attempt {} timed out for {target}", idx + 1);
                    } else {
                        return Err(anyhow!("failed to run {:?}: {msg}", self.binary));
                    }
                }
            }
        }

        Err(anyhow!("{}", format_ytdlp_error(&last_stderr)))
    }

    /// Fallback YouTube search via `yt-dlp --flat-playlist -J -- ytsearchN:query`.
    pub async fn search(
        &self,
        query: &str,
        max_results: usize,
        music_only: bool,
    ) -> Result<Vec<MediaItem>> {
        let clean_query = sanitize_ytdlp_search_query(query)?;
        let count = max_results.clamp(1, 30);
        let spec = format!("ytsearch{count}:{clean_query}");
        debug!("Searching via {:?}: {spec}", self.binary);

        let mut args = vec![
            "--flat-playlist".to_string(),
            "-J".to_string(),
            "--no-warnings".to_string(),
        ];
        if let Some(ff_dir) = resolved_ffmpeg_location() {
            args.push("--ffmpeg-location".to_string());
            args.push(ff_dir.to_string_lossy().to_string());
        }
        args.push("--".to_string());
        args.push(spec);

        let mut cmd = Command::new(&self.binary);
        cmd.args(&args);

        let output = run_command_with_timeout(
            cmd,
            Duration::from_secs(20),
            MAX_SUBPROCESS_STDOUT_BYTES,
            MAX_SUBPROCESS_STDERR_BYTES,
        )
        .await
        .map_err(|err| anyhow!("yt-dlp search failed: {err}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow!("yt-dlp search failed: {}", stderr.trim()));
        }

        let stdout = String::from_utf8(output.stdout).context("yt-dlp search output not UTF-8")?;
        parse_ytdlp_flat_playlist_json(&stdout, music_only)
    }

    /// Resolve a YouTube playlist URL into `Vec<MediaItem>` (cookie-free).
    pub async fn resolve_playlist(
        &self,
        playlist_url: &str,
        max_items: usize,
        is_music: bool,
    ) -> Result<Vec<MediaItem>> {
        self.resolve_playlist_with_cookies(playlist_url, max_items, is_music, None)
            .await
    }

    /// Resolve a YouTube playlist URL into `Vec<MediaItem>`, using `cookies_path` first when
    /// provided (for private / YouTube Music / Watch Later playlists) and automatically retrying
    /// cookie-free if the authenticated attempt fails on a public playlist.
    pub async fn resolve_playlist_with_cookies(
        &self,
        playlist_url: &str,
        max_items: usize,
        is_music: bool,
        cookies_path: Option<&Path>,
    ) -> Result<Vec<MediaItem>> {
        let validated_url = validate_ytdlp_playlist_url(playlist_url)?;
        let attempts: Vec<Option<&Path>> = match cookies_path {
            Some(p) => vec![Some(p), None],
            None => vec![None],
        };
        let mut last_stderr = String::new();

        for (idx, ck) in attempts.into_iter().enumerate() {
            let args = build_playlist_ytdlp_args(&validated_url, max_items, ck);
            let mut cmd = Command::new(&self.binary);
            cmd.args(&args);

            let run = run_command_with_timeout(
                cmd,
                Duration::from_secs(25),
                MAX_SUBPROCESS_STDOUT_BYTES,
                MAX_SUBPROCESS_STDERR_BYTES,
            )
            .await;

            match run {
                Ok(output) if output.status.success() => {
                    let stdout = String::from_utf8(output.stdout)
                        .context("yt-dlp playlist output not UTF-8")?;
                    let items = parse_ytdlp_flat_playlist_json(&stdout, is_music)?;
                    if !items.is_empty() || ck.is_none() {
                        return Ok(items);
                    }
                    // Authenticated returned empty; try anonymous once before concluding empty.
                    debug!(
                        "yt-dlp playlist attempt {} with cookies returned 0 items; retrying cookie-free",
                        idx + 1
                    );
                }
                Ok(output) => {
                    last_stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    debug!(
                        "yt-dlp playlist attempt {} (cookies={}) failed: {}",
                        idx + 1,
                        ck.is_some(),
                        last_stderr
                    );
                }
                Err(err) => {
                    last_stderr = err.to_string();
                    debug!(
                        "yt-dlp playlist attempt {} (cookies={}) error: {}",
                        idx + 1,
                        ck.is_some(),
                        last_stderr
                    );
                }
            }
        }

        Err(anyhow!("{}", format_playlist_ytdlp_error(&last_stderr)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_opus_251_audio_and_hw_decodable_mp4_video() {
        let sample = r#"{
            "id": "abc12345678",
            "title": "Architectural Light Study",
            "channel": "Studio Archive",
            "channel_id": "UC1234567890123456789012",
            "duration": 312.0,
            "thumbnail": "https://i.ytimg.com/vi/abc12345678/maxresdefault.jpg",
            "view_count": 48200,
            "chapters": [
                { "title": "Opening", "start_time": 0.0, "end_time": 95.0 },
                { "title": "Courtyard", "start_time": 95.0, "end_time": 312.0 }
            ],
            "formats": [
                {
                    "format_id": "140",
                    "url": "https://example.invalid/audio140.m4a",
                    "ext": "m4a",
                    "acodec": "mp4a.40.2",
                    "vcodec": "none",
                    "abr": 129.0,
                    "asr": 44100,
                    "protocol": "https"
                },
                {
                    "format_id": "251",
                    "url": "https://example.invalid/audio251.webm",
                    "ext": "webm",
                    "acodec": "opus",
                    "vcodec": "none",
                    "abr": 158.0,
                    "asr": 48000,
                    "protocol": "https"
                },
                {
                    "format_id": "248",
                    "url": "https://example.invalid/video248.webm",
                    "ext": "webm",
                    "acodec": "none",
                    "vcodec": "vp9",
                    "width": 1920,
                    "height": 1080,
                    "fps": 30.0,
                    "vbr": 2400.0,
                    "protocol": "https"
                },
                {
                    "format_id": "137",
                    "url": "https://example.invalid/video137.mp4",
                    "ext": "mp4",
                    "acodec": "none",
                    "vcodec": "avc1.640028",
                    "width": 1920,
                    "height": 1080,
                    "fps": 30.0,
                    "vbr": 3200.0,
                    "protocol": "https"
                }
            ]
        }"#;

        let resolved = parse_ytdlp_info_json(sample).unwrap();
        assert_eq!(resolved.item.id, "abc12345678");
        assert_eq!(resolved.item.title, "Architectural Light Study");
        assert_eq!(resolved.item.channel, "Studio Archive");
        assert_eq!(resolved.chapters.len(), 2);
        assert_eq!(resolved.chapters[1].title, "Courtyard");

        let audio = resolved.audio_stream.expect("audio stream expected");
        assert_eq!(audio.itag, Some(251));
        assert_eq!(audio.codec, "opus");
        assert_eq!(audio.bitrate_kbps, Some(158));
        assert!(audio.is_audio_only);

        let video = resolved.video_stream.expect("video stream expected");
        assert_eq!(video.itag, Some(137));
        assert_eq!(video.container, "mp4");
        assert_eq!(video.height, Some(1080));
        assert!(video.is_video_only);
    }

    #[test]
    fn prefers_h264_1080p_over_av1_4k_for_apple_m1_videotoolbox() {
        let sample = r#"{
            "id": "vid4k60test",
            "title": "4K Film",
            "uploader": "Cinematographer",
            "duration": 180.0,
            "thumbnails": [
                { "url": "https://i.ytimg.com/vi/vid4k60test/hqdefault.jpg", "width": 480, "height": 360 },
                { "url": "https://i.ytimg.com/vi/vid4k60test/maxresdefault.jpg", "width": 1280, "height": 720 }
            ],
            "formats": [
                {
                    "format_id": "137",
                    "url": "https://example.invalid/1080.mp4",
                    "ext": "mp4",
                    "acodec": "none",
                    "vcodec": "avc1.640028",
                    "width": 1920,
                    "height": 1080,
                    "fps": 30.0,
                    "protocol": "https"
                },
                {
                    "format_id": "401",
                    "url": "https://example.invalid/4k60.mp4",
                    "ext": "mp4",
                    "acodec": "none",
                    "vcodec": "av01.0.13M.08",
                    "width": 3840,
                    "height": 2160,
                    "fps": 60.0,
                    "protocol": "https"
                }
            ]
        }"#;

        let resolved = parse_ytdlp_info_json(sample).unwrap();
        let video = resolved.video_stream.expect("video expected");
        assert_eq!(video.itag, Some(137));
        assert_eq!(video.height, Some(1080));
        assert_eq!(video.codec, "avc1.640028");
        assert_eq!(
            resolved.item.thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/vid4k60test/maxresdefault.jpg")
        );
    }

    #[test]
    fn falls_back_to_4k_av1_when_no_h264_hevc_or_vp9_exists() {
        let sample = r#"{
            "id": "av1only1234",
            "title": "AV1 Only Film",
            "uploader": "Cinematographer",
            "duration": 90.0,
            "thumbnail": "https://i.ytimg.com/vi/av1only1234/hqdefault.jpg",
            "formats": [
                {
                    "format_id": "401",
                    "url": "https://example.invalid/4k60.mp4",
                    "ext": "mp4",
                    "acodec": "none",
                    "vcodec": "av01.0.13M.08",
                    "width": 3840,
                    "height": 2160,
                    "fps": 60.0,
                    "protocol": "https"
                }
            ]
        }"#;

        let resolved = parse_ytdlp_info_json(sample).unwrap();
        let video = resolved.video_stream.expect("video expected");
        assert_eq!(video.itag, Some(401));
        assert_eq!(video.badge_label(), "4K60");
        // 4:3 hqdefault.jpg must be replaced by guaranteed 16:9 mqdefault.jpg fallback.
        assert_eq!(
            resolved.item.thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/av1only1234/mqdefault.jpg")
        );
    }

    #[test]
    fn honors_premium_256k_aac_and_explicit_4k_quality_override() {
        let sample = r#"{
            "id": "premTest123",
            "title": "Master Audio 4K",
            "uploader": "Label",
            "duration": 240.0,
            "formats": [
                {
                    "format_id": "251",
                    "url": "https://example.invalid/opus.webm",
                    "ext": "webm",
                    "acodec": "opus",
                    "vcodec": "none",
                    "abr": 156.0,
                    "protocol": "https"
                },
                {
                    "format_id": "141",
                    "url": "https://example.invalid/prem256.m4a",
                    "ext": "m4a",
                    "acodec": "mp4a.40.2",
                    "vcodec": "none",
                    "abr": 256.0,
                    "protocol": "https"
                },
                {
                    "format_id": "137",
                    "url": "https://example.invalid/1080.mp4",
                    "ext": "mp4",
                    "acodec": "none",
                    "vcodec": "avc1.640028",
                    "width": 1920,
                    "height": 1080,
                    "fps": 30.0,
                    "protocol": "https"
                },
                {
                    "format_id": "313",
                    "url": "https://example.invalid/4k.webm",
                    "ext": "webm",
                    "acodec": "none",
                    "vcodec": "vp9",
                    "width": 3840,
                    "height": 2160,
                    "fps": 30.0,
                    "protocol": "https"
                }
            ]
        }"#;

        // Default (Auto1080p): Premium itag 141 audio + 1080p H.264 video.
        let r_auto = parse_ytdlp_info_json_with_max_height(sample, Some(1080)).unwrap();
        assert_eq!(r_auto.audio_stream.unwrap().itag, Some(141));
        assert_eq!(r_auto.video_stream.unwrap().itag, Some(137));

        // Explicit Max4k (2160): upgrades video to 4K!
        let r_4k = parse_ytdlp_info_json_with_max_height(sample, Some(2160)).unwrap();
        assert_eq!(r_4k.video_stream.unwrap().itag, Some(313));
    }

    #[test]
    fn builds_resilient_fallback_plans_and_error_classification() {
        // Premium signed-in plan: safe authenticated tier first (excluding tv_samsung/tv 403s),
        // then cookie-free safe default, mobile fallback, and tv only as last-resort auth fallback.
        let prem = build_resolve_attempt_plan(true, true);
        assert!(prem[0].use_cookies);
        assert_eq!(
            prem[0].player_client,
            Some("web_safari,default,-tv_samsung,-tv")
        );
        assert!(!prem[1].use_cookies);
        assert_eq!(prem[1].player_client, Some("default,-tv_samsung,-tv"));
        assert!(prem.last().is_some_and(|a| a.use_cookies));

        // Standard signed-in plan: fast cookie-free safe default first, then authenticated safe tier.
        let std_acct = build_resolve_attempt_plan(true, false);
        assert!(!std_acct[0].use_cookies);
        assert_eq!(std_acct[0].player_client, Some("default,-tv_samsung,-tv"));
        assert!(std_acct[1].use_cookies);
        assert_eq!(
            std_acct[1].player_client,
            Some("web_safari,default,-tv_samsung,-tv")
        );

        // Anonymous / Incognito plan: never uses cookies and never invokes tv_samsung/tv.
        let anon = build_resolve_attempt_plan(false, false);
        assert!(anon.iter().all(|a| !a.use_cookies));
        assert_eq!(anon[0].player_client, Some("default,-tv_samsung,-tv"));
        assert!(anon.len() >= 3);

        // Retry classification
        assert!(should_retry_ytdlp_error(
            "ERROR: [youtube] jPjQJYKhhk4: The page needs to be reloaded."
        ));
        assert!(should_retry_ytdlp_error(
            "ERROR: [youtube] abc12345678: Sign in to confirm your age"
        ));
        assert!(!should_retry_ytdlp_error(
            "ERROR: [youtube] abc12345678: Video unavailable"
        ));

        // Friendly error formatting strips raw CLI noise.
        let clean = format_ytdlp_error(
            "ERROR: [youtube] jPjQJYKhhk4: The page needs to be reloaded.",
        );
        assert!(!clean.contains("exit status"));
        assert!(clean.contains("temporarily rejected"));
    }

    #[test]
    fn resolves_platform_tool_binaries_and_checks_availability() {
        let yt = find_ytdlp_binary();
        let ff = find_ffmpeg_binary();
        let fp = find_ffprobe_binary();

        #[cfg(target_os = "windows")]
        {
            assert!(yt.to_string_lossy().ends_with("yt-dlp.exe"));
            assert!(ff.to_string_lossy().ends_with("ffmpeg.exe"));
            assert!(fp.to_string_lossy().ends_with("ffprobe.exe"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert!(yt.to_string_lossy().ends_with("yt-dlp"));
            assert!(ff.to_string_lossy().ends_with("ffmpeg"));
            assert!(fp.to_string_lossy().ends_with("ffprobe"));
        }

        assert!(!is_tool_available(Path::new(
            "zeflux-definitely-nonexistent-binary-99999"
        )));

        // ffmpeg_location_dir returns parent directory for a real file on disk, and None for bare/missing paths.
        let tmp_dir =
            std::env::temp_dir().join(format!("zeflux-ffloc-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let fake_ffmpeg = tmp_dir.join("ffmpeg");
        std::fs::write(&fake_ffmpeg, b"binary").unwrap();
        assert_eq!(ffmpeg_location_dir(&fake_ffmpeg), Some(tmp_dir.clone()));
        assert_eq!(ffmpeg_location_dir(&tmp_dir), Some(tmp_dir.clone()));
        assert_eq!(ffmpeg_location_dir(Path::new("ffmpeg")), None);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn builds_playlist_ytdlp_args_with_cookies_and_formats_friendly_errors() {
        let ck_path = Path::new("/tmp/zeflux-test-cookies.txt");
        let with_ck = build_playlist_ytdlp_args(
            "https://www.youtube.com/playlist?list=PLprivate123",
            200,
            Some(ck_path),
        );
        assert!(with_ck.contains(&"--flat-playlist".to_string()));
        assert!(with_ck.contains(&"200".to_string()));
        let ck_idx = with_ck.iter().position(|a| a == "--cookies").unwrap();
        assert_eq!(with_ck[ck_idx + 1], ck_path.to_string_lossy());
        assert_eq!(with_ck[with_ck.len() - 2], "--");

        let no_ck = build_playlist_ytdlp_args(
            "https://www.youtube.com/playlist?list=PLpublic123",
            50,
            None,
        );
        assert!(!no_ck.contains(&"--cookies".to_string()));

        let friendly = format_playlist_ytdlp_error(
            "ERROR: [youtube:tab] PLcskCBPNjS6E: YouTube said: The playlist does not exist.",
        );
        assert_eq!(
            friendly,
            "This playlist is private, empty, or unavailable. If it's a private playlist, try refreshing your YouTube sign-in."
        );
        assert!(!friendly.contains("[youtube:tab]"));
    }
}
