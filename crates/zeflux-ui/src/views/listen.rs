use crate::i18n::UiStrings;
use crate::icons::{render_icon, IconKind};
use crate::image_cache::ArtKind;
use crate::loading::{render_liquid_arc_spinner, render_listen_skeleton};
use crate::motion::ease_out_cubic;
use crate::state::{
    format_views, ContextMenuOrigin, FeedState, ScrollTarget, SortMenuTarget, ZefluxAppShell,
};
use crate::text::{clean_clamp, sanitize_ui_text};
use crate::tooltip::zeflux_tooltip;
use crate::views::{
    feed_sort_label, inner_content_w, is_scrolled_past_top_threshold, render_back_to_top_pill,
    render_sort_pill, responsive_list_cols, responsive_pick_count, responsive_shelf_cols,
    sticky_header_bg,
};
use gpui::{
    canvas, div, fill, img, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, rgba,
    size, AnyElement, App, AvailableSpace, Bounds, ClickEvent, Context, Div, ElementId, Font,
    FontFeatures, FontWeight, GlobalElementId, Hsla, ImageId, InspectorElementId, LayoutId,
    LineLayout, MouseButton, MouseDownEvent, ObjectFit, Pixels, Point, RenderImage, SharedString,
    Stateful, Style, TextRun, Window,
};
use smallvec::SmallVec;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::Instant;
use zeflux_core::{
    model::format_duration, sort_media_indices_by_feed, theme::lerp_hsla_via_rgba, FeedSort,
    MediaItem, PlaybackMode, ZefluxPalette,
};

/// Hover group shared by every cell; GPUI resolves it to the innermost cell being painted.
const CELL_GROUP: &str = "listen-cell";
/// Seconds the play button takes to rise onto a cover.
const LIFT_SECS: f32 = 0.16;
/// Surface of the spotlight band until its artwork wash is ready.
pub(crate) const BAND_BG: u32 = 0x1e1c19;
pub(crate) const BAND_RADIUS: f32 = 24.0;
pub(crate) const COVER_RADIUS: f32 = 14.0;
pub(crate) const TILE_RADIUS: f32 = 12.0;
pub(crate) const ROW_RADIUS: f32 = 8.0;
/// Track cover side, and the gap between a row's cover and its text.
pub(crate) const ROW_COVER: f32 = 48.0;
pub(crate) const ROW_GAP: f32 = 14.0;
/// Text block below a shelf cover: gap, two title lines, artist.
const TILE_COPY_H: f32 = 70.0;
pub(crate) const HEADING_H: f32 = 26.0;
/// Space below the last row: clears the playback capsule and the back-to-top button above it.
const PAGE_FOOT: f32 = 160.0;
/// Under the live meter, deep enough that lettering on the artwork cannot compete with its bars.
const MARKER_SHADE: u32 = 0x0b0a09c4;
const ROW_BUTTON: f32 = 28.0;
/// Room for a duration that gives way to radio, queue and download, then the menu button.
const TRAILING_W: f32 = ROW_BUTTON * 4.0;

// =============================================================================
// Geometry, shared with the loading skeleton
// =============================================================================

/// A rectangle inside a positioned parent, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn div(self) -> Div {
        div()
            .absolute()
            .left(px(self.x))
            .top(px(self.y))
            .w(px(self.w))
            .h(px(self.h))
    }
}

/// Equal cells in rows, relative to the grid's own origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellGrid {
    pub cols: usize,
    pub cell_w: f32,
    pub cell_h: f32,
    /// Distance between the left edges of neighbouring cells.
    step_x: f32,
}

impl CellGrid {
    /// `cols` whole-pixel columns reaching both edges of `width`, at least `gap` apart.
    fn spanning(width: f32, cols: usize, gap: f32) -> Self {
        let cols = cols.max(1);
        let gaps = (cols - 1) as f32;
        let cell_w = ((width - gap * gaps) / cols as f32).floor().max(1.0);
        Self {
            cols,
            cell_w,
            cell_h: 1.0,
            step_x: if cols > 1 {
                (width - cell_w) / gaps
            } else {
                cell_w
            },
        }
    }

    const fn with_cell_h(mut self, cell_h: f32) -> Self {
        self.cell_h = cell_h;
        self
    }

    pub fn width(self) -> f32 {
        self.step_x * (self.cols - 1) as f32 + self.cell_w
    }

    pub fn height(self, cells: usize) -> f32 {
        cells.div_ceil(self.cols) as f32 * self.cell_h
    }

    pub fn area(self, cell: usize) -> Area {
        Area::new(
            ((cell % self.cols) as f32 * self.step_x).round(),
            (cell / self.cols) as f32 * self.cell_h,
            self.cell_w,
            self.cell_h,
        )
    }

    /// Cells of every row that touches the vertical span `top..bottom`.
    fn touching(self, top: f32, bottom: f32, cells: usize) -> Range<usize> {
        if bottom <= 0.0 || bottom <= top {
            return 0..0;
        }
        let first = (top.max(0.0) / self.cell_h) as usize * self.cols;
        let last = ((bottom / self.cell_h).ceil() as usize).saturating_mul(self.cols);
        first.min(cells)..last.min(cells)
    }

    /// Cell under a point, `None` in the gutters.
    fn cell_at(self, x: f32, y: f32, cells: usize) -> Option<usize> {
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let col = (x / self.step_x) as usize;
        let cell = (y / self.cell_h) as usize * self.cols + col;
        (col < self.cols && x - col as f32 * self.step_x <= self.cell_w && cell < cells)
            .then_some(cell)
    }
}

/// The spotlight band: one large cover with its copy and actions, and the next picks beside it on
/// a wide page or below it on a narrow one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpotlightLayout {
    pub h: f32,
    pub cover: Area,
    pub copy: Area,
    pub actions: Area,
    pub rule: Area,
    pub heading: Area,
    pub picks: Area,
    pub picks_grid: CellGrid,
    pub pick_cover: f32,
    /// Title sizes to try with the lines each may use, largest first.
    title_steps: &'static [(f32, usize)],
}

impl SpotlightLayout {
    fn new(w: f32, picks: usize) -> Self {
        if w >= 1040.0 {
            Self::beside(w, picks)
        } else {
            Self::stacked(w, picks)
        }
    }

    fn beside(w: f32, picks: usize) -> Self {
        const PAD: f32 = 28.0;
        const GUTTER: f32 = 32.0;
        const ACTIONS_H: f32 = 40.0;
        const HEAD: f32 = 32.0;
        let side = if w >= 1440.0 {
            320.0
        } else if w >= 1120.0 {
            280.0
        } else {
            256.0
        };
        let list_w = (w * 0.28).clamp(300.0, 420.0).floor();
        let list_x = w - PAD - list_w;
        let copy_x = PAD + side + GUTTER;
        let copy_w = if picks > 0 {
            list_x - GUTTER * 2.0 - copy_x
        } else {
            w - PAD - copy_x
        };
        let row_h = ((side - HEAD) / picks.max(3) as f32).floor();
        Self {
            h: side + PAD * 2.0,
            cover: Area::new(PAD, PAD, side, side),
            copy: Area::new(copy_x, PAD, copy_w, side - ACTIONS_H - 22.0),
            actions: Area::new(copy_x, PAD + side - ACTIONS_H, copy_w, ACTIONS_H),
            rule: Area::new(list_x - GUTTER, PAD, 1.0, side),
            heading: Area::new(list_x, PAD, list_w, 20.0),
            picks: Area::new(list_x, PAD + HEAD, list_w, side - HEAD),
            picks_grid: CellGrid::spanning(list_w, 1, 0.0).with_cell_h(row_h),
            pick_cover: if row_h >= 72.0 { 56.0 } else { ROW_COVER },
            title_steps: &[(48.0, 2), (40.0, 2), (34.0, 2), (28.0, 3)],
        }
    }

