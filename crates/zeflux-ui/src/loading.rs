use crate::icons::{render_icon, IconKind};
use crate::motion::ease_out_cubic;
use crate::views::{
    grid_16_9_thumb_height,
    listen::{
        listen_sections, Area, ListenLayout, BAND_BG, BAND_RADIUS, COVER_RADIUS, ROW_COVER,
        ROW_GAP, ROW_RADIUS, TILE_RADIUS,
    },
};
use gpui::{
    canvas, div, fill, img, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, rgba,
    size, BoxShadow, Bounds, ContentMask, Corners, FontWeight, Hsla, ObjectFit, PathBuilder,
    Pixels, RenderImage, Rgba, Window,
};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use std::time::Instant;
use zeflux_core::ZefluxPalette;

/// Semantic tone for brief completion / error / informational frosted glass toasts (#414).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Success,
    Error,
    Info,
}

/// Refined frosted glass status toast (strictly for brief completion confirmations & real errors,
/// NEVER for `"Loading…"` status spam) (#414).
#[derive(Clone, Debug)]
pub struct StatusNotice {
    pub kind: NoticeKind,
    pub message: String,
    pub created_at: Instant,
}

impl StatusNotice {
    pub fn new(kind: NoticeKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            created_at: Instant::now(),
        }
    }

    pub fn success(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Success, message)
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Error, message)
    }

    pub fn info(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Info, message)
    }
}

/// Pure cubic-eased indeterminate comet segment `(start_norm, end_norm)` across `[0.0, 1.0]`
/// for the Linear/Apple-style `2px` top-edge luminous progress bar (#414).
#[inline]
pub fn compute_indeterminate_comet(phase: f32) -> (f32, f32) {
    let t = phase.rem_euclid(1.0);
    // Head accelerates early and coasts to the right edge; tail catches up smoothly.
    let head = ease_out_cubic((t * 1.28).clamp(0.0, 1.0));
    let tail_raw = ((t - 0.24) / 0.76).clamp(0.0, 1.0);
    let tail = tail_raw * tail_raw * (3.0 - 2.0 * tail_raw);
    let start = tail.min(head);
    let end = head.max((start + 0.06).min(1.0));
    (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0))
}

/// Pure variable-arc-sweep `(start_rad, sweep_rad)` for the Apple/macOS tapered Liquid Arc Ring (#414, #427).
/// Seamlessly periodic over `phase ∈ [0.0, 1.0)` with zero wrap jump and smooth `55°..260°` sweep.
#[inline]
pub fn compute_liquid_arc_span(phase: f32) -> (f32, f32) {
    let p = phase.rem_euclid(1.0);
    let base_angle = p * TAU - PI * 0.5;
    let breath = 0.5 - 0.5 * (p * TAU).cos();
    let sweep = 0.96 + breath * 3.58;
    let lag = 0.32 * (p * TAU).sin();
    (base_angle + lag, sweep)
}

