//! Full-bleed synced-lyrics scene: a wash of the artwork, the cover with its caption, and a karaoke
//! column whose lines fall out of focus with their distance from the voice.
//!
//! The scene stays dark with white text in every atmosphere. Everything is placed from one
//! [`Placement`] per frame and painted on canvases; `LyricsStageState` carries what must survive
//! between frames (shaped lines, the playback clock, springs, artwork cross-fades).

use crate::icons::{paint_icon, IconKind};
use crate::image_cache::ArtKind;
use crate::motion::{ease_out_cubic, SpringValue, SPRING_INERTIA, SPRING_LIQUID};
use crate::state::ZefluxAppShell;
use crate::text::sanitize_ui_text;
use gpui::{
    canvas, div, fill, hsla, linear_color_stop, linear_gradient, point, prelude::*, px, quad, rgb,
    rgba, size, transparent_black, BorderStyle, Bounds, BoxShadow, ContentMask, Context, Corners,
    CursorStyle, DispatchPhase, Div, Edges, Entity, Font, FontId, FontWeight, GlyphId, Hitbox,
    HitboxBehavior, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    RenderImage, ScrollWheelEvent, SharedString, Stateful, TextRun, Window,
};
use smallvec::SmallVec;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeflux_core::{LyricLine, MediaItem, SPRING_MORPH};
use zeflux_gpu::paint_shader_image;
use zeflux_media::PlaybackState;

// =============================================================================
// Voice: when a line is sung, derived from line start times alone
// =============================================================================

/// A row takes over this long before its first syllable, so the glide lands on the beat.
/// Same lead as `ZefluxAppShell::active_lyric_index`.
const LEAD_SEC: f64 = 0.12;
/// Seconds per weight unit (about one letter) of a typical, a very fast and a very slow delivery.
const TYPICAL_PACE: f64 = 0.095;
const PACE_LIMITS: (f64, f64) = (0.035, 0.19);
/// A line never stretches further than this over the song's own pace, however long the gap is.
const PACE_STRETCH: f64 = 1.25;
/// The singer breathes in before the next line.
const SUNG_SHARE_OF_GAP: f64 = 0.94;
/// Silence worth a pause row, before the first line and between two lines.
const INTRO_REST_SEC: f64 = 3.0;
const MIN_REST_SEC: f64 = 3.5;
/// A finished line stays lit this long before the pause row replaces it.
const REST_AFTER_SEC: f64 = 1.0;

/// Singing weight of a word (its letters plus the attack every word needs) and of the breath that
/// punctuation puts after it.
fn word_weight(word: &str) -> (f32, f32) {
    let letters: f32 = word
        .chars()
        .filter(|c| c.is_alphanumeric())
        // One CJK character or Hangul block is a whole syllable.
        .map(|c| if c >= '\u{2E80}' { 2.5 } else { 1.0 })
        .sum();
    if letters == 0.0 {
        return (0.0, 0.0);
    }
    let breath = word.ends_with([
        ',', '.', '!', '?', ';', ':', '…', '，', '。', '！', '？', '、',
    ]);
    (letters + 1.0, if breath { 2.0 } else { 0.0 })
}

fn line_weight(text: &str) -> f32 {
    text.split(' ')
        .map(word_weight)
        .map(|(voice, breath)| voice + breath)
        .sum()
}

/// Seconds the voice needs for a line of `weight`: the gap to the next line when it is sung at a
/// natural speed, less when a pause follows. `gap` is `None` on the last line.
fn sung_seconds(weight: f32, gap: Option<f64>, pace: f64) -> f64 {
    let natural = f64::from(weight.max(0.0)) * pace;
    match gap {
        Some(gap) => (natural * PACE_STRETCH).min(gap.max(0.0) * SUNG_SHARE_OF_GAP),
        None => natural,
    }
}

/// Byte offset the voice has reached in `text` at `progress` (`0.0..=1.0`) of the line.
/// Fractional inside a word; words take time by weight, so a short word does not race past.
fn voice_byte(text: &str, progress: f32) -> f32 {
    let total = line_weight(text);
    if !(progress > 0.0 && total > 0.0) {
        return 0.0;
    }
    let mut left = progress.min(1.0) * total;
    let mut start = 0;
    for word in text.split_inclusive(' ') {
        let (voice, breath) = word_weight(word.trim_end());
        if left < voice + breath {
            let share = (left / voice).min(1.0);
            return start as f32 + word.len() as f32 * share;
        }
        left -= voice + breath;
        start += word.len();
    }
    text.len() as f32
}

/// The song's own pace: the median over its lines, so slow ballads and rap both fill naturally.
fn song_pace(lines: &[LyricLine]) -> f64 {
    let mut paces: Vec<f64> = lines
        .windows(2)
        .filter_map(|pair| {
            let gap = pair[1].time_sec - pair[0].time_sec;
            let weight = f64::from(line_weight(&pair[0].text));
            (gap > 0.0 && weight > 0.0).then_some(gap / weight)
        })
        .collect();
    if paces.len() < 4 {
        return TYPICAL_PACE;
    }
    paces.sort_by(f64::total_cmp);
    paces[paces.len() / 2].clamp(PACE_LIMITS.0, PACE_LIMITS.1)
}

/// One entry of the column: a lyric line, or a pause in the singing when `text` is empty.
struct Row {
    start: f64,
    /// The voice, or the pause, is over.
    end: f64,
    text: SharedString,
    shape: Option<Shape>,
}

impl Row {
    fn new(start: f64, end: f64, text: SharedString) -> Self {
        Self {
            start,
            end,
            text,
            shape: None,
        }
    }

    fn is_rest(&self) -> bool {
        self.text.is_empty()
    }

    /// Share of the row's own time that has passed.
    fn progress(&self, now: f64) -> f32 {
        if now >= self.end {
            1.0
        } else if now > self.start {
            ((now - self.start) / (self.end - self.start)) as f32
        } else {
            0.0
        }
    }
}

fn build_rows(lines: &[LyricLine]) -> Vec<Row> {
    let pace = song_pace(lines);
    let mut rows = Vec::with_capacity(lines.len() + 4);
    if let Some(first) = lines.first().filter(|l| l.time_sec >= INTRO_REST_SEC) {
        rows.push(Row::new(0.0, first.time_sec, SharedString::default()));
    }
    for (i, line) in lines.iter().enumerate() {
        // Translated lyrics repeat a timestamp: such lines share the gap to the next distinct one.
        let next = lines[i + 1..]
            .iter()
            .map(|l| l.time_sec)
            .find(|t| *t > line.time_sec);
        let clean = sanitize_ui_text(&line.text);
        let weight = line_weight(&clean);
        if weight == 0.0 {
            let end = next.unwrap_or(line.time_sec);
            rows.push(Row::new(line.time_sec, end, SharedString::default()));
            continue;
        }
        let gap = next.map(|t| t - line.time_sec);
        let end = line.time_sec + sung_seconds(weight, gap, pace);
        rows.push(Row::new(line.time_sec, end, clean.into()));
        let last_of_group = lines.get(i + 1).is_some_and(|l| l.time_sec > line.time_sec);
        if let Some(next) = next.filter(|_| last_of_group) {
            let rest = end + REST_AFTER_SEC;
            if next - rest >= MIN_REST_SEC {
                rows.push(Row::new(rest, next, SharedString::default()));
            }
        }
    }
    rows
}

/// What the transport reports, with the user's sync offset applied.
#[derive(Clone, Copy)]
struct Transport {
    position_sec: f64,
    speed: f32,
    running: bool,
}

/// Playback time between transport reports. Reports advance in bursts of one audio buffer (and only
/// a few times a second in a background window), which would make the fill stutter.
#[derive(Default)]
struct SongClock {
    read_at: Option<Instant>,
    report: f64,
    now: f64,
}

impl SongClock {
    /// Largest lead over a report that stopped advancing (a stalled stream).
    const MAX_LEAD_SEC: f64 = 0.6;
    /// A larger disagreement is a seek, not jitter.
    const SEEK_SEC: f64 = 0.35;

    fn read(&mut self, at: Instant, transport: Transport) -> f64 {
        let report = transport.position_sec.max(0.0);
        let speed = f64::from(transport.speed);
        let dt = self
            .read_at
            .replace(at)
            .map_or(0.0, |last| at.saturating_duration_since(last).as_secs_f64());
        let fresh = report != self.report;
        self.report = report;
        let guess = self.now + dt * speed;
        self.now = if !transport.running || (fresh && (report - guess).abs() > Self::SEEK_SEC) {
            report
        } else if fresh {
            guess + (report - guess) * 0.2
        } else {
            guess.min(report + Self::MAX_LEAD_SEC * speed)
        };
        if !self.now.is_finite() {
            self.now = 0.0;
        }
        self.now
    }
}

// =============================================================================
// Type: shaping, line breaking and defocus
// =============================================================================

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn white(alpha: f32) -> Hsla {
    hsla(0.0, 0.0, 1.0, alpha)
}

/// Horizontal extent of one glyph in the unbroken line, with the character it prints.
#[derive(Clone, Copy, Debug)]
struct Cell {
    x0: f32,
    x1: f32,
    ch: char,
}

#[derive(Clone, Copy)]
struct Ink {
    font: FontId,
    id: GlyphId,
    is_emoji: bool,
    /// Bytes of the text this glyph prints.
    bytes: (f32, f32),
    /// Bytes of the whole word around it.
    word: (f32, f32),
}