    fn stacked(w: f32, picks: usize) -> Self {
        let roomy = w >= 560.0;
        let pad = if roomy { 24.0 } else { 20.0 };
        let side = if w >= 760.0 {
            224.0
        } else if roomy {
            200.0
        } else {
            120.0
        };
        let copy_x = pad + side + if roomy { 24.0 } else { 16.0 };
        let full_w = w - pad * 2.0;
        let copy_w = w - pad - copy_x;
        // Below 560px the actions no longer fit beside the cover and take their own row.
        let (copy_h, actions) = if roomy {
            (
                side - 58.0,
                Area::new(copy_x, pad + side - 40.0, copy_w, 40.0),
            )
        } else {
            (side, Area::new(pad, pad + side + 16.0, full_w, 40.0))
        };
        let rule_y = (pad + side).max(actions.y + actions.h) + 20.0;
        let list_y = rule_y + 42.0;
        let grid =
            CellGrid::spanning(full_w, if w >= 680.0 { 3 } else { 1 }, 24.0).with_cell_h(56.0);
        Self {
            h: if picks > 0 {
                list_y + grid.height(picks) + 14.0
            } else {
                rule_y - 20.0 + pad
            },
            cover: Area::new(pad, pad, side, side),
            copy: Area::new(copy_x, pad, copy_w, copy_h),
            actions,
            rule: Area::new(pad, rule_y, full_w, 1.0),
            heading: Area::new(pad, rule_y + 15.0, full_w, 20.0),
            picks: Area::new(pad, list_y, full_w, grid.height(picks)),
            picks_grid: grid,
            pick_cover: 44.0,
            title_steps: if roomy {
                &[(34.0, 2), (30.0, 2), (26.0, 2), (22.0, 3)]
            } else {
                &[(24.0, 2), (20.0, 3)]
            },
        }
    }
}

/// Geometry of the whole page for one content width and item count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ListenLayout {
    /// Leading feed items shown in the spotlight band; everything after them follows the sort.
    pub picks: usize,
    pub spotlight: SpotlightLayout,
    pub shelf: CellGrid,
    pub tracks: CellGrid,
}

impl ListenLayout {
    pub fn new(inner_w: f32, items: usize) -> Self {
        let picks = responsive_pick_count(inner_w).min(items);
        let shelf = CellGrid::spanning(inner_w, responsive_shelf_cols(inner_w), 20.0);
        Self {
            picks,
            spotlight: SpotlightLayout::new(inner_w, picks.saturating_sub(1)),
            shelf: shelf.with_cell_h(shelf.cell_w + TILE_COPY_H),
            tracks: CellGrid::spanning(inner_w, responsive_list_cols(inner_w), 40.0)
                .with_cell_h(64.0),
        }
    }
}

/// Vertical rhythm of the page, shared by the loaded feed and its skeleton.
pub(crate) fn listen_sections(
    spotlight: impl IntoElement,
    heading_and_shelf: Option<(AnyElement, AnyElement)>,
    tracks: Option<AnyElement>,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .child(spotlight)
        .when_some(heading_and_shelf, |page, (heading, shelf)| {
            page.child(
                div()
                    .relative()
                    .flex_none()
                    .mt(px(34.0))
                    .mb(px(14.0))
                    .h(px(HEADING_H))
                    .child(heading),
            )
            .child(shelf)
        })
        .when_some(tracks, |page, tracks| {
            page.child(div().flex_none().mt(px(20.0)).child(tracks))
        })
}

// =============================================================================
// Lazy grid
// =============================================================================

/// Cells a [`LazyGrid`] wants built for the current frame.
struct LazyCells {
    range: Range<usize>,
    /// Cell under the pointer and how far (`0..=1`) its hover artwork has risen.
    pointer: Option<(usize, f32)>,
}

impl LazyCells {
    fn lift(&self, cell: usize) -> Option<f32> {
        self.pointer
            .and_then(|(ix, lift)| (ix == cell).then_some(lift))
    }
}

type BuildCells = dyn Fn(LazyCells, &mut Window, &mut App) -> Vec<AnyElement>;

/// A grid that always occupies its full height inside the page's scroll container but builds only
/// the rows inside the viewport. The range is taken from the clip of the frame being drawn, so it
/// stays exact through resizes, scroll jumps and content changes.
struct LazyGrid {
    id: &'static str,
    grid: CellGrid,
    cells: usize,
    /// Extra distance built above and below the viewport so artwork is decoded before it shows.
    overscan: f32,
    reduced_motion: bool,
    build: Box<BuildCells>,
}

struct PointerLift {
    cell: Option<usize>,
    since: Instant,
}

impl IntoElement for LazyGrid {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for LazyGrid {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(
                px(self.grid.width()).into(),
                px(self.grid.height(self.cells)).into(),
            ),
            flex_shrink: 0.0,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let clip = window.content_mask().bounds;
        let range = self.grid.touching(
            f32::from(clip.top() - bounds.top()) - self.overscan,
            f32::from(clip.bottom() - bounds.top()) + self.overscan,
            self.cells,
        );
        let mouse = window.mouse_position();
        let local = mouse - bounds.origin;
        let hovered = clip
            .contains(&mouse)
            .then(|| {
                self.grid
                    .cell_at(f32::from(local.x), f32::from(local.y), self.cells)
            })
            .flatten();
        let lift = id.map_or(1.0, |id| {
            window.with_element_state(id, |state: Option<PointerLift>, window| {
                let state = state
                    .filter(|state| state.cell == hovered)
                    .unwrap_or_else(|| PointerLift {
                        cell: hovered,
                        since: Instant::now(),
                    });
                let t = if hovered.is_none() || self.reduced_motion {
                    1.0
                } else {
                    state.since.elapsed().as_secs_f32() / LIFT_SECS
                };
                if t < 1.0 {
                    window.request_animation_frame();
                }
                (ease_out_cubic(t), state)
            })
        });
        if range.is_empty() {
            return Vec::new();
        }
        let first = range.start;
        let request = LazyCells {
            range,
            pointer: hovered.map(|cell| (cell, lift)),
        };
        let mut cells = (self.build)(request, window, cx);
        for (offset, cell) in cells.iter_mut().enumerate() {
            let area = self.grid.area(first + offset);
            cell.prepaint_as_root(
                bounds.origin + point(px(area.x), px(area.y)),
                size(
                    AvailableSpace::Definite(px(area.w)),
                    AvailableSpace::Definite(px(area.h)),
                ),
                window,
                cx,
            );
        }
        cells
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout: &mut (),
        cells: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for cell in cells {
            cell.paint(window, cx);
        }
    }
}

// =============================================================================
// Items, order and actions
// =============================================================================

/// Feed position plus an id hash: what a handler captures instead of cloning the item. The hash
/// rejects a position that has since been taken by another item, and doubles as the element id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ItemRef {
    ix: usize,
    key: u64,
}

impl ItemRef {
    fn new(ix: usize, item: &MediaItem) -> Self {
        let mut hasher = DefaultHasher::new();
        hasher.write(item.id.as_bytes());
        Self {
            ix,
            key: hasher.finish(),
        }
    }

    fn resolve(self, shell: &ZefluxAppShell) -> Option<MediaItem> {
        let FeedState::Loaded(items) = &shell.listen_feed else {
            return None;
        };
        items
            .get(self.ix)
            .filter(|item| Self::new(self.ix, item) == self)
            .cloned()
    }
}

/// Feed indices of the releases in display order; `sorted` stays empty for the feed's own order.
#[derive(Clone)]
struct ReleaseOrder {
    first: usize,
    sorted: Option<Rc<[usize]>>,
}

impl ReleaseOrder {
    fn new(items: &[MediaItem], first: usize, sort: FeedSort) -> Self {
        let releases = &items[first..];
        let sorted = match sort {
            FeedSort::Default => None,
            FeedSort::TitleAsc => Some(title_order(releases)),
            _ => Some(sort_media_indices_by_feed(releases, sort).into()),
        };
        Self { first, sorted }
    }

    fn feed_ix(&self, position: usize) -> Option<usize> {
        match &self.sorted {
            Some(order) => order.get(position).map(|ix| self.first + ix),
            None => Some(self.first + position),
        }
    }
}