/// Sleek `2px` indeterminate luminous comet pinned directly beneath the 52px App Bar (`lib.rs`) (#414).
/// Zero allocations, zero `wgpu`, pauses into a gentle static hairline in Eco / Reduced Motion.
pub fn render_top_progress_bar(
    phase: f32,
    reduced_motion: bool,
    palette: &ZefluxPalette,
    atmosphere_t: f32,
) -> impl IntoElement {
    let is_dark = atmosphere_t > 0.45;
    let accent = if is_dark {
        palette.spark_violet
    } else {
        palette.text_primary
    };
    let accent_hi = if is_dark {
        palette.spark_rose
    } else {
        palette.spark_violet
    };
    let track_bg: Hsla = if is_dark {
        rgba(0xffffff12).into()
    } else {
        rgba(0x0b0a0910).into()
    };

    div()
        .w_full()
        .h(px(2.0))
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    if w <= 2.0 || h <= 0.5 {
                        return;
                    }
                    // Subtle hairline track
                    window.paint_quad(fill(bounds, track_bg));

                    let (start_n, end_n) = if reduced_motion {
                        (0.18, 0.82)
                    } else {
                        compute_indeterminate_comet(phase)
                    };
                    let x0 = f32::from(bounds.origin.x) + w * start_n;
                    let x1 = f32::from(bounds.origin.x) + w * end_n;
                    let seg_w = (x1 - x0).max(16.0);
                    let comet_bounds = Bounds {
                        origin: point(px(x0), bounds.origin.y),
                        size: size(px(seg_w), bounds.size.height),
                    };

                    let clear_tail = Hsla { a: 0.0, ..accent };
                    let mid_glow = Hsla {
                        a: if reduced_motion { 0.55 } else { 0.92 },
                        ..accent
                    };
                    let head_glow = Hsla {
                        a: if reduced_motion { 0.65 } else { 0.98 },
                        ..accent_hi
                    };

                    // Left fade-in tail -> luminous head
                    let left_w = seg_w * 0.65;
                    let left_bounds = Bounds {
                        origin: comet_bounds.origin,
                        size: size(px(left_w), bounds.size.height),
                    };
                    let right_bounds = Bounds {
                        origin: point(px(x0 + left_w), bounds.origin.y),
                        size: size(px((seg_w - left_w).max(1.0)), bounds.size.height),
                    };
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        window.paint_quad(fill(
                            left_bounds,
                            linear_gradient(
                                90.0,
                                linear_color_stop(clear_tail, 0.0),
                                linear_color_stop(mid_glow, 1.0),
                            ),
                        ));
                        window.paint_quad(fill(
                            right_bounds,
                            linear_gradient(
                                90.0,
                                linear_color_stop(mid_glow, 0.0),
                                linear_color_stop(head_glow, 1.0),
                            ),
                        ));
                    });
                },
            )
            .size_full(),
        )
}

/// Paint a smooth, tapered Apple/macOS Liquid Arc Ring spinner directly into `bounds` (#414).
pub fn paint_liquid_arc(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    stroke_px: f32,
    color: Hsla,
    phase: f32,
    reduced_motion: bool,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let diameter = w.min(h);
    if diameter <= 4.0 {
        return;
    }
    let cx = f32::from(bounds.origin.x) + w * 0.5;
    let cy = f32::from(bounds.origin.y) + h * 0.5;
    let radius = (diameter * 0.5 - stroke_px).max(2.0);

    // Subtle faint full track ring
    let track_segments = 24usize;
    let mut track = PathBuilder::stroke(px(stroke_px.max(1.0)));
    for i in 0..=track_segments {
        let a = (i as f32 / track_segments as f32) * TAU;
        let p = point(px(cx + radius * a.cos()), px(cy + radius * a.sin()));
        if i == 0 {
            track.move_to(p);
        } else {
            track.line_to(p);
        }
    }
    if let Ok(path) = track.build() {
        window.paint_path(
            path,
            Hsla {
                a: (color.a * 0.16).clamp(0.05, 0.22),
                ..color
            },
        );
    }

    // Tapered luminous foreground arc drawn in 4 smooth alpha-ramped sub-arcs (tail -> bright head)
    let (start_rad, sweep_rad) = if reduced_motion {
        (-PI * 0.5, PI * 1.15)
    } else {
        compute_liquid_arc_span(phase)
    };
    const BANDS: usize = 4;
    const STEPS_PER_BAND: usize = 6;
    for band in 0..BANDS {
        let t0 = band as f32 / BANDS as f32;
        let t1 = (band + 1) as f32 / BANDS as f32;
        let band_alpha = color.a * (0.22 + 0.78 * t1 * t1);
        let band_stroke = stroke_px * (0.76 + 0.24 * t1);
        let mut arc = PathBuilder::stroke(px(band_stroke.max(1.0)));
        for step in 0..=STEPS_PER_BAND {
            let frac = t0 + (t1 - t0) * (step as f32 / STEPS_PER_BAND as f32);
            let a = start_rad + sweep_rad * frac;
            let p = point(px(cx + radius * a.cos()), px(cy + radius * a.sin()));
            if step == 0 {
                arc.move_to(p);
            } else {
                arc.line_to(p);
            }
        }
        if let Ok(path) = arc.build() {
            window.paint_path(path, Hsla { a: band_alpha, ..color });
        }
    }
}

