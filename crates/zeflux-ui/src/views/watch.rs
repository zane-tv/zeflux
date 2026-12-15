use crate::icons::{render_icon, IconKind};
use crate::loading::{render_card_grid_skeleton, render_liquid_arc_spinner};
use crate::motion::{ease_out_cubic, stagger_progress};
use crate::state::{
    format_views, ContextMenuOrigin, FeedState, ScrollTarget, SortMenuTarget, ZefluxAppShell,
};
use crate::text::clean_clamp;
use crate::tooltip::zeflux_tooltip;
use crate::views::{
    feed_sort_label, grid_16_9_thumb_height, inner_content_w, is_scrolled_past_top_threshold,
    render_back_to_top_pill, render_sort_pill, responsive_continue_cols, responsive_video_cols,
    sticky_header_bg,
};
use gpui::{
    canvas, div, fill, img, linear_color_stop, linear_gradient, point, prelude::*, px, quad, rgb,
    rgba, size, BorderStyle, Bounds, Context, Corners, Edges, FontWeight, Hsla, MouseButton,
    ObjectFit, Pixels, Rgba, SharedString,
};
use zeflux_core::{
    model::format_duration, sort_media_indices_by_feed, FeedSort, MediaItem, PlaybackMode,
    ZefluxPalette,
};
use zeflux_yt::InboxItem;

