use crate::http::{
    run_command_with_timeout, MAX_SUBPROCESS_STDERR_BYTES, MAX_SUBPROCESS_STDOUT_BYTES,
};
use crate::text::sanitize_display_text;
use crate::ytdlp::find_ffprobe_binary;
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::Semaphore;
use tracing::debug;
use zeflux_core::{Chapter, MediaItem, StreamFormat};

fn null_to_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "m4a", "ogg", "opus", "aac", "alac", "aiff", "aif",
];

pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "mov", "webm", "m4v"];

/// Check whether `path` has a supported local audio file extension.
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Check whether `path` has a supported local video file extension.
pub fn is_video_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| VIDEO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Check whether `path` has a supported local audio or video file extension.
pub fn is_supported_media_file(path: &Path) -> bool {
    is_audio_file(path) || is_video_file(path)
}

/// Parse `(title, artist)` heuristically from a local file name.
/// Handles `"01 - Artist - Title.flac"`, `"Artist - Title.mp3"`, and bare `"Title.mp4"`.
pub fn parse_filename_metadata(path: &Path) -> (String, String) {
    let raw_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled")
        .trim();

    let stem = strip_leading_track_number(raw_stem);

    for sep in [" - ", " — ", " – "] {
        if let Some((left, right)) = stem.split_once(sep) {
            let artist = left.trim();
            let title = right.trim();
            if !artist.is_empty() && !title.is_empty() {
                return (title.to_string(), artist.to_string());
            }
        }
    }

    let fallback_artist = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !matches!(*s, "Downloads" | "Desktop" | "tmp" | "Zeflux"))
        .unwrap_or("Local File")
        .to_string();

    let title = if stem.is_empty() {
        raw_stem.to_string()
    } else {
        stem.to_string()
    };

    (title, fallback_artist)
}

