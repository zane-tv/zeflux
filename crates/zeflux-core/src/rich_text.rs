use serde::{Deserialize, Serialize};

/// A parsed segment of YouTube video description or comment text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RichTextSegment {
    Text(String),
    Timestamp { label: String, seconds: f64 },
    Url(String),
}

/// Tokenizes plain UTF-8 text (including Vietnamese diacritics and newlines) into plain text,
/// clickable `H:MM:SS` / `MM:SS` playback timestamps, and clickable `http(s)://` URLs.
///
/// Concatenating all emitted segments faithfully reconstructs the exact original `input`.
pub fn parse_rich_text(input: &str) -> Vec<RichTextSegment> {
    if input.is_empty() {
        return Vec::new();
    }

    let mut segments = Vec::new();
    let mut text_start = 0usize;
    let mut i = 0usize;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        if let Some((url_len, url)) = try_match_url(input, i) {
            if let Some(prefix) = input.get(text_start..i).filter(|s| !s.is_empty()) {
                segments.push(RichTextSegment::Text(prefix.to_string()));
            }
            segments.push(RichTextSegment::Url(url));
            i = i.saturating_add(url_len);
            text_start = i;
            continue;
        }

        if let Some((ts_len, label, seconds)) = try_match_timestamp(input, i) {
            if let Some(prefix) = input.get(text_start..i).filter(|s| !s.is_empty()) {
                segments.push(RichTextSegment::Text(prefix.to_string()));
            }
            segments.push(RichTextSegment::Timestamp { label, seconds });
            i = i.saturating_add(ts_len);
            text_start = i;
            continue;
        }

        let ch_len = input
            .get(i..)
            .and_then(|s| s.chars().next())
            .map(char::len_utf8)
            .unwrap_or(1);
        i = i.saturating_add(ch_len);
    }

    if let Some(tail) = input.get(text_start..).filter(|s| !s.is_empty()) {
        segments.push(RichTextSegment::Text(tail.to_string()));
    }

    segments
}

fn prev_char(input: &str, idx: usize) -> Option<char> {
    input.get(..idx)?.chars().next_back()
}

fn try_match_url(input: &str, start: usize) -> Option<(usize, String)> {
    let rest = input.get(start..)?;
    let scheme_len = if starts_with_ascii_ci(rest, "https://") {
        8
    } else if starts_with_ascii_ci(rest, "http://") {
        7
    } else {
        return None;
    };

    // Must not start immediately after an alphanumeric character (e.g. `foohttps://...`).
    if let Some(prev) = prev_char(input, start) {
        if prev.is_alphanumeric() {
            return None;
        }
    }

    let mut end = scheme_len;
    for (rel_idx, ch) in rest.get(scheme_len..)?.char_indices() {
        if ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>' | '"' | '\'' | '`') {
            break;
        }
        end = scheme_len + rel_idx + ch.len_utf8();
    }

    let mut raw = rest.get(..end)?;

    // Trim trailing sentence punctuation and unmatched closing brackets/parentheses.
    loop {
        let Some(last) = raw.chars().next_back() else {
            break;
        };
        let should_trim = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '”' | '’' => true,
            ')' => count_char(raw, '(') < count_char(raw, ')'),
            ']' => count_char(raw, '[') < count_char(raw, ']'),
            '}' => count_char(raw, '{') < count_char(raw, '}'),
            _ => false,
        };
        if should_trim {
            let Some(trimmed) = raw.get(..raw.len().saturating_sub(last.len_utf8())) else {
                break;
            };
            raw = trimmed;
        } else {
            break;
        }
    }

    // Require at least one valid host character after `http(s)://`.
    let after_scheme = raw.get(scheme_len..)?;
    if after_scheme.is_empty() || after_scheme.starts_with('/') {
        return None;
    }

    Some((raw.len(), raw.to_string()))
}

fn try_match_timestamp(input: &str, start: usize) -> Option<(usize, String, f64)> {
    let bytes = input.as_bytes();
    if !bytes.get(start)?.is_ascii_digit() {
        return None;
    }

    // Strict left boundary check: reject inside words, numbers, versions, paths, or colon chains.
    if let Some(prev) = prev_char(input, start) {
        if prev.is_alphanumeric() || matches!(prev, ':' | '.' | '/' | '_') {
            return None;
        }
    }

    // Read first numeric group (1 or 2 ASCII digits).
    let (p1, p1_len) = read_digits(bytes, start)?;
    if p1_len > 2 {
        return None;
    }
    let colon1 = start + p1_len;
    if bytes.get(colon1) != Some(&b':') {
        return None;
    }

    // Read second numeric group (must be EXACTLY 2 ASCII digits).
    let (p2, p2_len) = read_digits(bytes, colon1 + 1)?;
    if p2_len != 2 {
        return None;
    }

    let after_p2 = colon1 + 1 + p2_len;
    let (end, total_seconds) = if bytes.get(after_p2) == Some(&b':') {
        // H:MM:SS or HH:MM:SS
        let (p3, p3_len) = read_digits(bytes, after_p2 + 1)?;
        if p3_len != 2 || p2 >= 60 || p3 >= 60 {
            return None;
        }
        let secs = u64::from(p1) * 3600 + u64::from(p2) * 60 + u64::from(p3);
        (after_p2 + 1 + p3_len, secs as f64)
    } else {
        // M:SS or MM:SS
        if p2 >= 60 {
            return None;
        }
        let secs = u64::from(p1) * 60 + u64::from(p2);
        (after_p2, secs as f64)
    };

    // Strict right boundary check.
    if end < bytes.len() {
        let next = input.get(end..)?.chars().next()?;
        if next.is_alphanumeric() || matches!(next, ':' | '/' | '_') {
            return None;
        }
        // Reject fractional/version suffixes like `02:14.5` or `1:02.3`, while allowing
        // end-of-sentence punctuation like `Jump to 02:14.`.
        if next == '.' {
            if let Some(after_dot) = input.get(end + 1..).and_then(|s| s.chars().next()) {
                if after_dot.is_alphanumeric() {
                    return None;
                }
            }
        }
    }

    let label = input.get(start..end)?.to_string();
    Some((end - start, label, total_seconds))
}