/// Reusable pure-GPUI Liquid Arc Ring spinner (`13px` inline buttons, `36px` Video Stage) (#414).
pub fn render_liquid_arc_spinner(
    size_px: f32,
    stroke_px: f32,
    color: Hsla,
    phase: f32,
    reduced_motion: bool,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            paint_liquid_arc(window, bounds, stroke_px, color, phase, reduced_motion);
        },
    )
    .w(px(size_px))
    .h(px(size_px))
    .flex_none()
}

/// Subtle orbiting luminous ring around the Capsule circular Play/Pause button while resolving/buffering (#414).
pub fn render_capsule_play_ring(
    phase: f32,
    reduced_motion: bool,
    color: Hsla,
) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                paint_liquid_arc(window, bounds, 1.85, color, phase, reduced_motion);
            },
        )
        .size_full(),
    )
}

/// Cinema Video Stage loading backdrop (#414):
/// Softly dimmed active track thumbnail (zero harsh black flash) + centered `36px` Liquid Arc Ring
/// inside a subtle frosted circle — strictly zero verbose `"Loading video…"` text!
pub fn render_stage_loading_backdrop(
    thumb: Option<Arc<RenderImage>>,
    phase: f32,
    reduced_motion: bool,
    palette: &ZefluxPalette,
) -> impl IntoElement {
    let ring_color: Hsla = rgba(0xfdfcfcf2).into();
    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .rounded(px(16.0))
        .bg(palette.canvas)
        .flex()
        .items_center()
        .justify_center()
        .when_some(thumb, |container, image| {
            container.child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(0.42)
                    .child(img(image).size_full().object_fit(ObjectFit::Cover)),
            )
        })
        // Soft cinematic dim veil so the frosted glass spinner reads effortlessly over bright thumbnails
        .child(div().absolute().inset_0().bg(rgba(0x0b0a0980)))
        // Centered frosted glass circle holding the 36px Liquid Arc Ring
        .child(
            div()
                .w(px(62.0))
                .h(px(62.0))
                .rounded_full()
                .bg(rgba(0x121116ad))
                .border_1()
                .border_color(rgba(0xffffff29))
                .shadow(vec![BoxShadow {
                    color: rgba(0x00000055).into(),
                    offset: point(px(0.0), px(8.0)),
                    blur_radius: px(24.0),
                    spread_radius: px(0.0),
                }])
                .flex()
                .items_center()
                .justify_center()
                .child(render_liquid_arc_spinner(
                    36.0,
                    2.6,
                    ring_color,
                    phase,
                    reduced_motion,
                )),
        )
}