/// One printed line of a wrapped row.
struct Span {
    cells: Range<usize>,
    x0: f32,
    width: f32,
    /// Summed width of the printed lines above it.
    lead: f32,
}

/// Text shaped once per font size and broken to one measure.
struct Shape {
    font_px: f32,
    wrap_px: f32,
    ascent: f32,
    descent: f32,
    cells: Vec<Cell>,
    ink: Vec<Ink>,
    spans: SmallVec<[Span; 2]>,
}

fn starts_line(prev: char, ch: char) -> bool {
    const NEVER_FIRST: &str = "，。！？、；：）」』】》…,.!?;:)";
    if ch == ' ' {
        return false;
    }
    prev == ' ' || ((ch >= '\u{2E80}' || prev >= '\u{2E80}') && !NEVER_FIRST.contains(ch))
}

/// Greedy line breaking over measured glyphs; a word wider than the measure breaks inside.
fn break_lines(cells: &[Cell], width: f32) -> SmallVec<[Range<usize>; 2]> {
    let mut lines = SmallVec::new();
    let mut first = 0;
    let mut candidate = 0;
    for i in 1..cells.len() {
        if starts_line(cells[i - 1].ch, cells[i].ch) {
            candidate = i;
        }
        if cells[i].ch != ' ' && cells[i].x1 - cells[first].x0 > width {
            let cut = if candidate > first { candidate } else { i };
            lines.push(first..cut);
            first = cut;
        }
    }
    if first < cells.len() {
        lines.push(first..cells.len());
    }
    lines
}

/// Break to `width`, then narrow the measure while the line count holds, so a wrapped lyric reads as
/// an even block instead of leaving one orphan word.
fn balance_lines(cells: &[Cell], width: f32) -> SmallVec<[Range<usize>; 2]> {
    let lines = break_lines(cells, width);
    if lines.len() < 2 {
        return lines;
    }
    let (mut low, mut high) = (width * 0.3, width);
    for _ in 0..7 {
        let measure = (low + high) * 0.5;
        if break_lines(cells, measure).len() > lines.len() {
            low = measure;
        } else {
            high = measure;
        }
    }
    break_lines(cells, high)
}

impl Shape {
    fn new(text: &str, font: &Font, font_px: f32, wrap_px: f32, window: &Window) -> Self {
        let run = TextRun {
            len: text.len(),
            font: font.clone(),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let layout = window
            .text_system()
            .layout_line(text, px(font_px), &[run], None);
        let count = layout.runs.iter().map(|run| run.glyphs.len()).sum();
        let mut cells: Vec<Cell> = Vec::with_capacity(count);
        let mut ink: Vec<Ink> = Vec::with_capacity(count);
        for run in &layout.runs {
            for glyph in &run.glyphs {
                let tail = text.get(glyph.index..).unwrap_or("");
                let ch = tail.chars().next().unwrap_or(' ');
                let word_end = glyph.index + tail.find(' ').unwrap_or(tail.len());
                let word_start = text
                    .get(..glyph.index)
                    .and_then(|head| head.rfind(' '))
                    .map_or(0, |space| space + 1);
                let x0 = f32::from(glyph.position.x);
                if let (Some(cell), Some(last)) = (cells.last_mut(), ink.last_mut()) {
                    cell.x1 = x0;
                    if glyph.index as f32 > last.bytes.0 {
                        last.bytes.1 = glyph.index as f32;
                    }
                }
                cells.push(Cell {
                    x0,
                    x1: f32::from(layout.width),
                    ch,
                });
                ink.push(Ink {
                    font: run.font_id,
                    id: glyph.id,
                    is_emoji: glyph.is_emoji,
                    bytes: (glyph.index as f32, (glyph.index + ch.len_utf8()) as f32),
                    word: (word_start as f32, word_end as f32),
                });
            }
        }
        let mut shape = Self {
            font_px,
            wrap_px: 0.0,
            ascent: f32::from(layout.ascent),
            descent: f32::from(layout.descent),
            cells,
            ink,
            spans: SmallVec::new(),
        };
        shape.wrap(wrap_px);
        shape
    }

    fn wrap(&mut self, wrap_px: f32) {
        self.wrap_px = wrap_px;
        self.spans.clear();
        let mut lead = 0.0;
        for line in balance_lines(&self.cells, wrap_px) {
            let x0 = self.cells[line.start].x0;
            let printed = self.cells[line.clone()].iter().rfind(|c| c.ch != ' ');
            let width = printed.map_or(0.0, |c| (c.x1 - x0).max(0.0));
            self.spans.push(Span {
                cells: line,
                x0,
                width,
                lead,
            });
            lead += width;
        }
    }

    /// Shape one line that ends in an ellipsis when it is wider than `max_w`.
    fn clipped(text: &str, font: &Font, font_px: f32, max_w: f32, window: &Window) -> Self {
        let full = Self::new(text, font, font_px, f32::MAX, window);
        if full.width() <= max_w {
            return full;
        }
        let room = max_w - font_px;
        let kept = full.cells.iter().take_while(|c| c.x1 <= room).count();
        let cut = full.ink.get(kept).map_or(0, |glyph| glyph.bytes.0 as usize);
        let head = text.get(..cut).unwrap_or("");
        // Prefer a word boundary unless it would throw most of the line away.
        let head = head
            .rfind(' ')
            .filter(|space| space * 3 > cut * 2)
            .map_or(head, |i| &head[..i]);
        let head = head.trim_end_matches(|c: char| c.is_whitespace() || ",.-–|·:/(".contains(c));
        Self::new(&format!("{head}…"), font, font_px, f32::MAX, window)
    }

    fn width(&self) -> f32 {
        self.spans.last().map_or(0.0, |span| span.lead + span.width)
    }

    /// Length of printed line covered once the voice has reached `byte`.
    fn reach(&self, byte: f32) -> f32 {
        for span in self.spans.iter().rev() {
            for i in span.cells.clone().rev() {
                let (from, to) = self.ink[i].bytes;
                if byte >= from {
                    let share = ((byte - from) / (to - from).max(1.0)).min(1.0);
                    let x = mix(self.cells[i].x0, self.cells[i].x1, share) - span.x0;
                    return span.lead + x.clamp(0.0, span.width);
                }
            }
        }
        0.0
    }
}

/// Soft front of the sung part, along [`Shape::reach`].
struct Front {
    sung: f32,
    untouched: f32,
}

impl Front {
    fn new(reach: f32, total: f32, feather: f32) -> Self {
        // The front starts fully outside the first letter and ends fully outside the last one.
        let share = if total > 0.0 { reach / total } else { 0.0 };
        let sung = share * (total + feather) - feather;
        Self {
            sung,
            untouched: sung + feather,
        }
    }

    fn coverage(&self, x: f32) -> f32 {
        smooth((self.untouched - x) / (self.untouched - self.sung))
    }
}

/// Concentric rings of taps `(count, radius, weight, phase)` at unit sigma, fitted to a Gaussian
/// over the spectrum of bold text. GPUI cannot blur, so a defocused glyph is the sum of faint copies
/// spaced closer than its own stroke; wider blurs need more copies to stay free of ghosts.
type Rings = &'static [(u8, f32, f32, f32)];
const DEFOCUS: [(f32, Rings); 4] = [
    (3.3, &[(1, 0.0, 0.245, 0.0), (7, 1.512, 0.755, 6.06)]),
    (
        5.3,
        &[
            (1, 0.0, 0.110, 0.0),
            (6, 0.930, 0.514, 0.84),
            (9, 1.914, 0.376, 0.88),
        ],
    ),
    (
        7.2,
        &[
            (1, 0.0, 0.110, 0.0),
            (7, 0.917, 0.498, 1.12),
            (12, 1.858, 0.392, 1.30),
        ],
    ),
    (
        f32::MAX,
        &[
            (1, 0.0, 0.029, 0.0),
            (6, 0.577, 0.290, 1.26),
            (11, 1.215, 0.420, 1.54),
            (14, 2.051, 0.262, 0.72),
        ],
    ),
];
/// Below this many device pixels a glyph is painted once, sharp.
const SHARP_SIGMA: f32 = 0.45;

/// Faint copies `(dx, dy, alpha)` of a glyph that add up to its defocused image. Offsets are whole
/// device pixels, so every copy reuses the same rasterised glyph.
type Copies = SmallVec<[(f32, f32, f32); 32]>;

/// Spread white of `alpha` over a Gaussian of `sigma` device pixels, above a backdrop of mean luma
/// `backdrop`.
///
/// The frame buffer rounds every blend to 8 bits. Dozens of copies near one level would all round
/// the same way and visibly shift the brightness of whole lines, so light is handed out in whole
/// levels and the remainder carries over to the next copy.
fn defocus(sigma: f32, alpha: f32, backdrop: f32, copies: &mut Copies) {
    copies.clear();
    let headroom = 255.0 * (1.0 - backdrop);
    let (mut reached, mut given) = (0.0_f32, 0.0_f32);
    let rings = DEFOCUS
        .iter()
        .find(|(limit, _)| sigma <= *limit)
        .map_or(DEFOCUS[3].1, |k| k.1);
    for &(count, radius, weight, phase) in rings {
        for i in 0..count {
            // Stacked copies multiply their transparency.
            reached += weight / f32::from(count);
            let levels = (headroom * (1.0 - (1.0 - alpha).powf(reached)) - given).round();
            if levels < 1.0 {
                continue;
            }
            let angle = phase + std::f32::consts::TAU * f32::from(i) / f32::from(count);
            copies.push((
                (radius * sigma * angle.cos()).round(),
                (radius * sigma * angle.sin()).round(),
                levels / (headroom - given),
            ));
            given += levels;
        }
    }
}

// =============================================================================
// Composition
// =============================================================================

/// Height kept free for the floating playback capsule.
const CAPSULE_CLEARANCE: f32 = 108.0;
/// Narrower stages stack a compact header over the lyrics.
const TWO_COLUMN_MIN_W: f32 = 720.0;

/// Where everything sits in one frame, in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    cover: Bounds<Pixels>,
    cover_radius: f32,
    caption_x: f32,
    caption_w: f32,
    title_px: f32,
    title_baseline: f32,
    artist_baseline: f32,
    column: Bounds<Pixels>,
    /// Centre of the line being sung.
    anchor_y: f32,
    font_px: f32,
}

