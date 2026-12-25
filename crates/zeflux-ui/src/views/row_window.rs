//! Windowing for long lists inside a plain `overflow_y_scroll` container.
//!
//! Rows away from the viewport are replaced by at most two spacers in the same flex column, each
//! exactly as tall as the rows it stands for. Scroll extent, row positions and taffy's sub-pixel
//! rounding are therefore the same as with every row present.

use gpui::{canvas, div, prelude::*, px, AnyElement, ParentElement, Pixels, ScrollHandle, Size};
use std::cell::Cell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

/// Upper bound on how far the sections above a list can move it between two frames.
const MAX_SHIFT_PX: f32 = 900.0;
/// Covers rounding of the measured list origin to whole pixels.
const SLOP_PX: f32 = 2.0;

#[derive(Clone, Copy)]
struct Placement {
    key: u64,
    origin: f32,
}

/// Where a windowed list sat inside its scroll container when it was last laid out.
#[derive(Clone, Default)]
pub struct ListAnchor(Rc<Cell<Option<Placement>>>);

/// The scroll container around a windowed list, as known before layout.
pub struct ListViewport<'a> {
    pub scroll: &'a ScrollHandle,
    pub window: Size<Pixels>,
    key: u64,
}

impl<'a> ListViewport<'a> {
    /// `above` must change whenever the sections above the list change height.
    pub fn new(scroll: &'a ScrollHandle, window: Size<Pixels>, above: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        f32::from(window.width).to_bits().hash(&mut hasher);
        f32::from(window.height).to_bits().hash(&mut hasher);
        above.hash(&mut hasher);
        Self { scroll, window, key: hasher.finish() }
    }
}

/// The rows of one list that have to exist this frame.
pub struct RowWindow {
    pub rows: Range<usize>,
    count: usize,
    lead: Option<f32>,
    tail: Option<f32>,
    /// Distance from the top of the list to the top of the first built row.
    first_row_y: f32,
    first_row_h: f32,
    anchor: ListAnchor,
    scroll: ScrollHandle,
    key: u64,
}

impl ListAnchor {
    /// Pick the rows that can be visible once this frame is laid out. `height` is the exact
    /// unrounded height of a row and `gap` the flex gap between rows.
    pub fn window(
        &self,
        view: &ListViewport,
        count: usize,
        gap: f32,
        height: impl Fn(usize) -> f32,
    ) -> RowWindow {
        let window_h = f32::from(view.window.height);
        let (nearest, furthest, view_h) = match self.0.get() {
            Some(p) if p.key == view.key => {
                (p.origin, p.origin, window_h - f32::from(view.scroll.bounds().top()))
            }
            Some(p) => (p.origin - MAX_SHIFT_PX, p.origin + MAX_SHIFT_PX, window_h),
            None => (0.0, f32::INFINITY, window_h),
        };
        let span = visible_rows(
            Band { scroll_top: -f32::from(view.scroll.offset().y), view_h, nearest, furthest },
            count,
            gap,
            &height,
        );
        RowWindow {
            first_row_h: if span.rows.is_empty() { 0.0 } else { height(span.rows.start) },
            count,
            rows: span.rows,
            lead: span.lead,
            tail: span.tail,
            first_row_y: span.lead.map_or(0.0, |h| h + gap),
            anchor: self.clone(),
            scroll: view.scroll.clone(),
            key: view.key,
        }
    }
}

impl RowWindow {
    /// Rows within about two viewports of the visible ones, whose artwork is worth keeping warm.
    pub fn nearby(&self) -> impl Iterator<Item = usize> {
        let reach = self.rows.len().max(1) * 2;
        let built = self.rows.clone();
        (built.start.saturating_sub(reach)..(built.end + reach).min(self.count))
            .filter(move |row| !built.contains(row))
    }

    /// Children for the list's flex column: the built rows between their spacers.
    pub fn children<E>(self, mut row: impl FnMut(usize) -> E) -> impl Iterator<Item = AnyElement>
    where
        E: ParentElement + IntoElement,
    {
        let spacer = |h: f32| div().flex_none().h(px(h)).into_any_element();
        let (lead, tail) = (self.lead.map(spacer), self.tail.map(spacer));
        let mut probe = Some(Probe {
            anchor: self.anchor,
            scroll: self.scroll,
            key: self.key,
            row_y: self.first_row_y,
            row_h: self.first_row_h,
        });
        let rows = self.rows.map(move |i| match probe.take() {
            Some(probe) => row(i).child(probe.element()).into_any_element(),
            None => row(i).into_any_element(),
        });
        lead.into_iter().chain(rows).chain(tail)
    }
}

struct Probe {
    anchor: ListAnchor,
    scroll: ScrollHandle,
    key: u64,
    row_y: f32,
    row_h: f32,
}