/// Apple TV+ × MUBI × Criterion Editorial Watch Home (#141):
/// - Full-bleed `360px` Cinema Backdrop Hero with aspect-matched zero-corner-bleed artwork,
///   soft dominant-RGB Ambient Hero Aura Bleed, multi-stop directional cinema scrim,
///   frosted glass CTA pills, and 5-Pick Featured Carousel Switcher.
/// - Sleek `Continue Watching` resume filmstrip (`1`/`2`/`3` responsive cols) with crisp
///   `3px` Ember `#ff4704` bottom thumbnail progress bar & hover quick-actions.
/// - Frameless `1 → 5` column `16:9` cinema poster grids with hover-only frosted glass
///   quick-action icon pills (zero resting clutter) + Right-Click Glass Context Menu.
pub fn render_watch_view(
    shell: &ZefluxAppShell,
    content_width: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let active_filter = shell.watch_filter;
    let inner_w = inner_content_w(content_width);
    let filter_labels: [&str; 5] = [s.all, s.music, s.live, s.long, s.inbox];
    let pal = *palette;
    let view_w = content_width.max(320.0);
    let header_bg = sticky_header_bg(shell.atmosphere_t, shell.glass_t);
    let show_back_to_top = is_scrolled_past_top_threshold(&shell.watch_scroll);
    let watch_refreshing = if active_filter == 4 {
        shell.inbox_loading
    } else {
        matches!(shell.active_watch_feed(), FeedState::Loading)
    };
    let watch_sort = shell.watch_sort;
    let loading_phase = shell.loading_anim_phase;
    let reduced_motion = shell.is_reduced_motion();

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
        // 1. Pinned Compact Sticky Header (Title + 5 Filter Pills + Refresh)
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
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .id("watch-sticky-title")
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
                            shell.scroll_to_top(ScrollTarget::Watch, cx);
                        }))
                        .child(if active_filter == 4 {
                            s.subscription_inbox
                        } else {
                            s.watch
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_end()
                        .gap(px(6.0))
                        .children(filter_labels.iter().enumerate().map(|(idx, &label)| {
                            let active = active_filter == idx;
                            div()
                                .id(SharedString::from(format!("watch-filter-{idx}")))
                                .flex_none()
                                .h(px(30.0))
                                .px(px(13.0))
                                .rounded_full()
                                .border_1()
                                .border_color(if active {
                                    palette.cta_fill
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .bg(if active {
                                    palette.cta_fill
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if active {
                                    palette.cta_text
                                } else {
                                    palette.text_muted
                                })
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .hover(|st| {
                                    if active {
                                        st
                                    } else {
                                        st.bg(palette.plate).text_color(palette.text_primary)
                                    }
                                })
                                .when(active, |pill| {
                                    pill.tooltip(move |_, cx| {
                                        zeflux_tooltip(s.back_to_top, None, pal, cx)
                                    })
                                })
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.select_watch_filter(idx, cx);
                                }))
                                .child(label)
                        }))
                        .child(render_sort_pill(
                            "watch-sort-pill",
                            feed_sort_label(watch_sort, &s),
                            watch_sort != FeedSort::Default,
                            false,
                            s.sort_label,
                            pal,
                            cx.listener(|shell, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                shell.toggle_sort_popover(SortMenuTarget::Watch, ev.position, cx);
                            }),
                        ))
                        .child(
                            div()
                                .id("watch-refresh-btn")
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
                                    if shell.watch_filter == 4 {
                                        shell.refresh_subscription_inbox(cx);
                                    } else {
                                        shell.refresh_watch_filter_feed(shell.watch_filter, cx);
                                    }
                                }))
                                .child(if watch_refreshing {
                                    render_liquid_arc_spinner(
                                        13.0,
                                        1.6,
                                        palette.text_secondary,
                                        loading_phase,
                                        reduced_motion,
                                    )
                                    .into_any_element()
                                } else {
                                    render_icon(
                                        IconKind::Refresh,
                                        px(14.0),
                                        palette.text_secondary,
                                    )
                                    .into_any_element()
                                }),
                        ),
                ),
        )
        // 2. Scrollable Watch Content Body
        .child(
            div()
                .id("watch-view-scroll")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&shell.watch_scroll)
                .on_scroll_wheel(cx.listener(|shell, _, _, cx| {
                    shell.check_infinite_scroll(cx);
                    shell.sync_back_to_top(ScrollTarget::Watch, cx);
                }))
                .child(
                    div()
                        .w(px(content_width.max(320.0)))
                        .max_w_full()
                        .min_w_0()
                        .px(px(32.0))
                        .pt(px(20.0))
                        .pb(px(124.0))
                        .flex()
                        .flex_col()
                        .gap(px(28.0))
                .when(shell.is_account_session_expired(), |col| {
                    col.child(super::render_session_expired_banner(
                        shell, "watch", palette, cx,
                    ))
                })
                // Main Feed Body OR Smart Subscription Inbox
                .child(if active_filter == 4 {
                    render_subscription_inbox_section(shell, inner_w, palette, cx).into_any_element()
                } else {
                    match shell.active_watch_feed() {
                        FeedState::Loading => render_card_grid_skeleton(
                            inner_w,
                            responsive_video_cols(inner_w),
                            2,
                            true,
                            loading_phase,
                            reduced_motion,
                            palette,
                            shell.atmosphere_t,
                        )
                        .into_any_element(),
                        FeedState::Error(err) => {
                            let err_msg = err.clone();
                            let signed_in = shell.active_account.is_some();
                            div()
                                .w_full()
                                .min_w_0()
                                .p(px(28.0))
                                .rounded(px(24.0))
                                .bg(palette.panel)
                                .border_1()
                                .border_color(palette.border_hairline)
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .text_size(px(18.0))
                                        .font_weight(FontWeight::LIGHT)
                                        .text_color(palette.text_primary)
                                        .child(s.unable_to_load_feed),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .text_size(px(13.0))
                                        .text_color(palette.text_muted)
                                        .child(err_msg),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("watch-retry-btn")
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
                                                .on_click(cx.listener(move |shell, _, _, cx| {
                                                    shell.refresh_watch_filter_feed(
                                                        active_filter,
                                                        cx,
                                                    );
                                                }))
                                                .child(s.retry),
                                        )
                                        .when(active_filter != 0, |row| {
                                            row.child(
                                                div()
                                                    .id("watch-error-show-all")
                                                    .h(px(36.0))
                                                    .px(px(18.0))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(palette.border_strong)
                                                    .text_color(palette.text_primary)
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .hover(|st| st.bg(palette.plate))
                                                    .on_click(cx.listener(|shell, _, _, cx| {
                                                        shell.select_watch_filter(0, cx);
                                                    }))
                                                    .child(s.show_all),
                                            )
                                        })
                                        .when(signed_in, |row| {
                                            row.child(
                                                div()
                                                    .id("watch-error-resignin")
                                                    .h(px(36.0))
                                                    .px(px(18.0))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(palette.border_strong)
                                                    .text_color(palette.text_primary)
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .hover(|st| st.bg(palette.plate))
                                                    .on_click(cx.listener(|shell, _, _, cx| {
                                                        shell.open_sign_in_modal(cx);
                                                    }))
                                                    .child(s.re_sign_in),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id("watch-error-local")
                                                .h(px(36.0))
                                                .px(px(18.0))
                                                .rounded_full()
                                                .border_1()
                                                .border_color(palette.border_strong)
                                                .text_color(palette.text_primary)
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .hover(|st| st.bg(palette.plate))
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    shell.open_local_file_dialog(cx);
                                                }))
                                                .child(s.open_file),
                                        ),
                                )
                                .into_any_element()
                        }
                        FeedState::Loaded(items) => {
                            if items.is_empty() {
                                let signed_in = shell.active_account.is_some();
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .p(px(28.0))
                                    .rounded(px(22.0))
                                    .bg(palette.panel)
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .font_weight(FontWeight::LIGHT)
                                            .text_color(palette.text_primary)
                                            .child(if active_filter == 0 {
                                                s.watch_empty_feed
                                            } else {
                                                s.watch_empty_filter
                                            }),
                                    )
                                    .when(signed_in, |col| {
                                        col.child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(palette.text_muted)
                                                .child(s.watch_empty_signed_in_hint),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .id("watch-empty-refresh")
                                                    .h(px(34.0))
                                                    .px(px(16.0))
                                                    .rounded_full()
                                                    .bg(palette.cta_fill)
                                                    .text_color(palette.cta_text)
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(
                                                        move |shell, _, _, cx| {
                                                            shell.refresh_watch_filter_feed(
                                                                active_filter,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(s.refresh),
                                            )
                                            .when(active_filter != 0, |row| {
                                                row.child(
                                                    div()
                                                        .id("watch-empty-show-all")
                                                        .h(px(34.0))
                                                        .px(px(16.0))
                                                        .rounded_full()
                                                        .border_1()
                                                        .border_color(palette.border_strong)
                                                        .text_color(palette.text_primary)
                                                        .text_size(px(12.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .flex()
                                                        .items_center()
                                                        .cursor_pointer()
                                                        .hover(|st| st.bg(palette.plate))
                                                        .on_click(cx.listener(
                                                            |shell, _, _, cx| {
                                                                shell.select_watch_filter(0, cx);
                                                            },
                                                        ))
                                                        .child(s.show_all),
                                                )
                                            })
                                            .when(signed_in, |row| {
                                                row.child(
                                                    div()
                                                        .id("watch-empty-resignin")
                                                        .h(px(34.0))
                                                        .px(px(16.0))
                                                        .rounded_full()
                                                        .border_1()
                                                        .border_color(palette.border_strong)
                                                        .text_color(palette.text_primary)
                                                        .text_size(px(12.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .flex()
                                                        .items_center()
                                                        .cursor_pointer()
                                                        .hover(|st| st.bg(palette.plate))
                                                        .on_click(cx.listener(
                                                            |shell, _, _, cx| {
                                                                shell.open_sign_in_modal(cx);
                                                            },
                                                        ))
                                                        .child(s.re_sign_in),
                                                )
                                            }),
                                    )
                                    .into_any_element()
                            } else {
                                let featured_count = items.len().min(5);
                                let hero_idx = shell.watch_hero_index % featured_count;
                                let hero = items[hero_idx].clone();

                                let video_cols = responsive_video_cols(inner_w);
                                let strip_thumb_h =
                                    grid_16_9_thumb_height(inner_w, video_cols, 16.0);
                                let grid_thumb_h =
                                    grid_16_9_thumb_height(inner_w, video_cols, 18.0);
                                let cont_cols = responsive_continue_cols(inner_w);

                                // Exclude only the active hero item so switching picks keeps the rest alive cleanly
                                let remaining_raw: Vec<MediaItem> = items
                                    .iter()
                                    .enumerate()
                                    .filter(|(i, _)| *i != hero_idx)
                                    .map(|(_, it)| it.clone())
                                    .collect();
                                let sorted_rem_indices =
                                    sort_media_indices_by_feed(&remaining_raw, shell.watch_sort);
                                let remaining: Vec<MediaItem> = sorted_rem_indices
                                    .into_iter()
                                    .map(|idx| remaining_raw[idx].clone())
                                    .collect();
                                let strip_items: Vec<MediaItem> =
                                    remaining.iter().take(video_cols).cloned().collect();
                                let grid_items: Vec<MediaItem> =
                                    remaining.iter().skip(video_cols).cloned().collect();

                                let continue_items: Vec<(MediaItem, f64)> = shell
                                    .history
                                    .iter()
                                    .filter(|h| !h.item.is_music && h.position_sec > 2.0)
                                    .take(cont_cols)
                                    .map(|h| (h.item.clone(), h.position_sec))
                                    .collect();

                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(34.0))
                                    // 1. Full-Bleed Cinema Backdrop Hero + Ambient Hero Aura Bleed + 5-Pick Switcher
                                    .child(render_cinema_hero(
                                        shell,
                                        &hero,
                                        hero_idx,
                                        featured_count,
                                        inner_w,
                                        palette,
                                        cx,
                                    ))
                                    // 2. Continue Watching Resume Filmstrip (1/2/3 cols, 3px Ember progress bar)
                                    .when(!continue_items.is_empty(), |col| {
                                        let missing = cont_cols.saturating_sub(continue_items.len());
                                        col.child(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(14.0))
                                                .child(
                                                    div()
                                                        .text_size(px(18.0))
                                                        .font_weight(FontWeight::NORMAL)
                                                        .text_color(palette.text_primary)
                                                        .child(s.continue_watching),
                                                )
                                                .child(
                                                    div()
                                                        .id("watch-continue-strip")
                                                        .w_full()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_row()
                                                        .gap(px(16.0))
                                                        .children(continue_items.into_iter().map(
                                                            |(item, pos)| {
                                                                render_continue_watching_card(
                                                                    shell, &item, pos, cont_cols,
                                                                    palette, cx,
                                                                )
                                                            },
                                                        ))
                                                        .children((0..missing).map(|_| {
                                                            div().flex_1().min_w_0()
                                                        })),
                                                ),
                                        )
                                    })
                                    // 3. Up Next (Frameless Cinema Poster Strip, 1 → 5 cols)
                                    .when(!strip_items.is_empty(), |col| {
                                        let missing = video_cols.saturating_sub(strip_items.len());
                                        col.child(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(14.0))
                                                .child(
                                                    div()
                                                        .text_size(px(18.0))
                                                        .font_weight(FontWeight::NORMAL)
                                                        .text_color(palette.text_primary)
                                                        .child(s.up_next),
                                                )
                                                .child(
                                                    div()
                                                        .id("watch-filmstrip")
                                                        .w_full()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_row()
                                                        .gap(px(16.0))
                                                        .children(
                                                            strip_items
                                                                .iter()
                                                                .enumerate()
                                                                .map(|(idx, item)| {
                                                                    let p = stagger_progress(
                                                                        shell.route_enter_elapsed_ms(),
                                                                        idx,
                                                                        22.0,
                                                                        180.0,
                                                                    );
                                                                    div()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .pt(px(10.0 * (1.0 - p)))
                                                                        .opacity(0.35 + 0.65 * p)
                                                                        .child(render_frameless_video_card(
                                                                            shell,
                                                                            item,
                                                                            strip_thumb_h,
                                                                            &format!("strip-{idx}"),
                                                                            ContextMenuOrigin::General,
                                                                            false,
                                                                            palette,
                                                                            cx,
                                                                        ))
                                                                }),
                                                        )
                                                        .children((0..missing).map(|_| {
                                                            div().flex_1().min_w_0()
                                                        })),
                                                ),
                                        )
                                    })
                                    // 4. Responsive 1 → 5 Column Frameless Cinema Video Grid
                                    .when(!grid_items.is_empty(), |col| {
                                        let rows: Vec<Vec<MediaItem>> = grid_items
                                            .chunks(video_cols)
                                            .map(|c| c.to_vec())
                                            .collect();
                                        col.child(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(14.0))
                                                .child(
                                                    div()
                                                        .text_size(px(18.0))
                                                        .font_weight(FontWeight::NORMAL)
                                                        .text_color(palette.text_primary)
                                                        .child(s.more_videos),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(26.0))
                                                        .children(rows.into_iter().enumerate().map(
                                                            |(r_idx, row_items)| {
                                                                let missing = video_cols
                                                                    .saturating_sub(row_items.len());
                                                                div()
                                                                    .w_full()
                                                                    .min_w_0()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .gap(px(18.0))
                                                                    .children(
                                                                        row_items
                                                                            .into_iter()
                                                                            .enumerate()
                                                                            .map(|(c_idx, it)| {
                                                                                render_frameless_video_card(
                                                                                    shell,
                                                                                    &it,
                                                                                    grid_thumb_h,
                                                                                    &format!(
                                                                                        "g-{r_idx}-{c_idx}"
                                                                                    ),
                                                                                    ContextMenuOrigin::General,
                                                                                    false,
                                                                                    palette,
                                                                                    cx,
                                                                                )
                                                                            }),
                                                                    )
                                                                    .children((0..missing).map(
                                                                        |_| div().flex_1().min_w_0(),
                                                                    ))
                                                            },
                                                        )),
                                                ),
                                        )
                                    })
                                    // Quiet bottom Infinite Scroll footer pill
                                    .when(
                                        shell.active_watch_loading_more()
                                            || shell.active_watch_continuation().is_some(),
                                        |col| {
                                            let loading = shell.active_watch_loading_more();
                                            col.child(
                                                div()
                                                    .w_full()
                                                    .pt(px(6.0))
                                                    .flex()
                                                    .justify_center()
                                                    .child(
                                                        div()
                                                            .id("watch-load-more-pill")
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
                                                                    .on_click(cx.listener(
                                                                        |shell, _, _, cx| {
                                                                            shell.load_more_watch_feed(
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                            })
                                                            .when(loading, |b| {
                                                                b.child(render_liquid_arc_spinner(
                                                                    13.0,
                                                                    1.6,
                                                                    palette.text_secondary,
                                                                    loading_phase,
                                                                    reduced_motion,
                                                                ))
                                                            })
                                                            .child(s.load_more),
                                                    ),
                                            )
                                        },
                                    )
                                    .into_any_element()
                            }
                        }
                    }
                }),
                ),
        )
        // 3. Floating Frosted-Glass Back-to-Top (`↑`) Pill (strictly when scrolled > 320px)
        .when(show_back_to_top, |c| {
            c.child(render_back_to_top_pill(
                "watch-back-to-top",
                112.0,
                24.0,
                s.back_to_top,
                pal,
                shell.atmosphere_t,
                shell.glass_t,
                cx.listener(|shell, _, _, cx| {
                    shell.scroll_to_top(ScrollTarget::Watch, cx);
                }),
            ))
        })
}