impl Placement {
    /// Proportions of the reference: a `1099×571` area above the playback bar holds a `364` px
    /// cover at `62` px from the left and `31` px lyrics from `45%` of the width.
    fn new(stage: Bounds<Pixels>, controls_bottom: f32) -> Option<Self> {
        let left = f32::from(stage.origin.x);
        let top = f32::from(stage.origin.y);
        let w = f32::from(stage.size.width);
        let h = f32::from(stage.size.height) - CAPSULE_CLEARANCE;
        let floor = top + h;
        let ceiling = controls_bottom.max(top);
        if !(w >= 160.0 && floor - ceiling >= 140.0) {
            return None;
        }
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            Bounds::new(point(px(x), px(y)), size(px(w.max(0.0)), px(h.max(0.0))))
        };
        if w >= TWO_COLUMN_MIN_W {
            let font_px = (w * 0.0282).min(h * 0.0543).round().clamp(22.0, 44.0);
            let title_px = (font_px * 0.9).round().clamp(26.0, 36.0) * 0.5;
            let caption_h = title_px * 3.65;
            let side = (w * 0.3312)
                .min(h * 0.6375)
                .min(floor - ceiling - 20.0 - caption_h)
                .clamp(64.0, 520.0)
                .round();
            let cover_y = (top + (h - side - caption_h) * 0.5 - h * 0.022)
                .max(ceiling + 12.0)
                .round();
            let cover_x = (left + w * 0.0566).round();
            let column_x = (left + w * 0.448).round();
            Some(Self {
                cover: rect(cover_x, cover_y, side, side),
                cover_radius: 8.0,
                caption_x: cover_x,
                caption_w: side,
                title_px,
                title_baseline: cover_y + side + title_px * 2.04,
                artist_baseline: cover_y + side + title_px * 3.4,
                column: rect(
                    column_x,
                    ceiling + 6.0,
                    left + w * 0.966 - column_x,
                    floor - ceiling - 6.0,
                ),
                anchor_y: top + h * 0.472,
                font_px,
            })
        } else {
            let margin = 28.0_f32.min(w * 0.08);
            let title_px = 15.0;
            let side = 60.0;
            let cover_y = ceiling + 16.0;
            let text_x = left + margin + side + 14.0;
            let column_y = cover_y + side + 12.0;
            Some(Self {
                cover: rect(left + margin, cover_y, side, side),
                cover_radius: 6.0,
                caption_x: text_x,
                caption_w: (left + w - margin - text_x).max(0.0),
                title_px,
                title_baseline: cover_y + side * 0.5 - 4.0,
                artist_baseline: cover_y + side * 0.5 + 15.5,
                column: rect(left + margin, column_y, w - margin * 2.0, floor - column_y),
                anchor_y: column_y + (floor - column_y) * 0.3,
                font_px: (w * 0.052).round().clamp(20.0, 26.0),
            })
        }
    }

    fn line_h(&self) -> f32 {
        (self.font_px * 1.24).round()
    }

    /// Distance between the centres of two one-line rows.
    fn pitch(&self) -> f32 {
        (self.font_px * 1.968).round()
    }

    /// Light left for a printed line centred at `y`: lines dissolve before they touch the header
    /// above the column or the capsule below it.
    fn edge_light(&self, y: f32) -> f32 {
        let (fade, half) = (self.pitch(), self.line_h() * 0.4);
        smooth((self.column_bottom() - y - half) / fade)
            * smooth((y - self.column_top() - half) / (fade * 0.7))
    }

    fn column_top(&self) -> f32 {
        f32::from(self.column.origin.y)
    }

    fn column_bottom(&self) -> f32 {
        f32::from(self.column.origin.y + self.column.size.height)
    }
}

/// White of the unsung words of the active line, and of the lines waiting below it.
const UNSUNG: f32 = 0.20;
const WAITING: f32 = 0.18;
/// White of every other line while the pointer explores the column.
const EXPLORED: f32 = 0.44;
const POINTED: f32 = 0.94;
/// White that cannot be seen and is not painted.
const FAINTEST: f32 = 0.004;
/// Type size the blur of [`Slot::look`] is given for.
const REFERENCE_FONT_PX: f32 = 31.0;

/// A row laid out for the current frame.
#[derive(Clone, Copy, Debug)]
struct Slot {
    row: usize,
    top: f32,
    height: f32,
    /// White of the sung and of the unsung part.
    lit: f32,
    dim: f32,
    blur_px: f32,
    /// `1.0` for the row being sung, `0.0` one row away from it.
    focus: f32,
}

impl Slot {
    /// Optics of a row `d` rows below the voice (`d < 0`: already sung). `reveal` lifts the
    /// defocus while the pointer explores the column.
    fn look(row: usize, d: f32, reveal: f32) -> Self {
        let gone = (-d).clamp(0.0, 1.0);
        let ahead = d.max(0.0);
        let lit = mix(EXPLORED * reveal, 1.0, (1.0 - gone) * (1.0 - gone));
        let away = smooth(ahead.max(gone));
        let dim = mix(mix(UNSUNG, WAITING, away), EXPLORED, reveal * away.max(0.4));
        // A sung line dims before it blurs: stacked copies of bright text would look bolder.
        let blur = 4.0 * gone * gone + 1.35 * ahead.min(1.0) + 0.9 * (ahead - 1.0).clamp(0.0, 4.0);
        Self {
            row,
            top: 0.0,
            height: 0.0,
            lit,
            dim: dim * (1.0 - gone),
            blur_px: blur * (1.0 - reveal),
            focus: 1.0 - d.abs().min(1.0),
        }
    }
}

// =============================================================================
// Scene memory
// =============================================================================

/// Cross-fade between the artwork of two tracks. Holds URLs, never images: the thumbnail cache owns
/// the textures and keeps every image that is still looked up each frame.
#[derive(Default)]
struct ArtFade {
    shown: Option<String>,
    incoming: Option<(Option<String>, Instant)>,
    missing_since: Option<Instant>,
}

impl ArtFade {
    /// Old artwork stays this long under a track whose own artwork does not load.
    const PATIENCE: Duration = Duration::from_secs(3);

    /// Cross-fade to `want` as soon as its image is `ready`.
    fn follow(
        &mut self,
        want: Option<&str>,
        ready: impl FnOnce() -> bool,
        now: Instant,
        fade: Duration,
    ) {
        if self
            .incoming
            .as_ref()
            .is_some_and(|(_, at)| now.saturating_duration_since(*at) >= fade)
        {
            self.shown = self.incoming.take().and_then(|(url, _)| url);
        }
        let latest = self
            .incoming
            .as_ref()
            .map_or(self.shown.as_deref(), |(url, _)| url.as_deref());
        if latest == want {
            self.missing_since = None;
            return;
        }
        let next = if want.is_none() || ready() {
            want
        } else {
            let since = *self.missing_since.get_or_insert(now);
            if latest.is_none() || now.saturating_duration_since(since) < Self::PATIENCE {
                return;
            }
            None
        };
        if let Some((url, _)) = self.incoming.take() {
            self.shown = url;
        }
        self.incoming = Some((next.map(Into::into), now));
    }

    /// Artwork fading in, with its opacity.
    fn incoming(&self, now: Instant, fade: Duration) -> Option<(Option<&str>, f32)> {
        self.incoming.as_ref().map(|(url, at)| {
            let t = now.saturating_duration_since(*at).as_secs_f32() / fade.as_secs_f32();
            (url.as_deref(), smooth(t))
        })
    }

    fn is_busy(&self) -> bool {
        self.incoming.is_some()
    }
}

/// Mean luma of the stage without artwork.
const BARE_LUMA: f32 = 0.09;
const WASH_FADE: Duration = Duration::from_millis(900);
const COVER_FADE: Duration = Duration::from_millis(360);
/// Lyrics that arrive after the scene opened fade in.
const ARRIVAL: Duration = Duration::from_millis(420);
/// A pointer left resting on the column stops exploring, so the scene can settle again.
const POINTER_REST: Duration = Duration::from_secs(4);
/// Seeks further than this many rows cut close to the target and glide only the last ones.
const LONG_GLIDE_ROWS: f32 = 8.0;
const LANDING_ROWS: f32 = 2.5;

/// Title and artist shaped for one width.
struct Caption {
    width: f32,
    title: Shape,
    artist: Shape,
}

