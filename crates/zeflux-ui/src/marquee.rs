use crate::text::sanitize_ui_text;
use gpui::{
    canvas, div, point, prelude::*, px, quad, size, BorderStyle, Bounds, ContentMask, Corners,
    Edges, FontWeight, Hsla, Pixels, SharedString, TextRun,
};

/// Pause before the marquee begins gliding left (seconds).
pub const MARQUEE_START_PAUSE_SEC: f32 = 2.2;
/// Pause after reaching the end before smoothly resetting (seconds).
pub const MARQUEE_END_PAUSE_SEC: f32 = 1.5;
/// Gentle return glide duration back to start (seconds).
pub const MARQUEE_RETURN_SEC: f32 = 0.55;
/// Soft edge feather mask width on each side (pixels).
const EDGE_FADE_PX: f32 = 20.0;
const EDGE_FADE_STEPS: usize = 7;

/// Compute the horizontal scroll offset (`0.0..=overflow_px`) for an Editorial Pause-Glide Marquee.
///
/// Timeline per cycle:
/// - `[0.0, 2.2s]`: hold cleanly at `0.0` (readable opening phrase)
/// - `[2.2s, 2.2s + glide]`: steady linear glide at `speed_px_sec` (`~36px/s`)
/// - `[.. + 1.5s]`: hold cleanly at `overflow_px` (readable ending phrase)
/// - `[.. + 0.55s]`: smooth cubic ease back to `0.0`
pub fn compute_marquee_offset(elapsed_sec: f32, overflow_px: f32, speed_px_sec: f32) -> f32 {
    if overflow_px <= 1.0 || !elapsed_sec.is_finite() {
        return 0.0;
    }
    let speed = speed_px_sec.clamp(12.0, 120.0);
    let glide_sec = (overflow_px / speed).max(0.5);
    let cycle = MARQUEE_START_PAUSE_SEC + glide_sec + MARQUEE_END_PAUSE_SEC + MARQUEE_RETURN_SEC;
    let t = elapsed_sec.max(0.0) % cycle;

    if t <= MARQUEE_START_PAUSE_SEC {
        0.0
    } else if t <= MARQUEE_START_PAUSE_SEC + glide_sec {
        let frac = (t - MARQUEE_START_PAUSE_SEC) / glide_sec;
        overflow_px * frac.clamp(0.0, 1.0)
    } else if t <= MARQUEE_START_PAUSE_SEC + glide_sec + MARQUEE_END_PAUSE_SEC {
        overflow_px
    } else {
        let ret_t = ((t - MARQUEE_START_PAUSE_SEC - glide_sec - MARQUEE_END_PAUSE_SEC)
            / MARQUEE_RETURN_SEC)
            .clamp(0.0, 1.0);
        // Smooth ease-in-out cubic return
        let eased = if ret_t < 0.5 {
            4.0 * ret_t * ret_t * ret_t
        } else {
            1.0 - (-2.0 * ret_t + 2.0).powi(3) * 0.5
        };
        overflow_px * (1.0 - eased)
    }
}

/// Configuration for the GPU-driven Editorial Pause-Glide Marquee element.
#[derive(Clone, Debug)]
pub struct MarqueeConfig {
    pub text: String,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub font_weight: FontWeight,
    pub color: Hsla,
    /// Surface background color used for soft edge feather fades when text overflows.
    pub fade_bg: Hsla,
    /// Center text when it fits within container bounds.
    pub centered_when_fits: bool,
    /// Whether smooth pause-glide motion is enabled (false in Eco 0-FPS idle or disabled in Settings).
    pub animate: bool,
    /// Elapsed seconds for the current marquee timeline.
    pub elapsed_sec: f32,
    /// Glide velocity in pixels per second (default `36.0`).
    pub speed_px_sec: f32,
}

/// Ensure the marquee clip rect never collapses to `0px` height when Taffy resolves
/// a block-level child's percentage height inside a `flex_1().min_h_0()` container.
#[inline]
pub fn effective_marquee_clip_bounds(bounds: Bounds<Pixels>, line_height: Pixels) -> Bounds<Pixels> {
    let h = f32::from(bounds.size.height).max(f32::from(line_height));
    Bounds::new(bounds.origin, size(bounds.size.width, px(h)))
}

