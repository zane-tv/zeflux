pub mod channel;
pub mod library;
pub mod listen;
pub mod stage;
pub mod watch;

use crate::icons::{render_icon, IconKind};
use crate::tooltip::zeflux_tooltip;
use gpui::{
    div, point, prelude::*, px, rgba, App, BoxShadow, ClickEvent, Hsla, MouseButton, Rgba,
    ScrollHandle, Window,
};
use zeflux_core::{theme::lerp_hsla_via_rgba, ZefluxPalette};

/// Scroll offset threshold (in logical pixels) before showing the floating Back-to-Top (`↑`) pill.
pub const BACK_TO_TOP_THRESHOLD_PX: f32 = 320.0;

/// Pure threshold check: GPUI vertical scroll offsets are `<= 0.0` when scrolled down.
#[inline]
pub fn is_scroll_y_past_threshold(offset_y: f32) -> bool {
    -offset_y > BACK_TO_TOP_THRESHOLD_PX
}

/// Returns `true` when `handle` is scrolled down past `BACK_TO_TOP_THRESHOLD_PX` (`320px`).
#[inline]
pub fn is_scrolled_past_top_threshold(handle: &ScrollHandle) -> bool {
    is_scroll_y_past_threshold(f32::from(handle.offset().y))
}

/// Adaptive translucent backing for pinned sticky page headers across Editorial Light,
/// Obsidian Cinema, and Dark Glass (harmonized with the 52px App Bar).
#[inline]
pub fn sticky_header_bg(atmosphere_t: f32, glass_t: f32) -> Hsla {
    let light: Hsla = rgba(0xfdfcfcf0).into();
    let cinema: Hsla = rgba(0x0b0a09e6).into();
    let base = lerp_hsla_via_rgba(light, cinema, atmosphere_t);
    if glass_t > 0.001 {
        let smoked: Hsla = Rgba {
            r: 14.0 / 255.0,
            g: 13.0 / 255.0,
            b: 18.0 / 255.0,
            a: 0.36,
        }
        .into();
        lerp_hsla_via_rgba(base, smoked, glass_t)
    } else {
        base
    }
}

/// Floating `36×36` circular frosted-glass Back-to-Top (`↑`) pill anchored cleanly above
/// the Floating Playback Capsule (or inside a scrollable split pane).
#[allow(clippy::too_many_arguments)]
pub fn render_back_to_top_pill(
    id: &'static str,
    bottom_px: f32,
    right_px: f32,
    tooltip_label: &'static str,
    palette: ZefluxPalette,
    atmosphere_t: f32,
    glass_t: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let pill_bg = palette.capsule_glass_surface(atmosphere_t, glass_t);
    let shadow_color: Hsla = if atmosphere_t > 0.5 || glass_t > 0.5 {
        rgba(0x00000059).into()
    } else {
        rgba(0x0000001c).into()
    };

    div()
        .id(id)
        .absolute()
        .bottom(px(bottom_px))
        .right(px(right_px))
        .w(px(36.0))
        .h(px(36.0))
        .rounded_full()
        .bg(pill_bg)
        .border_1()
        .border_color(palette.border_strong)
        .shadow(vec![BoxShadow {
            color: shadow_color,
            offset: point(px(0.0), px(4.0)),
            blur_radius: px(14.0),
            spread_radius: px(0.0),
        }])
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |st| st.bg(palette.plate).border_color(palette.text_primary))
        .tooltip(move |_, cx| zeflux_tooltip(tooltip_label, None, palette, cx))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(on_click)
        .child(render_icon(IconKind::ArrowUp, px(15.0), palette.text_primary))
}

/// Available inner content width after subtracting horizontal page padding (`32px * 2 = 64px`).
#[inline]
pub fn inner_content_w(content_width: f32) -> f32 {
    (content_width - 64.0).max(320.0)
}

/// Watch Main Feed, Up Next & Subscription Inbox video grid columns (`#137`):
/// `< 640px` -> `1`, `640..960px` -> `2`, `960..1320px` -> `3`, `1320..1720px` -> `4`, `>= 1720px` -> `5`.
#[inline]
pub fn responsive_video_cols(content_w: f32) -> usize {
    if content_w < 640.0 {
        1
    } else if content_w < 960.0 {
        2
    } else if content_w < 1320.0 {
        3
    } else if content_w < 1720.0 {
        4
    } else {
        5
    }
}

