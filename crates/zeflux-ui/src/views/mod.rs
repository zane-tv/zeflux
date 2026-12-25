mod action_pill;
pub mod channel;
pub mod library;
pub mod listen;
pub mod lists;
pub(crate) mod lyrics_stage;
pub mod row_window;
pub mod stage;
pub mod watch;

use crate::i18n::UiStrings;
use crate::icons::{render_icon, IconKind};
use crate::state::{ActiveRoute, SortMenuTarget, ZefluxAppShell};
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, point, prelude::*, px, rgba, AnyElement, App, BoxShadow, ClickEvent, Context,
    FontWeight, Hsla, MouseButton, MouseDownEvent, Rgba, ScrollHandle, SharedString, Window,
};
use zeflux_core::{
    theme::lerp_hsla_via_rgba, ChannelVideoSort, DownloadsSort, FeedSort, HistorySort,
    LocalLibrarySort, PlaylistListSort, PlaylistTrackSort, SearchSort, SubscriptionSort,
    ZefluxPalette,
};
use zeflux_gpu::paint_glass_panel_rim;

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

/// Non-intrusive banner shown at the top of Watch & Listen ONLY when YouTube reported
/// `logged_in == 0` for the signed-in account and automatic refresh could not restore cookies.
pub fn render_session_expired_banner(
    shell: &ZefluxAppShell,
    id_prefix: &'static str,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let busy = shell.sign_in_busy;
    div()
        .w_full()
        .px(px(16.0))
        .py(px(12.0))
        .rounded(px(16.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_strong)
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w(px(220.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(s.session_expired_title),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(palette.text_secondary)
                        .child(s.session_expired_hint),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-refresh-session-btn")))
                .h(px(30.0))
                .px(px(14.0))
                .rounded_full()
                .bg(palette.cta_fill)
                .text_color(palette.cta_text)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(|st| st.opacity(0.88))
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.refresh_active_account_session(cx);
                }))
                .child(if busy {
                    s.refreshing_session
                } else {
                    s.refresh_session
                }),
        )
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

/// Listen quick picks in the spotlight band, the spotlight itself included:
/// `< 1440px` -> `4`, `>= 1440px` -> `5`.
#[inline]
pub fn responsive_pick_count(content_w: f32) -> usize {
    if content_w < 1440.0 {
        4
    } else {
        5
    }
}

/// Listen cover-shelf columns: as many `>= 168px` covers with `20px` gaps as fit, from `2` to `9`.
#[inline]
pub fn responsive_shelf_cols(content_w: f32) -> usize {
    (((content_w + 20.0) / 188.0) as usize).clamp(2, 9)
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

/// The page of the current route. The Stage is not one: the shell draws it anew every frame.
pub fn render_page(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> AnyElement {
    let content_w = shell.content_width();
    match &shell.route {
        ActiveRoute::Watch => {
            watch::render_watch_view(shell, content_w, palette, cx).into_any_element()
        }
        ActiveRoute::Listen => {
            listen::render_listen_view(shell, content_w, palette, cx).into_any_element()
        }
        ActiveRoute::Library => {
            library::render_library_view(shell, content_w, palette, cx).into_any_element()
        }
        ActiveRoute::Channel(channel) => {
            channel::render_channel_view(shell, channel, content_w, palette, cx).into_any_element()
        }
        ActiveRoute::Stage => div().into_any_element(),
    }
}

// =============================================================================
// Shared Multi-Screen Hybrid Sorting UI Helpers & Root-Level Glass Popover (#412)
// =============================================================================

pub fn feed_sort_label(sort: FeedSort, s: &UiStrings) -> &'static str {
    match sort {
        FeedSort::Default => s.sort_default,
        FeedSort::ViewsDesc => s.sort_views,
        FeedSort::DurationDesc => s.sort_longest,
        FeedSort::DurationAsc => s.sort_shortest,
        FeedSort::TitleAsc => s.sort_title_az,
    }
}

pub fn channel_sort_label(sort: ChannelVideoSort, s: &UiStrings) -> &'static str {
    match sort {
        ChannelVideoSort::Latest => s.sort_latest,
        ChannelVideoSort::Popular => s.sort_popular,
        ChannelVideoSort::Oldest => s.sort_oldest,
        ChannelVideoSort::DurationDesc => s.sort_longest,
        ChannelVideoSort::DurationAsc => s.sort_shortest,
        ChannelVideoSort::TitleAsc => s.sort_title_az,
    }
}

