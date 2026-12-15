use crate::icons::{render_icon, IconKind};
use crate::loading::{render_liquid_arc_spinner, render_listen_skeleton};
use crate::state::{ContextMenuOrigin, FeedState, ScrollTarget, SortMenuTarget, ZefluxAppShell};
use crate::text::clean_clamp;
use crate::tooltip::zeflux_tooltip;
use crate::views::{
    feed_sort_label, inner_content_w, is_scrolled_past_top_threshold, render_back_to_top_pill,
    render_sort_pill, responsive_list_cols, responsive_sphere_cols, sticky_header_bg,
};
use gpui::{
    canvas, div, img, prelude::*, px, rgb, rgba, Context, FontWeight, Hsla, MouseButton, ObjectFit,
    SharedString,
};
use zeflux_core::{
    model::format_duration, sort_media_indices_by_feed, FeedSort, MediaItem, PlaybackMode,
    ZefluxPalette,
};
use zeflux_gpu::paint_mini_orb_with_phase;

/// Editorial Light Listen Home backed 100% by real `zeflux-yt` YouTube Music feed,
/// adapting Audio Spheres (`2`/`3`/`4`/`5` cols) and Releases (`1`/`2`/`3` cols) by `content_width`.
pub fn render_listen_view(
    shell: &ZefluxAppShell,
    content_width: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let inner_w = inner_content_w(content_width);
    let sphere_cols = responsive_sphere_cols(inner_w);
    let release_cols = responsive_list_cols(inner_w);
    let orb_palettes: [[Hsla; 3]; 4] = [
        [palette.spark_violet, palette.spark_rose, palette.spark_ember],
        [rgb(0x1f5eff).into(), rgb(0xff6b35).into(), rgb(0x9b51e0).into()],
        [rgb(0xff4704).into(), rgb(0xff3d8b).into(), rgb(0x0447ff).into()],
        [rgb(0x274dff).into(), rgb(0x12a574).into(), rgb(0xff6b35).into()],
    ];
    let energy = (shell.metrics.rms * 0.7 + shell.metrics.beat_pulse * 0.4 + 0.15).clamp(0.12, 1.0);
    let base_phase = shell.shader_start.elapsed().as_secs_f32() * 0.85;
    let pal = *palette;
    let view_w = content_width.max(320.0);
    let header_bg = sticky_header_bg(shell.atmosphere_t, shell.glass_t);
    let show_back_to_top = is_scrolled_past_top_threshold(&shell.listen_scroll);
    let listen_loading = matches!(shell.listen_feed, FeedState::Loading);
    let listen_sort = shell.listen_sort;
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
                            cx.listener(|shell, ev: &gpui::MouseDownEvent, _, cx| {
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
                        .w(px(content_width.max(320.0)))
                        .max_w_full()
                        .min_w_0()
                        .px(px(32.0))
                        .pt(px(20.0))
                        .pb(px(120.0))
                        .flex()
                        .flex_col()
                        .gap(px(28.0))
                .when(shell.is_account_session_expired(), |col| {
                    col.child(super::render_session_expired_banner(
                        shell, "listen", palette, cx,
                    ))
                })
                .child(match &shell.listen_feed {
                    FeedState::Loading => render_listen_skeleton(
                        sphere_cols,
                        loading_phase,
                        reduced_motion,
                        palette,
                        shell.atmosphere_t,
                    )
                    .into_any_element(),
                    FeedState::Error(err) => {
                        let err_msg = err.clone();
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
                                    .child("Unable to load music feed"),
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
                                    .id("listen-retry-btn")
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
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.refresh_listen_feed(cx);
                                    }))
                                    .child("Retry"),
                            )
                            .into_any_element()
                    }
                    FeedState::Loaded(items) => {
                        let pick_count = sphere_cols.max(4).min(items.len());
                        let quick_picks: Vec<MediaItem> =
                            items.iter().take(pick_count).cloned().collect();
                        let releases_raw: Vec<MediaItem> =
                            items.iter().skip(pick_count).cloned().collect();
                        let releases: Vec<MediaItem> =
                            sort_media_indices_by_feed(&releases_raw, shell.listen_sort)
                                .into_iter()
                                .map(|idx| releases_raw[idx].clone())
                                .collect();
                        let pal_copy = *palette;

                        let sphere_rows: Vec<Vec<(usize, MediaItem)>> = quick_picks
                            .into_iter()
                            .enumerate()
                            .collect::<Vec<_>>()
                            .chunks(sphere_cols)
                            .map(|c| c.to_vec())
                            .collect();

                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(30.0))
                            // Responsive Audio Sphere Quick Pick Cards (2/3/4/5 cols with partial-row spacers)
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .text_size(px(17.0))
                                            .text_color(palette.text_primary)
                                            .child(s.quick_picks),
                                    )
                                    .children(sphere_rows.into_iter().map(|row_picks| {
                                        let missing = sphere_cols.saturating_sub(row_picks.len());
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_row()
                                            .gap(px(14.0))
                                            .children(row_picks.into_iter().map(
                                                |(idx, item)| {
                                                    let colors = orb_palettes[idx % 4];
                                                    let phase = base_phase + idx as f32 * 1.4;
                                                    let item_play = item.clone();
                                                    let item_ctx = item.clone();
                                                    let id = item.id.clone();

                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "listen-orb-{id}"
                                                        )))
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .p(px(16.0))
                                                        .rounded(px(20.0))
                                                        .bg(palette.panel)
                                                        .border_1()
                                                        .border_color(palette.border_hairline)
                                                        .flex()
                                                        .flex_col()
                                                        .items_center()
                                                        .gap(px(12.0))
                                                        .cursor_pointer()
                                                        .hover(|s| {
                                                            s.border_color(palette.border_strong)
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Right,
                                                            cx.listener(
                                                                move |shell,
                                                                      ev: &gpui::MouseDownEvent,
                                                                      _,
                                                                      cx| {
                                                                    cx.stop_propagation();
                                                                    shell.open_context_menu(
                                                                        item_ctx.clone(),
                                                                        ev.position,
                                                                        ContextMenuOrigin::General,
                                                                        None,
                                                                        cx,
                                                                    );
                                                                },
                                                            ),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |shell, _, _, cx| {
                                                                let mode = shell
                                                                    .mode_for_track_switch(
                                                                        PlaybackMode::AudioStudio,
                                                                    );
                                                                shell.play_item(
                                                                    item_play.clone(),
                                                                    mode,
                                                                    true,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(
                                                            div()
                                                                .w(px(96.0))
                                                                .h(px(96.0))
                                                                .flex_none()
                                                                .relative()
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .child(
                                                                    canvas(
                                                                        |_, _, _| {},
                                                                        move |bounds, _, window, _| {
                                                                            paint_mini_orb_with_phase(
                                                                                window, bounds,
                                                                                colors, energy,
                                                                                phase,
                                                                            );
                                                                        },
                                                                    )
                                                                    .size_full(),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .absolute()
                                                                        .w(px(32.0))
                                                                        .h(px(32.0))
                                                                        .rounded_full()
                                                                        .bg(rgba(0xfdfcfcd8))
                                                                        .text_color(rgb(0x000000))
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .text_size(px(11.0))
                                                                        .child("▶"),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .w_full()
                                                                .min_w_0()
                                                                .overflow_hidden()
                                                                .flex()
                                                                .flex_col()
                                                                .items_center()
                                                                .gap(px(3.0))
                                                                .child(
                                                                    div()
                                                                        .w_full()
                                                                        .min_w_0()
                                                                        .text_center()
                                                                        .text_size(px(13.0))
                                                                        .line_height(px(18.0))
                                                                        .font_weight(
                                                                            FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(
                                                                            palette.text_primary,
                                                                        )
                                                                        .child(clean_clamp(
                                                                            &item.title,
                                                                            32,
                                                                        )),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .w_full()
                                                                        .min_w_0()
                                                                        .text_center()
                                                                        .text_size(px(11.5))
                                                                        .line_height(px(16.0))
                                                                        .text_color(
                                                                            palette.text_muted,
                                                                        )
                                                                        .child(clean_clamp(
                                                                            &item.channel,
                                                                            26,
                                                                        )),
                                                                ),
                                                        )
                                                },
                                            ))
                                            .children((0..missing).map(|_| div().flex_1().min_w_0()))
                                    })),
                            )
                            // Responsive Releases & Tracks (1 col continuous list < 780px, 2 cols 780..1360px, 3 cols >= 1360px)
                            .when(!releases.is_empty(), |col| {
                                let total_releases = releases.len();
                                let release_rows: Vec<Vec<(usize, MediaItem)>> = releases
                                    .into_iter()
                                    .enumerate()
                                    .collect::<Vec<_>>()
                                    .chunks(release_cols)
                                    .map(|c| c.to_vec())
                                    .collect();
                                let grid_mode = release_cols >= 2;

                                col.child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .text_size(px(17.0))
                                                .text_color(palette.text_primary)
                                                .child(s.releases),
                                        )
                                        .child(if grid_mode {
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(10.0))
                                                .children(release_rows.into_iter().map(
                                                    |row_items| {
                                                        let missing = release_cols
                                                            .saturating_sub(row_items.len());
                                                        div()
                                                            .w_full()
                                                            .min_w_0()
                                                            .flex()
                                                            .flex_row()
                                                            .gap(px(12.0))
                                                            .children(row_items.into_iter().map(
                                                                |(idx, item)| {
                                                                    render_listen_release_row(
                                                                        shell,
                                                                        idx,
                                                                        total_releases,
                                                                        item,
                                                                        true,
                                                                        pal_copy,
                                                                        cx,
                                                                    )
                                                                },
                                                            ))
                                                            .children((0..missing).map(|_| {
                                                                div().flex_1().min_w_0()
                                                            }))
                                                    },
                                                ))
                                                .into_any_element()
                                        } else {
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .rounded(px(20.0))
                                                .bg(palette.panel)
                                                .border_1()
                                                .border_color(palette.border_hairline)
                                                .flex()
                                                .flex_col()
                                                .children(
                                                    release_rows
                                                        .into_iter()
                                                        .flatten()
                                                        .map(|(idx, item)| {
                                                            render_listen_release_row(
                                                                shell,
                                                                idx,
                                                                total_releases,
                                                                item,
                                                                false,
                                                                pal_copy,
                                                                cx,
                                                            )
                                                        })
                                                        .collect::<Vec<_>>(),
                                                )
                                                .into_any_element()
                                        }),
                                )
                            })
                            .when(
                                shell.listen_loading_more || shell.listen_continuation.is_some(),
                                |col| {
                                    let loading = shell.listen_loading_more;
                                    col.child(
                                        div()
                                            .w_full()
                                            .pt(px(4.0))
                                            .flex()
                                            .justify_center()
                                            .child(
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
                                                            .on_click(cx.listener(
                                                                |shell, _, _, cx| {
                                                                    shell.load_more_listen_feed(cx);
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
                }),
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

fn render_listen_release_row(
    shell: &ZefluxAppShell,
    idx: usize,
    total_releases: usize,
    item: MediaItem,
    as_card: bool,
    palette: ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let eff_url = ZefluxAppShell::effective_thumbnail_url(&item);
    let thumb = shell.thumbnail_circle(eff_url.as_deref());
    let is_current = shell
        .current_item
        .as_ref()
        .map(|c| c.id == item.id)
        .unwrap_or(false);
    let item_play = item.clone();
    let item_radio = item.clone();
    let item_q = item.clone();
    let item_dl = item.clone();
    let item_ctx = item.clone();
    let id = item.id.clone();

    div()
        .id(SharedString::from(format!("listen-row-{id}")))
        .when(as_card, |r| {
            r.flex_1()
                .rounded(px(16.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
        })
        .when(!as_card, |r| {
            r.w_full()
                .when(idx == 0, |r| r.rounded_t(px(19.0)))
                .when(idx + 1 == total_releases, |r| r.rounded_b(px(19.0)))
                .when(idx > 0, |r| {
                    r.border_t_1().border_color(palette.border_hairline)
                })
        })
        .min_w_0()
        .h(px(64.0))
        .px(px(12.0))
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .cursor_pointer()
        .hover(|st| {
            if as_card {
                st.border_color(palette.border_strong).bg(palette.plate)
            } else {
                st.bg(palette.plate)
            }
        })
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
            let mode = shell.mode_for_track_switch(PlaybackMode::AudioStudio);
            shell.play_item(item_play.clone(), mode, true, cx);
        }))
        .when(!as_card, |r| {
            r.child(
                div()
                    .w(px(22.0))
                    .flex_none()
                    .text_size(px(11.0))
                    .text_color(if is_current {
                        palette.text_primary
                    } else {
                        palette.text_tertiary
                    })
                    .child(format!("{:02}", idx + 1)),
            )
        })
        .child(
            div()
                .w(px(46.0))
                .h(px(46.0))
                .flex_none()
                .rounded_full()
                .overflow_hidden()
                .bg(palette.plate)
                .border_1()
                .border_color(if is_current {
                    palette.text_primary
                } else {
                    palette.border_hairline
                })
                .when_some(thumb, |d, image| {
                    d.child(
                        img(image)
                            .size_full()
                            .rounded_full()
                            .object_fit(ObjectFit::Contain),
                    )
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .line_clamp(1)
                        .text_size(px(13.0))
                        .line_height(px(17.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(clean_clamp(&item.title, if as_card { 38 } else { 64 })),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .line_clamp(1)
                        .text_size(px(11.5))
                        .line_height(px(15.0))
                        .text_color(palette.text_muted)
                        .child(clean_clamp(&item.channel, if as_card { 28 } else { 44 })),
                ),
        )
        .when(!as_card && item.duration_sec > 0.0, |r| {
            r.child(
                div()
                    .flex_none()
                    .text_size(px(11.5))
                    .text_color(palette.text_muted)
                    .child(format_duration(item.duration_sec)),
            )
        })
        .when(!as_card, |r| {
            r.child(
                div()
                    .id(SharedString::from(format!("listen-rad-{id}")))
                    .flex_none()
                    .px(px(9.0))
                    .py(px(3.0))
                    .rounded_full()
                    .border_1()
                    .border_color(palette.border_hairline)
                    .text_size(px(10.5))
                    .text_color(palette.text_secondary)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        cx.stop_propagation();
                        shell.start_radio_for_item(&item_radio, cx);
                    }))
                    .child(s.radio),
            )
        })
        .child(
            div()
                .id(SharedString::from(format!("listen-q-{id}")))
                .flex_none()
                .px(px(7.0))
                .py(px(3.0))
                .rounded_full()
                .border_1()
                .border_color(palette.border_hairline)
                .text_size(px(11.0))
                .text_color(palette.text_secondary)
                .tooltip(move |_, cx| zeflux_tooltip(s.tt_add_to_queue, None, palette, cx))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    cx.stop_propagation();
                    shell.enqueue_item(item_q.clone(), cx);
                }))
                .child("+"),
        )
        .child(
            div()
                .id(SharedString::from(format!("listen-dl-{id}")))
                .flex_none()
                .px(px(7.0))
                .py(px(3.0))
                .rounded_full()
                .border_1()
                .border_color(palette.border_hairline)
                .text_size(px(11.0))
                .text_color(palette.text_secondary)
                .tooltip(move |_, cx| zeflux_tooltip(s.download, None, palette, cx))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    cx.stop_propagation();
                    shell.open_download_picker(item_dl.clone(), cx);
                }))
                .child("↓"),
        )
}