/// Memory of the Lyrics scene between frames.
pub struct LyricsStageState {
    /// Track generation of the running lyric lookups, and their number.
    lookups: (u64, u32),
    /// Lyrics may still arrive: the column waits instead of saying there are none.
    searching_since: Option<Instant>,
    lyrics: Vec<LyricLine>,
    rows: Vec<Row>,
    slots: Vec<Slot>,
    arrived_at: Option<Instant>,
    advanced_at: Option<Instant>,
    clock: SongClock,
    now: f64,
    /// Row at the voice; fractional while the column glides.
    position: SpringValue,
    /// Half the number of extra rows sung at once (translated lyrics share a timestamp).
    unison: f32,
    /// `1.0` while the pointer explores the column.
    reveal: SpringValue,
    /// `1.0` while the wheel, not the voice, places the column at `browse_row`.
    browse: SpringValue,
    browse_row: f32,
    pointer_y: Option<f32>,
    pointer_at: Option<Instant>,
    over_controls: bool,
    pressed_row: Option<usize>,
    wash: ArtFade,
    cover: ArtFade,
    drift_sec: f32,
    /// Mean luma behind the text.
    backdrop: f32,
    stage: Bounds<Pixels>,
    placement: Option<Placement>,
    title: String,
    artist: String,
    caption: Option<Caption>,
    /// Text shown instead of lyrics.
    message: Option<&'static str>,
    message_shape: Option<(&'static str, Shape)>,
    opacity: f32,
}

impl Default for LyricsStageState {
    fn default() -> Self {
        Self {
            lookups: (0, 0),
            searching_since: None,
            lyrics: Vec::new(),
            rows: Vec::new(),
            slots: Vec::new(),
            arrived_at: None,
            advanced_at: None,
            clock: SongClock::default(),
            now: 0.0,
            position: SpringValue::new(0.0, SPRING_MORPH),
            unison: 0.0,
            reveal: SpringValue::new(0.0, SPRING_LIQUID),
            browse: SpringValue::new(0.0, SPRING_INERTIA),
            browse_row: 0.0,
            pointer_y: None,
            pointer_at: None,
            over_controls: false,
            pressed_row: None,
            wash: ArtFade::default(),
            cover: ArtFade::default(),
            drift_sec: 0.0,
            backdrop: BARE_LUMA,
            stage: Bounds::default(),
            placement: None,
            title: String::new(),
            artist: String::new(),
            caption: None,
            message: None,
            message_shape: None,
            opacity: 1.0,
        }
    }
}

impl LyricsStageState {
    pub fn lookup_started(&mut self, generation: u64) {
        if self.lookups.0 != generation {
            self.lookups = (generation, 0);
        }
        self.lookups.1 += 1;
    }

    pub fn lookup_finished(&mut self, generation: u64) {
        if self.lookups.0 == generation {
            self.lookups.1 = self.lookups.1.saturating_sub(1);
        }
    }

    /// The scene was drawn within the last second. Once it leaves the screen nothing advances it,
    /// so it must not keep the shell's tick loop running.
    pub fn is_on_screen(&self) -> bool {
        self.advanced_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
    }

    /// The picture still changes on its own, with or without playback.
    pub fn is_animating(&self) -> bool {
        self.is_on_screen()
            && (self.position.is_animating()
                || self.reveal.is_animating()
                || self.browse.is_animating()
                || self.wash.is_busy()
                || self.cover.is_busy()
                || self.arrived_at.is_some())
    }

    /// The waiting dots are on screen.
    pub fn is_searching(&self) -> bool {
        self.is_on_screen() && self.searching_since.is_some()
    }

    /// Bring the scene to `at`. With `reduced_motion` the column cuts instead of gliding.
    fn advance(
        &mut self,
        lyrics: &[LyricLine],
        at: Instant,
        transport: Transport,
        reduced_motion: bool,
    ) {
        let dt = self.advanced_at.replace(at).map_or(0.0, |last| {
            at.saturating_duration_since(last).as_secs_f32().min(0.05)
        });
        self.now = self.clock.read(at, transport);

        let reloaded = self.lyrics != lyrics;
        if reloaded {
            self.lyrics.clear();
            self.lyrics.extend_from_slice(lyrics);
            self.rows = build_rows(lyrics);
            self.slots.clear();
            self.pressed_row = None;
            self.over_controls = false;
            self.browse.snap(0.0);
            self.arrived_at = (!lyrics.is_empty()).then_some(at);
        }
        if self
            .arrived_at
            .is_some_and(|t| at.saturating_duration_since(t) >= ARRIVAL)
        {
            self.arrived_at = None;
        }

        let voice = self.voice_row();
        if reloaded {
            self.position.snap(voice);
        } else if voice != self.position.target {
            let glide = voice - self.position.value;
            if glide.abs() > LONG_GLIDE_ROWS {
                self.position.snap(voice - LANDING_ROWS * glide.signum());
            }
            self.position.set_target(voice);
        }

        let exploring = self.over_controls
            || (self.pointer_y.is_some()
                && self
                    .pointer_at
                    .is_some_and(|t| at.saturating_duration_since(t) < POINTER_REST));
        self.reveal.set_target(if exploring { 1.0 } else { 0.0 });
        if !exploring {
            self.browse.set_target(0.0);
        }
        for spring in [&mut self.position, &mut self.reveal, &mut self.browse] {
            if reduced_motion {
                spring.snap(spring.target);
            } else if dt > 0.0 {
                spring.step(dt);
            }
        }
        if transport.running && !reduced_motion {
            self.drift_sec += dt;
        }
    }

    /// Row at the voice now; between two rows when several share one timestamp.
    fn voice_row(&mut self) -> f32 {
        let started = self
            .rows
            .partition_point(|row| row.start <= self.now + LEAD_SEC);
        let Some(last) = started.checked_sub(1) else {
            self.unison = 0.0;
            return 0.0;
        };
        let start = self.rows[last].start;
        let first = self.rows[..last].partition_point(|row| row.start < start);
        self.unison = (last - first) as f32 * 0.5;
        (first + last) as f32 * 0.5
    }

    /// Row at the anchor of the column, wherever it comes from.
    fn view_row(&self) -> f32 {
        let last = self.rows.len().saturating_sub(1) as f32;
        mix(self.position.value, self.browse_row, self.browse.value).clamp(-0.4, last + 0.4)
    }

    fn scroll_rows(&mut self, rows: f32) {
        if self.rows.is_empty() || !rows.is_finite() {
            return;
        }
        let last = (self.rows.len() - 1) as f32;
        self.browse_row = (self.view_row() + rows).clamp(0.0, last);
        self.browse.snap(1.0);
    }

    fn row_under_pointer(&self) -> Option<usize> {
        let y = self.pointer_y?;
        self.slots
            .iter()
            .find(|slot| y >= slot.top && y < slot.top + slot.height)
            .map(|slot| slot.row)
    }

    /// Shape row `i` for the current column if needed and return its printed height.
    fn row_height(&mut self, i: usize, place: &Placement, font: &Font, window: &Window) -> f32 {
        let row = &mut self.rows[i];
        if row.is_rest() {
            return place.line_h();
        }
        let wrap_px = f32::from(place.column.size.width);
        match &mut row.shape {
            Some(shape) if shape.font_px == place.font_px => {
                if shape.wrap_px != wrap_px {
                    shape.wrap(wrap_px);
                }
            }
            stale => *stale = Some(Shape::new(&row.text, font, place.font_px, wrap_px, window)),
        }
        let lines = row
            .shape
            .as_ref()
            .map_or(1, |shape| shape.spans.len().max(1));
        place.line_h() * lines as f32
    }

    /// Lay out the rows that can be seen, outward from the anchor. Only these are ever shaped, so a
    /// long song costs no more than a short one.
    fn lay_rows(&mut self, place: &Placement, font: &Font, window: &Window) {
        self.slots.clear();
        if self.rows.is_empty() {
            return;
        }
        let reveal = self.reveal.value.clamp(0.0, 1.0);
        let gap = place.pitch() - place.line_h();
        let last = self.rows.len() - 1;
        let view = self.view_row();
        let base = (view.max(0.0) as usize).min(last);
        let base_h = self.row_height(base, place, font, window);
        let next_h = if base < last {
            self.row_height(base + 1, place, font, window)
        } else {
            place.line_h()
        };
        let origin = place.anchor_y - (view - base as f32) * ((base_h + next_h) * 0.5 + gap);

        let (mut y, mut h) = (origin, base_h);
        for i in base..=last {
            if i > base {
                let row_h = self.row_height(i, place, font, window);
                y += (h + row_h) * 0.5 + gap;
                h = row_h;
            }
            if y - h * 0.5 > place.column_bottom() {
                break;
            }
            self.push_slot(i, y, h, gap, reveal, place);
        }
        (y, h) = (origin, base_h);
        for i in (0..base).rev() {
            let row_h = self.row_height(i, place, font, window);
            y -= (h + row_h) * 0.5 + gap;
            h = row_h;
            let sung_away = self.position.value - self.unison - i as f32 >= 1.0;
            if y + h * 0.5 < place.column_top() || (sung_away && reveal < 0.004) {
                break;
            }
            self.push_slot(i, y, h, gap, reveal, place);
        }
    }

    fn push_slot(&mut self, i: usize, y: f32, h: f32, gap: f32, reveal: f32, place: &Placement) {
        let offset = i as f32 - self.position.value;
        let d = offset - offset.clamp(-self.unison, self.unison);
        let mut slot = Slot::look(i, d, reveal);
        // Rows below trail the glide a little, so the column stretches and settles like a chain.
        // The bound keeps rows apart when a long glide runs backwards.
        let stretch = (self.position.velocity * 0.018).clamp(-0.12, 0.25);
        let trail = stretch * (1.0 - self.browse.value) * d.clamp(0.0, 5.0);
        let y = y + trail * place.pitch();
        slot.top = y - (h + gap) * 0.5;
        slot.height = h + gap;
        slot.blur_px *= place.font_px / REFERENCE_FONT_PX;
        let outer_line = (h - place.line_h()) * 0.5;
        let light = [y - outer_line, y, y + outer_line]
            .map(|line_y| place.edge_light(line_y))
            .into_iter()
            .fold(0.0, f32::max);
        if slot.lit.max(slot.dim) * light > FAINTEST {
            self.slots.push(slot);
        }
    }