/// Releases by title. Folding the case of every title costs more than building the page, so the
/// order is kept until a title changes; the other sorts are cheaper than checking for that.
fn title_order(releases: &[MediaItem]) -> Rc<[usize]> {
    thread_local! {
        static LAST: RefCell<Option<(u64, Rc<[usize]>)>> = const { RefCell::new(None) };
    }
    let mut hasher = DefaultHasher::new();
    for item in releases {
        item.title.hash(&mut hasher);
    }
    let key = hasher.finish();
    LAST.with_borrow_mut(|last| match last {
        Some((known, order)) if *known == key => Rc::clone(order),
        _ => {
            let order: Rc<[usize]> =
                sort_media_indices_by_feed(releases, FeedSort::TitleAsc).into();
            *last = Some((key, Rc::clone(&order)));
            order
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemAction {
    Play,
    Radio,
    Enqueue,
    Download,
    Menu,
}

impl ItemAction {
    const fn id(self) -> &'static str {
        match self {
            Self::Play => "listen-play",
            Self::Radio => "listen-radio",
            Self::Enqueue => "listen-queue",
            Self::Download => "listen-download",
            Self::Menu => "listen-menu",
        }
    }

    const fn icon(self) -> IconKind {
        match self {
            Self::Play => IconKind::Play,
            Self::Radio => IconKind::Radio,
            Self::Enqueue => IconKind::QueueAdd,
            Self::Download => IconKind::Download,
            Self::Menu => IconKind::More,
        }
    }

    const fn label(self, s: &UiStrings) -> &'static str {
        match self {
            Self::Play => s.tt_play,
            Self::Radio => s.start_radio,
            Self::Enqueue => s.tt_add_to_queue,
            Self::Download => s.download,
            Self::Menu => s.more_actions,
        }
    }

    fn run(
        self,
        shell: &mut ZefluxAppShell,
        item: ItemRef,
        position: Point<Pixels>,
        cx: &mut Context<ZefluxAppShell>,
    ) {
        let Some(item) = item.resolve(shell) else {
            return;
        };
        match self {
            Self::Play => {
                let mode = shell.mode_for_track_switch(PlaybackMode::AudioStudio);
                shell.play_item(item, mode, true, cx);
            }
            Self::Radio => shell.start_radio_for_item(&item, cx),
            Self::Enqueue => shell.enqueue_item(item, cx),
            Self::Download => shell.open_download_picker(item, cx),
            Self::Menu => {
                shell.open_context_menu(item, position, ContextMenuOrigin::General, None, cx);
            }
        }
    }
}

/// Click plays the item, right-click opens its context menu.
fn playable<E: StatefulInteractiveElement + Styled>(
    element: E,
    item: ItemRef,
    cx: &mut Context<ZefluxAppShell>,
) -> E {
    element
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |shell, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                ItemAction::Menu.run(shell, item, ev.position, cx);
            }),
        )
        .on_click(cx.listener(move |shell, ev: &ClickEvent, _, cx| {
            ItemAction::Play.run(shell, item, ev.position(), cx);
        }))
}

// =============================================================================
// Measured text
// =============================================================================

#[derive(Clone, Copy)]
struct TypeStyle {
    px: f32,
    line_h: f32,
    weight: FontWeight,
}

impl TypeStyle {
    const fn new(px: f32, line_h: f32, weight: FontWeight) -> Self {
        Self { px, line_h, weight }
    }
}

const ROW_TITLE: TypeStyle = TypeStyle::new(14.0, 20.0, FontWeight::MEDIUM);
const TILE_TITLE: TypeStyle = TypeStyle::new(14.0, 19.0, FontWeight::MEDIUM);
const ARTIST: TypeStyle = TypeStyle::new(12.5, 18.0, FontWeight::NORMAL);
const LEAD_ARTIST: TypeStyle = TypeStyle::new(16.0, 22.0, FontWeight::NORMAL);

/// Text cut into lines that are known to fit, so nothing downstream needs to clip them.
#[derive(Clone)]
struct FittedText {
    lines: SmallVec<[SharedString; 3]>,
    clipped: bool,
}

fn is_ideograph(ch: char) -> bool {
    matches!(ch as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF)
}

/// Greedy breaks of `text` into at most `max_lines` ranges, where `advance(ix)` is the pen
/// position before byte `ix`. The last range runs to the end; the flag tells if it overflows.
fn break_lines(
    text: &str,
    width: f32,
    max_lines: usize,
    advance: impl Fn(usize) -> f32,
) -> (SmallVec<[Range<usize>; 3]>, bool) {
    let mut lines = SmallVec::new();
    let mut start = 0;
    loop {
        let origin = advance(start);
        let overflows = advance(text.len()) - origin > width;
        if !overflows || lines.len() + 1 >= max_lines {
            lines.push(start..text.len());
            return (lines, overflows);
        }
        let mut word = None;
        let mut glyph = None;
        let mut prev: Option<char> = None;
        for (offset, ch) in text[start..].char_indices() {
            let ix = start + offset;
            if let Some(before) = prev {
                let line_end = if before == ' ' { ix - 1 } else { ix };
                if advance(line_end) - origin > width {
                    break;
                }
                if before == ' ' || (is_ideograph(before) && is_ideograph(ch)) {
                    word = Some(ix);
                }
                if !matches!(ch as u32, 0x0300..=0x036F) {
                    glyph = Some(ix);
                }
            }
            prev = Some(ch);
        }
        let first_char = text[start..].chars().next().map_or(1, char::len_utf8);
        let next = word.or(glyph).unwrap_or(start + first_char);
        lines.push(start..next);
        start = next;
    }
}

/// Fits text to a width in the font the page inherits.
struct Typesetter<'a> {
    window: &'a Window,
    font: Font,
}

impl<'a> Typesetter<'a> {
    fn new(window: &'a Window) -> Self {
        Self {
            window,
            font: window.text_style().font(),
        }
    }

    /// The same font with digits of equal width.
    fn tabular(&self) -> Font {
        static TABULAR: LazyLock<FontFeatures> =
            LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
        Font {
            features: TABULAR.clone(),
            ..self.font.clone()
        }
    }

    fn shape(&self, text: &str, style: TypeStyle) -> Arc<LineLayout> {
        let run = TextRun {
            len: text.len(),
            font: Font {
                weight: style.weight,
                ..self.font.clone()
            },
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        self.window
            .text_system()
            .layout_line(text, px(style.px), &[run], None)
    }

    /// `text` in at most `max_lines` lines of `width`, ending in `…` when more follows, with
    /// `tail` kept whole behind the last line.
    fn fit(
        &self,
        text: &str,
        tail: &str,
        width: f32,
        max_lines: usize,
        style: TypeStyle,
    ) -> FittedText {
        thread_local! {
            /// Results by input, so a repaint only measures text it has not shown yet.
            static FITTED: RefCell<HashMap<u64, FittedText>> = RefCell::default();
        }
        /// Several screens of text; a resize fills it with widths that never come back.
        const CAPACITY: usize = 512;

        let mut hasher = DefaultHasher::new();
        (text, tail, max_lines, &self.font).hash(&mut hasher);
        [width, style.px, style.weight.0]
            .map(f32::to_bits)
            .hash(&mut hasher);
        let key = hasher.finish();
        if let Some(fitted) = FITTED.with_borrow(|memo| memo.get(&key).cloned()) {
            return fitted;
        }
        let fitted = self.measure(text, tail, width, max_lines, style);
        FITTED.with_borrow_mut(|memo| {
            if memo.len() >= CAPACITY {
                memo.clear();
            }
            memo.insert(key, fitted.clone());
        });
        fitted
    }

    /// GPUI's own wrapper knows no letters above U+024F and splits Vietnamese words at their
    /// toned vowels, so lines are broken here from the shaped glyph positions.
    fn measure(
        &self,
        text: &str,
        tail: &str,
        width: f32,
        max_lines: usize,
        style: TypeStyle,
    ) -> FittedText {
        let text = sanitize_ui_text(text);
        if text.is_empty() {
            return FittedText {
                lines: SmallVec::new(),
                clipped: false,
            };
        }
        let width = if tail.is_empty() {
            width
        } else {
            width - f32::from(self.shape(tail, style).width)
        };
        let shaped = self.shape(&text, style);
        let total = f32::from(shaped.width);
        let stops: SmallVec<[(usize, f32); 96]> = shaped
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| (glyph.index, f32::from(glyph.position.x)))
            .collect();
        let left_to_right = stops.is_sorted_by(|a, b| a.0 <= b.0 && a.1 <= b.1);
        let advance = |ix: usize| {
            if left_to_right {
                stops
                    .get(stops.partition_point(|stop| stop.0 < ix))
                    .map_or(total, |stop| stop.1)
            } else {
                // Bidirectional text is painted out of order; an even spread is close enough.
                total * ix as f32 / text.len() as f32
            }
        };
        let (ranges, clipped) = break_lines(&text, width, max_lines, advance);
        let last = ranges.len() - 1;
        let lines = ranges
            .into_iter()
            .enumerate()
            .map(|(ix, range)| {
                let line = &text[range.clone()];
                if ix < last {
                    return SharedString::from(line.trim().to_owned());
                }
                if !clipped {
                    return format!("{}{tail}", line.trim()).into();
                }
                let origin = advance(range.start);
                let limit = origin + width - f32::from(self.shape("…", style).width);
                let fits = line
                    .char_indices()
                    .take_while(|(at, ch)| advance(range.start + at + ch.len_utf8()) <= limit)
                    .count();
                format!("{}{tail}", clean_clamp(line, fits.max(2))).into()
            })
            .collect();
        FittedText { lines, clipped }
    }