/// Refined Frosted Glass Toast with crisp semantic status indicator (`Success` / `Error` / `Info`) (#414).
pub fn render_status_toast(
    notice: &StatusNotice,
    palette: &ZefluxPalette,
    atmosphere_t: f32,
    glass_t: f32,
) -> impl IntoElement {
    let t = (notice.created_at.elapsed().as_secs_f32() / 0.18).clamp(0.0, 1.0);
    let ease = ease_out_cubic(t);
    let toast_bg = palette.capsule_glass_surface(atmosphere_t, glass_t);
    let shadow_color: Hsla = if atmosphere_t > 0.5 || glass_t > 0.5 {
        rgba(0x00000066).into()
    } else {
        rgba(0x00000024).into()
    };

    let (badge_bg, border_tint) = match notice.kind {
        NoticeKind::Success => (rgba(0x10b981ff), rgba(0x10b98144)),
        NoticeKind::Error => (rgba(0xef4444ff), rgba(0xef444455)),
        NoticeKind::Info => (rgba(0x6366f1ff), rgba(0x00000000)),
    };

    div()
        .absolute()
        .top(px(62.0 + 8.0 * (1.0 - ease)))
        .right(px(20.0))
        .max_w(px(380.0))
        .opacity(ease)
        .h(px(34.0))
        .px(px(12.0))
        .rounded_full()
        .bg(toast_bg)
        .border_1()
        .border_color(if notice.kind == NoticeKind::Info {
            palette.border_strong
        } else {
            border_tint.into()
        })
        .shadow(vec![BoxShadow {
            color: shadow_color,
            offset: point(px(0.0), px(6.0)),
            blur_radius: px(18.0),
            spread_radius: px(0.0),
        }])
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(match notice.kind {
            NoticeKind::Success => div()
                .w(px(16.0))
                .h(px(16.0))
                .flex_none()
                .rounded_full()
                .bg(badge_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(render_icon(IconKind::Check, px(10.0), rgba(0xffffffff).into()))
                .into_any_element(),
            NoticeKind::Error => div()
                .w(px(16.0))
                .h(px(16.0))
                .flex_none()
                .rounded_full()
                .bg(badge_bg)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.5))
                .font_weight(FontWeight::BOLD)
                .text_color(rgba(0xffffffff))
                .child("!")
                .into_any_element(),
            NoticeKind::Info => div()
                .w(px(7.0))
                .h(px(7.0))
                .flex_none()
                .rounded_full()
                .bg(palette.spark_violet)
                .into_any_element(),
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(1)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_primary)
                .child(notice.message.clone()),
        )
}

#[derive(Clone, Copy)]
struct ShimmerStyle {
    base: Hsla,
    peak: Hsla,
    phase: f32,
    phase_offset: f32,
    reduced_motion: bool,
}

/// Paint a subtle animated horizontal luminous shimmer wave over a placeholder surface (#414).
fn paint_shimmer_surface(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius: Pixels,
    style: ShimmerStyle,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    window.paint_quad(fill(bounds, style.base).corner_radii(Corners::all(radius)));
    if style.reduced_motion {
        return;
    }

    let p = (style.phase + style.phase_offset).rem_euclid(1.0);
    // Sweep smoothly from `-0.45 * w` to `1.45 * w` so the glint enters and exits organically
    let center_x = f32::from(bounds.origin.x) + (-0.45 + p * 1.90) * w;
    let half_band = (w * 0.32).clamp(36.0, 220.0);
    let clear = Hsla {
        a: 0.0,
        ..style.peak
    };

    // Each side of the glint is the whole rounded block seen through a mask that ends at the sweep
    // centre, so it follows the block's corners at every position and radius.
    let (left, right) = (f32::from(bounds.left()), f32::from(bounds.right()));
    let stop = |color: Hsla, x: f32| linear_color_stop(color, (x - left) / w);
    let split = center_x.clamp(left, right);
    let rising = linear_gradient(
        90.0,
        stop(clear, center_x - half_band),
        stop(style.peak, center_x),
    );
    let falling = linear_gradient(
        90.0,
        stop(style.peak, center_x),
        stop(clear, center_x + half_band),
    );
    for (from, to, ramp) in [(left, split, rising), (split, right, falling)] {
        let side = Bounds {
            origin: point(px(from), bounds.origin.y),
            size: size(px(to - from), bounds.size.height),
        };
        window.with_content_mask(Some(ContentMask { bounds: side }), |window| {
            window.paint_quad(fill(bounds, ramp).corner_radii(Corners::all(radius)));
        });
    }
}

#[inline]
fn shimmer_colors(palette: &ZefluxPalette, atmosphere_t: f32) -> (Hsla, Hsla) {
    let base = palette.plate;
    let peak: Hsla = if atmosphere_t > 0.45 {
        Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.085,
        }
        .into()
    } else {
        Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.52,
        }
        .into()
    };
    (base, peak)
}