/// Paint a diffused multi-ring Ambient Hero Aura Bleed around the Cinema Hero frame
/// tinted from the active Hero thumbnail's dominant RGB (`0.18` Obsidian, `0.09` Editorial Light).
fn paint_hero_aura_bleed(
    window: &mut gpui::Window,
    bounds: Bounds<Pixels>,
    aura_rgb: [f32; 3],
    atmosphere_t: f32,
) {
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    if bw < 24.0 || bh < 24.0 {
        return;
    }
    let atm = atmosphere_t.clamp(0.0, 1.0);
    let peak_alpha = 0.09 + 0.09 * atm;
    let rings: [(f32, f32, f32); 3] = [
        (36.0, -8.0, 0.36),
        (20.0, -4.0, 0.62),
        (9.0, -1.0, 0.92),
    ];
    for (expand, y_bias, weight) in rings {
        let a = (peak_alpha * weight).clamp(0.0, 0.22);
        let col: Hsla = Rgba {
            r: aura_rgb[0].clamp(0.0, 1.0),
            g: aura_rgb[1].clamp(0.0, 1.0),
            b: aura_rgb[2].clamp(0.0, 1.0),
            a,
        }
        .into();
        let glow_b = Bounds::new(
            point(px(ox - expand), px(oy - expand * 0.65 + y_bias)),
            size(px(bw + expand * 2.0), px(bh + expand * 1.15)),
        );
        window.paint_quad(quad(
            glow_b,
            Corners::all(px(24.0 + expand * 0.6)),
            col,
            Edges::all(px(0.0)),
            col,
            BorderStyle::Solid,
        ));
    }
}