impl Probe {
    /// Invisible overlay on the first built row that records where layout put the list.
    fn element(self) -> impl IntoElement {
        canvas(
            move |bounds, _, _| {
                let top = f32::from(bounds.top() - self.scroll.bounds().top() - self.scroll.offset().y);
                self.anchor.0.set(Some(Placement { key: self.key, origin: top - self.row_y }));
                // `size_full` resolves against the padding box, so borders may be missing here.
                debug_assert!(
                    (f32::from(bounds.size.height) - self.row_h).abs() <= 2.5,
                    "windowed row is {:?} tall but was announced as {}",
                    bounds.size.height,
                    self.row_h,
                );
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// Scroll position in list-independent coordinates, with the list origin known to lie between
/// `nearest` and `furthest` from the top of the scrolled content.
#[derive(Clone, Copy)]
struct Band {
    scroll_top: f32,
    view_h: f32,
    nearest: f32,
    furthest: f32,
}

#[derive(Debug, PartialEq)]
struct Span {
    rows: Range<usize>,
    lead: Option<f32>,
    tail: Option<f32>,
}

fn visible_rows(band: Band, count: usize, gap: f32, height: &impl Fn(usize) -> f32) -> Span {
    let total = (0..count).map(height).sum::<f32>() + gap * count.saturating_sub(1) as f32;
    let scroll_top = band.scroll_top.max(0.0);
    // Prepaint clamps the offset again when the content turns out shorter than last frame.
    let settled_top = scroll_top.min((band.nearest.max(0.0) + total - band.view_h).max(0.0));
    let from = settled_top - band.furthest - SLOP_PX;
    let to = scroll_top + band.view_h - band.nearest + SLOP_PX;

    let (mut start, mut y) = (0, 0.0);
    while start < count && y + height(start) <= from {
        y += height(start) + gap;
        start += 1;
    }
    let lead = (start > 0).then_some(y - gap);
    let mut end = start;
    while end < count && y < to {
        y += height(end) + gap;
        end += 1;
    }
    let tail = (end < count).then_some(total - y);
    Span { rows: start..end, lead, tail }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAP: f32 = 26.0;

    fn row_h(i: usize) -> f32 {
        if i.is_multiple_of(3) { 203.5 } else { 184.0 }
    }

    fn list_height(span: &Span, count: usize) -> f32 {
        let blocks = span.rows.len() + usize::from(span.lead.is_some()) + usize::from(span.tail.is_some());
        let rows: f32 = span.rows.clone().map(row_h).sum();
        assert!(blocks > 0 || count == 0);
        span.lead.unwrap_or(0.0) + span.tail.unwrap_or(0.0) + rows + GAP * blocks.saturating_sub(1) as f32
    }

    #[test]
    fn windowed_rows_cover_the_viewport_and_keep_the_scroll_extent() {
        let count = 75;
        let full = (0..count).map(row_h).sum::<f32>() + GAP * (count - 1) as f32;
        let tops: Vec<f32> = (0..count)
            .scan(0.0, |y, i| {
                let top = *y;
                *y += row_h(i) + GAP;
                Some(top)
            })
            .collect();
        let (view_h, origin) = (700.0, 512.0);
        for step in 0..400 {
            let max_scroll = origin + full + 124.0 - view_h;
            let scroll_top = step as f32 * 47.5;
            let span = visible_rows(
                Band { scroll_top, view_h, nearest: origin, furthest: origin },
                count,
                GAP,
                &row_h,
            );
            assert_eq!(list_height(&span, count), full, "step {step}");
            // The offset that is really painted is the clamped one.
            let top = scroll_top.min(max_scroll) - origin;
            for (i, &y) in tops.iter().enumerate() {
                if y + row_h(i) > top && y < top + view_h {
                    assert!(span.rows.contains(&i), "row {i} missing at step {step}");
                }
            }
            assert!(span.rows.len() <= 6, "step {step} built {:?}", span.rows);
        }
    }

    #[test]
    fn an_unknown_origin_never_hides_a_visible_row() {
        let height = |_: usize| 44.0;
        let span = visible_rows(
            Band { scroll_top: 3_000.0, view_h: 600.0, nearest: 0.0, furthest: f32::INFINITY },
            200,
            5.0,
            &height,
        );
        assert_eq!(span.rows.start, 0);
        assert!(span.rows.end >= (3_600.0_f32 / 49.0) as usize);
    }

    #[test]
    fn degenerate_input_yields_a_consistent_span() {
        for (scroll_top, view_h) in [(f32::NAN, 600.0), (0.0, 0.0), (-50.0, 600.0), (1.0e9, 600.0)] {
            let span = visible_rows(
                Band { scroll_top, view_h, nearest: 0.0, furthest: 0.0 },
                10,
                0.0,
                &|_| 60.0,
            );
            let hidden = span.lead.unwrap_or(0.0) + span.tail.unwrap_or(0.0);
            assert_eq!(hidden + span.rows.len() as f32 * 60.0, 600.0);
        }
        let empty = visible_rows(
            Band { scroll_top: 0.0, view_h: 600.0, nearest: 0.0, furthest: 0.0 },
            0,
            5.0,
            &|_| 60.0,
        );
        assert_eq!(empty, Span { rows: 0..0, lead: None, tail: None });
    }
}