    /// Largest of `steps` whose lines fit; the smallest one ends in `…` if even that is short.
    fn fit_title(&self, text: &str, width: f32, steps: &[(f32, usize)]) -> (TypeStyle, FittedText) {
        let mut steps = steps.iter().copied();
        let (mut font_px, mut lines) = steps.next().unwrap_or((28.0, 2));
        loop {
            let style = TypeStyle::new(font_px, (font_px * 1.22).round(), FontWeight::LIGHT);
            let fitted = self.fit(text, "", width, lines, style);
            match steps.next() {
                Some(smaller) if fitted.clipped => (font_px, lines) = smaller,
                _ => return (style, fitted),
            }
        }
    }
}

/// Column of already fitted lines.
fn text_lines(text: FittedText, style: TypeStyle, color: Hsla) -> Div {
    div()
        .flex()
        .flex_col()
        .whitespace_nowrap()
        .text_size(px(style.px))
        .line_height(px(style.line_h))
        .font_weight(style.weight)
        .text_color(color)
        .children(text.lines)
}

// =============================================================================
// Shared pieces
// =============================================================================

/// Colours of a cell, which sits either on the page or on the dark artwork wash.
#[derive(Clone, Copy)]
struct Tones {
    title: Hsla,
    /// Artists, durations and resting icons: at least 4.5:1 on every surface below.
    quiet: Hsla,
    line: Hsla,
    plate: Hsla,
    hover: Hsla,
    press: Hsla,
    /// Hairline that keeps artwork readable where it matches the surface behind it.
    edge: Hsla,
}

impl Tones {
    fn page(palette: &ZefluxPalette) -> Self {
        Self {
            title: palette.text_primary,
            quiet: lerp_hsla_via_rgba(palette.text_muted, palette.text_secondary, 0.4),
            line: palette.border_hairline,
            plate: palette.plate,
            hover: palette.plate.opacity(0.72),
            press: palette.border_strong,
            edge: palette.text_primary.opacity(0.10),
        }
    }

    fn wash() -> Self {
        Self {
            title: rgb(0xfdfcfc).into(),
            quiet: rgba(0xfdfcfcd9).into(),
            line: rgba(0xfdfcfc26).into(),
            plate: rgba(0xfdfcfc26).into(),
            hover: rgba(0xfdfcfc1c).into(),
            press: rgba(0xfdfcfc2e).into(),
            edge: rgba(0xfdfcfc1f).into(),
        }
    }
}

/// Everything a cell builder shares across its cells.
struct CellCx<'a> {
    shell: &'a ZefluxAppShell,
    strings: &'a UiStrings,
    palette: ZefluxPalette,
    tones: Tones,
    type_: Typesetter<'a>,
}

impl CellCx<'_> {
    fn is_current(&self, item: &MediaItem) -> bool {
        self.shell
            .current_item
            .as_ref()
            .is_some_and(|current| current.id == item.id)
    }

    fn action(
        &self,
        action: ItemAction,
        item: ItemRef,
        side: f32,
        tones: &Tones,
        cx: &mut Context<ZefluxAppShell>,
    ) -> Stateful<Div> {
        let label = action.label(self.strings);
        let palette = self.palette;
        let press = tones.press;
        div()
            .id((action.id(), item.key))
            .flex_none()
            .w(px(side))
            .h(px(side))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |st| st.bg(press))
            .tooltip(move |_, cx| zeflux_tooltip(label, None, palette, cx))
            .on_click(cx.listener(move |shell, ev: &ClickEvent, _, cx| {
                cx.stop_propagation();
                action.run(shell, item, ev.position(), cx);
            }))
            .child(render_icon(
                action.icon(),
                px((side * 0.42).max(13.0).round()),
                tones.quiet,
            ))
    }

    /// The live meter on a dark chip in the corner of a large cover.
    fn live_chip(&self) -> Div {
        div()
            .absolute()
            .left(px(10.0))
            .bottom(px(10.0))
            .h(px(28.0))
            .px(px(10.0))
            .rounded_full()
            .bg(rgba(MARKER_SHADE))
            .flex()
            .items_center()
            .child(self.live_meter())
    }

    /// Marks the current track: four bars of its waveform around the playhead, lit while it plays.
    fn live_meter(&self) -> impl IntoElement {
        const BAR: f32 = 3.0;
        const STEP: f32 = 5.0;
        let progress = self.shell.snapshot.position_sec / self.shell.effective_duration_sec();
        let levels = meter_levels(&self.shell.effective_peaks(), progress as f32);
        let color: Hsla = if self.shell.snapshot.is_playing {
            self.palette.spark_ember
        } else {
            rgb(0xfdfcfc).into()
        };
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let full = f32::from(bounds.size.height);
                for (ix, level) in levels.into_iter().enumerate() {
                    let h = (full * level).round().max(BAR);
                    let bar = Bounds::new(
                        bounds.origin + point(px(ix as f32 * STEP), px(full - h)),
                        size(px(BAR), px(h)),
                    );
                    window.paint_quad(fill(bar, color).corner_radii(px(BAR * 0.5)));
                }
            },
        )
        .w(px(STEP * 3.0 + BAR))
        .h(px(16.0))
    }
}

/// Four points of a track's waveform around `progress`, stretched over the contrast of that
/// passage. The spectrum analyser sleeps away from the Stage, so the marker reads this instead.
fn meter_levels(peaks: &[f32], progress: f32) -> [f32; 4] {
    let last = peaks.len().saturating_sub(1);
    if last < 4 || !progress.is_finite() {
        return [0.45, 0.95, 0.7, 0.35];
    }
    let at = progress.clamp(0.0, 1.0) * last as f32;
    let near = &peaks[(at as usize).saturating_sub(6)..(at as usize + 7).min(peaks.len())];
    let low = near.iter().copied().fold(f32::MAX, f32::min);
    let high = near.iter().copied().fold(f32::MIN, f32::max);
    [-1.5, -0.5, 0.5, 1.5].map(|offset: f32| {
        let x = (at + offset).clamp(0.0, last as f32);
        let ix = x as usize;
        let level = peaks[ix] + (peaks[(ix + 1).min(last)] - peaks[ix]) * x.fract();
        0.3 + 0.7 * ((level - low) / (high - low).max(0.05)).clamp(0.0, 1.0)
    })
}

/// A square cover with a hairline edge, or a quiet plate with a note until its artwork is ready.
/// `overlays` are stacked on top.
fn cover(
    image: Option<Arc<RenderImage>>,
    side: f32,
    radius: f32,
    tones: &Tones,
    overlays: Vec<AnyElement>,
) -> AnyElement {
    let art = match image {
        Some(image) => img(image)
            .flex_none()
            .w(px(side))
            .h(px(side))
            .rounded(px(radius))
            .border_1()
            .border_color(tones.edge)
            .object_fit(ObjectFit::Fill)
            .into_any_element(),
        None => div()
            .flex_none()
            .w(px(side))
            .h(px(side))
            .rounded(px(radius))
            .bg(tones.plate)
            .flex()
            .items_center()
            .justify_center()
            .child(render_icon(
                IconKind::Music,
                px((side * 0.32).clamp(16.0, 40.0)),
                tones.quiet,
            ))
            .into_any_element(),
    };
    if overlays.is_empty() {
        return art;
    }
    div()
        .flex_none()
        .relative()
        .child(art)
        .children(overlays)
        .into_any_element()
}

