pub mod channel;
pub mod library;
pub mod listen;
pub mod stage;
pub mod watch;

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
}
