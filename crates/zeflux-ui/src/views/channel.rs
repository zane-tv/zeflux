use crate::state::{ContextMenuOrigin, FeedState, ZefluxAppShell};
use crate::text::clean_clamp;
use crate::views::watch::render_frameless_video_card;
use crate::views::{grid_16_9_thumb_height, inner_content_w, responsive_video_cols};
use gpui::{div, img, prelude::*, px, Context, FontWeight, ObjectFit};
use zeflux_core::{ChannelSubscription, MediaItem, ZefluxPalette};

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

    div()
        .id("channel-view-scroll")
        .size_full()
        .min_w_0()
        .overflow_y_scroll()
        .track_scroll(&shell.channel_scroll)
        .on_scroll_wheel(cx.listener(|shell, _, _, cx| {
            shell.check_infinite_scroll(cx);
        }))
        .child(
            div()
                .w_full()
                .min_w_0()
                .px(px(32.0))
                .pt(px(24.0))
                .pb(px(120.0))
                .flex()
                .flex_col()
                .gap(px(28.0))
                // 1. Editorial Channel Header
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .p(px(22.0))
                        .rounded(px(24.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(16.0))
                                // 56×56 Anti-Aliased Circular Channel Avatar
                                .child(
                                    div()
                                        .w(px(56.0))
                                        .h(px(56.0))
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
                                                .text_size(px(20.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(palette.text_secondary)
                                                .child(initial)
                                                .into_any_element()
                                        }),
                                )
                                // Whisper-300 Channel Name + Handle/Status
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
                                                .line_clamp(1)
                                                .text_size(px(28.0))
                                                .line_height(px(34.0))
                                                .font_weight(FontWeight::LIGHT)
                                                .text_color(palette.text_primary)
                                                .child(clean_clamp(&channel.name, 54)),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .when_some(handle_text, |row, handle| {
                                                    row.child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .text_color(palette.text_muted)
                                                            .child(handle),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .text_color(palette.text_tertiary)
                                                        .child(s.channel_videos),
                                                ),
                                        ),
                                ),
                        )
                        // Subscribe / Subscribed + Refresh Action Cluster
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
                                        .h(px(34.0))
                                        .px(px(16.0))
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
                                        .text_size(px(12.5))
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
                                            shell.toggle_subscription_channel(
                                                &sub_toggle_target,
                                                cx,
                                            );
                                        }))
                                        .child(if is_subbed {
                                            s.subscribed
                                        } else {
                                            s.subscribe
                                        }),
                                )
                                .child(
                                    div()
                                        .id("channel-refresh-btn")
                                        .h(px(34.0))
                                        .px(px(14.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(palette.border_hairline)
                                        .text_size(px(12.0))
                                        .text_color(palette.text_muted)
                                        .flex()
                                        .items_center()
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(palette.plate))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.refresh_channel_feed(refresh_target.clone(), cx);
                                        }))
                                        .child(s.refresh),
                                ),
                        ),
                )
                // 2. Responsive 1 → 5 Column Exact 16:9 Channel Videos Grid
                .child(match &shell.channel_feed {
                    FeedState::Loading => div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .gap(px(16.0))
                        .children((0..cols).map(|_| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(thumb_h + 92.0))
                                .rounded(px(20.0))
                                .bg(palette.panel)
                                .border_1()
                                .border_color(palette.border_hairline)
                        }))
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
                        let rows: Vec<Vec<MediaItem>> =
                            items.chunks(cols).map(|c| c.to_vec()).collect();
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
                                                    .items_center()
                                                    .when(!loading, |b| {
                                                        b.cursor_pointer()
                                                            .hover(|st| st.bg(palette.plate))
                                                            .on_click(cx.listener(
                                                                |shell, _, _, cx| {
                                                                    shell.load_more_channel_feed(cx);
                                                                },
                                                            ))
                                                    })
                                                    .child(if loading {
                                                        s.loading_more
                                                    } else {
                                                        s.load_more
                                                    }),
                                            ),
                                    )
                                },
                            )
                            .into_any_element()
                    }
                }),
        )
}