/// Paint a crisp single-line GPU-driven Editorial Pause-Glide Marquee.
///
/// - Measures exact Retina text width using `window.text_system().shape_line(...)` (100% accurate
///   for Vietnamese diacritics, CJK, emoji, and proportional SF Pro glyphs).
/// - When text fits cleanly inside `bounds`, renders static (centered or left-aligned) with zero
///   scroll and zero fade mask.
/// - When text overflows, clips strictly inside `ContentMask { bounds }`, glides smoothly with
///   `2.2s` start pause -> linear glide -> `1.5s` end pause -> gentle return, and paints feathered
///   edge fades on whichever edge is currently clipped!
pub fn render_marquee(cfg: MarqueeConfig) -> impl IntoElement {
    let clean = sanitize_ui_text(&cfg.text);
    let height = cfg.line_height;

    div()
        .flex()
        .w_full()
        .min_w_0()
        .h(height)
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    if clean.is_empty() || f32::from(bounds.size.width) <= 4.0 {
                        return;
                    }

                    let clip_bounds = effective_marquee_clip_bounds(bounds, cfg.line_height);
                    let mut font = window.text_style().font();
                    font.weight = cfg.font_weight;

                    let run = TextRun {
                        len: clean.len(),
                        font,
                        color: cfg.color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };

                    let shaped = window.text_system().shape_line(
                        SharedString::from(clean.clone()),
                        cfg.font_size,
                        &[run],
                        None,
                    );

                    let container_w = f32::from(clip_bounds.size.width);
                    let text_w = f32::from(shaped.width);
                    let oy = f32::from(clip_bounds.origin.y)
                        + ((f32::from(clip_bounds.size.height) - f32::from(cfg.line_height)) * 0.5)
                            .max(0.0);

                    if text_w <= container_w + 1.0 {
                        // Fits cleanly: zero scroll, zero fade mask!
                        let ox = if cfg.centered_when_fits {
                            f32::from(clip_bounds.origin.x) + (container_w - text_w) * 0.5
                        } else {
                            f32::from(clip_bounds.origin.x)
                        };
                        let _ = shaped.paint(point(px(ox), px(oy)), cfg.line_height, window, cx);
                        return;
                    }

                    let pad_right = 14.0_f32;
                    let overflow_px = (text_w - container_w + pad_right).max(0.0);
                    let offset = if cfg.animate {
                        compute_marquee_offset(cfg.elapsed_sec, overflow_px, cfg.speed_px_sec)
                    } else {
                        0.0
                    };

                    let paint_x = f32::from(clip_bounds.origin.x) - offset;
                    let fade_w = EDGE_FADE_PX.min(container_w * 0.22);
                    let left_strength = (offset / 16.0).clamp(0.0, 1.0);
                    let right_strength = ((overflow_px - offset) / 16.0).clamp(0.0, 1.0);

                    window.with_content_mask(Some(ContentMask { bounds: clip_bounds }), |window| {
                        let _ = shaped.paint(
                            point(px(paint_x), px(oy)),
                            cfg.line_height,
                            window,
                            cx,
                        );

                        // Soft left edge feather mask when scrolled past x = 0
                        if left_strength > 0.02 && cfg.fade_bg.a > 0.05 {
                            paint_edge_fade(
                                window,
                                clip_bounds,
                                fade_w,
                                cfg.fade_bg,
                                left_strength,
                                true,
                            );
                        }
                        // Soft right edge feather mask whenever trailing text is clipped
                        if right_strength > 0.02 && cfg.fade_bg.a > 0.05 {
                            paint_edge_fade(
                                window,
                                clip_bounds,
                                fade_w,
                                cfg.fade_bg,
                                right_strength,
                                false,
                            );
                        }
                    });
                },
            )
            .w_full()
            .h(height),
        )
}

/// Brief hold before a continuous conveyor-belt marquee starts gliding leftward (seconds).
pub const CONVEYOR_START_PAUSE_SEC: f32 = 0.85;
/// Visual gap between repeated copies on the conveyor belt (pixels).
pub const CONVEYOR_GAP_PX: f32 = 42.0;