fn read_digits(bytes: &[u8], start: usize) -> Option<(u32, usize)> {
    let mut len = 0usize;
    let mut val = 0u32;
    while let Some(&b) = bytes.get(start.saturating_add(len)) {
        if !b.is_ascii_digit() {
            break;
        }
        val = val.saturating_mul(10).saturating_add(u32::from(b - b'0'));
        len += 1;
        if len > 4 {
            return None;
        }
    }
    if len == 0 {
        None
    } else {
        Some((val, len))
    }
}

fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn count_char(s: &str, target: char) -> usize {
    s.chars().filter(|&c| c == target).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reconstruct(segments: &[RichTextSegment]) -> String {
        let mut out = String::new();
        for seg in segments {
            match seg {
                RichTextSegment::Text(s) | RichTextSegment::Url(s) => out.push_str(s),
                RichTextSegment::Timestamp { label, .. } => out.push_str(label),
            }
        }
        out
    }

    #[test]
    fn parses_timestamps_urls_and_vietnamese_text_losslessly() {
        let input = "0:00 Mở đầu — Tiếng Việt đầy đủ dấu\n(02:14) Điệp khúc cực cháy tại 1:05:20.\nNghe thêm tại https://youtu.be/dQw4w9WgXcQ?t=134, hoặc (https://example.com/nhạc?a=1)!";
        let segs = parse_rich_text(input);
        assert_eq!(reconstruct(&segs), input);
        assert_eq!(
            segs,
            vec![
                RichTextSegment::Timestamp {
                    label: "0:00".into(),
                    seconds: 0.0,
                },
                RichTextSegment::Text(" Mở đầu — Tiếng Việt đầy đủ dấu\n(".into()),
                RichTextSegment::Timestamp {
                    label: "02:14".into(),
                    seconds: 134.0,
                },
                RichTextSegment::Text(") Điệp khúc cực cháy tại ".into()),
                RichTextSegment::Timestamp {
                    label: "1:05:20".into(),
                    seconds: 3920.0,
                },
                RichTextSegment::Text(".\nNghe thêm tại ".into()),
                RichTextSegment::Url("https://youtu.be/dQw4w9WgXcQ?t=134".into()),
                RichTextSegment::Text(", hoặc (".into()),
                RichTextSegment::Url("https://example.com/nhạc?a=1".into()),
                RichTextSegment::Text(")!".into()),
            ]
        );
    }

    #[test]
    fn rejects_invalid_timestamps_versions_and_url_embedded_colons() {
        let input = "Bad 99:99 and 1:60:00 and 1:2:03 and 01:02:03:04 and v1.02:14 and 02:14.5 and https://example.com:8080/12:34/play [00:45-01:15]";
        let segs = parse_rich_text(input);
        assert_eq!(reconstruct(&segs), input);
        assert_eq!(
            segs,
            vec![
                RichTextSegment::Text(
                    "Bad 99:99 and 1:60:00 and 1:2:03 and 01:02:03:04 and v1.02:14 and 02:14.5 and "
                        .into()
                ),
                RichTextSegment::Url("https://example.com:8080/12:34/play".into()),
                RichTextSegment::Text(" [".into()),
                RichTextSegment::Timestamp {
                    label: "00:45".into(),
                    seconds: 45.0,
                },
                RichTextSegment::Text("-".into()),
                RichTextSegment::Timestamp {
                    label: "01:15".into(),
                    seconds: 75.0,
                },
                RichTextSegment::Text("]".into()),
            ]
        );
    }

    #[test]
    fn preserves_balanced_parens_in_urls_and_handles_empty_input() {
        assert!(parse_rich_text("").is_empty());

        let input = "See (https://en.wikipedia.org/wiki/Rust_(programming_language)).";
        let segs = parse_rich_text(input);
        assert_eq!(reconstruct(&segs), input);
        assert_eq!(
            segs,
            vec![
                RichTextSegment::Text("See (".into()),
                RichTextSegment::Url(
                    "https://en.wikipedia.org/wiki/Rust_(programming_language)".into()
                ),
                RichTextSegment::Text(").".into()),
            ]
        );
    }

    #[test]
    fn rejects_bare_scheme_and_word_attached_url() {
        let input = "Bare https:// and attached foohttp://example.com";
        let segs = parse_rich_text(input);
        assert_eq!(reconstruct(&segs), input);
        assert_eq!(segs, vec![RichTextSegment::Text(input.into())]);
    }
}