/// Watch `Continue Watching` horizontal card columns (`#137`):
/// `< 760px` -> `1`, `760..1360px` -> `2`, `>= 1360px` -> `3`.
#[inline]
pub fn responsive_continue_cols(content_w: f32) -> usize {
    if content_w < 760.0 {
        1
    } else if content_w < 1360.0 {
        2
    } else {
        3
    }
}

/// Listen `Audio Spheres` Quick Picks columns (`#137`):
/// `< 680px` -> `2`, `680..980px` -> `3`, `980..1440px` -> `4`, `>= 1440px` -> `5`.
#[inline]
pub fn responsive_sphere_cols(content_w: f32) -> usize {
    if content_w < 680.0 {
        2
    } else if content_w < 980.0 {
        3
    } else if content_w < 1440.0 {
        4
    } else {
        5
    }
}

/// Listen `Releases` & Library multi-column grids (`#137`):
/// `< 780px` -> `1`, `780..1360px` -> `2`, `>= 1360px` -> `3`.
#[inline]
pub fn responsive_list_cols(content_w: f32) -> usize {
    if content_w < 780.0 {
        1
    } else if content_w < 1360.0 {
        2
    } else {
        3
    }
}

/// Exact mathematically locked `16:9` thumbnail height for `cols` columns separated by `gap`.
#[inline]
pub fn grid_16_9_thumb_height(content_w: f32, cols: usize, gap: f32) -> f32 {
    let cols_f = cols.max(1) as f32;
    let card_w = ((content_w - gap * (cols_f - 1.0)) / cols_f).max(160.0);
    (card_w * 9.0 / 16.0).round()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responsive_video_breakpoints_cover_narrow_to_ultrawide() {
        assert_eq!(responsive_video_cols(500.0), 1);
        assert_eq!(responsive_video_cols(640.0), 2);
        assert_eq!(responsive_video_cols(959.0), 2);
        assert_eq!(responsive_video_cols(960.0), 3);
        assert_eq!(responsive_video_cols(1319.0), 3);
        assert_eq!(responsive_video_cols(1320.0), 4);
        assert_eq!(responsive_video_cols(1719.0), 4);
        assert_eq!(responsive_video_cols(1720.0), 5);
        assert_eq!(responsive_video_cols(2400.0), 5);
    }

    #[test]
    fn responsive_continue_sphere_and_list_breakpoints_match_spec() {
        assert_eq!(responsive_continue_cols(600.0), 1);
        assert_eq!(responsive_continue_cols(900.0), 2);
        assert_eq!(responsive_continue_cols(1440.0), 3);

        assert_eq!(responsive_sphere_cols(560.0), 2);
        assert_eq!(responsive_sphere_cols(820.0), 3);
        assert_eq!(responsive_sphere_cols(1150.0), 4);
        assert_eq!(responsive_sphere_cols(1600.0), 5);

        assert_eq!(responsive_list_cols(640.0), 1);
        assert_eq!(responsive_list_cols(1024.0), 2);
        assert_eq!(responsive_list_cols(1500.0), 3);
    }

    #[test]
    fn grid_16_9_thumb_height_preserves_exact_aspect_ratio() {
        // 4 columns on 1408px with 16px gaps -> (1408 - 48) / 4 = 340px -> 340 * 9 / 16 = 191.25 -> 191px
        assert_eq!(grid_16_9_thumb_height(1408.0, 4, 16.0), 191.0);
        // 3 columns on 1120px with 16px gaps -> (1120 - 32) / 3 = 362.67px -> 204px
        assert_eq!(grid_16_9_thumb_height(1120.0, 3, 16.0), 204.0);
    }

    #[test]
    fn back_to_top_threshold_only_triggers_past_320px() {
        assert!(!is_scroll_y_past_threshold(0.0));
        assert!(!is_scroll_y_past_threshold(-120.0));
        assert!(!is_scroll_y_past_threshold(-320.0));
        assert!(is_scroll_y_past_threshold(-320.5));
        assert!(is_scroll_y_past_threshold(-960.0));
    }

    #[test]
    fn sticky_header_bg_adapts_across_all_three_atmospheres() {
        let light = sticky_header_bg(0.0, 0.0);
        let cinema = sticky_header_bg(1.0, 0.0);
        let glass = sticky_header_bg(1.0, 1.0);
        assert!(light.l > 0.85, "light header should be bright");
        assert!(cinema.l < 0.15, "cinema header should be dark");
        assert!(
            glass.a < 0.5 && glass.a > 0.2,
            "dark glass header should stay translucent smoked glass"
        );
    }
}
