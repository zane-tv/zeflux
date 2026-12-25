//! Unicode- and Vietnamese-safe display text sanitization and word-aware truncation.
//!
//! Avoids GPUI 0.2.2's `TextOverflow::Truncate` 0px-min-content cache bug and
//! `line_clamp` mid-character clipping on centered/long YouTube titles.

/// Line height of text without an explicit `line_height`, as a multiple of its font size (GPUI's
/// `phi()`).
#[allow(
    clippy::approx_constant,
    reason = "`GOLDEN_RATIO` needs a newer Rust than the workspace supports"
)]
pub const DEFAULT_LINE_HEIGHT: f32 = 1.618_034;

/// Strip invisible control, bidi, zero-width, replacement, and private-use characters
/// while preserving all valid Latin, Vietnamese stacked diacritics, and CJK text.
pub fn sanitize_ui_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        let code = ch as u32;
        // Skip replacement char, private-use area, zero-width & bidi control chars
        if ch == '\u{FFFD}'
            || (0xE000..=0xF8FF).contains(&code)
            || matches!(
                code,
                0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF
            )
            || (ch.is_control() && ch != '\n' && ch != '\t')
        {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim_end().to_string()
}

/// Truncate display text cleanly at a word boundary with a real Unicode ellipsis (`…`),
/// never splitting a Vietnamese base character from its combining diacritical marks.
pub fn clean_clamp(raw: &str, max_chars: usize) -> String {
    let clean = sanitize_ui_text(raw);
    if max_chars == 0 {
        return String::new();
    }
    let char_count = clean.chars().count();
    if char_count <= max_chars {
        return clean;
    }

    // Reserve 1 char for '…'
    let budget = max_chars.saturating_sub(1).max(1);
    let mut end_byte = clean.len();
    let mut last_space_byte = None;
    let mut count = 0usize;

    for (byte_idx, ch) in clean.char_indices() {
        if count >= budget {
            end_byte = byte_idx;
            break;
        }
        if ch == ' ' {
            last_space_byte = Some(byte_idx);
        }
        // Combining diacritical marks don't advance visible glyph width
        if !is_combining_mark(ch) {
            count += 1;
        }
    }

    // Never leave dangling combining marks at the cut point
    let mut cut = match last_space_byte {
        Some(sp) if sp * 2 >= end_byte => sp,
        _ => end_byte,
    };
    while cut < clean.len() {
        let Some(ch) = clean[cut..].chars().next() else {
            break;
        };
        if is_combining_mark(ch) {
            cut += ch.len_utf8();
        } else {
            break;
        }
    }

    let prefix = clean[..cut].trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '|' | '-' | '·' | ',' | ':' | '/')
    });
    if prefix.is_empty() {
        format!("{}…", clean.chars().take(budget).collect::<String>())
    } else {
        format!("{prefix}…")
    }
}

fn is_combining_mark(ch: char) -> bool {
    let c = ch as u32;
    (0x0300..=0x036F).contains(&c)
        || (0x1AB0..=0x1AFF).contains(&c)
        || (0x1DC0..=0x1DFF).contains(&c)
        || (0xFE20..=0xFE2F).contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_vietnamese_diacritics_and_word_boundaries() {
        let title = "NHẠC REMIX LỘN XỘN x10000: Trả Cho Anh x Hai Người Hai Hướng x Chấp Niệm Trong Em";
        let clamped = clean_clamp(title, 52);
        assert!(clamped.starts_with("NHẠC REMIX LỘN XỘN"));
        assert!(clamped.ends_with('…'));
        assert!(clamped.chars().count() <= 54);
    }

    #[test]
    fn strips_zero_width_and_replacement_chars() {
        let raw = "Hello\u{200B}\u{FFFD}  World\u{E001}";
        assert_eq!(sanitize_ui_text(raw), "Hello World");
    }
}