/// Compute the continuous leftward offset (`0.0..loop_span_px`) for a seamless conveyor-belt
/// marquee ("chạy băng chuyền"):
/// - `[0.0, 0.85s]`: brief hold at `0.0` so the opening words are instantly legible
/// - `> 0.85s`: smooth continuous wraparound glide modulo `loop_span_px` (`text_w + gap`)
pub fn compute_conveyor_offset(elapsed_sec: f32, loop_span_px: f32, speed_px_sec: f32) -> f32 {
    if loop_span_px <= 1.0 || !elapsed_sec.is_finite() {
        return 0.0;
    }
    let t = elapsed_sec.max(0.0);
    if t <= CONVEYOR_START_PAUSE_SEC {
        return 0.0;
    }
    let speed = speed_px_sec.clamp(12.0, 120.0);
    let moved = (t - CONVEYOR_START_PAUSE_SEC) * speed;
    moved.rem_euclid(loop_span_px)
}

/// Paint a seamless continuous conveyor-belt single-line marquee ("chạy băng chuyền").
///
/// - Measures exact Retina text width with `window.text_system().shape_line(...)` (100% accurate
///   for Vietnamese diacritics, CJK, and proportional fonts).
/// - When text fits cleanly within `bounds`, renders static with zero scroll and zero fade mask.
/// - When text overflows and `animate == true`, renders two seamless copies separated by
///   `CONVEYOR_GAP_PX` gliding continuously leftward with feathered left & right edge fades!
pub fn render_conveyor_marquee(cfg: MarqueeConfig) -> impl IntoElement {
    let clean = sanitize_ui_text(&cfg.text);
    let height = cfg.line_height;

    div()
        .flex()
        .w_full()
        .min_w_0()
        .h(height)
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    if clean.is_empty() || f32::from(bounds.size.width) <= 4.0 {
                        return;
                    }

                    let clip_bounds = effective_marquee_clip_bounds(bounds, cfg.line_height);
                    let mut font = window.text_style().font();
                    font.weight = cfg.font_weight;

                    let run = TextRun {
                        len: clean.len(),
                        font,
                        color: cfg.color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };

                    let shaped = window.text_system().shape_line(
                        SharedString::from(clean.clone()),
                        cfg.font_size,
                        &[run],
                        None,
                    );

                    let container_w = f32::from(clip_bounds.size.width);
                    let text_w = f32::from(shaped.width);
                    let oy = f32::from(clip_bounds.origin.y)
                        + ((f32::from(clip_bounds.size.height) - f32::from(cfg.line_height)) * 0.5)
                            .max(0.0);

                    if text_w <= container_w + 1.0 {
                        let ox = if cfg.centered_when_fits {
                            f32::from(clip_bounds.origin.x) + (container_w - text_w) * 0.5
                        } else {
                            f32::from(clip_bounds.origin.x)
                        };
                        let _ = shaped.paint(point(px(ox), px(oy)), cfg.line_height, window, cx);
                        return;
                    }

                    let loop_span = text_w + CONVEYOR_GAP_PX;
                    let offset = if cfg.animate {
                        compute_conveyor_offset(cfg.elapsed_sec, loop_span, cfg.speed_px_sec)
                    } else {
                        0.0
                    };

                    let origin_x = f32::from(clip_bounds.origin.x);
                    let x1 = origin_x - offset;
                    let x2 = x1 + loop_span;
                    let fade_w = (EDGE_FADE_PX * 0.85).min(container_w * 0.22);
                    let left_strength = if cfg.animate && cfg.elapsed_sec > CONVEYOR_START_PAUSE_SEC {
                        ((cfg.elapsed_sec - CONVEYOR_START_PAUSE_SEC) / 0.35).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };

                    window.with_content_mask(Some(ContentMask { bounds: clip_bounds }), |window| {
                        let _ = shaped.paint(point(px(x1), px(oy)), cfg.line_height, window, cx);
                        if cfg.animate && x2 < origin_x + container_w {
                            let _ = shaped.paint(
                                point(px(x2), px(oy)),
                                cfg.line_height,
                                window,
                                cx,
                            );
                        }

                        if left_strength > 0.02 && cfg.fade_bg.a > 0.05 {
                            paint_edge_fade(
                                window,
                                clip_bounds,
                                fade_w,
                                cfg.fade_bg,
                                left_strength,
                                true,
                            );
                        }
                        if cfg.fade_bg.a > 0.05 {
                            paint_edge_fade(window, clip_bounds, fade_w, cfg.fade_bg, 1.0, false);
                        }
                    });
                },
            )
            .w_full()
            .h(height),
        )
}