/// Paint the Apple TV+ / MUBI directional cinema scrim (`bottom-left 0.88 -> mid 0.42 -> upper-right 0.0`)
/// directly inside `bounds` with exact `24px` Metal-antialiased corners.
fn paint_hero_cinema_scrim(window: &mut gpui::Window, bounds: Bounds<Pixels>, radius: Pixels) {
    let dark_bot: Hsla = Rgba {
        r: 0.043,
        g: 0.039,
        b: 0.035,
        a: 0.88,
    }
    .into();
    let dark_mid: Hsla = Rgba {
        r: 0.043,
        g: 0.039,
        b: 0.035,
        a: 0.36,
    }
    .into();
    let dark_clear: Hsla = Rgba {
        r: 0.043,
        g: 0.039,
        b: 0.035,
        a: 0.0,
    }
    .into();

    // 1. Vertical bottom-to-top cinema veil (heavy bottom for crisp typography, crystal clear top)
    let v_grad = linear_gradient(
        180.0,
        linear_color_stop(dark_clear, 0.14),
        linear_color_stop(dark_bot, 1.0),
    );
    window.paint_quad(fill(bounds, v_grad).corner_radii(Corners::all(radius)));

    // 2. Horizontal left-to-right readability veil so upper-right artwork radiates vividly
    let h_grad = linear_gradient(
        90.0,
        linear_color_stop(dark_mid, 0.0),
        linear_color_stop(dark_clear, 0.68),
    );
    window.paint_quad(fill(bounds, h_grad).corner_radii(Corners::all(radius)));

    // 3. Subtle 1px specular glass rim around the 24px cinema frame
    window.paint_quad(quad(
        bounds,
        Corners::all(radius),
        gpui::transparent_black(),
        Edges::all(px(1.0)),
        rgba(0xffffff26),
        BorderStyle::Solid,
    ));
}