pub fn search_sort_label(sort: SearchSort, s: &UiStrings) -> &'static str {
    match sort {
        SearchSort::Relevance => s.sort_relevance,
        SearchSort::UploadDate => s.sort_newest,
        SearchSort::ViewCount => s.sort_views,
        SearchSort::DurationDesc => s.sort_longest,
        SearchSort::DurationAsc => s.sort_shortest,
    }
}

pub fn history_sort_label(sort: HistorySort, s: &UiStrings) -> &'static str {
    match sort {
        HistorySort::Recent => s.sort_recent,
        HistorySort::MostPlayed => s.sort_most_played,
        HistorySort::DurationDesc => s.sort_longest,
        HistorySort::TitleAsc => s.sort_title_az,
    }
}

pub fn downloads_sort_label(sort: DownloadsSort, s: &UiStrings) -> &'static str {
    match sort {
        DownloadsSort::Newest => s.sort_newest,
        DownloadsSort::TitleAsc => s.sort_title_az,
        DownloadsSort::Kind => s.sort_kind,
    }
}

pub fn playlist_list_sort_label(sort: PlaylistListSort, s: &UiStrings) -> &'static str {
    match sort {
        PlaylistListSort::Default => s.sort_default,
        PlaylistListSort::NameAsc => s.sort_name_az,
        PlaylistListSort::TrackCountDesc => s.sort_track_count,
    }
}

pub fn playlist_track_sort_label(sort: PlaylistTrackSort, s: &UiStrings) -> &'static str {
    match sort {
        PlaylistTrackSort::Default => s.sort_default,
        PlaylistTrackSort::TitleAsc => s.sort_title_az,
        PlaylistTrackSort::ArtistAsc => s.sort_artist_az,
        PlaylistTrackSort::DurationDesc => s.sort_longest,
        PlaylistTrackSort::DurationAsc => s.sort_shortest,
        PlaylistTrackSort::ViewsDesc => s.sort_views,
    }
}

pub fn subscription_sort_label(sort: SubscriptionSort, s: &UiStrings) -> &'static str {
    match sort {
        SubscriptionSort::Activity => s.sort_activity,
        SubscriptionSort::NameAsc => s.sort_name_az,
        SubscriptionSort::RecentlyAdded => s.sort_recently_added,
    }
}

pub fn local_library_sort_label(sort: LocalLibrarySort, s: &UiStrings) -> &'static str {
    match sort {
        LocalLibrarySort::TitleAsc => s.sort_title_az,
        LocalLibrarySort::ArtistAsc => s.sort_artist_az,
        LocalLibrarySort::DurationDesc => s.sort_longest,
        LocalLibrarySort::DurationAsc => s.sort_shortest,
    }
}

/// Compact non-wrapping Sort Pill (`⇅ <label> ▾`) anchored inside sticky headers and toolbars (#412).
#[allow(clippy::too_many_arguments)]
pub fn render_sort_pill(
    id: &'static str,
    label: &'static str,
    highlighted: bool,
    compact: bool,
    tooltip_label: &'static str,
    palette: ZefluxPalette,
    on_mouse_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let h = if compact { 26.0 } else { 30.0 };
    let px_pad = if label.is_empty() {
        7.0
    } else if compact {
        9.0
    } else {
        11.0
    };
    let text_color = if highlighted {
        palette.text_primary
    } else {
        palette.text_secondary
    };

    div()
        .id(id)
        .flex_none()
        .h(px(h))
        .px(px(px_pad))
        .rounded_full()
        .bg(if highlighted {
            palette.plate
        } else {
            rgba(0x00000000).into()
        })
        .border_1()
        .border_color(if highlighted {
            palette.border_strong
        } else {
            palette.border_hairline
        })
        .text_size(px(if compact { 11.0 } else { 12.0 }))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text_color)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |st| st.bg(palette.plate).border_color(palette.border_strong))
        .tooltip(move |_, cx| zeflux_tooltip(tooltip_label, None, palette, cx))
        .on_mouse_down(MouseButton::Left, on_mouse_down)
        .child(render_icon(
            IconKind::Sort,
            px(if compact { 11.5 } else { 12.5 }),
            text_color,
        ))
        .when(!label.is_empty(), |pill| pill.child(label))
        .child(render_icon(
            IconKind::ChevronDown,
            px(if compact { 9.5 } else { 10.5 }),
            palette.text_muted,
        ))
}

