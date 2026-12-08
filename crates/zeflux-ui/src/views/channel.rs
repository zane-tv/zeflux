use crate::icons::{render_icon, IconKind};
use crate::loading::{render_card_grid_skeleton, render_liquid_arc_spinner};
use crate::state::{ContextMenuOrigin, FeedState, ScrollTarget, SortMenuTarget, ZefluxAppShell};
use crate::text::clean_clamp;
use crate::tooltip::zeflux_tooltip;
use crate::views::watch::render_frameless_video_card;
use crate::views::{
    channel_sort_label, grid_16_9_thumb_height, inner_content_w, is_scrolled_past_top_threshold,
    render_back_to_top_pill, render_sort_pill, responsive_video_cols, sticky_header_bg,
};
use gpui::{div, img, prelude::*, px, rgba, Context, FontWeight, ObjectFit, SharedString};
use zeflux_core::{
    sort_media_indices_by_channel, ChannelSubscription, ChannelVideoSort, MediaItem, ZefluxPalette,
};

/// Real Editorial Channel Page (`ActiveRoute::Channel(ChannelSubscription)`):
/// - Clean editorial header (`56×56` circular real channel avatar via `thumbnail_circle`,
///   whisper-300 Channel Name, handle/status, and 1-click two-way synced Subscribe/Subscribed pill).
/// - Responsive `1 → 5` column `16:9` video grid populated live via `yt.fetch_channel_videos_paged(...)`
///   with full Infinite Scroll, Watch / Audio / Download pills, and Right-Click Context Menu.
pub fn render_channel_view(
    shell: &ZefluxAppShell,
    channel: &ChannelSubscription,
    content_width: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let inner_w = inner_content_w(content_width);
    let cols = responsive_video_cols(inner_w);
    let thumb_h = grid_16_9_thumb_height(inner_w, cols, 18.0);

    let avatar_url = ZefluxAppShell::normalize_https_url(channel.avatar_url.as_deref());
    let avatar_img = shell.thumbnail_avatar(avatar_url.as_deref());
    let initial = channel
        .name
        .chars()
        .next()
        .unwrap_or('·')
        .to_uppercase()
        .to_string();

    let is_subbed = shell.subscriptions.iter().any(|sub| {
        (!channel.channel_id.is_empty() && sub.channel_id == channel.channel_id)
            || sub.name.eq_ignore_ascii_case(&channel.name)
    });
    let sub_toggle_target = channel.clone();
    let refresh_target = channel.clone();
    let handle_text = channel
        .handle
        .as_deref()
        .filter(|h| !h.trim().is_empty())
        .map(|h| {
            if h.starts_with('@') {
                h.to_string()
            } else {
                format!("@{h}")
            }
        });
    let subtitle_text = match handle_text {
        Some(handle) => format!("{handle} · {}", s.channel_videos),
        None => s.channel_videos.to_string(),
    };
    let pal = *palette;
    let view_w = content_width.max(320.0);
    let header_bg = sticky_header_bg(shell.atmosphere_t, shell.glass_t);
    let show_back_to_top = is_scrolled_past_top_threshold(&shell.channel_scroll);
    let channel_loading = matches!(shell.channel_feed, FeedState::Loading);
    let active_sort = shell.channel_sort;
    let active_server_sort = shell.channel_server_sort;
    let client_sort_active = !active_sort.is_server_sort();
    let loading_phase = shell.loading_anim_phase;
    let reduced_motion = shell.is_reduced_motion();
    let server_chips: [ChannelVideoSort; 3] = [
        ChannelVideoSort::Latest,
        ChannelVideoSort::Popular,
        ChannelVideoSort::Oldest,
    ];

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
        // 1. Pinned Compact Sticky Channel Bar (← Back + 28×28 Avatar + Clickable Name + Subscribe + Refresh)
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
                // Left: ← Back Pill + 28×28 Circular Avatar + Clickable Channel Name & Handle
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .id("channel-back-btn")
                                .flex_none()
                                .h(px(30.0))
                                .px(px(10.0))
                                .rounded_full()
                                .border_1()
                                .border_color(palette.border_hairline)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_secondary)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .hover(|st| {
                                    st.bg(palette.plate).text_color(palette.text_primary)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.navigate_back(cx);
                                }))
                                .child(render_icon(
                                    IconKind::ChevronLeft,
                                    px(13.0),
                                    palette.text_secondary,
                                ))
                                .child(s.back_btn),
                        )
                        // 28×28 Circular Channel Avatar
                        .child(
                            div()
                                .w(px(28.0))
                                .h(px(28.0))
                                .flex_none()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(palette.plate)
                                .border_1()
                                .border_color(palette.border_hairline)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if let Some(image) = avatar_img {
                                    img(image)
                                        .size_full()
                                        .rounded_full()
                                        .object_fit(ObjectFit::Contain)
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_secondary)
                                        .child(initial)
                                        .into_any_element()
                                }),
                        )
                        // Clickable Channel Name + Handle/Videos Subtitle (jumps back to top)
                        .child(
                            div()
                                .id("channel-sticky-title")
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .cursor_pointer()
                                .hover(|st| st.opacity(0.78))
                                .tooltip(move |_, cx| zeflux_tooltip(s.back_to_top, None, pal, cx))
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.scroll_to_top(ScrollTarget::Channel, cx);
                                }))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .line_clamp(1)
                                        .text_size(px(15.5))
                                        .line_height(px(20.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child(clean_clamp(&channel.name, 54)),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .line_clamp(1)
                                        .text_size(px(11.0))
                                        .line_height(px(14.0))
                                        .text_color(palette.text_muted)
                                        .child(subtitle_text),
                                ),
                        ),
                )
                // Right: Subscribe / Subscribed Pill + Refresh Icon
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("channel-sub-toggle-btn")
                                .flex_none()
                                .h(px(30.0))
                                .px(px(14.0))
                                .rounded_full()
                                .bg(if is_subbed {
                                    palette.plate
                                } else {
                                    palette.cta_fill
                                })
                                .border_1()
                                .border_color(if is_subbed {
                                    palette.border_strong
                                } else {
                                    palette.cta_fill
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if is_subbed {
                                    palette.text_primary
                                } else {
                                    palette.cta_text
                                })
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .hover(|st| {
                                    if is_subbed {
                                        st.border_color(palette.text_primary)
                                    } else {
                                        st
                                    }
                                })
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.toggle_subscription_channel(&sub_toggle_target, cx);
                                }))
                                .child(if is_subbed { s.subscribed } else { s.subscribe }),
                        )
                        .child(
                            div()
                                .id("channel-refresh-btn")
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
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.refresh_channel_feed(refresh_target.clone(), cx);
                                }))
                                .child(if channel_loading {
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
        // 1b. Pinned Channel Hybrid Sort Bar (1-Tap Server Chips: Latest | Popular | Oldest + Client Sort ⇅)
        .child(
            div()
                .w(px(view_w))
                .max_w_full()
                .min_w_0()
                .flex_none()
                .min_h(px(40.0))
                .px(px(28.0))
                .py(px(6.0))
                .bg(header_bg)
                .border_b_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .children(server_chips.into_iter().enumerate().map(|(idx, chip)| {
                    let is_exact = active_sort == chip;
                    let is_base_server = active_server_sort == chip;
                    div()
                        .id(SharedString::from(format!("channel-sort-chip-{idx}")))
                        .flex_none()
                        .h(px(26.0))
                        .px(px(11.0))
                        .rounded_full()
                        .bg(if is_exact {
                            palette.cta_fill
                        } else if is_base_server {
                            palette.plate
                        } else {
                            rgba(0x00000000).into()
                        })
                        .border_1()
                        .border_color(if is_exact {
                            palette.cta_fill
                        } else if is_base_server {
                            palette.border_strong
                        } else {
                            palette.border_hairline
                        })
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if is_exact {
                            palette.cta_text
                        } else if is_base_server {
                            palette.text_primary
                        } else {
                            palette.text_secondary
                        })
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(move |st| {
                            if is_exact {
                                st
                            } else {
                                st.bg(pal.plate).text_color(pal.text_primary)
                            }
                        })
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.set_channel_sort(chip, cx);
                        }))
                        .child(channel_sort_label(chip, &s))
                }))
                .child(
                    div()
                        .w(px(1.0))
                        .h(px(16.0))
                        .mx(px(4.0))
                        .flex_none()
                        .bg(palette.border_hairline),
                )
                .child(render_sort_pill(
                    "channel-client-sort-pill",
                    if client_sort_active {
                        channel_sort_label(active_sort, &s)
                    } else {
                        s.sort_label
                    },
                    client_sort_active,
                    true,
                    s.sort_label,
                    pal,
                    cx.listener(|shell, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        shell.toggle_sort_popover(SortMenuTarget::ChannelClient, ev.position, cx);
                    }),
                )),
        )
        // 2. Scrollable Channel Videos Grid Body
        .child(
            div()
                .id("channel-view-scroll")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&shell.channel_scroll)
                .on_scroll_wheel(cx.listener(|shell, _, _, cx| {
                    shell.check_infinite_scroll(cx);
                    shell.sync_back_to_top(ScrollTarget::Channel, cx);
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
                        .gap(px(24.0))
                        // Responsive 1 → 5 Column Exact 16:9 Channel Videos Grid
                .child(match &shell.channel_feed {
                    FeedState::Loading => render_card_grid_skeleton(
                        inner_w,
                        cols,
                        2,
                        false,
                        loading_phase,
                        reduced_motion,
                        palette,
                        shell.atmosphere_t,
                    )
                    .into_any_element(),
                    FeedState::Error(err) => {
                        let err_msg = err.clone();
                        let retry_target = channel.clone();
                        div()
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
                                    .text_size(px(14.0))
                                    .text_color(palette.text_muted)
                                    .child(err_msg),
                            )
                            .child(
                                div()
                                    .id("channel-retry-btn")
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
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.refresh_channel_feed(retry_target.clone(), cx);
                                    }))
                                    .child(s.retry),
                            )
                            .into_any_element()
                    }
                    FeedState::Loaded(items) if items.is_empty() => div()
                        .w_full()
                        .p(px(28.0))
                        .rounded(px(20.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .text_size(px(14.0))
                        .text_color(palette.text_muted)
                        .child(s.no_channel_videos)
                        .into_any_element(),
                    FeedState::Loaded(items) => {
                        let sorted_items: Vec<MediaItem> =
                            sort_media_indices_by_channel(items, shell.channel_sort)
                                .into_iter()
                                .map(|idx| items[idx].clone())
                                .collect();
                        let rows: Vec<Vec<MediaItem>> =
                            sorted_items.chunks(cols).map(|c| c.to_vec()).collect();
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(26.0))
                            .children(rows.into_iter().enumerate().map(|(r_idx, row_items)| {
                                let missing = cols.saturating_sub(row_items.len());
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .gap(px(18.0))
                                    .children(row_items.into_iter().enumerate().map(
                                        |(c_idx, item)| {
                                            render_frameless_video_card(
                                                shell,
                                                &item,
                                                thumb_h,
                                                &format!("ch-{r_idx}-{c_idx}"),
                                                ContextMenuOrigin::General,
                                                false,
                                                palette,
                                                cx,
                                            )
                                        },
                                    ))
                                    .children((0..missing).map(|_| div().flex_1().min_w_0()))
                            }))
                            .when(
                                shell.channel_loading_more || shell.channel_continuation.is_some(),
                                |col| {
                                    let loading = shell.channel_loading_more;
                                    col.child(
                                        div()
                                            .w_full()
                                            .pt(px(8.0))
                                            .flex()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .id("channel-load-more-pill")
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
                                                                    shell.load_more_channel_feed(cx);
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
                "channel-back-to-top",
                112.0,
                24.0,
                s.back_to_top,
                pal,
                shell.atmosphere_t,
                shell.glass_t,
                cx.listener(|shell, _, _, cx| {
                    shell.scroll_to_top(ScrollTarget::Channel, cx);
                }),
            ))
        })
}