/// Full-Bleed `360px` Cinema Backdrop Hero + Ambient Hero Aura Bleed + Featured 5-Pick Switcher (#141).
fn render_cinema_hero(
    shell: &ZefluxAppShell,
    item: &MediaItem,
    hero_idx: usize,
    featured_count: usize,
    inner_w: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let pal = *palette;
    let atmo_t = shell.atmosphere_t;
    let hero_h = if inner_w < 720.0 { 300.0_f32 } else { 360.0_f32 };
    let hero_aspect = (inner_w / hero_h).clamp(1.6, 4.6);
    let eff_url = ZefluxAppShell::effective_thumbnail_url(item);
    let backdrop = shell.thumbnail_hero_backdrop(eff_url.as_deref(), hero_aspect);
    // Smooth 120Hz spring-morphed ambient hero RGB (#158)
    let aura_rgb = shell.hero_aura_spring.value();
    let backdrop_img = backdrop.map(|(img, _)| img);
    let prev_backdrop_img = shell.hero_prev_backdrop.clone();
    let hero_fade = shell
        .hero_transition_start
        .map(|st| ease_out_cubic((st.elapsed().as_secs_f32() / 0.32).clamp(0.0, 1.0)))
        .unwrap_or(1.0);
    let hero_parallax_x = (1.0 - hero_fade) * 18.0 * shell.hero_transition_dir;
    let current_backdrop_for_prev = backdrop_img.clone();
    let current_backdrop_for_next = backdrop_img.clone();
    let current_backdrop_for_dots = backdrop_img.clone();

    let hero_ch_avatar_url = shell.channel_avatar_for_item(item);
    let hero_ch_avatar = shell.thumbnail_avatar(hero_ch_avatar_url.as_deref());
    let hero_ch_initial = item
        .channel
        .chars()
        .next()
        .unwrap_or('·')
        .to_uppercase()
        .to_string();
    let hero_ch_name = item.channel.clone();
    let item_ch_open = item.clone();

    let is_subbed = shell.is_item_channel_subscribed(item);
    let mut meta_parts = vec![clean_clamp(&item.channel, 34)];
    if item.duration_sec > 0.0 {
        meta_parts.push(format_duration(item.duration_sec));
    }
    if let Some(v) = item.view_count {
        meta_parts.push(format!("{} views", format_views(v)));
    }
    if let Some(ref pub_txt) = item.published_text {
        if !pub_txt.is_empty() {
            meta_parts.push(pub_txt.clone());
        }
    }
    let meta_line = meta_parts.join(" · ");

    let item_watch = item.clone();
    let item_audio = item.clone();
    let item_dl = item.clone();
    let item_sub = item.clone();
    let item_bg_click = item.clone();
    let item_ctx = item.clone();
    let sub_tip = if is_subbed { s.subscribed } else { s.subscribe };
    let dot_widths: [f32; 5] = std::array::from_fn(|i| shell.hero_dot_springs[i].value.clamp(4.0, 22.0));

    // Outer non-clipping wrapper allows the soft Ambient Hero Aura Bleed to glow organically outside the 24px card!
    div()
        .id("watch-cinema-hero")
        .w_full()
        .min_w_0()
        .h(px(hero_h))
        .relative()
        .rounded(px(24.0))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                shell.open_context_menu(
                    item_ctx.clone(),
                    ev.position,
                    ContextMenuOrigin::General,
                    None,
                    cx,
                );
            }),
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.play_item(item_bg_click.clone(), PlaybackMode::CinemaVideo, true, cx);
        }))
        // Layer 1a: Ambient Hero Aura Bleed + Backing Plate + Outgoing Hero Backdrop (320ms optical crossfade #158)
        .child(
            div().absolute().inset_0().child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let radius = px(24.0);
                        paint_hero_aura_bleed(window, bounds, aura_rgb, atmo_t);
                        window.paint_quad(quad(
                            bounds,
                            Corners::all(radius),
                            rgba(0x141210ff),
                            Edges::all(px(0.0)),
                            rgba(0x141210ff),
                            BorderStyle::Solid,
                        ));
                        if hero_fade < 0.995 {
                            if let Some(ref prev_img) = prev_backdrop_img {
                                let _ = window.paint_image(
                                    bounds,
                                    Corners::all(radius),
                                    prev_img.clone(),
                                    0,
                                    false,
                                );
                            }
                        }
                    },
                )
                .size_full(),
            ),
        )
        // Layer 1b: Active Hero Backdrop Fading In Smoothly over Outgoing Frame (zero corner bleed)
        .child(
            div()
                .absolute()
                .inset_0()
                .opacity(hero_fade)
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let radius = px(24.0);
                            if let Some(ref img_handle) = backdrop_img {
                                let _ = window.paint_image(
                                    bounds,
                                    Corners::all(radius),
                                    img_handle.clone(),
                                    0,
                                    false,
                                );
                            }
                        },
                    )
                    .size_full(),
                ),
        )
        // Layer 1c: Crisp Directional Cinema Scrim + 1px Specular Frame Rim on top of both backdrops
        .child(
            div().absolute().inset_0().child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_hero_cinema_scrim(window, bounds, px(24.0));
                    },
                )
                .size_full(),
            ),
        )
        // Layer 2: Bottom Editorial Overlay (Left: Channel Avatar + Meta + 35px Whisper Title + CTAs | Right: 5-Pick Switcher)
        .child(
            div()
                .size_full()
                .p(px(28.0))
                .flex()
                .flex_row()
                .items_end()
                .justify_between()
                .gap(px(20.0))
                // Bottom-Left Hero Copy & Frosted Glass CTAs (with silky ±18px -> 0px parallax settle)
                .child(
                    div()
                        .flex_1()
                        .max_w(px(740.0))
                        .min_w_0()
                        .ml(px(hero_parallax_x))
                        .opacity(0.35 + 0.65 * hero_fade)
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                // 24×24 Clickable Circular Channel Avatar (#165)
                                .child(
                                    div()
                                        .id("hero-channel-avatar")
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .flex_none()
                                        .rounded_full()
                                        .overflow_hidden()
                                        .bg(rgba(0xfdfcfc28))
                                        .border_1()
                                        .border_color(rgba(0xffffff44))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .tooltip(move |_, cx| {
                                            zeflux_tooltip(hero_ch_name.clone(), None, pal, cx)
                                        })
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.open_channel_for_item(&item_ch_open, cx);
                                        }))
                                        .child(if let Some(av) = hero_ch_avatar {
                                            img(av)
                                                .size_full()
                                                .rounded_full()
                                                .object_fit(ObjectFit::Contain)
                                                .into_any_element()
                                        } else {
                                            div()
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgba(0xfdfcfce6))
                                                .child(hero_ch_initial)
                                                .into_any_element()
                                        }),
                                )
                                .when(item.is_live, |row| {
                                    row.child(
                                        div()
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded_full()
                                            .bg(palette.semantic_live)
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(0xffffff))
                                            .child("LIVE"),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .line_clamp(1)
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgba(0xf7f5f2cc))
                                        .child(meta_line),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .line_clamp(2)
                                .text_size(if inner_w < 720.0 { px(26.0) } else { px(35.0) })
                                .line_height(if inner_w < 720.0 { px(32.0) } else { px(42.0) })
                                .font_weight(FontWeight::LIGHT)
                                .text_color(rgba(0xfdfcfcff))
                                .child(clean_clamp(&item.title, 96)),
                        )
                        .child(
                            div()
                                .pt(px(4.0))
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                // Primary Solid Chalk White `Watch` CTA
                                .child(
                                    div()
                                        .id("hero-watch-btn")
                                        .h(px(38.0))
                                        .px(px(18.0))
                                        .rounded_full()
                                        .bg(rgb(0xfdfcfc))
                                        .text_color(rgb(0x0b0a09))
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(7.0))
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(rgb(0xffffff)))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.play_item(
                                                item_watch.clone(),
                                                PlaybackMode::CinemaVideo,
                                                true,
                                                cx,
                                            );
                                        }))
                                        .child(render_icon(
                                            IconKind::Play,
                                            px(12.5),
                                            rgb(0x0b0a09).into(),
                                        ))
                                        .child(s.watch),
                                )
                                // Frosted Translucent Glass `Audio` CTA
                                .child(
                                    div()
                                        .id("hero-audio-btn")
                                        .h(px(38.0))
                                        .px(px(16.0))
                                        .rounded_full()
                                        .bg(rgba(0xfdfcfc24))
                                        .border_1()
                                        .border_color(rgba(0xffffff38))
                                        .text_color(rgba(0xfdfcfcff))
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(7.0))
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(rgba(0xfdfcfc38)))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.play_item(
                                                item_audio.clone(),
                                                PlaybackMode::AudioStudio,
                                                true,
                                                cx,
                                            );
                                        }))
                                        .child(render_icon(
                                            IconKind::AudioWave,
                                            px(14.0),
                                            rgba(0xfdfcfcff).into(),
                                        ))
                                        .child(s.audio),
                                )
                                // Crisp Circular Frosted Glass `Download` Icon Button
                                .child(
                                    div()
                                        .id("hero-download-btn")
                                        .w(px(38.0))
                                        .h(px(38.0))
                                        .rounded_full()
                                        .bg(rgba(0xfdfcfc1c))
                                        .border_1()
                                        .border_color(rgba(0xffffff30))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(rgba(0xfdfcfc33)))
                                        .tooltip(move |_, cx| {
                                            zeflux_tooltip(s.download, None, pal, cx)
                                        })
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.open_download_picker(item_dl.clone(), cx);
                                        }))
                                        .child(render_icon(
                                            IconKind::Download,
                                            px(15.0),
                                            rgba(0xfdfcfcff).into(),
                                        )),
                                )
                                // Crisp Circular Frosted Glass `Subscribe` Icon Button
                                .child(
                                    div()
                                        .id("hero-sub-btn")
                                        .w(px(38.0))
                                        .h(px(38.0))
                                        .rounded_full()
                                        .bg(if is_subbed {
                                            rgba(0xfdfcfce6)
                                        } else {
                                            rgba(0xfdfcfc1c)
                                        })
                                        .border_1()
                                        .border_color(rgba(0xffffff30))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|st| {
                                            if is_subbed {
                                                st
                                            } else {
                                                st.bg(rgba(0xfdfcfc33))
                                            }
                                        })
                                        .tooltip(move |_, cx| {
                                            zeflux_tooltip(sub_tip, None, pal, cx)
                                        })
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.toggle_subscription_for_item(&item_sub, cx);
                                        }))
                                        .child(render_icon(
                                            if is_subbed {
                                                IconKind::BellSubscribed
                                            } else {
                                                IconKind::BellOutline
                                            },
                                            px(15.0),
                                            if is_subbed {
                                                rgb(0x0b0a09).into()
                                            } else {
                                                rgba(0xfdfcfcff).into()
                                            },
                                        )),
                                ),
                        ),
                )
                // Bottom-Right: Featured 5-Pick Switcher (‹ + 5 pill dots + ›)
                .when(featured_count > 1, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .h(px(32.0))
                            .px(px(6.0))
                            .rounded_full()
                            .bg(rgba(0x0b0a0978))
                            .border_1()
                            .border_color(rgba(0xffffff24))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("hero-pick-prev")
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(rgba(0xffffff26)))
                                    .tooltip(move |_, cx| {
                                        zeflux_tooltip(s.tt_previous, None, pal, cx)
                                    })
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        cx.stop_propagation();
                                        let next = if shell.watch_hero_index == 0 {
                                            featured_count - 1
                                        } else {
                                            shell.watch_hero_index - 1
                                        };
                                        shell.select_watch_hero(
                                            next,
                                            -1.0,
                                            current_backdrop_for_prev.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(render_icon(
                                        IconKind::ChevronLeft,
                                        px(11.0),
                                        rgba(0xfdfcfce0).into(),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .children((0..featured_count).map(|dot_i| {
                                        let active = dot_i == hero_idx;
                                        let dot_w = dot_widths[dot_i % 5];
                                        let prev_bg = current_backdrop_for_dots.clone();
                                        div()
                                            .id(SharedString::from(format!("hero-dot-{dot_i}")))
                                            .h(px(14.0))
                                            .px(px(1.0))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                cx.stop_propagation();
                                                let dir = if dot_i >= shell.watch_hero_index {
                                                    1.0
                                                } else {
                                                    -1.0
                                                };
                                                shell.select_watch_hero(
                                                    dot_i,
                                                    dir,
                                                    prev_bg.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .w(px(dot_w))
                                                    .h(px(4.0))
                                                    .rounded_full()
                                                    .bg(if active {
                                                        rgba(0xfdfcfcff)
                                                    } else {
                                                        rgba(0xfdfcfc59)
                                                    }),
                                            )
                                    })),
                            )
                            .child(
                                div()
                                    .id("hero-pick-next")
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(rgba(0xffffff26)))
                                    .tooltip(move |_, cx| zeflux_tooltip(s.tt_next, None, pal, cx))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        cx.stop_propagation();
                                        let next = (shell.watch_hero_index + 1) % featured_count;
                                        shell.select_watch_hero(
                                            next,
                                            1.0,
                                            current_backdrop_for_next.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(render_icon(
                                        IconKind::ChevronRight,
                                        px(11.0),
                                        rgba(0xfdfcfce0).into(),
                                    )),
                            ),
                    )
                }),
        )
}