/// Relative luminance (WCAG) of an sRGB colour.
fn relative_luminance([r, g, b]: [f32; 3]) -> f32 {
    let linear = |c: f32| {
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// Black needed over a surface of this luminance for quiet wash text to keep 4.5:1 on it, even
/// where a saturated surface lends the translucent text nothing in its darkest channels.
fn dim_for(luminance: f32) -> f32 {
    const MAX_LUMINANCE: f32 = 0.11;
    if luminance <= MAX_LUMINANCE {
        0.0
    } else {
        1.0 - (MAX_LUMINANCE / luminance).powf(1.0 / 2.2)
    }
}

/// How far to dim a wash. It is capped by luma, which underrates saturated colours, so this takes
/// the brightest luminance in the picture itself, once per picture.
fn wash_dim(wash: &RenderImage) -> f32 {
    /// The wash carries no detail finer than this many pixels.
    const STRIDE: usize = 16;
    thread_local! {
        static LAST: Cell<Option<(ImageId, f32)>> = const { Cell::new(None) };
    }
    if let Some((_, dim)) = LAST.get().filter(|(id, _)| *id == wash.id) {
        return dim;
    }
    let row_bytes = (wash.size(0).width.0.max(1) as usize) * 4;
    let peak = wash
        .as_bytes(0)
        .unwrap_or_default()
        .chunks_exact(row_bytes)
        .step_by(STRIDE)
        .flat_map(|row| row.as_chunks::<4>().0.iter().step_by(STRIDE))
        .map(|bgra| relative_luminance([bgra[2], bgra[1], bgra[0]].map(|c| f32::from(c) / 255.0)))
        .fold(0.0, f32::max);
    let dim = dim_for(peak);
    LAST.set(Some((wash.id, dim)));
    dim
}

// =============================================================================
// Page
// =============================================================================

/// Listen home: a spotlight on the first quick pick washed in its own artwork, the next picks
/// beside it, then the releases as a shelf of covers that runs on into an open track list.
pub fn render_listen_view(
    shell: &ZefluxAppShell,
    content_width: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let inner_w = inner_content_w(content_width);
    let pal = *palette;
    let view_w = content_width.max(320.0);
    let header_bg = sticky_header_bg(shell.atmosphere_t, shell.glass_t);
    let show_back_to_top = is_scrolled_past_top_threshold(&shell.listen_scroll);
    let listen_loading = matches!(shell.listen_feed, FeedState::Loading);
    let listen_sort = shell.listen_sort;
    let loading_phase = shell.loading_anim_phase;
    let reduced_motion = shell.is_reduced_motion();

    let body = match &shell.listen_feed {
        FeedState::Loading => render_listen_skeleton(
            &ListenLayout::new(inner_w, usize::MAX),
            loading_phase,
            reduced_motion,
            palette,
            shell.atmosphere_t,
        )
        .into_any_element(),
        FeedState::Error(err) => render_notice(
            s.unable_to_load_feed,
            Some((s.listen_error_hint, err.clone())),
            s.retry,
            palette,
            cx,
        )
        .into_any_element(),
        FeedState::Loaded(items) if items.is_empty() => {
            render_notice(s.listen_empty, None, s.refresh, palette, cx).into_any_element()
        }
        FeedState::Loaded(items) => {
            render_feed(shell, items, inner_w, &s, palette, cx).into_any_element()
        }
    };

    div()
        .w(px(view_w))
        .max_w_full()
        .h_full()
        .min_w_0()
        .min_h_0()
        .relative()
        .flex()
        .flex_col()
        .overflow_hidden()
        // 1. Pinned Compact Sticky Header (Clickable Title + Refresh Icon)
        .child(
            div()
                .w(px(view_w))
                .max_w_full()
                .min_w_0()
                .flex_none()
                .min_h(px(52.0))
                .px(px(28.0))
                .py(px(10.0))
                .bg(header_bg)
                .border_b_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .id("listen-sticky-title")
                        .flex_none()
                        .text_size(px(22.0))
                        .line_height(px(28.0))
                        .font_weight(FontWeight::LIGHT)
                        .text_color(palette.text_primary)
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|st| st.opacity(0.75))
                        .tooltip(move |_, cx| zeflux_tooltip(s.back_to_top, None, pal, cx))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.scroll_to_top(ScrollTarget::Listen, cx);
                        }))
                        .child(s.listen),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(render_sort_pill(
                            "listen-sort-pill",
                            feed_sort_label(listen_sort, &s),
                            listen_sort != FeedSort::Default,
                            false,
                            s.sort_label,
                            pal,
                            cx.listener(|shell, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                shell.toggle_sort_popover(SortMenuTarget::Listen, ev.position, cx);
                            }),
                        ))
                        .child(
                            div()
                                .id("listen-refresh-btn")
                                .flex_none()
                                .w(px(30.0))
                                .h(px(30.0))
                                .rounded_full()
                                .border_1()
                                .border_color(palette.border_hairline)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|st| st.bg(palette.plate))
                                .tooltip(move |_, cx| zeflux_tooltip(s.refresh, None, pal, cx))
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.refresh_listen_feed(cx);
                                }))
                                .child(if listen_loading {
                                    render_liquid_arc_spinner(
                                        13.0,
                                        1.6,
                                        palette.text_secondary,
                                        loading_phase,
                                        reduced_motion,
                                    )
                                    .into_any_element()
                                } else {
                                    render_icon(IconKind::Refresh, px(14.0), palette.text_secondary)
                                        .into_any_element()
                                }),
                        ),
                ),
        )
        // 2. Scrollable Listen Body
        .child(
            div()
                .id("listen-view-scroll")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&shell.listen_scroll)
                .on_scroll_wheel(cx.listener(|shell, _, _, cx| {
                    shell.check_infinite_scroll(cx);
                    shell.sync_back_to_top(ScrollTarget::Listen, cx);
                }))
                .child(
                    div()
                        .w(px(view_w))
                        .max_w_full()
                        .min_w_0()
                        .px(px(32.0))
                        .pt(px(20.0))
                        .pb(px(PAGE_FOOT))
                        .flex()
                        .flex_col()
                        .gap(px(20.0))
                        .when(shell.is_account_session_expired(), |col| {
                            col.child(super::render_session_expired_banner(
                                shell, "listen", palette, cx,
                            ))
                        })
                        .child(body),
                ),
        )
        // 3. Floating Frosted-Glass Back-to-Top (`↑`) Pill (strictly when scrolled > 320px)
        .when(show_back_to_top, |c| {
            c.child(render_back_to_top_pill(
                "listen-back-to-top",
                112.0,
                24.0,
                s.back_to_top,
                pal,
                shell.atmosphere_t,
                shell.glass_t,
                cx.listener(|shell, _, _, cx| {
                    shell.scroll_to_top(ScrollTarget::Listen, cx);
                }),
            ))
        })
}

/// Full-width notice for a feed that failed or came back empty, with the one way out of it.
/// `failure` is the localized advice and the raw error shown small below it.
fn render_notice(
    title: &'static str,
    failure: Option<(&'static str, String)>,
    action: &'static str,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let quiet = Tones::page(palette).quiet;
    div()
        .w_full()
        .min_w_0()
        .p(px(28.0))
        .rounded(px(BAND_RADIUS))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_col()
        .items_start()
        .child(
            div()
                .text_size(px(22.0))
                .line_height(px(30.0))
                .font_weight(FontWeight::LIGHT)
                .text_color(palette.text_primary)
                .child(title),
        )
        .when_some(failure, |card, (advice, error)| {
            card.child(
                div()
                    .mt(px(4.0))
                    .text_size(px(14.0))
                    .line_height(px(20.0))
                    .text_color(palette.text_secondary)
                    .child(advice),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .mt(px(8.0))
                    .text_size(px(12.0))
                    .line_height(px(17.0))
                    .text_color(quiet)
                    .child(error),
            )
        })
        .child(
            div()
                .id("listen-retry-btn")
                .mt(px(18.0))
                .h(px(36.0))
                .px(px(18.0))
                .rounded_full()
                .bg(palette.cta_fill)
                .text_color(palette.cta_text)
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(|st| st.opacity(0.88))
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.refresh_listen_feed(cx);
                }))
                .child(action),
        )
}