fn paint_edge_fade(
    window: &mut gpui::Window,
    bounds: Bounds<Pixels>,
    fade_w: f32,
    mut bg: Hsla,
    strength: f32,
    is_left: bool,
) {
    let step_w = (fade_w / EDGE_FADE_STEPS as f32).max(1.0);
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    let base_a = bg.a.clamp(0.0, 1.0);

    for i in 0..EDGE_FADE_STEPS {
        // Quadratic ease for velvety feathering without visible banding
        let t = 1.0 - (i as f32 / EDGE_FADE_STEPS as f32);
        bg.a = base_a * strength * t * t;
        let x = if is_left {
            ox + i as f32 * step_w
        } else {
            ox + bw - (i as f32 + 1.0) * step_w
        };
        window.paint_quad(quad(
            Bounds::new(point(px(x), px(oy)), size(px(step_w + 0.5), px(bh))),
            Corners::all(px(0.0)),
            bg,
            Edges::all(px(0.0)),
            bg,
            BorderStyle::Solid,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marquee_holds_during_start_pause_then_glides_and_holds_at_end() {
        let overflow = 180.0;
        let speed = 36.0; // 5.0s glide

        assert_eq!(compute_marquee_offset(0.0, overflow, speed), 0.0);
        assert_eq!(compute_marquee_offset(2.1, overflow, speed), 0.0);

        let mid = compute_marquee_offset(2.2 + 2.5, overflow, speed);
        assert!((mid - 90.0).abs() < 0.5, "expected ~90.0 mid-glide, got {mid}");

        let end_hold = compute_marquee_offset(2.2 + 5.0 + 0.5, overflow, speed);
        assert!((end_hold - overflow).abs() < 0.01);

        let zero_overflow = compute_marquee_offset(4.0, 0.0, speed);
        assert_eq!(zero_overflow, 0.0);
    }

    #[test]
    fn conveyor_marquee_holds_briefly_then_loops_continuously() {
        let span = 200.0;
        let speed = 40.0; // 5.0s per full revolution

        assert_eq!(compute_conveyor_offset(0.0, span, speed), 0.0);
        assert_eq!(
            compute_conveyor_offset(CONVEYOR_START_PAUSE_SEC - 0.05, span, speed),
            0.0
        );

        let mid = compute_conveyor_offset(CONVEYOR_START_PAUSE_SEC + 2.5, span, speed);
        assert!((mid - 100.0).abs() < 0.01, "expected 100.0, got {mid}");

        // Wraps seamlessly after one complete span without jumping back to pause
        let wrapped = compute_conveyor_offset(CONVEYOR_START_PAUSE_SEC + 5.5, span, speed);
        assert!((wrapped - 20.0).abs() < 0.01, "expected 20.0 after wrap, got {wrapped}");

        assert_eq!(compute_conveyor_offset(3.0, 0.0, speed), 0.0);
    }

    #[test]
    fn clip_bounds_never_collapses_to_zero_height() {
        let collapsed = Bounds::new(point(px(120.0), px(55.5)), size(px(330.0), px(0.0)));
        let fixed = effective_marquee_clip_bounds(collapsed, px(18.0));
        assert_eq!(fixed.origin, collapsed.origin);
        assert_eq!(fixed.size.width, px(330.0));
        assert_eq!(fixed.size.height, px(18.0));

        let taller = Bounds::new(point(px(10.0), px(20.0)), size(px(200.0), px(24.0)));
        assert_eq!(effective_marquee_clip_bounds(taller, px(18.0)).size.height, px(24.0));
    }
}