/// Sleek `Continue Watching` Resume Card (`1`/`2`/`3` responsive cols) with exact `16:9` thumbnail
/// (`216×122` / `176×99`), ultra-crisp `3px` Ember `#ff4704` progress bar along the bottom thumbnail edge,
/// hover-only frosted glass quick-action icons, and clean resume time (`5:14 / 5:23`).
fn render_continue_watching_card(
    shell: &ZefluxAppShell,
    item: &MediaItem,
    resume_pos: f64,
    cont_cols: usize,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let eff_url = ZefluxAppShell::effective_thumbnail_url(item);
    let thumb = shell.thumbnail_image(eff_url.as_deref());
    let (thumb_w, thumb_h) = if cont_cols >= 3 {
        (176.0_f32, 99.0_f32)
    } else {
        (216.0_f32, 122.0_f32)
    };
    let frac = if item.duration_sec > 0.0 {
        (resume_pos / item.duration_sec).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let time_label = if item.duration_sec > 0.0 {
        format!(
            "{} / {}",
            format_duration(resume_pos),
            format_duration(item.duration_sec)
        )
    } else {
        format_duration(resume_pos)
    };

    let item_play = item.clone();
    let item_audio = item.clone();
    let item_dl = item.clone();
    let item_ctx = item.clone();
    let id = item.id.clone();
    let grp = SharedString::from(format!("cont-grp-{id}"));
    let pal = *palette;

    div()
        .id(SharedString::from(format!("watch-cont-{id}")))
        .group(grp.clone())
        .flex_1()
        .min_w_0()
        .p(px(8.0))
        .rounded(px(18.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .cursor_pointer()
        .hover(|st| st.border_color(palette.border_strong))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                shell.open_context_menu(
                    item_ctx.clone(),
                    ev.position,
                    ContextMenuOrigin::History,
                    (resume_pos >= 1.0).then_some(resume_pos),
                    cx,
                );
            }),
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.play_item(item_play.clone(), PlaybackMode::CinemaVideo, true, cx);
            if resume_pos > 2.0 {
                shell.seek_to(resume_pos, cx);
            }
        }))
        // Exact 16:9 Thumbnail (`216×122` / `176×99`) + Bottom 3px Ember Progress Bar + Hover Quick-Action Pill
        .child(
            div()
                .w(px(thumb_w))
                .h(px(thumb_h))
                .flex_none()
                .rounded(px(12.0))
                .overflow_hidden()
                .bg(palette.plate)
                .relative()
                .when_some(thumb, |d, image| {
                    d.child(
                        img(image)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .rounded(px(12.0))
                            .object_fit(ObjectFit::Cover),
                    )
                })
                // Hover-only top-right frosted glass quick-action icons
                .child(
                    div()
                        .absolute()
                        .top(px(6.0))
                        .right(px(6.0))
                        .p(px(2.0))
                        .rounded_full()
                        .bg(rgba(0x0b0a09b8))
                        .border_1()
                        .border_color(rgba(0xffffff26))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .opacity(0.0)
                        .group_hover(grp, |st| st.opacity(1.0))
                        .child(
                            div()
                                .id(SharedString::from(format!("watch-cont-aud-{id}")))
                                .w(px(24.0))
                                .h(px(24.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|st| st.bg(rgba(0xffffff28)))
                                .tooltip(move |_, cx| zeflux_tooltip(s.audio, None, pal, cx))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.play_item(
                                        item_audio.clone(),
                                        PlaybackMode::AudioStudio,
                                        true,
                                        cx,
                                    );
                                }))
                                .child(render_icon(
                                    IconKind::AudioWave,
                                    px(12.5),
                                    rgba(0xfdfcfcff).into(),
                                )),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("watch-cont-dl-{id}")))
                                .w(px(24.0))
                                .h(px(24.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|st| st.bg(rgba(0xffffff28)))
                                .tooltip(move |_, cx| zeflux_tooltip(s.download, None, pal, cx))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.open_download_picker(item_dl.clone(), cx);
                                }))
                                .child(render_icon(
                                    IconKind::Download,
                                    px(12.5),
                                    rgba(0xfdfcfcff).into(),
                                )),
                        ),
                )
                // Ultra-crisp 3px Ember #ff4704 luminous progress bar flush along bottom edge
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(3.0))
                        .bg(rgba(0x0b0a0988))
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(frac))
                                .bg(rgb(0xff4704)),
                        ),
                ),
        )
        // Right Clean Metadata + Resume Time
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(thumb_h))
                .py(px(4.0))
                .pr(px(6.0))
                .overflow_hidden()
                .flex()
                .flex_col()
                .justify_between()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .line_clamp(2)
                                .text_size(px(13.5))
                                .line_height(px(18.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(clean_clamp(&item.title, 62)),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .line_clamp(1)
                                .text_size(px(12.0))
                                .text_color(palette.text_muted)
                                .child(clean_clamp(&item.channel, 32)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_tertiary)
                        .child(time_label),
                ),
        )
}