fn render_feed(
    shell: &ZefluxAppShell,
    items: &[MediaItem],
    inner_w: f32,
    s: &UiStrings,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let layout = ListenLayout::new(inner_w, items.len());
    let order = ReleaseOrder::new(items, layout.picks, shell.listen_sort);
    let releases = items.len() - layout.picks;
    let shelved = releases.min(layout.shelf.cols);
    let reduced_motion = shell.is_reduced_motion();
    let pal = *palette;
    let tones = Tones::page(palette);

    let spotlight = LazyGrid {
        id: "listen-spotlight",
        grid: CellGrid::spanning(inner_w, 1, 0.0).with_cell_h(layout.spotlight.h),
        cells: 1,
        overscan: 200.0,
        reduced_motion,
        build: Box::new(cx.processor(move |shell, _: LazyCells, window, cx| {
            build_spotlight(shell, &layout, pal, window, cx)
        })),
    };
    let shelf = (shelved > 0).then(|| {
        let order = order.clone();
        LazyGrid {
            id: "listen-shelf",
            grid: layout.shelf,
            cells: shelved,
            overscan: 200.0,
            reduced_motion,
            build: Box::new(cx.processor(move |shell, cells: LazyCells, window, cx| {
                let side = layout.shelf.cell_w;
                build_cells(
                    shell,
                    &cells,
                    pal,
                    tones,
                    window,
                    cx,
                    |ctx, items, cell, cx| {
                        let ix = order.feed_ix(cell)?;
                        let item = items.get(ix)?;
                        Some(render_tile(ctx, ix, item, side, cells.lift(cell), cx))
                    },
                )
            })),
        }
    });
    let tracks = (releases > shelved).then(|| {
        let look = RowLook {
            w: layout.tracks.cell_w,
            h: layout.tracks.cell_h,
            cover: ROW_COVER,
            cols: layout.tracks.cols,
        };
        LazyGrid {
            id: "listen-tracks",
            grid: layout.tracks,
            cells: releases - shelved,
            overscan: layout.tracks.cell_h,
            reduced_motion,
            build: Box::new(cx.processor(move |shell, cells: LazyCells, window, cx| {
                build_cells(
                    shell,
                    &cells,
                    pal,
                    tones,
                    window,
                    cx,
                    |ctx, items, cell, cx| {
                        let ix = order.feed_ix(shelved + cell)?;
                        let item = items.get(ix)?;
                        Some(render_row(ctx, look, cell, ix, item, cells.lift(cell), cx))
                    },
                )
            })),
        }
    });
    let heading = div()
        .text_size(px(18.0))
        .line_height(px(HEADING_H))
        .text_color(palette.text_primary)
        .child(s.releases);

    listen_sections(
        spotlight,
        shelf.map(|shelf| (heading.into_any_element(), shelf.into_any_element())),
        tracks.map(IntoElement::into_any_element),
    )
    .when(
        shell.listen_loading_more || shell.listen_continuation.is_some(),
        |col| {
            let loading = shell.listen_loading_more;
            col.child(
                div().w_full().pt(px(28.0)).flex().justify_center().child(
                    div()
                        .id("listen-load-more-pill")
                        .h(px(34.0))
                        .px(px(18.0))
                        .rounded_full()
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .text_size(px(12.5))
                        .text_color(palette.text_secondary)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .when(!loading, |b| {
                            b.cursor_pointer()
                                .hover(|st| st.bg(palette.plate))
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.load_more_listen_feed(cx);
                                }))
                        })
                        .when(loading, |b| {
                            b.child(render_liquid_arc_spinner(
                                13.0,
                                1.6,
                                palette.text_secondary,
                                shell.loading_anim_phase,
                                reduced_motion,
                            ))
                        })
                        .child(s.load_more),
                ),
            )
        },
    )
}

/// Build the requested cells of a grid from the loaded feed.
fn build_cells(
    shell: &ZefluxAppShell,
    cells: &LazyCells,
    palette: ZefluxPalette,
    tones: Tones,
    window: &Window,
    cx: &mut Context<ZefluxAppShell>,
    mut cell: impl FnMut(
        &CellCx,
        &[MediaItem],
        usize,
        &mut Context<ZefluxAppShell>,
    ) -> Option<AnyElement>,
) -> Vec<AnyElement> {
    let FeedState::Loaded(items) = &shell.listen_feed else {
        return Vec::new();
    };
    let strings = shell.strings();
    let ctx = CellCx {
        shell,
        strings: &strings,
        palette,
        tones,
        type_: Typesetter::new(window),
    };
    cells
        .range
        .clone()
        .map_while(|ix| cell(&ctx, items, ix, cx))
        .collect()
}

#[derive(Clone, Copy)]
struct RowLook {
    w: f32,
    h: f32,
    cover: f32,
    cols: usize,
}

/// One open row: cover, title over artist, duration. Under the pointer radio, queue and download
/// replace the duration; the menu button beside them never hides, so every action can be found
/// without hovering. Rows too narrow for that column carry the duration in the artist line.
fn render_row(
    ctx: &CellCx,
    look: RowLook,
    cell: usize,
    ix: usize,
    item: &MediaItem,
    lift: Option<f32>,
    cx: &mut Context<ZefluxAppShell>,
) -> AnyElement {
    let target = ItemRef::new(ix, item);
    let tones = ctx.tones;
    let current = ctx.is_current(item);
    let url = ZefluxAppShell::effective_thumbnail_url(item);
    let duration = (item.duration_sec.is_finite() && item.duration_sec > 0.0)
        .then(|| format_duration(item.duration_sec));

    let full = look.w >= 330.0;
    let trailing_w = if full {
        TRAILING_W + 8.0
    } else if look.w >= 260.0 {
        ROW_BUTTON + 8.0
    } else {
        0.0
    };
    let text_w = (look.w - look.cover - ROW_GAP - trailing_w).max(24.0);
    let title = ctx.type_.fit(&item.title, "", text_w, 1, ROW_TITLE);
    let tail = duration
        .as_ref()
        .filter(|_| !full)
        .map(|duration| format!(" · {duration}"));
    let artist = ctx.type_.fit(
        &item.channel,
        tail.as_deref().unwrap_or_default(),
        text_w,
        1,
        ARTIST,
    );

    let backing = |color: Hsla| {
        div()
            .absolute()
            .left(px(-10.0))
            .right(px(-10.0))
            .top(px(3.0))
            .bottom(px(3.0))
            .rounded(px(TILE_RADIUS))
            .bg(color)
    };
    let veil = |shade: u32| {
        div()
            .absolute()
            .inset_0()
            .rounded(px(ROW_RADIUS))
            .bg(rgba(shade))
            .flex()
            .items_center()
            .justify_center()
    };
    let overlays = match lift {
        _ if current => vec![veil(MARKER_SHADE)
            .child(ctx.live_meter())
            .into_any_element()],
        Some(lift) => vec![veil(0x0b0a09a8)
            .opacity(0.0)
            .group_hover(CELL_GROUP, move |st| st.opacity(lift))
            .child(render_icon(IconKind::Play, px(18.0), rgb(0xfdfcfc).into()))
            .into_any_element()],
        None => Vec::new(),
    };

    let root = div()
        .id(("listen-item", target.key))
        .group(CELL_GROUP)
        .relative()
        .w(px(look.w))
        .h(px(look.h))
        .flex()
        .flex_row()
        .items_center();
    playable(root, target, cx)
        .when(cell >= look.cols, |row| {
            row.child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(look.cover + ROW_GAP))
                    .right_0()
                    .h(px(1.0))
                    .bg(tones.line),
            )
        })
        .when(current, |row| row.child(backing(tones.plate)))
        .when_some(lift.filter(|_| !current), |row, lift| {
            row.child(
                backing(tones.hover)
                    .opacity(0.0)
                    .group_hover(CELL_GROUP, move |st| st.opacity(lift)),
            )
        })
        .child(cover(
            ctx.shell.thumbnail_square(url.as_deref()),
            look.cover,
            ROW_RADIUS,
            &tones,
            overlays,
        ))
        .child(
            div()
                .flex_none()
                .w(px(text_w))
                .ml(px(ROW_GAP))
                .mr_auto()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .child(text_lines(title, ROW_TITLE, tones.title))
                .child(text_lines(artist, ARTIST, tones.quiet)),
        )
        .when_some(duration.filter(|_| full), |row, duration| {
            row.child(
                div()
                    .flex_none()
                    .mr(px(8.0))
                    .whitespace_nowrap()
                    .font(ctx.type_.tabular())
                    .text_size(px(ARTIST.px))
                    .line_height(px(ARTIST.line_h))
                    .text_color(tones.quiet)
                    .when(lift.is_some(), |d| {
                        d.group_hover(CELL_GROUP, |st| st.opacity(0.0))
                    })
                    .child(duration),
            )
        })
        .when(trailing_w > 0.0, |row| {
            row.child(ctx.action(ItemAction::Menu, target, ROW_BUTTON, &tones, cx))
        })
        .when_some(lift.filter(|_| full), |row, lift| {
            row.child(
                div()
                    .absolute()
                    .top_0()
                    .right(px(ROW_BUTTON))
                    .h_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .opacity(0.0)
                    .group_hover(CELL_GROUP, move |st| st.opacity(lift))
                    .children(
                        [ItemAction::Radio, ItemAction::Enqueue, ItemAction::Download]
                            .map(|action| ctx.action(action, target, ROW_BUTTON, &tones, cx)),
                    ),
            )
        })
        .into_any_element()
}