    /// Prepaint: place the frame and shape whatever became visible.
    fn prepare(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> Option<Placement> {
        self.placement = Placement::new(self.stage, f32::from(bounds.origin.y));
        let place = self.placement?;
        let mut font = window.text_style().font();
        font.weight = FontWeight::BOLD;

        let (width, title_px) = (place.caption_w, place.title_px);
        let fits = |c: &Caption| c.width == width && c.title.font_px == title_px;
        if !self.caption.as_ref().is_some_and(fits) {
            let shape =
                |raw: &str| Shape::clipped(&sanitize_ui_text(raw), &font, title_px, width, window);
            self.caption = Some(Caption {
                width,
                title: shape(&self.title),
                artist: shape(&self.artist),
            });
        }

        if let Some(text) = self.message {
            let text_px = (place.font_px * 0.62).round();
            let wrap_px = f32::from(place.column.size.width);
            let fits = |(shown, shape): &(&str, Shape)| {
                *shown == text && shape.font_px == text_px && shape.wrap_px == wrap_px
            };
            if !self.message_shape.as_ref().is_some_and(fits) {
                self.message_shape =
                    Some((text, Shape::new(text, &font, text_px, wrap_px, window)));
            }
        }
        self.lay_rows(&place, &font, window);
        Some(place)
    }

    fn paint(&self, place: &Placement, window: &mut Window) {
        let arrival = self
            .arrived_at
            .zip(self.advanced_at)
            .map_or(1.0, |(from, now)| {
                smooth(now.saturating_duration_since(from).as_secs_f32() / ARRIVAL.as_secs_f32())
            });
        let opacity = self.opacity * arrival;
        window.paint_layer(self.stage, |window| {
            if let Some(caption) = &self.caption {
                let title = point(place.caption_x, place.title_baseline);
                let artist = point(place.caption_x, place.artist_baseline);
                paint_line(&caption.title, title, self.opacity, window);
                paint_line(&caption.artist, artist, self.opacity * 0.52, window);
            }
            if let Some((_, shape)) = self
                .message_shape
                .as_ref()
                .filter(|_| self.message.is_some())
            {
                let lines = shape.spans.len() as f32;
                let line_h = shape.font_px * 1.36;
                let first = place.anchor_y - line_h * lines * 0.5
                    + (line_h + shape.ascent - shape.descent) * 0.5;
                let origin = point(f32::from(place.column.origin.x), first);
                paint_block(shape, origin, line_h, self.opacity * 0.55, window);
            }
            if let Some((since, now)) = self.searching_since.zip(self.advanced_at) {
                let t = now.saturating_duration_since(since).as_secs_f32();
                let dots = [0.0, 1.0, 2.0].map(|i| {
                    let wave = mix(0.42, 0.16, 0.5 + 0.5 * (t * 3.6 - i * 0.9).cos());
                    (wave * self.opacity * smooth(t * 2.5), 1.0)
                });
                paint_dots(place, place.anchor_y, dots, 0.0, window);
            }
            let pointed = self
                .row_under_pointer()
                .filter(|_| self.reveal.value > 0.01);
            for slot in &self.slots {
                let mut slot = *slot;
                if pointed == Some(slot.row) {
                    let glow = self.reveal.value.clamp(0.0, 1.0);
                    slot.lit = slot.lit.max(POINTED * glow);
                    // The line being sung still has to show how far the voice is.
                    slot.dim = mix(slot.dim, mix(POINTED, EXPLORED, slot.focus), glow);
                }
                slot.lit *= opacity;
                slot.dim *= opacity;
                let row = &self.rows[slot.row];
                match &row.shape {
                    Some(shape) if !row.is_rest() => {
                        paint_lyric(row, shape, &slot, place, self.now, self.backdrop, window);
                    }
                    _ => paint_rest(row, &slot, place, self.now, window),
                }
            }
        });
    }
}

// =============================================================================
// Paint
// =============================================================================

fn snap(v: f32, scale: f32) -> f32 {
    (v * scale).round() / scale
}

/// One plain line at a baseline.
fn paint_line(shape: &Shape, at: gpui::Point<f32>, alpha: f32, window: &mut Window) {
    paint_block(shape, at, 0.0, alpha, window);
}

/// Plain sharp text, one printed line every `line_h`, from the first baseline.
fn paint_block(shape: &Shape, at: gpui::Point<f32>, line_h: f32, alpha: f32, window: &mut Window) {
    let scale = window.scale_factor();
    for (line, span) in shape.spans.iter().enumerate() {
        let y = snap(at.y + line_h * line as f32, scale);
        for i in span.cells.clone() {
            let origin = point(px(at.x + shape.cells[i].x0 - span.x0), px(y));
            paint_ink(&shape.ink[i], origin, shape.font_px, alpha, window);
        }
    }
}

fn paint_ink(ink: &Ink, at: gpui::Point<Pixels>, font_px: f32, alpha: f32, window: &mut Window) {
    // A glyph that cannot be rasterised is skipped; the rest of the line still reads.
    let _ = if !ink.is_emoji {
        window.paint_glyph(at, ink.font, ink.id, px(font_px), white(alpha))
    } else if alpha > 0.4 {
        window.paint_emoji(at, ink.font, ink.id, px(font_px))
    } else {
        Ok(())
    };
}

fn paint_lyric(
    row: &Row,
    shape: &Shape,
    slot: &Slot,
    place: &Placement,
    now: f64,
    backdrop: f32,
    window: &mut Window,
) {
    let scale = window.scale_factor();
    let font_px = shape.font_px;
    let line_h = place.line_h();
    let sigma = slot.blur_px * scale;
    let sharp = sigma <= SHARP_SIGMA;
    let voice = voice_byte(&row.text, row.progress(now));
    let front = Front::new(shape.reach(voice), shape.width(), font_px * 0.40);
    // Words of the active line wait slightly low and rise to the baseline as they are sung.
    let sink = font_px * 0.08 * slot.focus;
    let printed_h = line_h * shape.spans.len() as f32;
    let first =
        slot.top + (slot.height - printed_h) * 0.5 + (line_h + shape.ascent - shape.descent) * 0.5;

    let mut copies = Copies::new();
    let mut copies_for = f32::NAN;
    for (line, span) in shape.spans.iter().enumerate() {
        let baseline = first + line_h * line as f32;
        let light = place.edge_light(baseline - (shape.ascent - shape.descent) * 0.5);
        let (dim, lit) = (slot.dim * light, slot.lit * light);
        if lit.max(dim) < FAINTEST {
            continue;
        }
        for i in span.cells.clone() {
            let (cell, ink) = (&shape.cells[i], &shape.ink[i]);
            if cell.ch == ' ' {
                continue;
            }
            let risen = (voice - ink.word.0) / (ink.word.1 - ink.word.0).max(1.0);
            let y = baseline + sink * (1.0 - smooth(risen));
            // Sub-pixel heights only while a word rises; elsewhere glyphs share one raster.
            let rising = risen > 0.0 && risen < 1.0 && sharp;
            let y = if rising { y } else { snap(y, scale) };
            let x = f32::from(place.column.origin.x) + cell.x0 - span.x0;
            let at = span.lead + cell.x0 - span.x0;
            let until = at + cell.x1 - cell.x0;
            let crossed = front.sung < until && front.untouched > at;
            if crossed && sharp {
                paint_crossed(
                    ink,
                    point(x, y),
                    at..until,
                    &front,
                    (dim, lit),
                    font_px,
                    window,
                );
                continue;
            }
            let alpha = mix(dim, lit, front.coverage((at + until) * 0.5));
            if alpha < FAINTEST {
                continue;
            }
            if sharp {
                paint_ink(ink, point(px(x), px(y)), font_px, alpha, window);
                continue;
            }
            if alpha != copies_for {
                copies_for = alpha;
                defocus(sigma, alpha, backdrop, &mut copies);
            }
            for &(dx, dy, copy_alpha) in &copies {
                let origin = point(px(x + dx / scale), px(y + dy / scale));
                paint_ink(ink, origin, font_px, copy_alpha, window);
            }
        }
    }
}

/// A glyph under the moving front, cut into strips of one device pixel so the light crosses it softly.
fn paint_crossed(
    ink: &Ink,
    at: gpui::Point<f32>,
    extent: Range<f32>,
    front: &Front,
    (dim, lit): (f32, f32),
    font_px: f32,
    window: &mut Window,
) {
    let scale = window.scale_factor();
    let to_x = at.x - extent.start;
    let first = ((front.sung.max(extent.start) + to_x) * scale).floor();
    let last = ((front.untouched.min(extent.end) + to_x) * scale)
        .ceil()
        .max(first + 1.0);
    let strips = (last - first) as usize;
    // Ink may overhang its advance on both sides.
    let (left, right) = (at.x - font_px, extent.end + to_x + font_px);
    for strip in 0..strips {
        let x0 = if strip == 0 {
            left
        } else {
            (first + strip as f32) / scale
        };
        let x1 = if strip + 1 == strips {
            right
        } else {
            (first + strip as f32 + 1.0) / scale
        };
        let mid = (first + strip as f32 + 0.5) / scale - to_x;
        let alpha = mix(dim, lit, front.coverage(mid));
        let mask = ContentMask {
            bounds: Bounds::from_corners(
                point(px(x0), px(at.y - font_px * 2.0)),
                point(px(x1), px(at.y + font_px)),
            ),
        };
        window.with_content_mask(Some(mask), |window| {
            paint_ink(ink, point(px(at.x), px(at.y)), font_px, alpha, window);
        });
    }
}

/// A pause in the singing: its dots light up one after the other until the voice returns.
fn paint_rest(row: &Row, slot: &Slot, place: &Placement, now: f64, window: &mut Window) {
    let progress = row.progress(now) * 3.0;
    let y = slot.top + slot.height * 0.5;
    let light = place.edge_light(y);
    let dots = [0.0_f32, 1.0, 2.0].map(|i| {
        let breath = (now * 1.7 - f64::from(i) * 0.6).sin() as f32 * 0.09 * slot.focus;
        (
            mix(slot.dim, slot.lit, smooth(progress - i)) * light,
            1.0 + breath,
        )
    });
    paint_dots(place, y, dots, slot.blur_px, window);
}

/// Three small dots `(alpha, scale)` where a line would start.
fn paint_dots(place: &Placement, y: f32, dots: [(f32, f32); 3], blur_px: f32, window: &mut Window) {
    let radius = place.font_px * 0.15;
    let mut x = f32::from(place.column.origin.x) + radius;
    for (alpha, scale) in dots {
        let r = radius * scale;
        let dot = Bounds::new(point(px(x - r), px(y - r)), size(px(r * 2.0), px(r * 2.0)));
        x += radius * 4.2;
        window.paint_shadows(
            dot,
            Corners::all(px(r)),
            &[BoxShadow {
                color: white(alpha),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(blur_px),
                spread_radius: px(0.0),
            }],
        );
    }
}

/// The artwork wash. The middle of the artwork, usually its strongest colours, glows from behind the
/// cover and leaves the calmer edge to the lyrics. It drifts too slowly to be noticed as motion.
fn wash_layer(image: Option<Arc<RenderImage>>, drift_sec: f32, opacity: f32) -> Div {
    div().absolute().inset_0().opacity(opacity).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let Some(image) = image else {
                    window.paint_quad(fill(
                        bounds,
                        linear_gradient(
                            180.0,
                            linear_color_stop(rgb(0x23201d), 0.0),
                            linear_color_stop(rgb(0x0f0e0c), 1.0),
                        ),
                    ));
                    return;
                };
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let turn = drift_sec * std::f32::consts::TAU / 150.0;
                let middle = bounds.origin
                    + point(
                        px(w * (0.12 + 0.06 * turn.sin())),
                        px(h * (0.43 + 0.06 * (turn * 0.7).sin())),
                    );
                // Large enough to cover the stage at both ends of the drift.
                let zoomed = size(px(w * 1.9), px(h * 1.36));
                paint_shader_image(window, Bounds::centered_at(middle, zoomed), px(0.0), &image);
            },
        )
        .size_full(),
    )
}