fn shimmer_block(
    radius: f32,
    phase: f32,
    phase_offset: f32,
    reduced_motion: bool,
    base: Hsla,
    peak: Hsla,
) -> impl IntoElement {
    let style = ShimmerStyle {
        base,
        peak,
        phase,
        phase_offset,
        reduced_motion,
    };
    div().size_full().rounded(px(radius)).overflow_hidden().child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                paint_shimmer_surface(window, bounds, px(radius), style);
            },
        )
        .size_full(),
    )
}

/// Animated layout-accurate Shimmer Skeleton for `Watch`, `Watch Inbox`, and `Channel Page` (#414).
#[allow(clippy::too_many_arguments)]
pub fn render_card_grid_skeleton(
    inner_w: f32,
    cols: usize,
    rows: usize,
    include_hero: bool,
    phase: f32,
    reduced_motion: bool,
    palette: &ZefluxPalette,
    atmosphere_t: f32,
) -> impl IntoElement {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let thumb_h = grid_16_9_thumb_height(inner_w, cols, 18.0);
    let (base, peak) = shimmer_colors(palette, atmosphere_t);

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(26.0))
        .when(include_hero, |col| {
            col.child(
                div()
                    .w_full()
                    .h(px(360.0))
                    .rounded(px(24.0))
                    .border_1()
                    .border_color(palette.border_hairline)
                    .overflow_hidden()
                    .child(shimmer_block(24.0, phase, 0.0, reduced_motion, base, peak)),
            )
        })
        .children((0..rows).map(move |r_idx| {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .gap(px(18.0))
                .children((0..cols).map(move |c_idx| {
                    let offset = (r_idx * cols + c_idx) as f32 * 0.06;
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w_full()
                                .h(px(thumb_h))
                                .rounded(px(16.0))
                                .border_1()
                                .border_color(palette.border_hairline)
                                .overflow_hidden()
                                .child(shimmer_block(
                                    16.0,
                                    phase,
                                    offset,
                                    reduced_motion,
                                    base,
                                    peak,
                                )),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(28.0))
                                        .h(px(28.0))
                                        .flex_none()
                                        .rounded_full()
                                        .overflow_hidden()
                                        .child(shimmer_block(
                                            14.0,
                                            phase,
                                            offset + 0.03,
                                            reduced_motion,
                                            base,
                                            peak,
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(7.0))
                                        .pt(px(2.0))
                                        .child(
                                            div()
                                                .w(gpui::relative(0.86))
                                                .h(px(13.0))
                                                .rounded_full()
                                                .overflow_hidden()
                                                .child(shimmer_block(
                                                    7.0,
                                                    phase,
                                                    offset + 0.05,
                                                    reduced_motion,
                                                    base,
                                                    peak,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .w(gpui::relative(0.54))
                                                .h(px(10.5))
                                                .rounded_full()
                                                .overflow_hidden()
                                                .child(shimmer_block(
                                                    6.0,
                                                    phase,
                                                    offset + 0.08,
                                                    reduced_motion,
                                                    base,
                                                    peak,
                                                )),
                                        ),
                                ),
                        )
                }))
        }))
}