/// One frameless shelf cover with its title and artist. The pointer brings up the play button and
/// the same quick actions the track rows carry.
fn render_tile(
    ctx: &CellCx,
    ix: usize,
    item: &MediaItem,
    side: f32,
    lift: Option<f32>,
    cx: &mut Context<ZefluxAppShell>,
) -> AnyElement {
    let target = ItemRef::new(ix, item);
    let url = ZefluxAppShell::effective_thumbnail_url(item);
    let art = ctx
        .shell
        .cover_art(url.as_deref(), ArtKind::Tile)
        .or_else(|| ctx.shell.thumbnail_square(url.as_deref()));
    let title = ctx.type_.fit(&item.title, "", side, 2, TILE_TITLE);
    let artist = ctx.type_.fit(&item.channel, "", side, 1, ARTIST);
    let hover = lift.map(|lift| render_tile_hover(ctx, target, lift, cx).into_any_element());
    let live = ctx
        .is_current(item)
        .then(|| ctx.live_chip().into_any_element());

    let root = div()
        .id(("listen-item", target.key))
        .group(CELL_GROUP)
        .relative()
        .w(px(side))
        .flex()
        .flex_col();
    playable(root, target, cx)
        .child(cover(
            art,
            side,
            TILE_RADIUS,
            &ctx.tones,
            hover.into_iter().chain(live).collect(),
        ))
        .child(text_lines(title, TILE_TITLE, ctx.tones.title).mt(px(10.0)))
        .child(text_lines(artist, ARTIST, ctx.tones.quiet).mt(px(2.0)))
        .into_any_element()
}

fn render_tile_hover(
    ctx: &CellCx,
    target: ItemRef,
    lift: f32,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let tones = Tones::wash();
    div()
        .absolute()
        .inset_0()
        .rounded(px(TILE_RADIUS))
        .bg(linear_gradient(
            180.0,
            linear_color_stop(rgba(0x0b0a0933), 0.0),
            linear_color_stop(rgba(0x0b0a0999), 1.0),
        ))
        .opacity(0.0)
        .group_hover(CELL_GROUP, move |st| st.opacity(lift))
        .child(
            div()
                .absolute()
                .top(px(8.0))
                .right(px(8.0))
                .p(px(3.0))
                .rounded_full()
                .bg(rgba(0x0b0a09c4))
                .border_1()
                .border_color(rgba(0xffffff2c))
                .flex()
                .flex_row()
                .gap(px(2.0))
                .children(
                    [ItemAction::Radio, ItemAction::Enqueue, ItemAction::Download]
                        .map(|action| ctx.action(action, target, 26.0, &tones, cx)),
                ),
        )
        .child(
            div()
                .absolute()
                .right(px(10.0))
                .bottom(px(2.0 + 8.0 * lift))
                .w(px(44.0))
                .h(px(44.0))
                .rounded_full()
                .bg(rgb(0xfdfcfc))
                .flex()
                .items_center()
                .justify_center()
                .child(render_icon(IconKind::Play, px(18.0), rgb(0x0b0a09).into())),
        )
}

/// The facts the feed really carries about an item: length and views.
fn meta_line(item: &MediaItem, s: &UiStrings) -> Option<String> {
    let duration = (item.duration_sec.is_finite() && item.duration_sec > 0.0)
        .then(|| format_duration(item.duration_sec));
    let views = item
        .view_count
        .filter(|views| *views > 0)
        .map(|views| format!("{} {}", format_views(views), s.views_unit));
    match (duration, views) {
        (Some(duration), Some(views)) => Some(format!("{duration} · {views}")),
        (duration, views) => duration.or(views),
    }
}

/// The band that opens the page. The first pick's artwork colours the whole surface; its sharp
/// cover, title and actions lead, and the next picks follow as a compact list on the same wash.
fn build_spotlight(
    shell: &ZefluxAppShell,
    layout: &ListenLayout,
    palette: ZefluxPalette,
    window: &Window,
    cx: &mut Context<ZefluxAppShell>,
) -> Vec<AnyElement> {
    let FeedState::Loaded(items) = &shell.listen_feed else {
        return Vec::new();
    };
    let Some(item) = items.first() else {
        return Vec::new();
    };
    let spot = layout.spotlight;
    let next_picks = layout.picks - 1;
    let s = shell.strings();
    let tones = Tones::wash();
    let ctx = CellCx {
        shell,
        strings: &s,
        palette,
        tones,
        type_: Typesetter::new(window),
    };
    let target = ItemRef::new(0, item);
    let url = ZefluxAppShell::effective_thumbnail_url(item);
    let wash = shell.ambient_backdrop(url.as_deref());
    let art = shell
        .cover_art(url.as_deref(), ArtKind::Stage)
        .or_else(|| shell.thumbnail_square(url.as_deref()));

    let own_actions_row = spot.actions.x == spot.cover.x;
    let pill_pad = if spot.actions.w < 300.0 { 14.0 } else { 18.0 };
    let (title_style, title) = ctx
        .type_
        .fit_title(&item.title, spot.copy.w, spot.title_steps);
    let artist = ctx
        .type_
        .fit(&item.channel, "", spot.copy.w, 1, LEAD_ARTIST);
    let live = ctx
        .is_current(item)
        .then(|| ctx.live_chip().into_any_element());

    let lead = Area::new(
        0.0,
        0.0,
        if next_picks > 0 && spot.rule.w <= 1.0 {
            spot.rule.x
        } else {
            spot.actions.x + spot.actions.w
        },
        if next_picks > 0 && spot.rule.h <= 1.0 {
            spot.rule.y
        } else {
            spot.h
        },
    );

    let band = div()
        .relative()
        .size_full()
        .rounded(px(BAND_RADIUS))
        .map(|band| match wash {
            Some((image, _)) => {
                let dim = wash_dim(&image);
                band.child(
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .rounded(px(BAND_RADIUS))
                        .object_fit(ObjectFit::Fill),
                )
                .when(dim > 0.0, |band| {
                    band.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(BAND_RADIUS))
                            .bg(gpui::black().opacity(dim)),
                    )
                })
            }
            None => band.bg(rgb(BAND_BG)),
        })
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(BAND_RADIUS))
                .border_1()
                .border_color(tones.edge),
        )
        .child(playable(
            lead.div().id(("listen-item", target.key)),
            target,
            cx,
        ))
        .child(spot.cover.div().child(cover(
            art,
            spot.cover.w,
            COVER_RADIUS,
            &tones,
            live.into_iter().collect(),
        )))
        .child(
            spot.copy
                .div()
                .flex()
                .flex_col()
                .map(|copy| {
                    if own_actions_row {
                        copy.justify_center()
                    } else {
                        copy.justify_end()
                    }
                })
                .child(text_lines(title, title_style, tones.title))
                .child(text_lines(artist, LEAD_ARTIST, tones.title).mt(px(8.0)))
                .when_some(meta_line(item, &s), |copy, meta| {
                    copy.child(
                        div()
                            .mt(px(3.0))
                            .whitespace_nowrap()
                            .font(ctx.type_.tabular())
                            .text_size(px(13.0))
                            .line_height(px(18.0))
                            .text_color(tones.quiet)
                            .child(meta),
                    )
                }),
        )
        .child(
            spot.actions
                .div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(render_spotlight_pill(
                    &ctx,
                    ItemAction::Play,
                    target,
                    s.tt_play,
                    pill_pad,
                    cx,
                ))
                .child(render_spotlight_pill(
                    &ctx,
                    ItemAction::Radio,
                    target,
                    s.radio,
                    pill_pad,
                    cx,
                ))
                .children([ItemAction::Enqueue, ItemAction::Download].map(|action| {
                    ctx.action(action, target, 40.0, &tones, cx)
                        .border_1()
                        .border_color(tones.press)
                })),
        );

    let band = if next_picks == 0 {
        band
    } else {
        let look = RowLook {
            w: spot.picks_grid.cell_w,
            h: spot.picks_grid.cell_h,
            cover: spot.pick_cover,
            cols: spot.picks_grid.cols,
        };
        band.child(spot.rule.div().bg(tones.line))
            .child(
                spot.heading
                    .div()
                    .text_size(px(13.0))
                    .line_height(px(20.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tones.quiet)
                    .child(s.quick_picks),
            )
            .child(spot.picks.div().child(LazyGrid {
                id: "listen-picks",
                grid: spot.picks_grid,
                cells: next_picks,
                overscan: 0.0,
                reduced_motion: shell.is_reduced_motion(),
                build: Box::new(cx.processor(move |shell, cells: LazyCells, window, cx| {
                    build_cells(
                        shell,
                        &cells,
                        palette,
                        Tones::wash(),
                        window,
                        cx,
                        |ctx, items, cell, cx| {
                            let ix = cell + 1;
                            let item = items.get(ix)?;
                            let lift = cells.lift(cell);
                            Some(render_row(ctx, look, cell, ix, item, lift, cx))
                        },
                    )
                })),
            }))
    };
    vec![band.into_any_element()]
}