/// The cover at its current place, or a quiet plate while the track has no artwork.
fn cover_layer(
    scene: &Rc<RefCell<LyricsStageState>>,
    image: Option<Arc<RenderImage>>,
    opacity: f32,
) -> Div {
    let scene = Rc::clone(scene);
    div().absolute().inset_0().opacity(opacity).child(
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let Some(place) = scene.borrow().placement else {
                    return;
                };
                let radius = px(place.cover_radius);
                let plate = |fill: Hsla| {
                    quad(
                        place.cover,
                        Corners::all(radius),
                        fill,
                        Edges::all(px(1.0)),
                        white(0.07),
                        BorderStyle::Solid,
                    )
                };
                if let Some(image) = image {
                    paint_shader_image(window, place.cover, radius, &image);
                    // Keeps a black cover apart from the black wash it casts.
                    window.paint_quad(plate(transparent_black()));
                    return;
                }
                window.paint_quad(plate(rgb(0x2a2723).into()));
                let side = (f32::from(place.cover.size.width) * 0.14).max(18.0);
                let icon = Bounds::centered_at(place.cover.center(), size(px(side), px(side)));
                paint_icon(window, icon, IconKind::Music, white(0.38));
            },
        )
        .size_full(),
    )
}

// =============================================================================
// Scene
// =============================================================================

/// Sharpest square cover in the cache right now.
fn cover_image(shell: &ZefluxAppShell, url: Option<&str>) -> Option<Arc<RenderImage>> {
    shell
        .cover_art(url, ArtKind::Stage)
        .or_else(|| {
            shell.thumbnail_image(url).filter(|image| {
                let size = image.size(0);
                size.width == size.height
            })
        })
        .or_else(|| shell.thumbnail_square(url))
}

/// Full-bleed synced-lyrics scene of the Audio Studio Stage. It is white on dark in every
/// atmosphere.
pub(super) fn render_lyrics_stage(
    shell: &ZefluxAppShell,
    item: &MediaItem,
    top_controls: impl IntoElement,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let now = Instant::now();
    let art = item.thumbnail_url.as_deref().filter(|url| !url.is_empty());
    let scene = Rc::clone(&shell.lyrics_stage);
    let mut state = scene.borrow_mut();
    if state.title != item.title || state.artist != item.channel {
        state.title.clone_from(&item.title);
        state.artist.clone_from(&item.channel);
        state.caption = None;
    }
    let synced = !shell.lyrics.is_empty();
    // A first lookup that found nothing is repeated once the stream reports its exact duration.
    if !synced && (state.lookups.1 > 0 || shell.is_resolving_stream) {
        state.searching_since.get_or_insert(now);
    } else {
        state.searching_since = None;
    }
    state.message = (!synced && state.searching_since.is_none()).then_some(s.no_synced_lyrics);
    let playing = &shell.snapshot;
    let transport = Transport {
        position_sec: playing.position_sec + shell.lyrics_offset_sec,
        speed: playing.playback_speed,
        running: playing.is_playing && playing.state == PlaybackState::Playing,
    };
    state.advance(&shell.lyrics, now, transport, shell.is_reduced_motion());
    state.wash.follow(
        art,
        || shell.ambient_backdrop(art).is_some(),
        now,
        WASH_FADE,
    );
    state
        .cover
        .follow(art, || cover_image(shell, art).is_some(), now, COVER_FADE);
    // Entering from another visualizer.
    let enter = shell.viz_fade_start.map_or(1.0, |start| {
        ease_out_cubic(start.elapsed().as_secs_f32() / 0.26)
    });
    state.opacity = enter;
    if state.is_animating() || state.is_searching() {
        // The shell's tick loop sleeps while playback is paused.
        let shell = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = shell.update(cx, |shell, cx| shell.ensure_tick_loop(cx));
        });
    }

    let wash_of = |url: Option<&str>| match shell.ambient_backdrop(url) {
        Some((image, [r, g, b])) => (Some(image), 0.299 * r + 0.587 * g + 0.114 * b),
        None => (None, BARE_LUMA),
    };
    let drift = state.drift_sec;
    let (image, mut backdrop) = wash_of(state.wash.shown.as_deref());
    let wash = wash_layer(image, drift, enter);
    let next_wash = state.wash.incoming(now, WASH_FADE).map(|(url, t)| {
        let (image, luma) = wash_of(url);
        backdrop = mix(backdrop, luma, t);
        wash_layer(image, drift, enter * t)
    });
    state.backdrop = backdrop;
    let cover = cover_layer(
        &scene,
        cover_image(shell, state.cover.shown.as_deref()),
        enter,
    );
    let next_cover = state
        .cover
        .incoming(now, COVER_FADE)
        .map(|(url, t)| cover_layer(&scene, cover_image(shell, url), enter * t));

    let sync_opacity = {
        let kept = if shell.lyrics_offset_sec.abs() > 0.05 {
            0.6
        } else {
            0.0
        };
        state.reveal.value.clamp(kept, 1.0) * enter
    };
    drop(state);

    let stage_scene = Rc::clone(&scene);
    div()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .relative()
        .child(
            canvas(
                move |bounds, _, _| stage_scene.borrow_mut().stage = bounds,
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .child(wash)
        .children(next_wash)
        .child(cover)
        .children(next_cover)
        .child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .flex_none()
                        .px(px(28.0))
                        .pt(px(14.0))
                        .child(top_controls),
                )
                .child(
                    render_column(scene, cx.entity())
                        .flex_1()
                        .w_full()
                        .min_h_0(),
                ),
        )
        .when(synced && sync_opacity > 0.01, |stage| {
            stage.child(render_sync_control(shell, sync_opacity, cx))
        })
}

/// Caption and lyrics, with the pointer behaviour of the column.
fn render_column(
    scene: Rc<RefCell<LyricsStageState>>,
    shell: Entity<ZefluxAppShell>,
) -> gpui::Canvas<Option<(Placement, Hitbox)>> {
    let painted = Rc::clone(&scene);
    canvas(
        move |bounds, window, _| {
            let place = scene.borrow_mut().prepare(bounds, window)?;
            let region = window.insert_hitbox(place.column, HitboxBehavior::Normal);
            Some((place, region))
        },
        move |_, frame, window, _| {
            let Some((place, region)) = frame else {
                return;
            };
            let state = painted.borrow();
            state.paint(&place, window);
            if state.rows.is_empty() {
                return;
            }
            if state.row_under_pointer().is_some() {
                window.set_cursor_style(CursorStyle::PointingHand, &region);
            }
            drop(state);
            listen_to_pointer(region, place.pitch(), shell, window);
        },
    )
}

