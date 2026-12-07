/// Sanitize external display text (YouTube titles, channel names, chapters, lyrics)
/// for clean native macOS CoreText rendering:
/// - Decodes HTML entities (`&amp;`, `&quot;`, `&#39;`, `&#x...;`, `&#...;`, etc.)
/// - Strips replacement characters (`\u{FFFD}`), control characters, zero-width / bidi
///   formatting characters, private-use glyphs, and stray variation selectors
/// - Composes common NFD Vietnamese/Latin combining sequences into NFC precomposed codepoints
/// - Collapses abnormal whitespace cleanly
pub fn sanitize_display_text(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }

    // Decode HTML entities (up to 2 passes to catch double-encoded `&amp;quot;`).
    let decoded_once = decode_html_entities(raw);
    let decoded = if decoded_once.contains('&') {
        decode_html_entities(&decoded_once)
    } else {
        decoded_once
    };

    // Normalize common NFD combining diacritics (especially Vietnamese) to precomposed NFC.
    let composed = compose_latin_vietnamese_nfc(&decoded);

    // Strip invisible/control/private-use/replacement characters and collapse whitespace.
    let mut out = String::with_capacity(composed.len());
    let mut pending_space = false;

    for ch in composed.chars() {
        if is_dropped_char(ch) {
            continue;
        }
        if ch.is_whitespace() || ch == '\u{00A0}' {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(ch);
    }

    out
}

/// Sanitize multiline external text (YouTube video descriptions and comments) while
/// preserving intentional `\n` line breaks: decodes HTML entities, normalizes Vietnamese
/// NFD combining accents to NFC, normalizes `\r\n`/`\r` to `\n`, and strips invisible
/// control/bidi/PUA/replacement chars.
pub fn sanitize_multiline_text(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }

    let decoded_once = decode_html_entities(raw);
    let decoded = if decoded_once.contains('&') {
        decode_html_entities(&decoded_once)
    } else {
        decoded_once
    };

    let composed = compose_latin_vietnamese_nfc(&decoded);
    let normalized = composed.replace("\r\n", "\n").replace('\r', "\n");

    let mut out = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        if ch == '\n' {
            out.push('\n');
        } else if ch == '\t' || ch == '\u{00A0}' {
            out.push(' ');
        } else if !is_dropped_char(ch) {
            out.push(ch);
        }
    }

    out.trim().to_string()
}

fn is_dropped_char(ch: char) -> bool {
    let cp = ch as u32;
    if ch == '\u{FFFD}' {
        return true;
    }
    // Control chars except standard whitespace (which are normalized to spaces).
    if ch.is_control() && !ch.is_whitespace() {
        return true;
    }
    // Soft hyphen, zero-width spaces/joiners, LTR/RTL marks, bidi overrides, BOM.
    if matches!(
        cp,
        0x00AD
            | 0x034F
            | 0x061C
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0xFE00..=0xFE0F
            | 0xFEFF
    ) {
        return true;
    }
    // Private Use Areas (BMP + Supplementary Planes).
    if matches!(cp, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD) {
        return true;
    }
    false
}

/// Decode common named and numeric (`&#...;` / `&#x...;`) HTML entities.
pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi_rel) = input[i + 1..].find(';') {
                // Only inspect reasonable entity lengths (`&...;` <= 12 chars).
                if (2..=12).contains(&semi_rel) {
                    let entity = &input[i + 1..i + 1 + semi_rel];
                    if let Some(replacement) = decode_single_entity(entity) {
                        out.push_str(&replacement);
                        i += semi_rel + 2;
                        continue;
                    }
                }
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn decode_single_entity(entity: &str) -> Option<String> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        let cp = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(cp).map(|c| c.to_string());
    }
    if let Some(dec) = entity.strip_prefix('#') {
        let cp = dec.parse::<u32>().ok()?;
        return char::from_u32(cp).map(|c| c.to_string());
    }

    let mapped = match entity {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "ndash" => "–",
        "mdash" => "—",
        "hellip" => "…",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "middot" => "·",
        "bull" => "•",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        _ => return None,
    };
    Some(mapped.to_string())
}

/// Compose NFD combining diacritics for Latin/Vietnamese vowels so stacked Vietnamese
/// accents render cleanly in single precomposed glyphs on macOS CoreText.
fn compose_latin_vietnamese_nfc(input: &str) -> String {
    let mut out: Vec<char> = Vec::with_capacity(input.len());
    for ch in input.chars() {
        if let Some(last) = out.last_mut() {
            if let Some(combined) = combine_pair(*last, ch) {
                *last = combined;
                continue;
            }
        }
        out.push(ch);
    }
    out.into_iter().collect()
}