/// Animated Shimmer Skeleton for `Listen`, placed by the same [`ListenLayout`] as the loaded page
/// so nothing moves when the feed arrives (#414).
pub(crate) fn render_listen_skeleton(
    layout: &ListenLayout,
    phase: f32,
    reduced_motion: bool,
    palette: &ZefluxPalette,
    atmosphere_t: f32,
) -> impl IntoElement {
    const TRACK_ROWS: usize = 8;
    let block = move |(base, peak): (Hsla, Hsla), area: Area, radius: f32, offset: f32| {
        area.div().child(shimmer_block(
            radius,
            phase,
            offset,
            reduced_motion,
            base,
            peak,
        ))
    };
    // Cover, title and artist of one item, its cover centred in a row or on top of a tile.
    let item = move |tone, cover: Area, radius, text: Area, offset| {
        let title = Area {
            w: text.w * 0.7,
            h: 12.0,
            ..text
        };
        let artist = Area {
            y: text.y + 20.0,
            w: text.w * 0.42,
            h: 10.0,
            ..text
        };
        [
            block(tone, cover, radius, offset),
            block(tone, title, 6.0, offset),
            block(tone, artist, 5.0, offset),
        ]
    };
    let row = move |tone, cell: Area, side: f32, offset| {
        let mid = cell.y + cell.h * 0.5;
        let text_x = cell.x + side + ROW_GAP;
        item(
            tone,
            Area::new(cell.x, mid - side * 0.5, side, side),
            ROW_RADIUS,
            Area::new(text_x, mid - 15.0, cell.w - side - ROW_GAP, 0.0),
            offset,
        )
    };

    // The band is a dark artwork wash in every atmosphere, so its placeholders are too.
    let on_band: (Hsla, Hsla) = (rgba(0xfdfcfc1a).into(), rgba(0xfdfcfc14).into());
    let spot = layout.spotlight;
    let copy = spot.copy;
    let copy_end = copy.y + copy.h;
    let line = move |up: f32, w: f32, h: f32| Area::new(copy.x, copy_end - up, copy.w * w, h);
    let action = move |x: f32, w: f32| Area::new(spot.actions.x + x, spot.actions.y, w, 40.0);
    let heading = Area {
        y: spot.heading.y + 4.0,
        w: 84.0,
        h: 12.0,
        ..spot.heading
    };
    let band = div()
        .relative()
        .flex_none()
        .w_full()
        .h(px(spot.h))
        .rounded(px(BAND_RADIUS))
        .bg(rgb(BAND_BG))
        .child(block(on_band, spot.cover, COVER_RADIUS, 0.0))
        .child(block(on_band, line(90.0, 0.82, 28.0), 8.0, 0.05))
        .child(block(on_band, line(46.0, 0.46, 16.0), 8.0, 0.08))
        .child(block(on_band, line(18.0, 0.28, 12.0), 6.0, 0.10))
        .children(
            [
                action(0.0, 90.0),
                action(98.0, 98.0),
                action(204.0, 40.0),
                action(252.0, 40.0),
            ]
            .map(|area| block(on_band, area, 20.0, 0.12)),
        )
        .child(spot.rule.div().bg(rgba(0xfdfcfc26)))
        .child(block(on_band, heading, 6.0, 0.14))
        .children((1..layout.picks).flat_map(|pick| {
            let cell = spot.picks_grid.area(pick - 1);
            let cell = Area {
                x: spot.picks.x + cell.x,
                y: spot.picks.y + cell.y,
                ..cell
            };
            row(on_band, cell, spot.pick_cover, 0.12 + pick as f32 * 0.05)
        }));

    let on_page = shimmer_colors(palette, atmosphere_t);
    let hairline = palette.border_hairline;
    let (shelf, tracks) = (layout.shelf, layout.tracks);
    let rows = TRACK_ROWS * tracks.cols;
    listen_sections(
        band,
        Some((
            block(on_page, Area::new(0.0, 5.0, 132.0, 16.0), 8.0, 0.2).into_any_element(),
            div()
                .relative()
                .flex_none()
                .w_full()
                .h(px(shelf.height(shelf.cols)))
                .children((0..shelf.cols).flat_map(|ix| {
                    let cell = shelf.area(ix);
                    let cover = Area { h: cell.w, ..cell };
                    let text = Area {
                        y: cell.w + 14.0,
                        ..cell
                    };
                    item(on_page, cover, TILE_RADIUS, text, 0.2 + ix as f32 * 0.05)
                }))
                .into_any_element(),
        )),
        Some(
            div()
                .relative()
                .w_full()
                .h(px(tracks.height(rows)))
                .children((tracks.cols..rows).map(|ix| {
                    let cell = tracks.area(ix);
                    let inset = ROW_COVER + ROW_GAP;
                    Area::new(cell.x + inset, cell.y, cell.w - inset, 1.0)
                        .div()
                        .bg(hairline)
                }))
                .children((0..rows).flat_map(|ix| {
                    row(on_page, tracks.area(ix), ROW_COVER, 0.3 + ix as f32 * 0.03)
                }))
                .into_any_element(),
        ),
    )
}