/// Explore, scroll and click-to-seek inside `region`.
fn listen_to_pointer(
    region: Hitbox,
    pitch: f32,
    shell: Entity<ZefluxAppShell>,
    window: &mut Window,
) {
    window.on_mouse_event({
        let (region, shell) = (region.clone(), shell.clone());
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let y = region
                .is_hovered(window)
                .then(|| f32::from(event.position.y));
            shell.update(cx, |shell, cx| {
                let mut state = shell.lyrics_stage.borrow_mut();
                if y.is_none() && state.pointer_y.is_none() {
                    return;
                }
                state.pointer_y = y;
                state.pointer_at = Some(Instant::now());
                drop(state);
                cx.notify();
            });
        }
    });
    window.on_mouse_event({
        let (region, shell) = (region.clone(), shell.clone());
        move |event: &ScrollWheelEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !region.should_handle_scroll(window) {
                return;
            }
            let delta = f32::from(event.delta.pixel_delta(px(pitch)).y);
            shell.update(cx, |shell, cx| {
                let mut state = shell.lyrics_stage.borrow_mut();
                state.pointer_y = Some(f32::from(event.position.y));
                state.pointer_at = Some(Instant::now());
                state.scroll_rows(-delta / pitch);
                drop(state);
                cx.notify();
            });
            cx.stop_propagation();
        }
    });
    window.on_mouse_event({
        let (region, shell) = (region.clone(), shell.clone());
        move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && region.is_hovered(window)
            {
                shell.update(cx, |shell, _| {
                    let mut state = shell.lyrics_stage.borrow_mut();
                    state.pointer_y = Some(f32::from(event.position.y));
                    state.pressed_row = state.row_under_pointer();
                });
            }
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
            return;
        }
        let over = region.is_hovered(window);
        shell.update(cx, |shell, cx| {
            let start = {
                let mut state = shell.lyrics_stage.borrow_mut();
                state.pointer_y = over.then(|| f32::from(event.position.y));
                let pressed = state.pressed_row.take();
                let row = pressed.filter(|row| state.row_under_pointer() == Some(*row));
                if row.is_some() {
                    state.browse.set_target(0.0);
                }
                row.and_then(|row| state.rows.get(row)).map(|row| row.start)
            };
            if let Some(start) = start {
                shell.seek_to((start - shell.lyrics_offset_sec).max(0.0), cx);
            }
        });
    });
}