fn combine_pair(base: char, mark: char) -> Option<char> {
    // Structural vowel modifiers first (circumflex, breve, horn) and tones (grave, acute, tilde, hook, dot below).
    let res = match (base, mark) {
        // Circumflex \u{0302}
        ('a', '\u{0302}') => 'â',
        ('A', '\u{0302}') => 'Â',
        ('e', '\u{0302}') => 'ê',
        ('E', '\u{0302}') => 'Ê',
        ('o', '\u{0302}') => 'ô',
        ('O', '\u{0302}') => 'Ô',
        // Breve \u{0306}
        ('a', '\u{0306}') => 'ă',
        ('A', '\u{0306}') => 'Ă',
        // Horn \u{031B}
        ('o', '\u{031B}') => 'ơ',
        ('O', '\u{031B}') => 'Ơ',
        ('u', '\u{031B}') => 'ư',
        ('U', '\u{031B}') => 'Ư',

        // Grave \u{0300}
        ('a', '\u{0300}') => 'à',
        ('A', '\u{0300}') => 'À',
        ('â', '\u{0300}') => 'ầ',
        ('Â', '\u{0300}') => 'Ầ',
        ('ă', '\u{0300}') => 'ằ',
        ('Ă', '\u{0300}') => 'Ằ',
        ('e', '\u{0300}') => 'è',
        ('E', '\u{0300}') => 'È',
        ('ê', '\u{0300}') => 'ề',
        ('Ê', '\u{0300}') => 'Ề',
        ('i', '\u{0300}') => 'ì',
        ('I', '\u{0300}') => 'Ì',
        ('o', '\u{0300}') => 'ò',
        ('O', '\u{0300}') => 'Ò',
        ('ô', '\u{0300}') => 'ồ',
        ('Ô', '\u{0300}') => 'Ồ',
        ('ơ', '\u{0300}') => 'ờ',
        ('Ơ', '\u{0300}') => 'Ờ',
        ('u', '\u{0300}') => 'ù',
        ('U', '\u{0300}') => 'Ù',
        ('ư', '\u{0300}') => 'ừ',
        ('Ư', '\u{0300}') => 'Ừ',
        ('y', '\u{0300}') => 'ỳ',
        ('Y', '\u{0300}') => 'Ỳ',

        // Acute \u{0301}
        ('a', '\u{0301}') => 'á',
        ('A', '\u{0301}') => 'Á',
        ('â', '\u{0301}') => 'ấ',
        ('Â', '\u{0301}') => 'Ấ',
        ('ă', '\u{0301}') => 'ắ',
        ('Ă', '\u{0301}') => 'Ắ',
        ('e', '\u{0301}') => 'é',
        ('E', '\u{0301}') => 'É',
        ('ê', '\u{0301}') => 'ế',
        ('Ê', '\u{0301}') => 'Ế',
        ('i', '\u{0301}') => 'í',
        ('I', '\u{0301}') => 'Í',
        ('o', '\u{0301}') => 'ó',
        ('O', '\u{0301}') => 'Ó',
        ('ô', '\u{0301}') => 'ố',
        ('Ô', '\u{0301}') => 'Ố',
        ('ơ', '\u{0301}') => 'ớ',
        ('Ơ', '\u{0301}') => 'Ớ',
        ('u', '\u{0301}') => 'ú',
        ('U', '\u{0301}') => 'Ú',
        ('ư', '\u{0301}') => 'ứ',
        ('Ư', '\u{0301}') => 'Ứ',
        ('y', '\u{0301}') => 'ý',
        ('Y', '\u{0301}') => 'Ý',

        // Tilde \u{0303}
        ('a', '\u{0303}') => 'ã',
        ('A', '\u{0303}') => 'Ã',
        ('â', '\u{0303}') => 'ẫ',
        ('Â', '\u{0303}') => 'Ẫ',
        ('ă', '\u{0303}') => 'ẵ',
        ('Ă', '\u{0303}') => 'Ẵ',
        ('e', '\u{0303}') => 'ẽ',
        ('E', '\u{0303}') => 'Ẽ',
        ('ê', '\u{0303}') => 'ễ',
        ('Ê', '\u{0303}') => 'Ễ',
        ('i', '\u{0303}') => 'ĩ',
        ('I', '\u{0303}') => 'Ĩ',
        ('o', '\u{0303}') => 'õ',
        ('O', '\u{0303}') => 'Õ',
        ('ô', '\u{0303}') => 'ỗ',
        ('Ô', '\u{0303}') => 'Ỗ',
        ('ơ', '\u{0303}') => 'ỡ',
        ('Ơ', '\u{0303}') => 'Ỡ',
        ('u', '\u{0303}') => 'ũ',
        ('U', '\u{0303}') => 'Ũ',
        ('ư', '\u{0303}') => 'ữ',
        ('Ư', '\u{0303}') => 'Ữ',
        ('y', '\u{0303}') => 'ỹ',
        ('Y', '\u{0303}') => 'Ỹ',

        // Hook above \u{0309}
        ('a', '\u{0309}') => 'ả',
        ('A', '\u{0309}') => 'Ả',
        ('â', '\u{0309}') => 'ẩ',
        ('Â', '\u{0309}') => 'Ẩ',
        ('ă', '\u{0309}') => 'ẳ',
        ('Ă', '\u{0309}') => 'Ẳ',
        ('e', '\u{0309}') => 'ẻ',
        ('E', '\u{0309}') => 'Ẻ',
        ('ê', '\u{0309}') => 'ể',
        ('Ê', '\u{0309}') => 'Ể',
        ('i', '\u{0309}') => 'ỉ',
        ('I', '\u{0309}') => 'Ỉ',
        ('o', '\u{0309}') => 'ỏ',
        ('O', '\u{0309}') => 'Ỏ',
        ('ô', '\u{0309}') => 'ổ',
        ('Ô', '\u{0309}') => 'Ổ',
        ('ơ', '\u{0309}') => 'ở',
        ('Ơ', '\u{0309}') => 'Ở',
        ('u', '\u{0309}') => 'ủ',
        ('U', '\u{0309}') => 'Ủ',
        ('ư', '\u{0309}') => 'ử',
        ('Ư', '\u{0309}') => 'Ử',
        ('y', '\u{0309}') => 'ỷ',
        ('Y', '\u{0309}') => 'Ỷ',

        // Dot below \u{0323}
        ('a', '\u{0323}') => 'ạ',
        ('A', '\u{0323}') => 'Ạ',
        ('â', '\u{0323}') => 'ậ',
        ('Â', '\u{0323}') => 'Ậ',
        ('ă', '\u{0323}') => 'ặ',
        ('Ă', '\u{0323}') => 'Ặ',
        ('e', '\u{0323}') => 'ẹ',
        ('E', '\u{0323}') => 'Ẹ',
        ('ê', '\u{0323}') => 'ệ',
        ('Ê', '\u{0323}') => 'Ệ',
        ('i', '\u{0323}') => 'ị',
        ('I', '\u{0323}') => 'Ị',
        ('o', '\u{0323}') => 'ọ',
        ('O', '\u{0323}') => 'Ọ',
        ('ô', '\u{0323}') => 'ộ',
        ('Ô', '\u{0323}') => 'Ộ',
        ('ơ', '\u{0323}') => 'ợ',
        ('Ơ', '\u{0323}') => 'Ợ',
        ('u', '\u{0323}') => 'ụ',
        ('U', '\u{0323}') => 'Ụ',
        ('ư', '\u{0323}') => 'ự',
        ('Ư', '\u{0323}') => 'Ự',
        ('y', '\u{0323}') => 'ỵ',
        ('Y', '\u{0323}') => 'Ỵ',

        // Common European diaeresis / stroke
        ('a', '\u{0308}') => 'ä',
        ('o', '\u{0308}') => 'ö',
        ('u', '\u{0308}') => 'ü',
        ('A', '\u{0308}') => 'Ä',
        ('O', '\u{0308}') => 'Ö',
        ('U', '\u{0308}') => 'Ü',
        ('n', '\u{0303}') => 'ñ',
        ('N', '\u{0303}') => 'Ñ',
        _ => return None,
    };
    Some(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_html_entities_and_double_encoding() {
        assert_eq!(
            sanitize_display_text("Rock &amp; Roll &#39;Live&#x27; &quot;4K&quot;"),
            "Rock & Roll 'Live' \"4K\""
        );
        assert_eq!(sanitize_display_text("A &amp;amp; B"), "A & B");
    }

    #[test]
    fn strips_invisible_control_pua_and_replacement_chars() {
        let dirty = "Tr\u{200B}ả\u{FEFF} Cho\u{FFFD} Anh\u{E001}\u{202E}  \t  Nhạc\x07";
        assert_eq!(sanitize_display_text(dirty), "Trả Cho Anh Nhạc");
    }

    #[test]
    fn normalizes_nfd_vietnamese_to_precomposed_nfc() {
        // NFD: "Cha\u{0302}\u{0301}p Nie\u{0302}\u{0323}m" -> NFC: "Chấp Niệm"
        let nfd = "Cha\u{0302}\u{0301}p Nie\u{0302}\u{0323}m";
        let clean = sanitize_display_text(nfd);
        assert_eq!(clean, "Chấp Niệm");
        assert_eq!(clean.chars().count(), 9);
    }

    #[test]
    fn multiline_sanitizer_preserves_newlines_and_cleans_entities() {
        let raw = "00:00 Intro &amp; Theme\r\n02:14 Cha\u{0302}\u{0301}p Nie\u{0302}\u{0323}m\u{200B}\n\nhttps://example.com";
        let clean = sanitize_multiline_text(raw);
        assert_eq!(
            clean,
            "00:00 Intro & Theme\n02:14 Chấp Niệm\n\nhttps://example.com"
        );
    }
}