/// Root-level Frosted Glass Sort Popover (mounted in `lib.rs` above all `overflow_hidden` headers) (#412).
pub fn render_sort_popover(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    window: &Window,
    cx: &mut Context<ZefluxAppShell>,
) -> Option<impl IntoElement> {
    let (target, anchor) = shell.active_sort_popover?;
    let s = shell.strings();
    let pal = *palette;
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;
    let pop_bg = palette.capsule_glass_surface(shell.atmosphere_t, shell.glass_t);
    let shadow_color: Hsla = if shell.atmosphere_t > 0.5 || shell.glass_t > 0.5 {
        rgba(0x0000006e).into()
    } else {
        rgba(0x00000024).into()
    };

    #[derive(Clone, Copy)]
    enum SortChoice {
        Watch(FeedSort),
        Listen(FeedSort),
        Channel(ChannelVideoSort),
        History(HistorySort),
        Downloads(DownloadsSort),
        PlaylistList(PlaylistListSort),
        PlaylistTracks(PlaylistTrackSort),
        Subscriptions(SubscriptionSort),
        WatchLater(FeedSort),
        LikedMusic(FeedSort),
        Local(LocalLibrarySort),
    }

    let options: Vec<(&'static str, bool, SortChoice)> = match target {
        SortMenuTarget::Watch => FeedSort::ALL
            .into_iter()
            .map(|opt| (feed_sort_label(opt, &s), shell.watch_sort == opt, SortChoice::Watch(opt)))
            .collect(),
        SortMenuTarget::Listen => FeedSort::ALL
            .into_iter()
            .map(|opt| {
                (
                    feed_sort_label(opt, &s),
                    shell.listen_sort == opt,
                    SortChoice::Listen(opt),
                )
            })
            .collect(),
        SortMenuTarget::ChannelClient => {
            let server_active = shell.channel_server_sort;
            let client_opts = [
                server_active,
                ChannelVideoSort::DurationDesc,
                ChannelVideoSort::DurationAsc,
                ChannelVideoSort::TitleAsc,
            ];
            client_opts
                .into_iter()
                .map(|opt| {
                    let lbl = if opt.is_server_sort() {
                        s.sort_default
                    } else {
                        channel_sort_label(opt, &s)
                    };
                    let selected = if opt.is_server_sort() {
                        shell.channel_sort.is_server_sort()
                    } else {
                        shell.channel_sort == opt
                    };
                    (lbl, selected, SortChoice::Channel(opt))
                })
                .collect()
        }
        SortMenuTarget::LibraryHistory => HistorySort::ALL
            .into_iter()
            .map(|opt| {
                (
                    history_sort_label(opt, &s),
                    shell.library_sorts.history == opt,
                    SortChoice::History(opt),
                )
            })
            .collect(),
        SortMenuTarget::LibraryDownloads => DownloadsSort::ALL
            .into_iter()
            .map(|opt| {
                (
                    downloads_sort_label(opt, &s),
                    shell.library_sorts.downloads == opt,
                    SortChoice::Downloads(opt),
                )
            })
            .collect(),
        SortMenuTarget::LibraryPlaylistList => PlaylistListSort::ALL
            .into_iter()
            .map(|opt| {
                (
                    playlist_list_sort_label(opt, &s),
                    shell.library_sorts.playlist_list == opt,
                    SortChoice::PlaylistList(opt),
                )
            })
            .collect(),
        SortMenuTarget::LibraryPlaylistTracks => PlaylistTrackSort::ALL
            .into_iter()
            .map(|opt| {
                (
                    playlist_track_sort_label(opt, &s),
                    shell.library_sorts.playlist_tracks == opt,
                    SortChoice::PlaylistTracks(opt),
                )
            })
            .collect(),
        SortMenuTarget::LibrarySubscriptions => SubscriptionSort::ALL
            .into_iter()
            .map(|opt| {
                (
                    subscription_sort_label(opt, &s),
                    shell.library_sorts.subscriptions == opt,
                    SortChoice::Subscriptions(opt),
                )
            })
            .collect(),
        SortMenuTarget::LibraryWatchLater => FeedSort::ALL
            .into_iter()
            .map(|opt| {
                (
                    feed_sort_label(opt, &s),
                    shell.library_sorts.watch_later == opt,
                    SortChoice::WatchLater(opt),
                )
            })
            .collect(),
        SortMenuTarget::LibraryLikedMusic => FeedSort::ALL
            .into_iter()
            .map(|opt| {
                (
                    feed_sort_label(opt, &s),
                    shell.library_sorts.liked_music == opt,
                    SortChoice::LikedMusic(opt),
                )
            })
            .collect(),
        SortMenuTarget::LibraryLocal => LocalLibrarySort::ALL
            .into_iter()
            .map(|opt| {
                (
                    local_library_sort_label(opt, &s),
                    shell.library_sorts.local == opt,
                    SortChoice::Local(opt),
                )
            })
            .collect(),
    };

    let vp = window.viewport_size();
    let vp_w = f32::from(vp.width).max(360.0);
    let vp_h = f32::from(vp.height).max(280.0);
    let pop_w = 196.0_f32;
    let est_h = (options.len() as f32) * 32.0 + 38.0;
    let left = (f32::from(anchor.x) - pop_w * 0.72).clamp(14.0, (vp_w - pop_w - 14.0).max(14.0));
    let top = (f32::from(anchor.y) + 14.0).clamp(58.0, (vp_h - est_h - 14.0).max(58.0));

    Some(
        div()
            .id("sort-popover-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    shell.close_sort_popover(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|shell, _, _, cx| {
                    shell.close_sort_popover(cx);
                }),
            )
            .child(
                div()
                    .id("sort-popover-card")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(pop_w))
                    .p(px(6.0))
                    .rounded(px(14.0))
                    .bg(pop_bg)
                    .border_1()
                    .border_color(palette.border_strong)
                    .shadow(vec![BoxShadow {
                        color: shadow_color,
                        offset: point(px(0.0), px(12.0)),
                        blur_radius: px(28.0),
                        spread_radius: px(0.0),
                    }])
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .when(glass_t > 0.01, |card| {
                        card.child(
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        paint_glass_panel_rim(
                                            window,
                                            bounds,
                                            px(14.0),
                                            lighting_aura,
                                            glass_t,
                                            beat_pulse,
                                        );
                                    },
                                )
                                .size_full(),
                            ),
                        )
                    })
                    .child(
                        div()
                            .px(px(10.0))
                            .pt(px(3.0))
                            .pb(px(4.0))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.text_tertiary)
                            .child(s.sort_label.to_uppercase()),
                    )
                    .children(options.into_iter().enumerate().map(|(idx, (label, is_sel, choice))| {
                        div()
                            .id(SharedString::from(format!("sort-opt-{idx}")))
                            .h(px(30.0))
                            .px(px(10.0))
                            .rounded(px(9.0))
                            .bg(if is_sel {
                                pal.plate
                            } else {
                                rgba(0x00000000).into()
                            })
                            .text_size(px(12.5))
                            .font_weight(if is_sel {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if is_sel {
                                pal.text_primary
                            } else {
                                pal.text_secondary
                            })
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(move |st| st.bg(pal.plate).text_color(pal.text_primary))
                            .on_click(cx.listener(move |shell, _, _, cx| match choice {
                                SortChoice::Watch(v) => shell.set_watch_sort(v, cx),
                                SortChoice::Listen(v) => shell.set_listen_sort(v, cx),
                                SortChoice::Channel(v) => shell.set_channel_sort(v, cx),
                                SortChoice::History(v) => shell.set_history_sort(v, cx),
                                SortChoice::Downloads(v) => shell.set_downloads_sort(v, cx),
                                SortChoice::PlaylistList(v) => shell.set_playlist_list_sort(v, cx),
                                SortChoice::PlaylistTracks(v) => {
                                    shell.set_playlist_tracks_sort(v, cx)
                                }
                                SortChoice::Subscriptions(v) => {
                                    shell.set_subscriptions_sort(v, cx)
                                }
                                SortChoice::WatchLater(v) => shell.set_watch_later_sort(v, cx),
                                SortChoice::LikedMusic(v) => shell.set_liked_music_sort(v, cx),
                                SortChoice::Local(v) => shell.set_local_library_sort(v, cx),
                            }))
                            .child(label)
                            .when(is_sel, |row| {
                                row.child(render_icon(IconKind::Check, px(12.0), pal.text_primary))
                            })
                    })),
            ),
    )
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
    fn responsive_continue_shelf_and_list_breakpoints_match_spec() {
        assert_eq!(responsive_continue_cols(600.0), 1);
        assert_eq!(responsive_continue_cols(900.0), 2);
        assert_eq!(responsive_continue_cols(1440.0), 3);

        assert_eq!(responsive_shelf_cols(320.0), 2);
        assert_eq!(responsive_shelf_cols(736.0), 4);
        assert_eq!(responsive_shelf_cols(1152.0), 6);
        assert_eq!(responsive_shelf_cols(1632.0), 8);
        assert_eq!(responsive_shelf_cols(f32::NAN), 2);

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