/// Frameless Cinema Poster Video Card (#141) shared across Watch Up Next, Main Feed, Inbox & Channel:
/// - Top: exact `16:9` `rounded(px(16.))` poster with subtle specular hairline border brightening on hover,
///   bottom-right duration pill, and Hover-Only Frosted Glass Quick-Action Pill (`AudioWave` / `QueueAdd` / `Download`).
/// - Bottom: zero box border, `pt(px(10.))`, clean 2-line title + quiet single-line `channel · views · published`.
#[allow(clippy::too_many_arguments)]
pub fn render_frameless_video_card(
    shell: &ZefluxAppShell,
    item: &MediaItem,
    thumb_h: f32,
    tag: &str,
    origin: ContextMenuOrigin,
    dimmed_seen: bool,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let eff_url = ZefluxAppShell::effective_thumbnail_url(item);
    let thumb = shell.thumbnail_image(eff_url.as_deref());
    let ch_avatar_url = shell.channel_avatar_for_item(item);
    let ch_avatar_img = shell.thumbnail_avatar(ch_avatar_url.as_deref());
    let ch_initial = item
        .channel
        .chars()
        .next()
        .unwrap_or('·')
        .to_uppercase()
        .to_string();
    let ch_name_tip = item.channel.clone();
    let item_ch_click = item.clone();
    let pal = *palette;

    let mut sub_parts = vec![clean_clamp(&item.channel, 28)];
    if let Some(v) = item.view_count {
        sub_parts.push(format!("{} views", format_views(v)));
    }
    if let Some(ref pub_txt) = item.published_text {
        if !pub_txt.is_empty() {
            sub_parts.push(pub_txt.clone());
        }
    }
    let subtitle = sub_parts.join(" · ");

    let item_play = item.clone();
    let item_audio = item.clone();
    let item_q = item.clone();
    let item_dl = item.clone();
    let item_ctx = item.clone();
    let id = item.id.clone();
    let grp = SharedString::from(format!("vid-grp-{tag}-{id}"));
    let is_inbox = matches!(origin, ContextMenuOrigin::Inbox);
    let seen_id = item.id.clone();

    div()
        .id(SharedString::from(format!("watch-card-{tag}-{id}")))
        .group(grp.clone())
        .flex_1()
        .min_w_0()
        .opacity(if dimmed_seen { 0.56 } else { 1.0 })
        .flex()
        .flex_col()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                shell.open_context_menu(item_ctx.clone(), ev.position, origin.clone(), None, cx);
            }),
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            if is_inbox {
                shell.mark_inbox_item_seen(&seen_id, cx);
            }
            shell.play_item(item_play.clone(), PlaybackMode::CinemaVideo, true, cx);
        }))
        // 1. Frameless Exact 16:9 Cinema Poster (`rounded(16px)`) + Hover-Only Frosted Glass Quick-Action Pill
        .child(
            div()
                .w_full()
                .h(px(thumb_h))
                .rounded(px(16.0))
                .overflow_hidden()
                .bg(palette.plate)
                .border_1()
                .border_color(palette.border_hairline)
                .group_hover(grp.clone(), |st| st.border_color(palette.border_strong))
                .relative()
                .when_some(thumb, |d, image| {
                    d.child(
                        img(image)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .rounded(px(15.0))
                            .object_fit(ObjectFit::Cover),
                    )
                })
                // Hover-Only Top-Right Frosted Glass Quick-Action Pill (hidden completely at rest!)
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
                        .items_center()
                        .gap(px(2.0))
                        .opacity(0.0)
                        .group_hover(grp, |st| st.opacity(1.0))
                        .child(
                            div()
                                .id(SharedString::from(format!("card-aud-{tag}-{id}")))
                                .w(px(26.0))
                                .h(px(26.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|st| st.bg(rgba(0xffffff2a)))
                                .tooltip(move |_, cx| zeflux_tooltip(s.audio, None, pal, cx))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.play_item(
                                        item_audio.clone(),
                                        PlaybackMode::AudioStudio,
                                        true,
                                        cx,
                                    );
                                }))
                                .child(render_icon(
                                    IconKind::AudioWave,
                                    px(13.0),
                                    rgba(0xfdfcfcff).into(),
                                )),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("card-q-{tag}-{id}")))
                                .w(px(26.0))
                                .h(px(26.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|st| st.bg(rgba(0xffffff2a)))
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_add_to_queue, None, pal, cx)
                                })
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.enqueue_item(item_q.clone(), cx);
                                }))
                                .child(render_icon(
                                    IconKind::QueueAdd,
                                    px(13.0),
                                    rgba(0xfdfcfcff).into(),
                                )),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("card-dl-{tag}-{id}")))
                                .w(px(26.0))
                                .h(px(26.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|st| st.bg(rgba(0xffffff2a)))
                                .tooltip(move |_, cx| zeflux_tooltip(s.download, None, pal, cx))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.open_download_picker(item_dl.clone(), cx);
                                }))
                                .child(render_icon(
                                    IconKind::Download,
                                    px(13.0),
                                    rgba(0xfdfcfcff).into(),
                                )),
                        ),
                )
                // Clean Duration / Live Badge Bottom-Right
                .when(item.is_live || item.duration_sec > 0.0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(8.0))
                            .right(px(8.0))
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(if item.is_live {
                                palette.semantic_live
                            } else {
                                rgba(0x0b0a09c8).into()
                            })
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba(0xf7f5f2ff))
                            .child(if item.is_live {
                                "LIVE".to_string()
                            } else {
                                format_duration(item.duration_sec)
                            }),
                    )
                }),
        )
        // 2. Frameless Gallery Caption Below: 28×28 Circular Channel Avatar + Clean 2-Line Title & Meta (#165)
        .child(
            div()
                .w_full()
                .min_w_0()
                .pt(px(10.0))
                .px(px(2.0))
                .flex()
                .flex_row()
                .items_start()
                .gap(px(10.0))
                // Clickable 28×28 Circular Real Channel Avatar -> opens Editorial Channel Page!
                .child(
                    div()
                        .id(SharedString::from(format!("card-ch-av-{tag}-{id}")))
                        .w(px(28.0))
                        .h(px(28.0))
                        .mt(px(2.0))
                        .flex_none()
                        .rounded_full()
                        .overflow_hidden()
                        .bg(palette.plate)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|st| st.border_color(palette.border_strong))
                        .tooltip(move |_, cx| {
                            zeflux_tooltip(ch_name_tip.clone(), None, pal, cx)
                        })
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            shell.open_channel_for_item(&item_ch_click, cx);
                        }))
                        .child(if let Some(av) = ch_avatar_img {
                            img(av)
                                .size_full()
                                .rounded_full()
                                .object_fit(ObjectFit::Contain)
                                .into_any_element()
                        } else {
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_secondary)
                                .child(ch_initial)
                                .into_any_element()
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .line_clamp(2)
                                .text_size(px(14.0))
                                .line_height(px(19.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(clean_clamp(&item.title, 76)),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .line_clamp(1)
                                .text_size(px(12.0))
                                .line_height(px(16.5))
                                .text_color(palette.text_muted)
                                .child(subtitle),
                        ),
                ),
        )
}