/// Animated layout-accurate Shimmer Skeleton for `Library -> Playlists` track list,
/// `Command Bar ⌘K` search results, and `Inspector -> Autoplay` (#414).
pub fn render_track_list_skeleton(
    rows: usize,
    compact: bool,
    phase: f32,
    reduced_motion: bool,
    palette: &ZefluxPalette,
    atmosphere_t: f32,
) -> impl IntoElement {
    let (base, peak) = shimmer_colors(palette, atmosphere_t);
    let row_h = if compact { 44.0 } else { 56.0 };
    let thumb_w = if compact { 32.0 } else { 58.0 };
    let thumb_h = if compact { 32.0 } else { 34.0 };
    let thumb_r = if compact { 16.0 } else { 7.0 };

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(if compact { 6.0 } else { 8.0 }))
        .children((0..rows.max(1)).map(move |idx| {
            let offset = idx as f32 * 0.08;
            let title_w = match idx % 3 {
                0 => 0.72,
                1 => 0.58,
                _ => 0.66,
            };
            div()
                .w_full()
                .min_w_0()
                .h(px(row_h))
                .px(px(if compact { 8.0 } else { 14.0 }))
                .rounded(px(if compact { 11.0 } else { 14.0 }))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(thumb_w))
                        .h(px(thumb_h))
                        .flex_none()
                        .rounded(px(thumb_r))
                        .overflow_hidden()
                        .child(shimmer_block(
                            thumb_r,
                            phase,
                            offset,
                            reduced_motion,
                            base,
                            peak,
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(if compact { 5.0 } else { 6.0 }))
                        .child(
                            div()
                                .w(gpui::relative(title_w))
                                .h(px(if compact { 10.5 } else { 12.0 }))
                                .rounded_full()
                                .overflow_hidden()
                                .child(shimmer_block(
                                    6.0,
                                    phase,
                                    offset + 0.03,
                                    reduced_motion,
                                    base,
                                    peak,
                                )),
                        )
                        .child(
                            div()
                                .w(gpui::relative(0.42))
                                .h(px(if compact { 9.0 } else { 10.0 }))
                                .rounded_full()
                                .overflow_hidden()
                                .child(shimmer_block(
                                    5.0,
                                    phase,
                                    offset + 0.06,
                                    reduced_motion,
                                    base,
                                    peak,
                                )),
                        ),
                )
        }))
}