fn strip_leading_track_number(stem: &str) -> &str {
    let bytes = stem.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 || i > 3 {
        return stem;
    }
    let rest = &stem[i..];
    for prefix in [". ", " - ", "- ", " "] {
        if let Some(after) = rest.strip_prefix(prefix) {
            let trimmed = after.trim();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    stem
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    format: Option<FfprobeFormat>,
    #[serde(default, deserialize_with = "null_to_default")]
    streams: Vec<FfprobeStream>,
    #[serde(default, deserialize_with = "null_to_default")]
    chapters: Vec<FfprobeChapter>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    #[serde(default)]
    format_name: Option<String>,
    #[serde(default)]
    duration: Option<String>,
    #[serde(default)]
    bit_rate: Option<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    tags: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    #[serde(default)]
    codec_type: Option<String>,
    #[serde(default)]
    codec_name: Option<String>,
    #[serde(default)]
    sample_rate: Option<String>,
    #[serde(default)]
    bit_rate: Option<String>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    avg_frame_rate: Option<String>,
    #[serde(default)]
    r_frame_rate: Option<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    disposition: HashMap<String, i64>,
}

#[derive(Debug, Deserialize)]
struct FfprobeChapter {
    #[serde(default)]
    start_time: Option<String>,
    #[serde(default)]
    end_time: Option<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    tags: HashMap<String, String>,
}

fn lookup_tag_ci(tags: &HashMap<String, String>, key: &str) -> Option<String> {
    tags.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn parse_fps_ratio(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if let Some((num_s, den_s)) = trimmed.split_once('/') {
        let num: f32 = num_s.parse().ok()?;
        let den: f32 = den_s.parse().ok()?;
        if den > 0.0 && num > 0.0 {
            return Some(num / den);
        }
        return None;
    }
    trimmed.parse::<f32>().ok().filter(|v| *v > 0.0)
}

/// Build a `MediaItem` from a local path without running `ffprobe` (pure filename/extension fallback).
pub fn local_item_from_path_fallback(path: &Path) -> MediaItem {
    let (title, artist) = parse_filename_metadata(path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_video = is_video_file(path);
    let url = path.to_string_lossy().to_string();

    let mut item = MediaItem::from_local_file(
        path.to_path_buf(),
        sanitize_display_text(&title),
        sanitize_display_text(&artist),
    );
    item.is_music = !is_video;

    let stream = StreamFormat {
        url,
        itag: None,
        container: ext.clone(),
        codec: ext,
        bitrate_kbps: None,
        sample_rate_hz: None,
        width: None,
        height: None,
        fps: None,
        is_audio_only: !is_video,
        is_video_only: false,
    };

    item.audio_stream = Some(stream.clone());
    if is_video {
        item.video_stream = Some(stream);
    }

    item
}

/// Parse `ffprobe -print_format json -show_format -show_streams -show_chapters` output into a `MediaItem`.
pub fn parse_ffprobe_json(path: &Path, raw_json: &str) -> Result<MediaItem> {
    let parsed: FfprobeOutput =
        serde_json::from_str(raw_json).context("failed to parse ffprobe JSON")?;

    let (fallback_title, fallback_artist) = parse_filename_metadata(path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let path_str = path.to_string_lossy().to_string();

    let (title, artist, duration_sec, format_bitrate_bps, container) =
        if let Some(fmt) = parsed.format.as_ref() {
            let t = lookup_tag_ci(&fmt.tags, "title").unwrap_or(fallback_title);
            let a = lookup_tag_ci(&fmt.tags, "artist")
                .or_else(|| lookup_tag_ci(&fmt.tags, "album_artist"))
                .or_else(|| lookup_tag_ci(&fmt.tags, "composer"))
                .unwrap_or(fallback_artist);
            let dur = fmt
                .duration
                .as_deref()
                .and_then(|d| d.parse::<f64>().ok())
                .filter(|d| d.is_finite() && *d >= 0.0)
                .unwrap_or(0.0);
            let br = fmt
                .bit_rate
                .as_deref()
                .and_then(|b| b.parse::<u64>().ok());
            let cont = if !ext.is_empty() {
                ext.clone()
            } else {
                fmt.format_name
                    .as_deref()
                    .and_then(|f| f.split(',').next())
                    .unwrap_or("")
                    .to_string()
            };
            (t, a, dur, br, cont)
        } else {
            (fallback_title, fallback_artist, 0.0, None, ext.clone())
        };

    let mut audio_stream: Option<StreamFormat> = None;
    let mut video_stream: Option<StreamFormat> = None;

    for stream in &parsed.streams {
        let kind = stream.codec_type.as_deref().unwrap_or("");
        match kind {
            "audio" if audio_stream.is_none() => {
                let bitrate_kbps = stream
                    .bit_rate
                    .as_deref()
                    .and_then(|b| b.parse::<u64>().ok())
                    .or(format_bitrate_bps)
                    .map(|bps| (bps / 1000) as u32);
                let sample_rate_hz = stream
                    .sample_rate
                    .as_deref()
                    .and_then(|sr| sr.parse::<u32>().ok());
                audio_stream = Some(StreamFormat {
                    url: path_str.clone(),
                    itag: None,
                    container: container.clone(),
                    codec: stream.codec_name.clone().unwrap_or_else(|| ext.clone()),
                    bitrate_kbps,
                    sample_rate_hz,
                    width: None,
                    height: None,
                    fps: None,
                    is_audio_only: true,
                    is_video_only: false,
                });
            }
            "video" if video_stream.is_none() => {
                // Skip embedded album art cover images (attached_pic == 1).
                if stream.disposition.get("attached_pic").copied().unwrap_or(0) == 1 {
                    continue;
                }
                if matches!(
                    stream.codec_name.as_deref(),
                    Some("mjpeg" | "png" | "bmp" | "webp")
                ) {
                    continue;
                }
                let fps = stream
                    .avg_frame_rate
                    .as_deref()
                    .and_then(parse_fps_ratio)
                    .or_else(|| stream.r_frame_rate.as_deref().and_then(parse_fps_ratio));
                let bitrate_kbps = stream
                    .bit_rate
                    .as_deref()
                    .and_then(|b| b.parse::<u64>().ok())
                    .map(|bps| (bps / 1000) as u32);
                video_stream = Some(StreamFormat {
                    url: path_str.clone(),
                    itag: None,
                    container: container.clone(),
                    codec: stream.codec_name.clone().unwrap_or_else(|| ext.clone()),
                    bitrate_kbps,
                    sample_rate_hz: None,
                    width: stream.width,
                    height: stream.height,
                    fps,
                    is_audio_only: false,
                    is_video_only: false,
                });
            }
            _ => {}
        }
    }

    let chapters: Vec<Chapter> = parsed
        .chapters
        .iter()
        .filter_map(|c| {
            let start = c.start_time.as_deref()?.parse::<f64>().ok()?;
            let end = c.end_time.as_deref()?.parse::<f64>().ok()?;
            if end <= start {
                return None;
            }
            let title = sanitize_display_text(
                &lookup_tag_ci(&c.tags, "title").unwrap_or_else(|| "Chapter".to_string()),
            );
            Some(Chapter {
                title,
                start_sec: start.max(0.0),
                end_sec: end,
            })
        })
        .collect();

    let mut item = MediaItem::from_local_file(
        path.to_path_buf(),
        sanitize_display_text(&title),
        sanitize_display_text(&artist),
    );
    item.duration_sec = duration_sec;
    item.is_music = video_stream.is_none() && !is_video_file(path);
    item.chapters = chapters;
    item.audio_stream = audio_stream;
    item.video_stream = video_stream;

    Ok(item)
}

/// Probe a single local audio/video file using `ffprobe` (with graceful filename fallback).
pub async fn probe_local_file(path: impl AsRef<Path>) -> Result<MediaItem> {
    let path = path.as_ref();
    if !path.is_file() {
        return Err(anyhow!("local media file not found: {}", path.display()));
    }

    let ffprobe = find_ffprobe_binary();
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut cmd = Command::new(&ffprobe);
    cmd.args([
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        "-show_chapters",
        "-i",
    ])
    .arg(&canonical);

    let probe_res = run_command_with_timeout(
        cmd,
        Duration::from_secs(6),
        MAX_SUBPROCESS_STDOUT_BYTES,
        MAX_SUBPROCESS_STDERR_BYTES,
    )
    .await;

    match probe_res {
        Ok(output) if output.status.success() => {
            if let Ok(json_str) = String::from_utf8(output.stdout) {
                match parse_ffprobe_json(path, &json_str) {
                    Ok(item) => return Ok(item),
                    Err(err) => {
                        debug!("ffprobe JSON parse fallback for {}: {err}", path.display());
                    }
                }
            }
        }
        Ok(output) => {
            debug!(
                "ffprobe exited with {} for {}, using filename fallback",
                output.status,
                path.display()
            );
        }
        Err(err) => {
            debug!(
                "ffprobe unavailable or timed out for {} ({err}), using filename fallback",
                path.display()
            );
        }
    }

    Ok(local_item_from_path_fallback(path))
}

/// Scan a directory for supported local audio/video files and probe their metadata concurrently.
pub async fn scan_directory(dir: impl AsRef<Path>, recursive: bool) -> Result<Vec<MediaItem>> {
    let root = dir.as_ref();
    if !root.is_dir() {
        return Err(anyhow!("directory not found: {}", root.display()));
    }

    let mut paths = Vec::new();
    collect_media_paths(root, recursive, &mut paths)?;
    paths.sort();

    let sem = Arc::new(Semaphore::new(8));
    let mut handles = Vec::with_capacity(paths.len());

    for path in paths {
        let permit = sem.clone().acquire_owned().await?;
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            probe_local_file(&path).await.ok()
        }));
    }

    let mut items = Vec::new();
    for handle in handles {
        if let Ok(Some(item)) = handle.await {
            items.push(item);
        }
    }

    items.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(items)
}

fn collect_media_paths(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries = std::fs::read_dir(dir)
        .with_context(|| format!("failed to read directory {}", dir.display()))?;

    for entry in entries.flatten() {
        let path = entry.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with('.') {
                continue;
            }
        }
        if path.is_dir() {
            if recursive {
                let _ = collect_media_paths(&path, true, out);
            }
        } else if path.is_file() && is_supported_media_file(&path) {
            out.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_supported_audio_and_video_extensions() {
        assert!(is_audio_file(Path::new("track.flac")));
        assert!(is_audio_file(Path::new("Track.MP3")));
        assert!(is_audio_file(Path::new("song.m4a")));
        assert!(is_audio_file(Path::new("voice.wav")));
        assert!(is_audio_file(Path::new("ambient.ogg")));
        assert!(!is_video_file(Path::new("track.flac")));

        assert!(is_video_file(Path::new("film.mp4")));
        assert!(is_video_file(Path::new("clip.MKV")));
        assert!(is_video_file(Path::new("demo.mov")));
        assert!(is_supported_media_file(Path::new("film.mp4")));
        assert!(!is_supported_media_file(Path::new("readme.txt")));
        assert!(!is_supported_media_file(Path::new("cover.png")));
    }

    #[test]
    fn parses_filename_metadata_variants() {
        let (title, artist) =
            parse_filename_metadata(Path::new("/Music/01 - Nils Frahm - Says.flac"));
        assert_eq!(artist, "Nils Frahm");
        assert_eq!(title, "Says");

        let (title2, artist2) =
            parse_filename_metadata(Path::new("/Movies/Bonobo - Kerala.mp4"));
        assert_eq!(artist2, "Bonobo");
        assert_eq!(title2, "Kerala");

        let (title3, artist3) =
            parse_filename_metadata(Path::new("/Users/demo/Albums/Spaces/02. Hammers.wav"));
        assert_eq!(title3, "Hammers");
        assert_eq!(artist3, "Spaces");
    }

    #[test]
    fn parses_ffprobe_json_ignoring_album_art_stream() {
        let json = r#"{
            "format": {
                "format_name": "flac",
                "duration": "498.25",
                "bit_rate": "912000",
                "tags": {
                    "TITLE": "Says",
                    "ARTIST": "Nils Frahm"
                }
            },
            "streams": [
                {
                    "codec_type": "audio",
                    "codec_name": "flac",
                    "sample_rate": "48000",
                    "bit_rate": "912000"
                },
                {
                    "codec_type": "video",
                    "codec_name": "mjpeg",
                    "width": 1000,
                    "height": 1000,
                    "disposition": { "attached_pic": 1 }
                }
            ],
            "chapters": []
        }"#;

        let item = parse_ffprobe_json(Path::new("/tmp/says.flac"), json).unwrap();
        assert_eq!(item.title, "Says");
        assert_eq!(item.channel, "Nils Frahm");
        assert!((item.duration_sec - 498.25).abs() < 1e-4);
        assert!(item.is_music);
        assert!(item.video_stream.is_none());

        let audio = item.audio_stream.expect("audio stream expected");
        assert_eq!(audio.codec, "flac");
        assert_eq!(audio.sample_rate_hz, Some(48000));
        assert_eq!(audio.bitrate_kbps, Some(912));
    }

    #[test]
    fn parses_ffprobe_video_with_chapters() {
        let json = r#"{
            "format": {
                "format_name": "mov,mp4,m4a",
                "duration": "120.5",
                "tags": { "title": "Studio Film", "artist": "Director" }
            },
            "streams": [
                {
                    "codec_type": "video",
                    "codec_name": "hevc",
                    "width": 3840,
                    "height": 2160,
                    "avg_frame_rate": "60/1"
                },
                {
                    "codec_type": "audio",
                    "codec_name": "aac",
                    "sample_rate": "48000",
                    "bit_rate": "256000"
                }
            ],
            "chapters": [
                { "start_time": "0.0", "end_time": "60.0", "tags": { "title": "Act I" } },
                { "start_time": "60.0", "end_time": "120.5", "tags": { "title": "Act II" } }
            ]
        }"#;

        let item = parse_ffprobe_json(Path::new("/tmp/studio.mp4"), json).unwrap();
        assert!(!item.is_music);
        assert_eq!(item.chapters.len(), 2);
        let v = item.video_stream.expect("video stream expected");
        assert_eq!(v.height, Some(2160));
        assert_eq!(v.fps, Some(60.0));
        assert_eq!(v.badge_label(), "4K60");
    }
}