/// Labelled 40px action on the wash: solid for playing, outlined otherwise.
fn render_spotlight_pill(
    ctx: &CellCx,
    action: ItemAction,
    target: ItemRef,
    label: &'static str,
    pad: f32,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let solid = action == ItemAction::Play;
    let tones = ctx.tones;
    let ink: Hsla = if solid {
        rgb(0x0b0a09).into()
    } else {
        tones.title
    };
    div()
        .id((action.id(), target.key))
        .flex_none()
        .h(px(40.0))
        .px(px(pad))
        .rounded_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .whitespace_nowrap()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .cursor_pointer()
        .map(|pill| {
            if solid {
                pill.bg(rgb(0xfdfcfc)).hover(|st| st.opacity(0.88))
            } else {
                pill.border_1()
                    .border_color(tones.press)
                    .hover(move |st| st.bg(tones.press))
            }
        })
        .on_click(cx.listener(move |shell, ev: &ClickEvent, _, cx| {
            cx.stop_propagation();
            action.run(shell, target, ev.position(), cx);
        }))
        .child(render_icon(action.icon(), px(15.0), ink))
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Rgba;

    /// Broken lines of `text` under a fixed pitch of 10px per character.
    fn broken(text: &str, width: f32, max_lines: usize) -> (Vec<&str>, bool) {
        let (ranges, overflows) = break_lines(text, width, max_lines, |ix| {
            text[..ix].chars().count() as f32 * 10.0
        });
        assert_eq!(ranges.first().map(|range| range.start), Some(0));
        assert_eq!(ranges.last().map(|range| range.end), Some(text.len()));
        assert!(ranges.windows(2).all(|pair| pair[0].end == pair[1].start));
        let lines = ranges.into_iter().map(|range| text[range].trim());
        (lines.collect(), overflows)
    }

    #[test]
    fn title_lines_never_split_a_vietnamese_word() {
        let text = "NGƯỜI TÌNH MÙA ĐÔNG VÀ HỘI CHỢ XÚC ĐỘNG";
        for width in (60..460).step_by(10) {
            let (lines, overflows) = broken(text, width as f32, 20);
            assert!(!overflows);
            assert_eq!(lines.join(" "), text, "width {width}");
            assert!(lines.iter().all(|line| line.chars().count() * 10 <= width));
        }
    }

    #[test]
    fn text_without_spaces_still_breaks_and_hostile_widths_terminate() {
        let (lines, _) = broken("夜に駆ける世界の終わりに", 50.0, 9);
        assert!(lines.iter().all(|line| line.chars().count() <= 5));
        let (lines, _) = broken("Donaudampfschifffahrt", 60.0, 9);
        assert_eq!(lines, ["Donaud", "ampfsc", "hifffa", "hrt"]);
        for width in [0.0, -8.0, f32::NAN] {
            assert!(broken("Lạc Trôi", width, 3).0.len() <= 3);
        }
    }

    #[test]
    fn band_areas_stay_inside_and_apart_at_every_width() {
        for w in (320..2400).step_by(3) {
            for items in [1, 2, 4, 5, 200] {
                let w = w as f32;
                let layout = ListenLayout::new(w, items);
                let spot = layout.spotlight;
                let next = layout.picks - 1;
                let inside = |area: Area| {
                    area.x >= 0.0
                        && area.y >= 0.0
                        && area.x + area.w <= w
                        && area.y + area.h <= spot.h
                };
                let ctx = format!("width {w}, {items} items");
                assert!(
                    inside(spot.cover) && inside(spot.copy) && inside(spot.actions),
                    "{ctx}"
                );
                assert!(spot.copy.x >= spot.cover.x + spot.cover.w, "{ctx}");
                // Play, Radio, queue and download take 273px in Vietnamese at their tightest.
                assert!(spot.actions.w >= 280.0, "{ctx}: actions {}", spot.actions.w);
                if next > 0 {
                    assert!(inside(spot.picks) && inside(spot.heading), "{ctx}");
                    assert!(spot.picks_grid.height(next) <= spot.picks.h, "{ctx}");
                    assert!(spot.pick_cover < spot.picks_grid.cell_h, "{ctx}");
                }
                for grid in [layout.shelf, layout.tracks] {
                    let last = grid.area(grid.cols - 1);
                    assert!(last.x + last.w <= w + 0.5, "{ctx}");
                }
            }
        }
    }

    #[test]
    fn lazy_range_is_whole_rows_of_what_is_visible() {
        let grid = CellGrid::spanning(900.0, 3, 40.0).with_cell_h(64.0);
        assert_eq!(grid.touching(0.0, 128.0, 200), 0..6);
        assert_eq!(grid.touching(63.0, 129.0, 200), 0..9);
        assert_eq!(grid.touching(64.0, 128.0, 200), 3..6);
        assert_eq!(grid.touching(-500.0, -1.0, 200), 0..0);
        assert_eq!(grid.touching(64.0 * 66.0, 1e9, 200), 198..200);
        assert!(grid.touching(1e6, 1e6 + 800.0, 200).is_empty());
        assert!(grid.touching(f32::NAN, f32::NAN, 200).is_empty());
        assert_eq!(grid.height(200), 67.0 * 64.0);
    }

    #[test]
    fn pointer_hits_cells_but_not_gutters() {
        let grid = CellGrid::spanning(640.0, 2, 40.0).with_cell_h(64.0);
        assert_eq!(grid.cell_at(10.0, 70.0, 5), Some(2));
        assert_eq!(grid.cell_at(320.0, 10.0, 5), None);
        assert_eq!(grid.cell_at(345.0, 10.0, 5), Some(1));
        assert_eq!(grid.cell_at(345.0, 130.0, 5), None);
    }

    #[test]
    fn sorting_reorders_releases_and_leaves_the_picks_alone() {
        let items: Vec<MediaItem> = ["Z pick", "Y pick", "Mưa", "Anh", "Biển"]
            .iter()
            .enumerate()
            .map(|(ix, title)| MediaItem::from_youtube(format!("id{ix}"), *title, "c"))
            .collect();
        let shown = |sort| {
            let order = ReleaseOrder::new(&items, 2, sort);
            (0..3)
                .filter_map(|at| order.feed_ix(at))
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(FeedSort::Default), [2, 3, 4]);
        assert_eq!(shown(FeedSort::TitleAsc), [3, 4, 2]);
    }

    fn contrast(text: Hsla, surface: [f32; 3]) -> f32 {
        let ink = Rgba::from(text);
        let over = [ink.r, ink.g, ink.b];
        let mixed = std::array::from_fn(|i| surface[i] + (over[i] - surface[i]) * ink.a);
        let (a, b) = (relative_luminance(mixed), relative_luminance(surface));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn quiet_text_keeps_aa_contrast_on_every_surface() {
        let glass = ZefluxPalette::dark_glass();
        for palette in [
            ZefluxPalette::editorial_light(),
            ZefluxPalette::obsidian_cinema(),
            glass,
        ] {
            let quiet = Tones::page(&palette).quiet;
            for surface in [palette.canvas, palette.panel, palette.plate] {
                let surface = Rgba::from(surface);
                let ratio = contrast(quiet, [surface.r, surface.g, surface.b]);
                assert!(ratio >= 4.5, "{ratio}");
            }
        }
        // Every hue at the brightest luma a wash can reach.
        for step in 0..72 {
            let hue = Rgba::from(gpui::hsla(step as f32 / 72.0, 1.0, 0.5, 1.0));
            let luma = 0.299 * hue.r + 0.587 * hue.g + 0.114 * hue.b;
            let wash = [hue.r, hue.g, hue.b].map(|c| (c * 0.34 / luma).min(1.0));
            let kept = 1.0 - dim_for(relative_luminance(wash));
            let ratio = contrast(Tones::wash().quiet, wash.map(|c| c * kept));
            assert!(ratio >= 4.5, "hue {step}: {ratio}");
        }
    }
}