/// Animated layout-accurate Shimmer Skeleton for `Inspector -> Video Details` & `Comments` (#414).
pub fn render_comments_skeleton(
    rows: usize,
    include_description: bool,
    phase: f32,
    reduced_motion: bool,
    palette: &ZefluxPalette,
    atmosphere_t: f32,
) -> impl IntoElement {
    let (base, peak) = shimmer_colors(palette, atmosphere_t);

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .when(include_description, |col| {
            col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(gpui::relative(0.94))
                            .h(px(10.5))
                            .rounded_full()
                            .overflow_hidden()
                            .child(shimmer_block(5.0, phase, 0.0, reduced_motion, base, peak)),
                    )
                    .child(
                        div()
                            .w(gpui::relative(0.84))
                            .h(px(10.5))
                            .rounded_full()
                            .overflow_hidden()
                            .child(shimmer_block(
                                5.0,
                                phase,
                                0.05,
                                reduced_motion,
                                base,
                                peak,
                            )),
                    )
                    .child(
                        div()
                            .w(gpui::relative(0.62))
                            .h(px(10.5))
                            .rounded_full()
                            .overflow_hidden()
                            .child(shimmer_block(
                                5.0,
                                phase,
                                0.10,
                                reduced_motion,
                                base,
                                peak,
                            )),
                    ),
            )
        })
        .children((0..rows).map(move |idx| {
            let offset = idx as f32 * 0.09;
            div()
                .w_full()
                .min_w_0()
                .p(px(10.0))
                .rounded(px(12.0))
                .bg(palette.canvas)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_row()
                .items_start()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(24.0))
                        .h(px(24.0))
                        .flex_none()
                        .rounded_full()
                        .overflow_hidden()
                        .child(shimmer_block(
                            12.0,
                            phase,
                            offset,
                            reduced_motion,
                            base,
                            peak,
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w(gpui::relative(0.45))
                                .h(px(10.0))
                                .rounded_full()
                                .overflow_hidden()
                                .child(shimmer_block(
                                    5.0,
                                    phase,
                                    offset + 0.03,
                                    reduced_motion,
                                    base,
                                    peak,
                                )),
                        )
                        .child(
                            div()
                                .w(gpui::relative(0.92))
                                .h(px(10.0))
                                .rounded_full()
                                .overflow_hidden()
                                .child(shimmer_block(
                                    5.0,
                                    phase,
                                    offset + 0.06,
                                    reduced_motion,
                                    base,
                                    peak,
                                )),
                        )
                        .child(
                            div()
                                .w(gpui::relative(0.68))
                                .h(px(10.0))
                                .rounded_full()
                                .overflow_hidden()
                                .child(shimmer_block(
                                    5.0,
                                    phase,
                                    offset + 0.09,
                                    reduced_motion,
                                    base,
                                    peak,
                                )),
                        ),
                )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indeterminate_comet_stays_bounded_and_sweeps_forward() {
        for step in 0..=20 {
            let p = step as f32 / 20.0;
            let (s, e) = compute_indeterminate_comet(p);
            assert!((0.0..=1.0).contains(&s), "start out of bounds: {s}");
            assert!((0.0..=1.0).contains(&e), "end out of bounds: {e}");
            assert!(e >= s, "end ({e}) must be >= start ({s})");
        }
        let (s_early, e_early) = compute_indeterminate_comet(0.15);
        let (s_late, e_late) = compute_indeterminate_comet(0.85);
        assert!(e_late >= e_early && s_late > s_early);
    }

    #[test]
    fn liquid_arc_span_always_has_clean_visible_sweep() {
        for step in 0..=24 {
            let p = step as f32 / 24.0;
            let (start, sweep) = compute_liquid_arc_span(p);
            assert!(start.is_finite());
            assert!(sweep.is_finite());
            assert!(
                (0.90..=4.60).contains(&sweep),
                "arc sweep out of expected aesthetic range: {sweep}"
            );
        }
        // Continuous rotation across sequential frames + seamless wrap between 0.0 and 1.0
        let (a0, s0) = compute_liquid_arc_span(0.0);
        let (a1, _) = compute_liquid_arc_span(0.30);
        let (a_end, s_end) = compute_liquid_arc_span(0.9999);
        assert!((a1 - a0).abs() > 1.2, "spinner must visibly rotate over 300ms");
        assert!((s_end - s0).abs() < 0.02, "sweep must wrap seamlessly at 1.0");
        let wrap_diff = (a_end - (a0 + TAU)).abs();
        assert!(wrap_diff < 0.02, "angle must wrap seamlessly without jumping: {wrap_diff}");
    }

    #[test]
    fn status_notice_constructors_set_semantic_kind() {
        assert_eq!(StatusNotice::success("ok").kind, NoticeKind::Success);
        assert_eq!(StatusNotice::error("err").kind, NoticeKind::Error);
        assert_eq!(StatusNotice::info("note").kind, NoticeKind::Info);
    }
}