/// `−0.5s / reset / +0.5s` for lyrics that run early or late.
fn render_sync_control(
    shell: &ZefluxAppShell,
    opacity: f32,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let offset_sec = shell.lyrics_offset_sec;
    let step = |id: &'static str, label: SharedString, alpha: f32| -> Stateful<Div> {
        div()
            .id(id)
            .h(px(22.0))
            .px(px(8.0))
            .rounded_full()
            .flex()
            .items_center()
            .text_color(white(alpha))
            .cursor_pointer()
            .hover(|st| st.bg(white(0.12)).text_color(white(1.0)))
            .child(label)
    };
    div()
        .id("stage-lyric-offset")
        .absolute()
        .bottom(px(CAPSULE_CLEARANCE))
        .right(px(28.0))
        .h(px(30.0))
        .pl(px(12.0))
        .pr(px(4.0))
        .rounded_full()
        .bg(rgba(0x0b0a09b8))
        .border_1()
        .border_color(white(0.10))
        .opacity(opacity)
        .occlude()
        .on_hover(cx.listener(|shell, over: &bool, _, cx| {
            shell.lyrics_stage.borrow_mut().over_controls = *over;
            cx.notify();
        }))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .child(
            div()
                .pr(px(4.0))
                .text_color(white(0.5))
                .child(shell.strings().island_lyrics_sync_prefix),
        )
        .child(
            step("stage-lyric-offset-minus", "−0.5s".into(), 0.8).on_click(cx.listener(
                |shell, _, _, cx| {
                    shell.adjust_lyrics_offset(-0.5, cx);
                },
            )),
        )
        .child(
            step(
                "stage-lyric-offset-reset",
                format!("{offset_sec:+.1}s").into(),
                if offset_sec.abs() > 0.05 { 1.0 } else { 0.5 },
            )
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.reset_lyrics_offset(cx);
            })),
        )
        .child(
            step("stage-lyric-offset-plus", "+0.5s".into(), 0.8).on_click(cx.listener(
                |shell, _, _, cx| {
                    shell.adjust_lyrics_offset(0.5, cx);
                },
            )),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIETNAMESE: &str = "Có những ngày trời nắng ấm chỉ muốn được ngồi cạnh bên em thật lâu";

    fn line(time_sec: f64, text: &str) -> LyricLine {
        LyricLine {
            time_sec,
            text: text.into(),
        }
    }

    fn song(lines: usize, spacing: f64) -> Vec<LyricLine> {
        (0..lines)
            .map(|i| line(i as f64 * spacing, "And it feels like medication"))
            .collect()
    }

    fn paused(position_sec: f64) -> Transport {
        Transport {
            position_sec,
            speed: 1.0,
            running: false,
        }
    }

    fn running(position_sec: f64) -> Transport {
        Transport {
            running: true,
            ..paused(position_sec)
        }
    }

    fn stage(w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(64.0), px(52.0)), size(px(w), px(h)))
    }

    /// Every character `10` px wide.
    fn cells(text: &str) -> Vec<Cell> {
        text.chars()
            .enumerate()
            .map(|(i, ch)| Cell {
                x0: i as f32 * 10.0,
                x1: i as f32 * 10.0 + 10.0,
                ch,
            })
            .collect()
    }

    #[test]
    fn voice_moves_forward_and_stays_inside_the_text() {
        for text in [
            "",
            " ",
            "♪",
            "I",
            VIETNAMESE,
            "Ấm Ổ, ơi…",
            "愛してるって言って",
        ] {
            let mut last = 0.0;
            for step in 0..=240 {
                let byte = voice_byte(text, step as f32 / 200.0);
                assert!(
                    byte >= last && byte <= text.len() as f32,
                    "{text:?} {step}: {byte}"
                );
                last = byte;
            }
            let sung = if line_weight(text) > 0.0 {
                text.len() as f32
            } else {
                0.0
            };
            assert_eq!(last, sung, "{text:?}");
            assert_eq!(voice_byte(text, f32::NAN), 0.0);
        }
    }

    #[test]
    fn words_take_time_by_length_and_end_on_character_boundaries() {
        let total = line_weight(VIETNAMESE);
        let (mut weight, mut end) = (0.0, 0);
        for word in VIETNAMESE.split_inclusive(' ') {
            let (voice, breath) = word_weight(word.trim_end());
            weight += voice + breath;
            end += word.len();
            let byte = voice_byte(VIETNAMESE, weight / total);
            assert!(
                (byte - end as f32).abs() < 0.05,
                "{word:?}: {byte} vs {end}"
            );
        }
        let short_word_share = word_weight("a").0 / line_weight("a bloodstream");
        assert!(short_word_share < 0.2);
    }

    #[test]
    fn fill_spans_a_normal_gap_but_never_crawls_through_a_pause() {
        let weight = line_weight("You tried hard to suck them out");
        let normal = sung_seconds(weight, Some(2.9), TYPICAL_PACE);
        assert!((2.6..2.9).contains(&normal), "{normal}");
        let paused = sung_seconds(weight, Some(12.0), TYPICAL_PACE);
        assert_eq!(paused, sung_seconds(weight, Some(600.0), TYPICAL_PACE));
        assert!(paused < 4.5, "{paused}");
        let last = sung_seconds(weight, None, TYPICAL_PACE);
        assert!((2.0..4.5).contains(&last), "{last}");
        assert_eq!(sung_seconds(0.0, None, TYPICAL_PACE), 0.0);
    }

    #[test]
    fn zero_gap_finishes_a_line_at_once() {
        let end = 5.0 + sung_seconds(20.0, Some(0.0), TYPICAL_PACE);
        let row = Row::new(5.0, end, "Again".into());
        assert_eq!(row.progress(4.99), 0.0);
        assert_eq!(row.progress(5.0), 1.0);
    }

    #[test]
    fn last_line_follows_the_pace_of_the_song() {
        let end_of_last = |spacing: f64| {
            let rows = build_rows(&song(8, spacing));
            rows.last().map_or(0.0, |row| row.end - row.start)
        };
        assert!((end_of_last(5.0) - 5.0).abs() < 0.01);
        assert!((end_of_last(1.5) - 1.5).abs() < 0.01);
    }

    #[test]
    fn pauses_get_their_own_rows() {
        let rows = build_rows(&[
            line(8.0, "I got toxins in my bloodstream"),
            line(11.0, "You tried hard to suck them out"),
            line(30.0, "Again"),
            line(33.0, "♪"),
            line(36.0, "Lại một lần nữa"),
        ]);
        let shape: Vec<bool> = rows.iter().map(Row::is_rest).collect();
        assert_eq!(shape, [true, false, false, true, false, true, false]);
        assert_eq!((rows[0].start, rows[0].end), (0.0, 8.0));
        assert!(rows[3].start > rows[2].end && rows[3].end == 30.0);
        assert_eq!((rows[5].start, rows[5].end), (33.0, 36.0));
        assert!(build_rows(&[]).is_empty());
    }

    #[test]
    fn lines_with_one_timestamp_are_sung_together() {
        let lyrics = [
            line(1.0, "Again"),
            line(4.0, "愛してるって言って"),
            line(4.0, "Hãy nói rằng em yêu anh"),
            line(8.0, "Again"),
        ];
        let mut scene = LyricsStageState::default();
        scene.advance(&lyrics, Instant::now(), paused(5.0), false);
        assert_eq!((scene.position.value, scene.unison), (1.5, 0.5));
        assert!(scene.rows[1].end > 5.0 && scene.rows[2].end > 5.0);
    }

    #[test]
    fn clock_glides_between_reports_and_follows_seeks() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut clock = SongClock::default();
        assert_eq!(clock.read(at(0), running(10.0)), 10.0);
        let mut last = 10.0;
        for frame in 1..=31 {
            let now = clock.read(at(frame * 16), running(10.0));
            assert!((0.015..0.017).contains(&(now - last)), "{now} after {last}");
            last = now;
        }
        let now = clock.read(at(512), running(10.5));
        assert!(now > last && now - last < 0.03, "{now} after {last}");
        let stalled = clock.read(at(9_000), running(10.5));
        assert!(stalled <= 10.5 + SongClock::MAX_LEAD_SEC);
        assert_eq!(clock.read(at(9_016), running(60.0)), 60.0);
        assert_eq!(clock.read(at(9_032), paused(59.99)), 59.99);
        assert!(clock.read(at(9_048), running(f64::NAN)).is_finite());
    }

    #[test]
    fn wrapped_lines_fit_the_column_and_leave_no_orphan() {
        let covers = |text: &str, width: f32| {
            let cells = cells(text);
            let lines = balance_lines(&cells, width);
            let mut next = 0;
            for range in &lines {
                assert_eq!(range.start, next);
                next = range.end;
            }
            assert_eq!(next, cells.len());
            lines
                .iter()
                .map(|range| {
                    let printed: String = cells[range.clone()].iter().map(|c| c.ch).collect();
                    printed.trim_end().to_string()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(covers("aaaa bbbb cccc dd", 150.0), ["aaaa bbbb", "cccc dd"]);
        assert_eq!(covers("one line", 150.0), ["one line"]);
        for text in [
            "wwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwww",
            "愛してるって言って。もう一度だけ聞かせて。",
        ] {
            for printed in covers(text, 100.0) {
                assert!(
                    printed.chars().count() <= 10 && !printed.starts_with('。'),
                    "{printed}"
                );
            }
        }
        covers(VIETNAMESE, 0.0);
        covers("", 100.0);
    }

    #[test]
    fn placement_matches_the_reference_proportions() {
        let place = Placement::new(stage(1099.0, 679.0), 102.0).expect("room for the scene");
        let cover_x = f32::from(place.cover.origin.x) - 64.0;
        let cover_y = f32::from(place.cover.origin.y) - 52.0;
        assert!((cover_x - 62.0).abs() <= 1.0 && (cover_y - 65.0).abs() <= 2.0);
        assert_eq!(f32::from(place.cover.size.width), 364.0);
        assert!((f32::from(place.column.origin.x) - 64.0 - 494.0).abs() <= 2.0);
        assert!((place.anchor_y - 52.0 - 571.0 * 0.47).abs() <= 2.0);
        assert_eq!((place.font_px, place.pitch()), (31.0, 61.0));
    }

    #[test]
    fn placement_never_touches_the_controls_or_the_capsule() {
        for (w, h, controls) in [
            (460.0, 648.0, 130.0),
            (620.0, 648.0, 90.0),
            (800.0, 648.0, 50.0),
            (1216.0, 848.0, 50.0),
            (1440.0, 420.0, 50.0),
            (1856.0, 1028.0, 50.0),
        ] {
            let bounds = stage(w, h);
            let place = Placement::new(bounds, 52.0 + controls).expect("room for the scene");
            let floor = 52.0 + h - CAPSULE_CLEARANCE;
            let cover_right = f32::from(place.cover.origin.x + place.cover.size.width);
            assert!(
                f32::from(place.cover.origin.y) >= 52.0 + controls,
                "{w}x{h}"
            );
            assert!(place.artist_baseline + 4.0 <= floor, "{w}x{h}");
            assert!(
                place.column_bottom() <= floor && place.anchor_y < floor,
                "{w}x{h}"
            );
            assert!(place.column_top() < place.anchor_y, "{w}x{h}");
            if w >= TWO_COLUMN_MIN_W {
                assert!(
                    f32::from(place.column.origin.x) > cover_right + 24.0,
                    "{w}x{h}"
                );
            }
        }
        for (w, h) in [
            (0.0, 0.0),
            (900.0, 200.0),
            (f32::NAN, 700.0),
            (900.0, f32::NAN),
        ] {
            assert_eq!(Placement::new(stage(w, h), 60.0), None);
        }
    }

    #[test]
    fn front_leaves_the_first_letter_dark_and_the_last_one_lit() {
        assert_eq!(Front::new(0.0, 300.0, 12.0).coverage(0.0), 0.0);
        assert_eq!(Front::new(300.0, 300.0, 12.0).coverage(300.0), 1.0);
        let middle = Front::new(150.0, 300.0, 12.0);
        assert_eq!((middle.coverage(130.0), middle.coverage(170.0)), (1.0, 0.0));
        assert!(Front::new(0.0, 0.0, 12.0).coverage(0.0).is_finite());
    }

    #[test]
    fn defocused_copies_add_up_to_the_requested_light() {
        let mut copies = Copies::new();
        for sigma in [0.6, 2.7, 4.4, 6.4, 9.0, 40.0] {
            for alpha in [0.01, 0.1, 0.18, 0.6, 1.0] {
                defocus(sigma, alpha, 0.23, &mut copies);
                let floor = 255.0 * 0.23;
                let level = copies
                    .iter()
                    .fold(floor, |level, (_, _, a)| level + (255.0 - level) * a);
                let wanted = floor + alpha * (255.0 - floor);
                assert!(
                    (level - wanted).abs() <= 1.0,
                    "{sigma} {alpha}: {level} vs {wanted}"
                );
                assert!(copies.iter().all(|(dx, dy, a)| {
                    dx.fract() == 0.0 && dy.fract() == 0.0 && (0.0..=1.0).contains(a)
                }));
            }
        }
    }

    #[test]
    fn old_artwork_stays_until_the_new_one_is_ready_or_given_up() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut fade = ArtFade::default();
        fade.follow(Some("a"), || true, at(0), WASH_FADE);
        fade.follow(Some("a"), || true, at(1_000), WASH_FADE);
        assert_eq!((fade.shown.as_deref(), fade.is_busy()), (Some("a"), false));

        fade.follow(Some("b"), || false, at(1_016), WASH_FADE);
        assert_eq!((fade.shown.as_deref(), fade.is_busy()), (Some("a"), false));
        fade.follow(Some("b"), || true, at(1_500), WASH_FADE);
        assert_eq!(fade.incoming(at(1_500), WASH_FADE), Some((Some("b"), 0.0)));
        fade.follow(Some("b"), || true, at(2_500), WASH_FADE);
        assert_eq!(fade.shown.as_deref(), Some("b"));

        fade.follow(Some("broken"), || false, at(3_000), WASH_FADE);
        fade.follow(Some("broken"), || false, at(6_100), WASH_FADE);
        assert_eq!(fade.incoming(at(6_100), WASH_FADE), Some((None, 0.0)));
    }

    #[test]
    fn one_line_glides_and_a_far_seek_cuts_close_to_its_target() {
        let lyrics = song(60, 3.0);
        let start = Instant::now();
        let mut scene = LyricsStageState::default();
        scene.advance(&lyrics, start, paused(1.0), false);
        assert_eq!(scene.position.value, 0.0);
        scene.advance(
            &lyrics,
            start + Duration::from_millis(16),
            paused(3.5),
            false,
        );
        assert!(scene.position.value < 0.2 && scene.position.target == 1.0);
        scene.advance(
            &lyrics,
            start + Duration::from_millis(32),
            paused(150.5),
            false,
        );
        let left = scene.position.target - scene.position.value;
        assert!(
            scene.position.target == 50.0 && left > 0.0 && left <= LANDING_ROWS,
            "{left}"
        );
        scene.advance(
            &lyrics,
            start + Duration::from_millis(48),
            paused(3.5),
            true,
        );
        assert!(scene.position.value == 1.0 && !scene.position.is_animating());
    }

    #[test]
    fn a_resting_pointer_gives_the_column_back_to_the_voice() {
        let lyrics = song(20, 3.0);
        let start = Instant::now();
        let mut scene = LyricsStageState::default();
        scene.advance(&lyrics, start, paused(1.0), false);
        scene.pointer_y = Some(200.0);
        scene.pointer_at = Some(start);
        scene.scroll_rows(6.0);
        scene.advance(&lyrics, start + Duration::from_secs(1), paused(1.0), false);
        assert_eq!((scene.reveal.target, scene.view_row()), (1.0, 6.0));
        scene.scroll_rows(500.0);
        assert_eq!(scene.view_row(), 19.0);
        scene.advance(&lyrics, start + POINTER_REST, paused(1.0), false);
        assert_eq!((scene.reveal.target, scene.browse.target), (0.0, 0.0));
    }

    #[test]
    fn a_scene_that_left_the_screen_does_not_keep_the_shell_awake() {
        let mut scene = LyricsStageState::default();
        scene.advance(&song(9, 3.0), Instant::now(), paused(1.0), false);
        scene.position.set_target(5.0);
        assert!(scene.is_animating());
        scene.advanced_at = Instant::now().checked_sub(Duration::from_secs(2));
        assert!(!scene.is_animating());
    }
}