/// Smart Subscription Inbox (chronological FEsubscriptions feed, Shorts filter, frameless responsive grid).
fn render_subscription_inbox_section(
    shell: &ZefluxAppShell,
    inner_w: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();

    if shell.active_account.is_none() || shell.incognito_mode {
        return div()
            .w_full()
            .p(px(28.0))
            .rounded(px(22.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border_hairline)
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(15.0))
                    .text_color(palette.text_primary)
                    .child(s.sign_in_for_inbox),
            )
            .child(
                div()
                    .id("inbox-signin-cta")
                    .h(px(34.0))
                    .px(px(16.0))
                    .rounded_full()
                    .bg(palette.cta_fill)
                    .text_color(palette.cta_text)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|shell, _, _, cx| {
                        if shell.incognito_mode {
                            shell.toggle_incognito(cx);
                        } else {
                            shell.open_sign_in_modal(cx);
                        }
                    }))
                    .child(if shell.incognito_mode {
                        s.incognito_mode
                    } else {
                        s.sign_in
                    }),
            )
            .into_any_element();
    }

    let cols = responsive_video_cols(inner_w);
    let thumb_h = grid_16_9_thumb_height(inner_w, cols, 18.0);
    let loading_phase = shell.loading_anim_phase;
    let reduced_motion = shell.is_reduced_motion();
    let inbox_sorted: Vec<InboxItem> = if shell.watch_sort == FeedSort::Default {
        shell.inbox_items.clone()
    } else {
        let media: Vec<MediaItem> = shell.inbox_items.iter().map(|e| e.item.clone()).collect();
        sort_media_indices_by_feed(&media, shell.watch_sort)
            .into_iter()
            .map(|idx| shell.inbox_items[idx].clone())
            .collect()
    };
    let rows: Vec<Vec<InboxItem>> = inbox_sorted.chunks(cols).map(|c| c.to_vec()).collect();

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(20.0))
        // Inbox Controls Bar (Shorts Filter Toggle)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("inbox-toggle-shorts")
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded_full()
                        .bg(if shell.settings.filter_shorts {
                            palette.cta_fill
                        } else {
                            palette.panel
                        })
                        .border_1()
                        .border_color(palette.border_hairline)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if shell.settings.filter_shorts {
                            palette.cta_text
                        } else {
                            palette.text_secondary
                        })
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.settings.filter_shorts = !shell.settings.filter_shorts;
                            shell.save_app_settings(cx);
                            shell.refresh_subscription_inbox(cx);
                        }))
                        .child(if shell.settings.filter_shorts {
                            s.hide_shorts
                        } else {
                            s.show_shorts
                        }),
                ),
        )
        .when(shell.inbox_loading, |col| {
            col.child(render_card_grid_skeleton(
                inner_w,
                cols,
                2,
                false,
                loading_phase,
                reduced_motion,
                palette,
                shell.atmosphere_t,
            ))
        })
        .when(!shell.inbox_loading && shell.inbox_items.is_empty(), |col| {
            col.child(
                div()
                    .w_full()
                    .p(px(28.0))
                    .rounded(px(20.0))
                    .bg(palette.panel)
                    .border_1()
                    .border_color(palette.border_hairline)
                    .text_size(px(14.0))
                    .text_color(palette.text_muted)
                    .child(s.inbox_empty),
            )
        })
        .children(rows.into_iter().enumerate().map(|(r_idx, row_items)| {
            let missing = cols.saturating_sub(row_items.len());
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .gap(px(18.0))
                .children(row_items.into_iter().enumerate().map(|(c_idx, entry)| {
                    render_frameless_video_card(
                        shell,
                        &entry.item,
                        thumb_h,
                        &format!("inb-{r_idx}-{c_idx}"),
                        ContextMenuOrigin::Inbox,
                        entry.is_seen,
                        palette,
                        cx,
                    )
                }))
                .children((0..missing).map(|_| div().flex_1().min_w_0()))
        }))
        .when(
            shell.inbox_loading_more || shell.inbox_continuation.is_some(),
            |col| {
                let loading = shell.inbox_loading_more;
                col.child(
                    div()
                        .w_full()
                        .pt(px(8.0))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .id("inbox-load-more-pill")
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
                                            shell.load_more_inbox(cx);
                                        }))
                                })
                                .when(loading, |b| {
                                    b.child(render_liquid_arc_spinner(
                                        13.0,
                                        1.6,
                                        palette.text_secondary,
                                        loading_phase,
                                        reduced_motion,
                                    ))
                                })
                                .child(s.load_more),
                        ),
                )
            },
        )
        .into_any_element()
}
