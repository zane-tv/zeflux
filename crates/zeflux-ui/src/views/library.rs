use crate::icons::{render_icon, IconKind};
use crate::loading::{render_liquid_arc_spinner, render_track_list_skeleton};
use crate::shared_list::Entry;
use crate::state::{ContextMenuOrigin, LibraryTab, ScrollTarget, SortMenuTarget, ZefluxAppShell};
use crate::text::{clean_clamp, DEFAULT_LINE_HEIGHT};
use crate::tooltip::zeflux_tooltip;
use crate::views::lists::SortedList;
use crate::views::row_window::{ListViewport, RowWindow};
use crate::views::{
    downloads_sort_label, feed_sort_label, history_sort_label, inner_content_w,
    is_scrolled_past_top_threshold, local_library_sort_label, playlist_list_sort_label,
    playlist_track_sort_label, render_back_to_top_pill, render_sort_pill, responsive_list_cols,
    sticky_header_bg, subscription_sort_label,
};
use gpui::{
    canvas, div, img, point, prelude::*, px, rgba, Context, ElementInputHandler, FontWeight,
    MouseButton, ObjectFit, SharedString,
};
use std::ops::Range;
use zeflux_core::{
    model::format_duration, sort_playlist_indices, ChannelSubscription, DownloadRecord,
    DownloadStatus, DownloadsSort, FeedSort, HistoryEntry, HistorySort, LocalLibrarySort,
    MediaItem, MediaSource, PlaybackMode, PlaylistListSort, PlaylistTrackSort, SubscriptionSort,
    ZefluxPalette,
};

/// Render the local SQLite Library View (History, Downloads, Playlists, Subscriptions, Local)
/// with responsive `1`/`2`/`3` column grids adapted to `content_width`.
pub fn render_library_view(
    shell: &ZefluxAppShell,
    content_width: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let active_tab = shell.library_tab;
    let inner_w = inner_content_w(content_width);
    let list_cols = responsive_list_cols(inner_w);
    let pal = *palette;
    let view_w = content_width.max(320.0);
    let header_bg = sticky_header_bg(shell.atmosphere_t, shell.glass_t);
    let is_playlists_tab = active_tab == LibraryTab::Playlists;
    let show_library_back_to_top =
        !is_playlists_tab && is_scrolled_past_top_threshold(&shell.library_scroll);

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
        // 1. Pinned Compact Sticky Library Top Bar (Clickable Title + Bounded 7-Tab Pill Bar)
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
                        .id("library-sticky-title")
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
                            let target = if shell.library_tab == LibraryTab::Playlists {
                                ScrollTarget::PlaylistTracks
                            } else {
                                ScrollTarget::Library
                            };
                            shell.scroll_to_top(target, cx);
                        }))
                        .child(s.library),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .child(
                            div()
                                .max_w_full()
                                .min_w_0()
                                .min_h(px(32.0))
                                .p(px(3.0))
                                .rounded(px(18.0))
                                .bg(palette.panel)
                                .border_1()
                                .border_color(palette.border_hairline)
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(2.0))
                                .children(LibraryTab::ALL.into_iter().map(|tab| {
                                    let active = tab == active_tab;
                                    let dl_count = if tab == LibraryTab::Downloads {
                                        shell.active_downloads_count()
                                    } else {
                                        0
                                    };
                                    let lbl = tab.label_i18n(&s);
                                    let label = if dl_count > 0 {
                                        format!("{lbl} ({dl_count})")
                                    } else {
                                        lbl.to_string()
                                    };
                                    div()
                                        .id(SharedString::from(format!("lib-tab-{}", tab.label())))
                                        .flex_none()
                                        .h(px(26.0))
                                        .px(px(11.0))
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .bg(if active {
                                            palette.cta_fill
                                        } else {
                                            rgba(0x00000000).into()
                                        })
                                        .text_color(if active {
                                            palette.cta_text
                                        } else {
                                            palette.text_secondary
                                        })
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .when(active, |pill| {
                                            pill.tooltip(move |_, cx| {
                                                zeflux_tooltip(s.back_to_top, None, pal, cx)
                                            })
                                        })
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            if shell.library_tab == tab {
                                                let target = if tab == LibraryTab::Playlists {
                                                    ScrollTarget::PlaylistTracks
                                                } else {
                                                    ScrollTarget::Library
                                                };
                                                shell.scroll_to_top(target, cx);
                                                return;
                                            }
                                            shell.library_tab = tab;
                                            shell.library_scroll.set_offset(point(px(0.0), px(0.0)));
                                            shell
                                                .playlist_tracks_scroll
                                                .set_offset(point(px(0.0), px(0.0)));
                                            shell.back_to_top_visible = false;
                                            shell.reload_library_data();
                                            if matches!(
                                                tab,
                                                LibraryTab::WatchLater | LibraryTab::LikedMusic
                                            ) && shell.active_account.is_some()
                                                && !shell.incognito_mode
                                            {
                                                shell.refresh_account_library(cx);
                                            }
                                            cx.notify();
                                        }))
                                        .child(label)
                                })),
                        ),
                ),
        )
        // 2. Active Tab Body (Dual-Pane Independent Scroll for Playlists; Standard Scroll for other 6 tabs)
        .child(if is_playlists_tab {
            div()
                .flex_1()
                .min_h_0()
                .w(px(content_width.max(320.0)))
                .max_w_full()
                .min_w_0()
                .px(px(28.0))
                .pt(px(14.0))
                .pb(px(96.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(render_playlists_tab(shell, content_width, palette, cx))
                .into_any_element()
        } else {
            div()
                .id("library-view-scroll")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&shell.library_scroll)
                .on_scroll_wheel(cx.listener(|shell, _, _, cx| {
                    shell.sync_back_to_top(ScrollTarget::Library, cx);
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
                        .child(match active_tab {
                            LibraryTab::History => {
                                render_history_tab(shell, list_cols, palette, cx).into_any_element()
                            }
                            LibraryTab::Downloads => {
                                render_downloads_tab(shell, palette, cx).into_any_element()
                            }
                            LibraryTab::Subscriptions => {
                                render_subscriptions_tab(shell, list_cols, palette, cx)
                                    .into_any_element()
                            }
                            LibraryTab::WatchLater => render_synced_media_tab(
                                shell,
                                PlaybackMode::CinemaVideo,
                                false,
                                SortMenuTarget::LibraryWatchLater,
                                shell.library_sorts.watch_later,
                                list_cols,
                                palette,
                                cx,
                            )
                            .into_any_element(),
                            LibraryTab::LikedMusic => render_synced_media_tab(
                                shell,
                                PlaybackMode::AudioStudio,
                                true,
                                SortMenuTarget::LibraryLikedMusic,
                                shell.library_sorts.liked_music,
                                list_cols,
                                palette,
                                cx,
                            )
                            .into_any_element(),
                            LibraryTab::Local => {
                                render_local_tab(shell, list_cols, palette, cx).into_any_element()
                            }
                            LibraryTab::Playlists => div().into_any_element(),
                        }),
                )
                .into_any_element()
        })
        // 3. Floating Frosted-Glass Back-to-Top (`↑`) Pill for the 6 scrollable Library tabs
        .when(show_library_back_to_top, |c| {
            c.child(render_back_to_top_pill(
                "library-back-to-top",
                112.0,
                24.0,
                s.back_to_top,
                pal,
                shell.atmosphere_t,
                shell.glass_t,
                cx.listener(|shell, _, _, cx| {
                    shell.scroll_to_top(ScrollTarget::Library, cx);
                }),
            ))
        })
}

fn render_history_tab(
    shell: &ZefluxAppShell,
    cols: usize,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    if shell.history.is_empty() {
        return div()
            .w_full()
            .p(px(28.0))
            .rounded(px(20.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border_hairline)
            .text_size(px(14.0))
            .text_color(palette.text_muted)
            .child("No playback history yet")
            .into_any_element();
    }

    let s = shell.strings();
    let pal = *palette;
    let active_sort = shell.library_sorts.history;
    let history = &shell.lists.history;

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(render_sort_pill(
                    "lib-history-sort-pill",
                    history_sort_label(active_sort, &s),
                    active_sort != HistorySort::Recent,
                    true,
                    s.sort_label,
                    pal,
                    cx.listener(|shell, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        shell.toggle_sort_popover(SortMenuTarget::LibraryHistory, ev.position, cx);
                    }),
                ))
                .child(
                    div()
                        .id("lib-clear-history")
                        .h(px(26.0))
                        .px(px(12.0))
                        .rounded_full()
                        .border_1()
                        .border_color(palette.border_hairline)
                        .text_size(px(11.5))
                        .text_color(palette.text_muted)
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.plate))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            let _ = shell.services.store.clear_history();
                            shell.history.clear();
                            cx.notify();
                        }))
                        .child("Clear History"),
                ),
        )
        .child({
            let hist_len = history.len();
            let s = shell.strings();
            let pal_copy = *palette;
            let grid_mode = cols >= 2;
            let cols = cols.max(1);
            let gap = if grid_mode { 10.0 } else { 0.0 };
            let rows = library_rows(shell, "history", cols, hist_len, gap, |_| 64.0);
            for entry in rows.nearby().flat_map(|row| row_cells(row, cols, hist_len)).filter_map(|i| history.get(i)) {
                let url = ZefluxAppShell::effective_thumbnail_url(&entry.item);
                warm_row_art(shell, url.as_deref(), entry.item.is_music);
            }

            let build_row = |idx: usize,
                             entry: Entry<HistoryEntry>,
                             cx: &mut Context<ZefluxAppShell>| {
                let entry_play = entry.clone();
                let entry_ctx = entry.clone();
                let entry_rm = entry.clone();
                let resume_sec = entry.position_sec;
                let item_id = &entry.item.id;
                let is_audio = entry.item.is_music;
                let default_mode = if is_audio {
                    PlaybackMode::AudioStudio
                } else {
                    PlaybackMode::CinemaVideo
                };
                let eff_url = ZefluxAppShell::effective_thumbnail_url(&entry.item);
                let thumb = if is_audio {
                    shell.thumbnail_circle(eff_url.as_deref())
                } else {
                    shell.thumbnail_image(eff_url.as_deref())
                };

                div()
                    .id(SharedString::from(format!("hist-row-{item_id}")))
                    .when(grid_mode, |r| {
                        r.flex_1()
                            .min_w_0()
                            .rounded(px(16.0))
                            .bg(pal_copy.panel)
                            .border_1()
                            .border_color(pal_copy.border_hairline)
                    })
                    .when(!grid_mode, |r| {
                        r.w_full()
                            .when(idx == 0, |r| r.rounded_t(px(19.0)))
                            .when(idx + 1 == hist_len, |r| r.rounded_b(px(19.0)))
                            .when(idx > 0, |r| {
                                r.border_t_1().border_color(pal_copy.border_hairline)
                            })
                    })
                    .h(px(64.0))
                    .px(px(14.0))
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .cursor_pointer()
                    .hover(|st| st.bg(pal_copy.plate))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            shell.open_context_menu(
                                entry_ctx.item.clone(),
                                ev.position,
                                ContextMenuOrigin::History,
                                (resume_sec >= 1.0).then_some(resume_sec),
                                cx,
                            );
                        }),
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        let mode = shell.mode_for_track_switch(default_mode);
                        shell.play_item(entry_play.item.clone(), mode, true, cx);
                        if resume_sec > 2.0 {
                            shell.seek_to(resume_sec, cx);
                        }
                    }))
                    .child(if is_audio {
                        div()
                            .w(px(40.0))
                            .h(px(40.0))
                            .flex_none()
                            .rounded_full()
                            .overflow_hidden()
                            .bg(pal_copy.plate)
                            .border_1()
                            .border_color(pal_copy.border_hairline)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if let Some(image) = thumb {
                                img(image)
                                    .size_full()
                                    .rounded_full()
                                    .object_fit(ObjectFit::Contain)
                                    .into_any_element()
                            } else {
                                render_icon(IconKind::Music, px(15.0), pal_copy.text_muted)
                                    .into_any_element()
                            })
                            .into_any_element()
                    } else {
                        div()
                            .w(px(64.0))
                            .h(px(36.0))
                            .flex_none()
                            .rounded(px(7.0))
                            .overflow_hidden()
                            .bg(pal_copy.plate)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if let Some(image) = thumb {
                                img(image)
                                    .size_full()
                                    .rounded(px(7.0))
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element()
                            } else {
                                render_icon(IconKind::CinemaLens, px(15.0), pal_copy.text_muted)
                                    .into_any_element()
                            })
                            .into_any_element()
                    })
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
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal_copy.text_primary)
                                    .child(clean_clamp(
                                        &entry.item.title,
                                        if grid_mode { 42 } else { 72 },
                                    )),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .line_clamp(1)
                                    .text_size(px(11.5))
                                    .text_color(pal_copy.text_muted)
                                    .child(entry.item.channel.clone()),
                            ),
                    )
                    .when(!grid_mode, |r| {
                        r.child(
                            div()
                                .flex_none()
                                .text_size(px(11.5))
                                .text_color(pal_copy.text_muted)
                                .child(if entry.position_sec > 1.0 {
                                    format!(
                                        "{} / {}",
                                        format_duration(entry.position_sec),
                                        format_duration(entry.item.duration_sec)
                                    )
                                } else {
                                    format_duration(entry.item.duration_sec)
                                }),
                        )
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("hist-rm-{item_id}")))
                            .flex_none()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded_full()
                            .text_size(px(12.0))
                            .text_color(pal_copy.text_tertiary)
                            .hover(|st| st.bg(pal_copy.plate))
                            .tooltip(move |_, cx| {
                                zeflux_tooltip(s.tt_remove, None, pal_copy, cx)
                            })
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                cx.stop_propagation();
                                shell.delete_history_entry(&entry_rm.item.id, cx);
                            }))
                            .child("×"),
                    )
            };

            if grid_mode {
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .children(rows.children(|row| {
                        let cells = row_cells(row, cols, hist_len);
                        let missing = cols - cells.len();
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .gap(px(12.0))
                            .children(cells.filter_map(|idx| {
                                Some(build_row(idx, history.entry(idx)?, cx))
                            }))
                            .children((0..missing).map(|_| div().flex_1().min_w_0()))
                    }))
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .rounded(px(20.0))
                    .bg(palette.panel)
                    .border_1()
                    .border_color(palette.border_hairline)
                    .flex()
                    .flex_col()
                    .children(rows.children(|idx| match history.entry(idx) {
                        Some(entry) => build_row(idx, entry, cx),
                        None => div().id("hist-row-gone"),
                    }))
                    .into_any_element()
            }
        })
        .into_any_element()
}

/// Rows of a library list: cells `row * cols..` in reading order.
fn row_cells(row: usize, cols: usize, len: usize) -> Range<usize> {
    row * cols..((row + 1) * cols).min(len)
}

/// Window over one of the lists in the shared Library scroll container. The controls above each of
/// them have a fixed height, so the tab alone identifies their position.
fn library_rows(
    shell: &ZefluxAppShell,
    tab: &'static str,
    cols: usize,
    len: usize,
    gap: f32,
    height: impl Fn(usize) -> f32,
) -> RowWindow {
    let view = ListViewport::new(&shell.library_scroll, shell.view_size, (tab, cols));
    shell.lists.library_anchor.window(&view, len.div_ceil(cols), gap, height)
}

fn warm_row_art(shell: &ZefluxAppShell, url: Option<&str>, circle: bool) {
    if circle {
        shell.warm_circle(url);
    } else {
        shell.warm_thumbnail(url);
    }
}

/// Exact height of a download row: 12px padding, the title over the status line, a hairline above
/// every row but the first, and the progress bar while the job is active.
fn download_row_h(idx: usize, active: bool) -> f32 {
    let title = 13.5 * DEFAULT_LINE_HEIGHT;
    let status = (11.5 * DEFAULT_LINE_HEIGHT).max(10.0 * DEFAULT_LINE_HEIGHT + 2.0);
    24.0 + (title + 2.0 + status)
        + if idx > 0 { 1.0 } else { 0.0 }
        + if active { 8.0 + 3.0 } else { 0.0 }
}

fn download_media_item(job: &DownloadRecord) -> MediaItem {
    MediaItem {
        id: job.media_id.clone(),
        source: match &job.output_path {
            Some(path) => MediaSource::LocalFile(path.clone()),
            None => MediaSource::YouTube(job.media_id.clone()),
        },
        title: job.title.clone(),
        channel: job.channel.clone(),
        channel_id: None,
        channel_avatar_url: None,
        duration_sec: 0.0,
        thumbnail_url: job.thumbnail_url.clone(),
        view_count: None,
        published_text: None,
        is_live: false,
        is_music: job.kind.is_audio_only(),
        audio_stream: None,
        video_stream: None,
        chapters: Vec::new(),
    }
}

fn render_downloads_tab(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    if shell.downloads.is_empty() {
        return div()
            .w_full()
            .p(px(28.0))
            .rounded(px(20.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border_hairline)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(15.0))
                    .text_color(palette.text_primary)
                    .child("No downloads yet"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(palette.text_muted)
                    .child("Use Download on any video or track to save audio to ~/Music/Zeflux or video to ~/Movies/Zeflux."),
            )
            .into_any_element();
    }

    let s = shell.strings();
    let pal_copy = *palette;
    let active_sort = shell.library_sorts.downloads;
    let downloads = &shell.lists.downloads;
    let rows = library_rows(shell, "downloads", 1, downloads.len(), 0.0, |idx| {
        let active = downloads.get(idx).is_some_and(|job| job.status.is_active());
        download_row_h(idx, active)
    });
    for job in rows.nearby().filter_map(|idx| downloads.get(idx)) {
        warm_row_art(shell, job.thumbnail_url.as_deref(), job.kind.is_audio_only());
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .child(render_sort_pill(
                    "lib-downloads-sort-pill",
                    downloads_sort_label(active_sort, &s),
                    active_sort != DownloadsSort::Newest,
                    true,
                    s.sort_label,
                    pal_copy,
                    cx.listener(|shell, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        shell.toggle_sort_popover(
                            SortMenuTarget::LibraryDownloads,
                            ev.position,
                            cx,
                        );
                    }),
                )),
        )
        .child(
            div()
                .w_full()
                .rounded(px(20.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .children(rows.children(|idx| {
            let Some(job) = downloads.entry(idx) else {
                return div().id("dl-row-gone");
            };
            let job_cancel = job.clone();
            let job_del = job.clone();
            let job_play = job.clone();
            let job_finder = job.clone();
            let job_ctx = job.clone();
            let is_active = job.status.is_active();
            let is_completed = job.status == DownloadStatus::Completed && job.output_path.is_some();
            let pct = job.progress_pct.clamp(0.0, 100.0);
            let is_audio = job.kind.is_audio_only();
            let thumb = if is_audio {
                shell.thumbnail_circle(job.thumbnail_url.as_deref())
            } else {
                shell.thumbnail_image(job.thumbnail_url.as_deref())
            };
            let status_detail = match &job.status {
                DownloadStatus::Downloading => {
                    let mut parts = vec![format!("{pct:.0}%")];
                    if let Some(ref sp) = job.speed_text {
                        parts.push(sp.clone());
                    }
                    if let Some(ref eta) = job.eta_text {
                        parts.push(format!("ETA {eta}"));
                    }
                    parts.join(" · ")
                }
                DownloadStatus::Completed => {
                    if let Some(bytes) = job.file_size_bytes {
                        format!("Saved · {:.1} MB", bytes as f64 / (1024.0 * 1024.0))
                    } else {
                        "Saved".to_string()
                    }
                }
                DownloadStatus::Failed(msg) => format!("Failed · {msg}"),
                other => other.label().to_string(),
            };

            div()
                .id(SharedString::from(format!("dl-row-{}", job.id)))
                .px(px(16.0))
                .py(px(12.0))
                .when(idx > 0, |r| {
                    r.border_t_1().border_color(palette.border_hairline)
                })
                .flex()
                .flex_col()
                .gap(px(8.0))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        shell.open_context_menu(
                            download_media_item(&job_ctx),
                            ev.position,
                            ContextMenuOrigin::General,
                            None,
                            cx,
                        );
                    }),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(if is_audio {
                            div()
                                .w(px(40.0))
                                .h(px(40.0))
                                .flex_none()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(palette.plate)
                                .border_1()
                                .border_color(palette.border_hairline)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if let Some(image) = thumb {
                                    img(image)
                                        .size_full()
                                        .rounded_full()
                                        .object_fit(ObjectFit::Contain)
                                        .into_any_element()
                                } else {
                                    render_icon(IconKind::Music, px(15.0), palette.text_muted)
                                        .into_any_element()
                                })
                                .into_any_element()
                        } else {
                            div()
                                .w(px(64.0))
                                .h(px(36.0))
                                .flex_none()
                                .rounded(px(7.0))
                                .overflow_hidden()
                                .bg(palette.plate)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if let Some(image) = thumb {
                                    img(image)
                                        .size_full()
                                        .rounded(px(7.0))
                                        .object_fit(ObjectFit::Cover)
                                        .into_any_element()
                                } else {
                                    render_icon(IconKind::CinemaLens, px(15.0), palette.text_muted)
                                        .into_any_element()
                                })
                                .into_any_element()
                        })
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
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child(clean_clamp(&job.title, 66)),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex_none()
                                                .px(px(6.0))
                                                .py(px(1.0))
                                                .rounded(px(5.0))
                                                .bg(palette.plate)
                                                .text_size(px(10.0))
                                                .text_color(palette.text_secondary)
                                                .child(job.kind.label()),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .line_clamp(1)
                                                .text_size(px(11.5))
                                                .text_color(palette.text_muted)
                                                .child(status_detail),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .when(is_completed, |r| {
                                    r.child(
                                        div()
                                            .id(SharedString::from(format!("dl-play-{}", job.id)))
                                            .h(px(28.0))
                                            .px(px(12.0))
                                            .rounded_full()
                                            .bg(palette.cta_fill)
                                            .text_color(palette.cta_text)
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                shell.play_completed_download(&job_play, cx);
                                            }))
                                            .child("Play"),
                                    )
                                })
                                .when(job.output_path.is_some(), |r| {
                                    r.child(
                                        div()
                                            .id(SharedString::from(format!("dl-finder-{}", job.id)))
                                            .h(px(28.0))
                                            .px(px(10.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(palette.border_strong)
                                            .text_size(px(11.5))
                                            .text_color(palette.text_secondary)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(palette.plate))
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(s.tt_reveal_finder, None, pal_copy, cx)
                                            })
                                            .on_click(cx.listener(move |shell, _, _, _| {
                                                if let Some(path) = &job_finder.output_path {
                                                    shell.reveal_download(path);
                                                }
                                            }))
                                            .child("Finder"),
                                    )
                                })
                                .when(is_active, |r| {
                                    r.child(
                                        div()
                                            .id(SharedString::from(format!("dl-cancel-{}", job.id)))
                                            .h(px(28.0))
                                            .px(px(10.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(palette.border_strong)
                                            .text_size(px(11.5))
                                            .text_color(palette.text_secondary)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(palette.plate))
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(s.cancel, None, pal_copy, cx)
                                            })
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                shell.cancel_download(&job_cancel.id, cx);
                                            }))
                                            .child("Cancel"),
                                    )
                                })
                                .when(!is_active, |r| {
                                    r.child(
                                        div()
                                            .id(SharedString::from(format!("dl-del-{}", job.id)))
                                            .h(px(28.0))
                                            .px(px(9.0))
                                            .rounded_full()
                                            .text_size(px(12.0))
                                            .text_color(palette.text_tertiary)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(palette.plate))
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(s.tt_delete, None, pal_copy, cx)
                                            })
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                shell.delete_download(&job_del.id, cx);
                                            }))
                                            .child("×"),
                                    )
                                }),
                        ),
                )
                .when(is_active, |card| {
                    card.child(
                        div()
                            .w_full()
                            .h(px(3.0))
                            .rounded_full()
                            .bg(palette.border_strong)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(pct / 100.0))
                                    .rounded_full()
                                    .bg(palette.text_primary),
                            ),
                    )
                })
        }))
        )
        .into_any_element()
}

fn render_playlists_tab(
    shell: &ZefluxAppShell,
    content_width: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let selected_id = shell.selected_playlist_id.clone();
    let selected_remote_id = shell.selected_remote_playlist_id.clone();
    let s = shell.strings();
    let pal_copy = *palette;
    let signed_in_sync = shell.active_account.is_some() && !shell.incognito_mode;
    let import_bar_open = shell.playlist_import_bar_open;
    let import_active = shell.playlist_import_input_active;
    let import_busy = shell.playlist_import_busy;
    let resync_busy = shell.playlist_resync_busy;
    let loading_more = shell.remote_playlist_loading_more;
    let syncing_library = shell.syncing_library;
    let loading_phase = shell.loading_anim_phase;
    let reduced_motion = shell.is_reduced_motion();
    let pl_list_sort = shell.library_sorts.playlist_list;
    let local_pl_indices = sort_playlist_indices(&shell.playlists, pl_list_sort);
    let mut remote_pl_indices: Vec<usize> = (0..shell.remote_playlists.len()).collect();
    match pl_list_sort {
        PlaylistListSort::Default => {}
        PlaylistListSort::NameAsc => {
            remote_pl_indices.sort_by(|&i, &j| {
                let a = &shell.remote_playlists[i];
                let b = &shell.remote_playlists[j];
                a.title
                    .trim()
                    .to_lowercase()
                    .cmp(&b.title.trim().to_lowercase())
                    .then_with(|| i.cmp(&j))
            });
        }
        PlaylistListSort::TrackCountDesc => {
            remote_pl_indices.sort_by(|&i, &j| {
                let a = &shell.remote_playlists[i];
                let b = &shell.remote_playlists[j];
                b.item_count
                    .unwrap_or(0)
                    .cmp(&a.item_count.unwrap_or(0))
                    .then_with(|| {
                        a.title
                            .trim()
                            .to_lowercase()
                            .cmp(&b.title.trim().to_lowercase())
                    })
                    .then_with(|| i.cmp(&j))
            });
        }
    }
    let entity_imp = cx.entity().clone();
    let focus_imp = shell.inline_input_focus.clone();
    let caret_alpha = shell.caret_opacity();

    // Map YouTube source_playlist_id -> local Playlist.id so remote rows show synced badges & 1-click Re-sync
    let local_by_source: std::collections::HashMap<String, String> = shell
        .playlists
        .iter()
        .filter_map(|p| {
            p.source_playlist_id
                .as_ref()
                .map(|src| (src.clone(), p.id.clone()))
        })
        .collect();

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .overflow_hidden()
        // 1. Pinned Compact Playlists Toolbar (+ Import YouTube toggle · + New Playlist · [↻])
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        // Collapsible + Import YouTube toggle pill
                        .child(
                            div()
                                .id("lib-toggle-import-pl")
                                .flex_none()
                                .h(px(32.0))
                                .px(px(13.0))
                                .rounded_full()
                                .border_1()
                                .border_color(if import_bar_open {
                                    palette.cta_fill
                                } else {
                                    palette.border_hairline
                                })
                                .bg(if import_bar_open {
                                    palette.cta_fill
                                } else {
                                    palette.panel
                                })
                                .text_color(if import_bar_open {
                                    palette.cta_text
                                } else {
                                    palette.text_primary
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .hover(|st| {
                                    if import_bar_open {
                                        st
                                    } else {
                                        st.bg(palette.plate)
                                    }
                                })
                                .on_click(cx.listener(|shell, _, window, cx| {
                                    shell.toggle_playlist_import_bar(window, cx);
                                }))
                                .child(render_icon(
                                    IconKind::Link,
                                    px(12.0),
                                    if import_bar_open {
                                        palette.cta_text
                                    } else {
                                        palette.text_secondary
                                    },
                                ))
                                .child(s.import_youtube),
                        )
                        // Create Local Playlist toggle button
                        .child(
                            div()
                                .id("lib-new-playlist")
                                .flex_none()
                                .h(px(32.0))
                                .px(px(13.0))
                                .rounded_full()
                                .border_1()
                                .border_color(if shell.new_playlist_input_open {
                                    palette.cta_fill
                                } else {
                                    palette.border_hairline
                                })
                                .bg(if shell.new_playlist_input_open {
                                    palette.cta_fill
                                } else {
                                    palette.panel
                                })
                                .text_color(if shell.new_playlist_input_open {
                                    palette.cta_text
                                } else {
                                    palette.text_primary
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .hover(|st| {
                                    if shell.new_playlist_input_open {
                                        st
                                    } else {
                                        st.bg(palette.plate)
                                    }
                                })
                                .on_click(cx.listener(|shell, _, window, cx| {
                                    shell.open_new_playlist_input(window, cx);
                                }))
                                .child(render_icon(
                                    IconKind::Plus,
                                    px(12.0),
                                    if shell.new_playlist_input_open {
                                        palette.cta_text
                                    } else {
                                        palette.text_secondary
                                    },
                                ))
                                .child(s.new_playlist),
                        )
                        // Refresh YouTube Playlists button
                        .when(signed_in_sync, |row| {
                            row.child(
                                div()
                                    .id("lib-refresh-yt-playlists")
                                    .flex_none()
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .bg(palette.panel)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .tooltip(move |_, cx| {
                                        zeflux_tooltip(s.refresh, None, pal_copy, cx)
                                    })
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.refresh_account_library(cx);
                                    }))
                                    .child(if syncing_library {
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
                                            px(13.0),
                                            palette.text_secondary,
                                        )
                                        .into_any_element()
                                    }),
                            )
                        }),
                )
                // Collapsible YouTube Playlist URL Import Bar (auto-focused on open, closes on Esc / Import)
                .when(import_bar_open, |col| {
                    let import_empty = shell.playlist_import_url_input.is_empty();
                    let import_overflow_tail = shell.playlist_import_url_input.chars().count() > 44;
                    col.child(
                        div()
                            .w_full()
                            .max_w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("lib-import-pl-input")
                                    .track_focus(&shell.inline_input_focus)
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .h(px(34.0))
                                    .px(px(12.0))
                                    .rounded_full()
                                    .bg(palette.panel)
                                    .border_1()
                                    .border_color(if import_active {
                                        palette.text_primary
                                    } else {
                                        palette.border_hairline
                                    })
                                    .relative()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_text()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|shell, _, window, cx| {
                                            shell.focus_playlist_import_input(window, cx);
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .when(import_active, |field| {
                                        field.child(
                                            div().absolute().inset_0().child(
                                                canvas(
                                                    |_, _, _| {},
                                                    move |bounds, _, window, cx| {
                                                        window.handle_input(
                                                            &focus_imp,
                                                            ElementInputHandler::new(
                                                                bounds,
                                                                entity_imp.clone(),
                                                            ),
                                                            cx,
                                                        );
                                                    },
                                                )
                                                .size_full(),
                                            ),
                                        )
                                    })
                                    .child(render_icon(
                                        IconKind::Link,
                                        px(13.0),
                                        palette.text_tertiary,
                                    ))
                                    .child(if import_empty {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .when(import_active, |r| {
                                                r.child(
                                                    div()
                                                        .w(px(1.5))
                                                        .h(px(14.0))
                                                        .mr(px(1.5))
                                                        .flex_none()
                                                        .bg(palette.text_primary)
                                                        .opacity(caret_alpha),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_size(px(12.5))
                                                    .text_color(palette.text_muted)
                                                    .child(s.import_playlist_placeholder),
                                            )
                                            .into_any_element()
                                    } else {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .when(import_overflow_tail, |r| r.justify_end())
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .px(if shell.input_select_all {
                                                        px(3.0)
                                                    } else {
                                                        px(0.0)
                                                    })
                                                    .rounded(px(4.0))
                                                    .bg(if shell.input_select_all {
                                                        palette.selection()
                                                    } else {
                                                        rgba(0x00000000).into()
                                                    })
                                                    .whitespace_nowrap()
                                                    .text_size(px(12.5))
                                                    .text_color(palette.text_primary)
                                                    .child(shell.playlist_import_url_input.clone()),
                                            )
                                            .when(import_active, |r| {
                                                r.child(
                                                    div()
                                                        .w(px(1.5))
                                                        .h(px(14.0))
                                                        .ml(px(1.0))
                                                        .flex_none()
                                                        .bg(palette.text_primary)
                                                        .opacity(caret_alpha),
                                                )
                                            })
                                            .into_any_element()
                                    }),
                            )
                            // 1-Click Paste URL & Import shortcut
                            .child(
                                div()
                                    .id("lib-import-pl-paste")
                                    .flex_none()
                                    .h(px(34.0))
                                    .px(px(12.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_strong)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.text_primary)
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .when(!import_busy, |b| {
                                        b.cursor_pointer()
                                            .hover(|st| st.bg(palette.plate))
                                            .on_click(cx.listener(|shell, _, window, cx| {
                                                shell.paste_and_import_youtube_playlist(window, cx);
                                            }))
                                    })
                                    .child(s.paste_url),
                            )
                            // Import submit pill
                            .child(
                                div()
                                    .id("lib-import-pl-submit")
                                    .flex_none()
                                    .h(px(34.0))
                                    .px(px(15.0))
                                    .rounded_full()
                                    .bg(if import_busy {
                                        palette.plate
                                    } else {
                                        palette.cta_fill
                                    })
                                    .text_color(if import_busy {
                                        palette.text_muted
                                    } else {
                                        palette.cta_text
                                    })
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .whitespace_nowrap()
                                    .when(!import_busy, |b| {
                                        b.cursor_pointer().on_click(cx.listener(
                                            |shell, _, window, cx| {
                                                shell.import_youtube_playlist_from_input(
                                                    window, cx,
                                                );
                                            },
                                        ))
                                    })
                                    .when(import_busy, |b| {
                                        b.child(render_liquid_arc_spinner(
                                            13.0,
                                            1.6,
                                            palette.text_muted,
                                            loading_phase,
                                            reduced_motion,
                                        ))
                                    })
                                    .child(s.import_btn),
                            )
                            // Compact close pill
                            .child(
                                div()
                                    .id("lib-import-pl-close")
                                    .flex_none()
                                    .w(px(30.0))
                                    .h(px(30.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .text_size(px(13.0))
                                    .text_color(palette.text_muted)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .tooltip(move |_, cx| {
                                        zeflux_tooltip(s.tt_close, None, pal_copy, cx)
                                    })
                                    .on_click(cx.listener(|shell, _, window, cx| {
                                        shell.toggle_playlist_import_bar(window, cx);
                                    }))
                                    .child("×"),
                            ),
                    )
                })
                // Optional inline New Local Playlist Name row
                .when(shell.new_playlist_input_open, |col| {
                    let entity = cx.entity().clone();
                    let focus_ime = shell.inline_input_focus.clone();
                    let name_empty = shell.new_playlist_name_input.is_empty();
                    let name_overflow_tail = shell.new_playlist_name_input.chars().count() > 24;
                    col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("lib-new-playlist-input")
                                    .track_focus(&shell.inline_input_focus)
                                    .h(px(34.0))
                                    .w(px(260.0))
                                    .max_w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .px(px(12.0))
                                    .rounded_full()
                                    .bg(palette.canvas)
                                    .border_1()
                                    .border_color(palette.text_primary)
                                    .relative()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .cursor_text()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|shell, _, window, cx| {
                                            window.focus(&shell.inline_input_focus);
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div().absolute().inset_0().child(
                                            canvas(
                                                |_, _, _| {},
                                                move |bounds, _, window, cx| {
                                                    window.handle_input(
                                                        &focus_ime,
                                                        ElementInputHandler::new(
                                                            bounds,
                                                            entity.clone(),
                                                        ),
                                                        cx,
                                                    );
                                                },
                                            )
                                            .size_full(),
                                        ),
                                    )
                                    .child(if name_empty {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(14.0))
                                                    .mr(px(1.5))
                                                    .flex_none()
                                                    .bg(palette.text_primary)
                                                    .opacity(caret_alpha),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_size(px(12.5))
                                                    .text_color(palette.text_muted)
                                                    .child(s.playlist_name_placeholder),
                                            )
                                            .into_any_element()
                                    } else {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .when(name_overflow_tail, |r| r.justify_end())
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .whitespace_nowrap()
                                                    .text_size(px(12.5))
                                                    .text_color(palette.text_primary)
                                                    .child(shell.new_playlist_name_input.clone()),
                                            )
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(14.0))
                                                    .ml(px(1.0))
                                                    .flex_none()
                                                    .bg(palette.text_primary)
                                                    .opacity(caret_alpha),
                                            )
                                            .into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .id("lib-create-playlist-confirm")
                                    .h(px(34.0))
                                    .px(px(14.0))
                                    .rounded_full()
                                    .bg(palette.cta_fill)
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.cta_text)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|shell, _, window, cx| {
                                        shell.create_playlist_from_input(window, cx);
                                    }))
                                    .child(s.create_btn),
                            ),
                    )
                }),
        )
        // 2. True Dual-Pane Split Body: Independent Left Playlist Sidebar | Independent Right Detail Panel
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .gap(px(16.0))
                .overflow_hidden()
                // Left Sidebar: Independent Scrollable Local + YouTube Playlists
                .child(
                    div()
                        .w(px(236.0))
                        .h_full()
                        .min_h_0()
                        .min_w_0()
                        .flex_none()
                        .overflow_hidden()
                        .rounded(px(20.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("pl-sidebar-scroll")
                                .size_full()
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&shell.playlist_sidebar_scroll)
                                .child(
                                    div()
                                        .w(px(234.0))
                                        .max_w_full()
                                        .min_w_0()
                                        .p(px(10.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        // Section 1 Header: Local Playlists + Compact Sidebar Sort Pill
                        .child(
                            div()
                                .w_full()
                                .px(px(6.0))
                                .pt(px(2.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .line_clamp(1)
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_tertiary)
                                        .child(format!(
                                            "{} ({})",
                                            s.local_playlists,
                                            shell.playlists.len()
                                        )),
                                )
                                .child(render_sort_pill(
                                    "lib-pl-list-sort-pill",
                                    if pl_list_sort == PlaylistListSort::Default {
                                        ""
                                    } else {
                                        playlist_list_sort_label(pl_list_sort, &s)
                                    },
                                    pl_list_sort != PlaylistListSort::Default,
                                    true,
                                    s.sort_label,
                                    pal_copy,
                                    cx.listener(|shell, ev: &gpui::MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        shell.toggle_sort_popover(
                                            SortMenuTarget::LibraryPlaylistList,
                                            ev.position,
                                            cx,
                                        );
                                    }),
                                )),
                        )
                        .when(shell.playlists.is_empty(), |col| {
                            col.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .text_size(px(12.0))
                                    .text_color(palette.text_muted)
                                    .child(s.no_playlists_yet),
                            )
                        })
                        .children(
                            local_pl_indices
                                .into_iter()
                                .map(|orig_idx| {
                                    let pl = &shell.playlists[orig_idx];
                                    let active = selected_remote_id.is_none()
                                        && selected_id.as_deref() == Some(pl.id.as_str());
                                    let is_linked = pl.source_playlist_id.is_some();
                                    let pid = pl.id.clone();
                                    let pid_del = pl.id.clone();
                                    div()
                                        .id(SharedString::from(format!("pl-sel-{}", pl.id)))
                                        .h(px(36.0))
                                        .px(px(10.0))
                                        .rounded_full()
                                        .bg(if active {
                                            palette.cta_fill
                                        } else {
                                            rgba(0x00000000).into()
                                        })
                                        .text_color(if active {
                                            palette.cta_text
                                        } else {
                                            palette.text_primary
                                        })
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .hover(|st| if active { st } else { st.bg(palette.plate) })
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.select_playlist(pid.clone(), cx);
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(5.0))
                                                .when(is_linked, |r| {
                                                    r.child(render_icon(
                                                        IconKind::Link,
                                                        px(11.0),
                                                        if active {
                                                            palette.cta_text
                                                        } else {
                                                            palette.semantic_sponsor
                                                        },
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .line_clamp(1)
                                                        .text_size(px(12.5))
                                                        .child(format!(
                                                            "{} ({})",
                                                            pl.name, pl.item_count
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("pl-del-{}", pl.id)))
                                                .flex_none()
                                                .px(px(5.0))
                                                .text_size(px(12.0))
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(s.tt_delete, None, pal_copy, cx)
                                                })
                                                .on_click(cx.listener(move |shell, _, _, cx| {
                                                    cx.stop_propagation();
                                                    shell.delete_playlist(&pid_del, cx);
                                                }))
                                                .child("×"),
                                        )
                                })
                                .collect::<Vec<_>>(),
                        )
                        // Hairline divider between Local & YouTube sections
                        .child(
                            div()
                                .w_full()
                                .h(px(1.0))
                                .my(px(4.0))
                                .bg(palette.border_hairline),
                        )
                        // Section 2 Header: YouTube Playlists
                        .child(
                            div()
                                .px(px(8.0))
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_tertiary)
                                .child(if signed_in_sync {
                                    format!(
                                        "{} ({})",
                                        s.youtube_playlists,
                                        shell.remote_playlists.len()
                                    )
                                } else {
                                    s.youtube_playlists.to_string()
                                }),
                        )
                        .when(!signed_in_sync, |col| {
                            col.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .line_height(px(16.0))
                                            .text_color(palette.text_muted)
                                            .child(s.sign_in_sync_playlists_hint),
                                    )
                                    .child(
                                        div()
                                            .id("lib-pl-signin-btn")
                                            .h(px(28.0))
                                            .px(px(12.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(palette.border_strong)
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_primary)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| st.bg(palette.plate))
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                shell.open_sign_in_modal(cx);
                                            }))
                                            .child(s.sign_in),
                                    ),
                            )
                        })
                        .when(signed_in_sync && shell.remote_playlists.is_empty(), |col| {
                            col.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .text_size(px(11.5))
                                    .text_color(palette.text_muted)
                                    .child(s.no_playlists_yet),
                            )
                        })
                        .when(signed_in_sync, |col| {
                            col.children(
                                remote_pl_indices
                                    .into_iter()
                                    .map(|orig_idx| {
                                        let rp = &shell.remote_playlists[orig_idx];
                                        let active = selected_remote_id.as_deref()
                                            == Some(rp.id.as_str());
                                        let is_saved = local_by_source.contains_key(&rp.id);
                                        let rid = rp.id.clone();
                                        let count_str = rp
                                            .item_count
                                            .map(|c| format!(" ({c})"))
                                            .unwrap_or_default();
                                        div()
                                            .id(SharedString::from(format!("pl-yt-{}", rp.id)))
                                            .h(px(36.0))
                                            .px(px(10.0))
                                            .rounded_full()
                                            .bg(if active {
                                                palette.cta_fill
                                            } else {
                                                rgba(0x00000000).into()
                                            })
                                            .text_color(if active {
                                                palette.cta_text
                                            } else {
                                                palette.text_primary
                                            })
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|st| {
                                                if active {
                                                    st
                                                } else {
                                                    st.bg(palette.plate)
                                                }
                                            })
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                shell.select_remote_playlist(rid.clone(), cx);
                                            }))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .line_clamp(1)
                                                    .text_size(px(12.5))
                                                    .child(format!("{}{count_str}", rp.title)),
                                            )
                                            .when(is_saved, |r| {
                                                r.child(render_icon(
                                                    IconKind::Check,
                                                    px(11.5),
                                                    if active {
                                                        palette.cta_text
                                                    } else {
                                                        palette.semantic_sponsor
                                                    },
                                                ))
                                            })
                                    })
                                    .collect::<Vec<_>>(),
                            )
                        }),
                                ),
                        ),
                )
                // Right Detail Panel (Pinned Header + Independent Scrollable Track List + Floating ↑ Pill)
                .child(render_playlist_detail_panel(
                    shell,
                    content_width,
                    &local_by_source,
                    resync_busy,
                    loading_more,
                    palette,
                    cx,
                )),
        )
}

fn render_playlist_detail_panel(
    shell: &ZefluxAppShell,
    content_width: f32,
    local_by_source: &std::collections::HashMap<String, String>,
    resync_busy: bool,
    loading_more: bool,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let pal_copy = *palette;

    // Resolve active view: Remote YouTube Playlist Preview OR Local Playlist
    let no_tracks = SortedList::default();
    let (
        title,
        subtitle,
        badge_text,
        cover_url,
        tracks,
        is_remote,
        remote_id_opt,
        local_id_opt,
        local_has_source,
        matching_local_id_for_remote,
        has_more,
        is_loading,
    ) = if let Some(ref rid) = shell.selected_remote_playlist_id {
        if let Some(cached) = shell.remote_playlist_cache.get(rid) {
            let sub = match (&cached.author, &cached.total_count_text) {
                (Some(a), Some(c)) => format!("{a} · {c}"),
                (Some(a), None) => format!("{a} · {} tracks", cached.items.len()),
                (None, Some(c)) => c.clone(),
                (None, None) => format!("{} tracks", cached.items.len()),
            };
            let cover = cached
                .thumbnail_url
                .clone()
                .or_else(|| cached.items.first().and_then(|i| i.thumbnail_url.clone()));
            let existing_local = local_by_source.get(&cached.playlist_id).cloned();
            (
                cached.title.clone(),
                sub,
                Some(if existing_local.is_some() {
                    s.synced_badge
                } else {
                    s.youtube_badge
                }),
                cover,
                &shell.lists.tracks,
                true,
                Some(cached.playlist_id.clone()),
                None,
                false,
                existing_local,
                cached.continuation.is_some(),
                shell.remote_playlist_preview_loading,
            )
        } else {
            let meta = shell.remote_playlists.iter().find(|r| &r.id == rid);
            let title = meta
                .map(|r| r.title.clone())
                .unwrap_or_else(|| rid.clone());
            let cover = meta.and_then(|r| r.thumbnail_url.clone());
            (
                title,
                s.loading_playlist.to_string(),
                Some(s.youtube_badge),
                cover,
                &no_tracks,
                true,
                Some(rid.clone()),
                None,
                false,
                local_by_source.get(rid).cloned(),
                false,
                shell.remote_playlist_preview_loading,
            )
        }
    } else if let Some(ref lid) = shell.selected_playlist_id {
        if let Some(pl) = shell.playlists.iter().find(|p| &p.id == lid) {
            let cover = pl.source_thumbnail_url.clone().or_else(|| {
                shell
                    .selected_playlist_items
                    .first()
                    .and_then(|i| i.thumbnail_url.clone())
            });
            let has_source = pl.source_playlist_id.is_some();
            let has_cont = shell.local_playlist_continuations.contains_key(&pl.id);
            (
                pl.name.clone(),
                format!("{} tracks", shell.selected_playlist_items.len()),
                if has_source {
                    Some(s.synced_badge)
                } else {
                    None
                },
                cover,
                &shell.lists.tracks,
                false,
                None,
                Some(pl.id.clone()),
                has_source,
                None,
                has_cont,
                false,
            )
        } else {
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .min_h_0()
                .p(px(28.0))
                .rounded(px(20.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .text_size(px(13.5))
                .text_color(palette.text_muted)
                .child(s.select_playlist_hint)
                .into_any_element();
        }
    } else {
        return div()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .p(px(28.0))
            .rounded(px(20.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border_hairline)
            .text_size(px(13.5))
            .text_color(palette.text_muted)
            .child(s.select_playlist_hint)
            .into_any_element();
    };

    let cover_img = shell.thumbnail_image(cover_url.as_deref());
    let track_sort = shell.library_sorts.playlist_tracks;
    let loading_phase = shell.loading_anim_phase;
    let reduced_motion = shell.is_reduced_motion();
    // Play All, Shuffle, Queue and Download All act on the tracks in the order shown (#412)
    let has_tracks = !tracks.is_empty();
    let tracks_play = tracks.clone();
    let tracks_shuffle = tracks.clone();
    let tracks_queue = tracks.clone();
    let tracks_dl = tracks.clone();
    let rows = shell.lists.tracks_anchor.window(
        &ListViewport::new(&shell.playlist_tracks_scroll, shell.view_size, content_width.to_bits()),
        tracks.len(),
        0.0,
        |_| 56.0,
    );
    for item in rows.nearby().filter_map(|idx| tracks.get(idx)) {
        warm_row_art(shell, item.thumbnail_url.as_deref(), item.is_music);
    }
    let right_pane_w = (content_width - 56.0 - 236.0 - 16.0 - 2.0).max(260.0);
    let show_tracks_back_to_top = is_scrolled_past_top_threshold(&shell.playlist_tracks_scroll);

    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .min_h_0()
        .relative()
        .overflow_hidden()
        .rounded(px(20.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_col()
        // 1. Pinned Detail Panel Header (Cover + Title + Badge + Complete Action Bar)
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_none()
                .p(px(16.0))
                .border_b_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(14.0))
                        .child(
                            div()
                                .w(px(56.0))
                                .h(px(56.0))
                                .flex_none()
                                .rounded(px(11.0))
                                .overflow_hidden()
                                .bg(palette.plate)
                                .border_1()
                                .border_color(palette.border_hairline)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if let Some(image) = cover_img {
                                    img(image)
                                        .size_full()
                                        .rounded(px(12.0))
                                        .object_fit(ObjectFit::Cover)
                                        .into_any_element()
                                } else {
                                    render_icon(IconKind::PlaylistAdd, px(22.0), palette.text_muted)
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
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .line_clamp(1)
                                                .text_size(px(18.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(palette.text_primary)
                                                .child(title),
                                        )
                                        .when_some(badge_text, |row, badge| {
                                            row.child(
                                                div()
                                                    .flex_none()
                                                    .px(px(8.0))
                                                    .py(px(2.0))
                                                    .rounded_full()
                                                    .bg(palette.plate)
                                                    .border_1()
                                                    .border_color(palette.border_hairline)
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(palette.text_secondary)
                                                    .whitespace_nowrap()
                                                    .child(badge),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(palette.text_muted)
                                        .child(subtitle),
                                ),
                        ),
                )
                // Complete Action Bar: Play All | Shuffle | Add to Queue | Download All | Save to App / Re-sync
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .when(has_tracks, |bar| {
                            bar.child(
                                div()
                                    .id("pl-act-play-all")
                                    .h(px(32.0))
                                    .px(px(14.0))
                                    .rounded_full()
                                    .bg(palette.cta_fill)
                                    .text_color(palette.cta_text)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .whitespace_nowrap()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.play_playlist_tracks(tracks_play.to_vec(), false, cx);
                                    }))
                                    .child(render_icon(IconKind::Play, px(11.5), palette.cta_text))
                                    .child(s.play_all),
                            )
                            .child(
                                div()
                                    .id("pl-act-shuffle")
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_strong)
                                    .text_color(palette.text_primary)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .whitespace_nowrap()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.play_playlist_tracks(
                                            tracks_shuffle.to_vec(),
                                            true,
                                            cx,
                                        );
                                    }))
                                    .child(render_icon(
                                        IconKind::Shuffle,
                                        px(12.0),
                                        palette.text_secondary,
                                    ))
                                    .child(s.shuffle),
                            )
                            .child(
                                div()
                                    .id("pl-act-queue")
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .text_color(palette.text_primary)
                                    .text_size(px(12.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .whitespace_nowrap()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.enqueue_playlist_tracks(&tracks_queue.to_vec(), cx);
                                    }))
                                    .child(render_icon(
                                        IconKind::QueueAdd,
                                        px(12.0),
                                        palette.text_secondary,
                                    ))
                                    .child(s.add_to_queue),
                            )
                            .child(
                                div()
                                    .id("pl-act-download-all")
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .text_color(palette.text_primary)
                                    .text_size(px(12.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .whitespace_nowrap()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.download_playlist_tracks(&tracks_dl.to_vec(), cx);
                                    }))
                                    .child(render_icon(
                                        IconKind::Download,
                                        px(12.0),
                                        palette.text_secondary,
                                    ))
                                    .child(s.download_all),
                            )
                        })
                        // Save to App OR Re-sync on Remote Preview
                        .when(is_remote && has_tracks, |bar| {
                            if let Some(existing_lid) = matching_local_id_for_remote.clone() {
                                bar.child(
                                    div()
                                        .id("pl-act-remote-resync")
                                        .h(px(32.0))
                                        .px(px(12.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(palette.border_strong)
                                        .text_color(palette.text_primary)
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .whitespace_nowrap()
                                        .when(!resync_busy, |b| {
                                            b.cursor_pointer()
                                                .hover(|st| st.bg(palette.plate))
                                                .on_click(cx.listener(move |shell, _, _, cx| {
                                                    shell.resync_imported_playlist(
                                                        &existing_lid,
                                                        cx,
                                                    );
                                                }))
                                        })
                                        .child(if resync_busy {
                                            render_liquid_arc_spinner(
                                                12.5,
                                                1.5,
                                                palette.text_secondary,
                                                loading_phase,
                                                reduced_motion,
                                            )
                                            .into_any_element()
                                        } else {
                                            render_icon(
                                                IconKind::Refresh,
                                                px(12.0),
                                                palette.text_secondary,
                                            )
                                            .into_any_element()
                                        })
                                        .child(s.resync),
                                )
                            } else if let Some(rid) = remote_id_opt.clone() {
                                bar.child(
                                    div()
                                        .id("pl-act-save-to-app")
                                        .h(px(32.0))
                                        .px(px(12.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(palette.border_strong)
                                        .text_color(palette.text_primary)
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(palette.plate))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.save_remote_playlist_to_app(&rid, cx);
                                        }))
                                        .child(render_icon(
                                            IconKind::Plus,
                                            px(12.0),
                                            palette.text_secondary,
                                        ))
                                        .child(s.save_to_app),
                                )
                            } else {
                                bar
                            }
                        })
                        // 1-Click Re-sync on Local Imported Playlist
                        .when(!is_remote && local_has_source, |bar| {
                            if let Some(lid) = local_id_opt.clone() {
                                bar.child(
                                    div()
                                        .id("pl-act-local-resync")
                                        .h(px(32.0))
                                        .px(px(12.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(palette.border_strong)
                                        .text_color(palette.text_primary)
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .whitespace_nowrap()
                                        .when(!resync_busy, |b| {
                                            b.cursor_pointer()
                                                .hover(|st| st.bg(palette.plate))
                                                .on_click(cx.listener(move |shell, _, _, cx| {
                                                    shell.resync_imported_playlist(&lid, cx);
                                                }))
                                        })
                                        .child(if resync_busy {
                                            render_liquid_arc_spinner(
                                                12.5,
                                                1.5,
                                                palette.text_secondary,
                                                loading_phase,
                                                reduced_motion,
                                            )
                                            .into_any_element()
                                        } else {
                                            render_icon(
                                                IconKind::Refresh,
                                                px(12.0),
                                                palette.text_secondary,
                                            )
                                            .into_any_element()
                                        })
                                        .child(s.resync),
                                )
                            } else {
                                bar
                            }
                        })
                        .when(has_tracks, |bar| {
                            bar.child(render_sort_pill(
                                "pl-tracks-sort-pill",
                                playlist_track_sort_label(track_sort, &s),
                                track_sort != PlaylistTrackSort::Default,
                                false,
                                s.sort_label,
                                pal_copy,
                                cx.listener(|shell, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    shell.toggle_sort_popover(
                                        SortMenuTarget::LibraryPlaylistTracks,
                                        ev.position,
                                        cx,
                                    );
                                }),
                            ))
                        }),
                ),
        )
        // 2. Independent Scrollable Track List (Tracks + Bottom Load More)
        .child(
            div()
                .id("pl-tracks-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .overflow_y_scroll()
                .track_scroll(&shell.playlist_tracks_scroll)
                .on_scroll_wheel(cx.listener(|shell, _, _, cx| {
                    shell.sync_back_to_top(ScrollTarget::PlaylistTracks, cx);
                }))
                .child(
                    div()
                        .w(px(right_pane_w))
                        .max_w_full()
                        .min_w_0()
                        .pb(px(12.0))
                        .flex()
                        .flex_col()
                        // Loading or Empty Body
        .when(is_loading && tracks.is_empty(), |col| {
            col.child(
                div().p(px(12.0)).child(render_track_list_skeleton(
                    6,
                    false,
                    loading_phase,
                    reduced_motion,
                    palette,
                    shell.atmosphere_t,
                )),
            )
        })
        .when(!is_loading && tracks.is_empty(), |col| {
            col.child(
                div()
                    .p(px(24.0))
                    .text_size(px(13.0))
                    .text_color(palette.text_muted)
                    .child(s.no_tracks_in_playlist),
            )
        })
        // Track Rows
        .children({
            let pl_len = tracks.len();
            rows.children(|idx| {
                    let Some(item) = tracks.entry(idx) else {
                        return div().id("pl-item-gone");
                    };
                    let play_item = item.clone();
                    let ctx_item = item.clone();
                    let rm_item = item.clone();
                    let item_id = &item.id;
                    let local_id_for_row = local_id_opt.clone();
                    let is_audio = item.is_music;
                    let default_mode = if is_audio {
                        PlaybackMode::AudioStudio
                    } else {
                        PlaybackMode::CinemaVideo
                    };
                    let thumb = if is_audio {
                        shell.thumbnail_circle(item.thumbnail_url.as_deref())
                    } else {
                        shell.thumbnail_image(item.thumbnail_url.as_deref())
                    };
                    let sub = crate::state::format_queue_subtitle(&item.channel, item.duration_sec);

                    div()
                        .id(SharedString::from(format!("pl-item-{idx}-{item_id}")))
                        .h(px(56.0))
                        .px(px(14.0))
                        .when(idx + 1 == pl_len && !has_more, |r| r.rounded_b(px(19.0)))
                        .when(idx > 0, |r| {
                            r.border_t_1().border_color(palette.border_hairline)
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .hover(|st| st.bg(palette.plate))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener({
                                let pl_ctx = local_id_for_row.clone();
                                move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    let origin = match &pl_ctx {
                                        Some(pid) => ContextMenuOrigin::Playlist(pid.clone()),
                                        None => ContextMenuOrigin::General,
                                    };
                                    shell.open_context_menu(
                                        MediaItem::clone(&ctx_item),
                                        ev.position,
                                        origin,
                                        None,
                                        cx,
                                    );
                                }
                            }),
                        )
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            let mode = shell.mode_for_track_switch(default_mode);
                            shell.play_item(MediaItem::clone(&play_item), mode, true, cx);
                        }))
                        .child(if is_audio {
                            div()
                                .w(px(38.0))
                                .h(px(38.0))
                                .flex_none()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(palette.plate)
                                .border_1()
                                .border_color(palette.border_hairline)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if let Some(image) = thumb {
                                    img(image)
                                        .size_full()
                                        .rounded_full()
                                        .object_fit(ObjectFit::Contain)
                                        .into_any_element()
                                } else {
                                    render_icon(IconKind::Music, px(15.0), palette.text_muted)
                                        .into_any_element()
                                })
                                .into_any_element()
                        } else {
                            div()
                                .w(px(64.0))
                                .h(px(36.0))
                                .flex_none()
                                .rounded(px(7.0))
                                .overflow_hidden()
                                .bg(palette.plate)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if let Some(image) = thumb {
                                    img(image)
                                        .size_full()
                                        .rounded(px(7.0))
                                        .object_fit(ObjectFit::Cover)
                                        .into_any_element()
                                } else {
                                    render_icon(IconKind::CinemaLens, px(15.0), palette.text_muted)
                                        .into_any_element()
                                })
                                .into_any_element()
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .line_clamp(1)
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child(item.title.clone()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .line_clamp(1)
                                        .text_size(px(11.5))
                                        .text_color(palette.text_muted)
                                        .child(sub),
                                ),
                        )
                        .when_some(local_id_for_row, |row, pid| {
                            row.child(
                                div()
                                    .id(SharedString::from(format!("pl-rm-{idx}-{item_id}")))
                                    .px(px(6.0))
                                    .text_size(px(12.0))
                                    .text_color(palette.text_tertiary)
                                    .tooltip(move |_, cx| {
                                        zeflux_tooltip(s.tt_remove, None, pal_copy, cx)
                                    })
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        cx.stop_propagation();
                                        shell.remove_item_from_playlist(&pid, &rm_item.id, cx);
                                    }))
                                    .child("×"),
                            )
                        })
                })
                .collect::<Vec<_>>()
        })
        // Bottom Pagination ("Load More" for playlists > 200 tracks)
        .when(has_more || loading_more, |col| {
            col.child(
                div()
                    .w_full()
                    .py(px(14.0))
                    .border_t_1()
                    .border_color(palette.border_hairline)
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("pl-load-more-btn")
                            .h(px(32.0))
                            .px(px(16.0))
                            .rounded_full()
                            .border_1()
                            .border_color(palette.border_strong)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.text_primary)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(7.0))
                            .when(!loading_more, |b| {
                                b.cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.load_more_active_playlist(cx);
                                    }))
                            })
                            .when(loading_more, |b| {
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
        }),
                ),
        )
        // 3. Floating Frosted-Glass Back-to-Top (`↑`) Pill inside the Track List Pane
        .when(show_tracks_back_to_top, |c| {
            c.child(render_back_to_top_pill(
                "pl-tracks-back-to-top",
                16.0,
                16.0,
                s.back_to_top,
                pal_copy,
                shell.atmosphere_t,
                shell.glass_t,
                cx.listener(|shell, _, _, cx| {
                    shell.scroll_to_top(ScrollTarget::PlaylistTracks, cx);
                }),
            ))
        })
        .into_any_element()
}

fn render_subscriptions_tab(
    shell: &ZefluxAppShell,
    cols: usize,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    if shell.subscriptions.is_empty() {
        return div()
            .w_full()
            .p(px(28.0))
            .rounded(px(20.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border_hairline)
            .text_size(px(14.0))
            .text_color(palette.text_muted)
            .child(s.no_channels_yet)
            .into_any_element();
    }

    let grid_mode = cols >= 2;
    let active_sort = shell.library_sorts.subscriptions;
    let subs = &shell.lists.subscriptions;
    let cols = cols.max(1);
    let rows = library_rows(shell, "subscriptions", cols, subs.len(), 10.0, |_| 62.0);
    for sub in rows.nearby().flat_map(|row| row_cells(row, cols, subs.len())).filter_map(|i| subs.get(i)) {
        let url = ZefluxAppShell::normalize_https_url(sub.avatar_url.as_deref());
        shell.warm_avatar(url.as_deref());
    }
    let pal = *palette;

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .child(render_sort_pill(
                    "lib-subs-sort-pill",
                    subscription_sort_label(active_sort, &s),
                    active_sort != SubscriptionSort::Activity,
                    true,
                    s.sort_label,
                    pal,
                    cx.listener(|shell, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        shell.toggle_sort_popover(
                            SortMenuTarget::LibrarySubscriptions,
                            ev.position,
                            cx,
                        );
                    }),
                )),
        )
        .children(rows.children(|row| {
            let cells = row_cells(row, cols, subs.len());
            let missing = cols - cells.len();
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .children(cells.filter_map(|idx| subs.entry(idx)).map(|sub| {
                    let cid = &sub.channel_id;
                    let sub_open = sub.clone();
                    let sub_remove = sub.clone();
                    let avatar_url =
                        ZefluxAppShell::normalize_https_url(sub.avatar_url.as_deref());
                    let avatar_img = shell.thumbnail_avatar(avatar_url.as_deref());
                    let initial = sub
                        .name
                        .chars()
                        .next()
                        .unwrap_or('·')
                        .to_uppercase()
                        .to_string();
                    let unread = sub.unread;

                    div()
                        .id(SharedString::from(format!("sub-row-{cid}")))
                        .flex_1()
                        .min_w_0()
                        .h(px(62.0))
                        .px(px(14.0))
                        .rounded(px(16.0))
                        .bg(pal.panel)
                        .border_1()
                        .border_color(pal.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .hover(|st| st.border_color(pal.border_strong).bg(pal.plate))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.open_channel(ChannelSubscription::clone(&sub_open), cx);
                        }))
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
                                        .w(px(34.0))
                                        .h(px(34.0))
                                        .flex_none()
                                        .rounded_full()
                                        .overflow_hidden()
                                        .bg(pal.plate)
                                        .border_1()
                                        .border_color(pal.border_hairline)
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
                                                .text_color(pal.text_secondary)
                                                .child(initial)
                                                .into_any_element()
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .line_clamp(1)
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.text_primary)
                                        .child(clean_clamp(
                                            &sub.name,
                                            if grid_mode { 26 } else { 52 },
                                        )),
                                )
                                .when(unread, |r| {
                                    r.child(
                                        div()
                                            .w(px(6.0))
                                            .h(px(6.0))
                                            .flex_none()
                                            .rounded_full()
                                            .bg(pal.spark_violet),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("sub-unsub-{cid}")))
                                .flex_none()
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded_full()
                                .border_1()
                                .border_color(pal.border_strong)
                                .text_size(px(11.0))
                                .text_color(pal.text_secondary)
                                .flex()
                                .items_center()
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.remove_subscription(&sub_remove.channel_id, cx);
                                }))
                                .child(s.unsubscribe),
                        )
                }))
                .children((0..missing).map(|_| div().flex_1().min_w_0()))
        }))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_synced_media_tab(
    shell: &ZefluxAppShell,
    default_mode: PlaybackMode,
    square_art: bool,
    sort_target: SortMenuTarget,
    active_sort: FeedSort,
    cols: usize,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    if shell.active_account.is_none() || shell.incognito_mode {
        return div()
            .w_full()
            .p(px(28.0))
            .rounded(px(20.0))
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
                    .child(s.sign_in_for_inbox),
            )
            .child(
                div()
                    .id("lib-synced-signin-btn")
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

    let items = &shell.lists.synced;
    if items.is_empty() {
        return div()
            .w_full()
            .p(px(28.0))
            .rounded(px(20.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border_hairline)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(palette.text_muted)
                    .child("No items loaded yet"),
            )
            .child(
                div()
                    .id("lib-synced-refresh-btn")
                    .h(px(30.0))
                    .px(px(12.0))
                    .rounded_full()
                    .border_1()
                    .border_color(palette.border_strong)
                    .text_size(px(12.0))
                    .text_color(palette.text_primary)
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.refresh_account_library(cx);
                    }))
                    .child(s.refresh),
            )
            .into_any_element();
    }

    let grid_mode = cols >= 2;
    let cols = cols.max(1);
    let tab = if square_art { "liked" } else { "watch-later" };
    let rows = library_rows(shell, tab, cols, items.len(), 10.0, |_| 64.0);
    for item in rows.nearby().flat_map(|row| row_cells(row, cols, items.len())).filter_map(|i| items.get(i)) {
        let url = ZefluxAppShell::effective_thumbnail_url(item);
        warm_row_art(shell, url.as_deref(), square_art);
    }
    let pal = *palette;
    let sort_pill_id = if square_art {
        "lib-liked-music-sort-pill"
    } else {
        "lib-watch-later-sort-pill"
    };
    let syncing_library = shell.syncing_library;
    let loading_phase = shell.loading_anim_phase;
    let reduced_motion = shell.is_reduced_motion();

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(render_sort_pill(
                    sort_pill_id,
                    feed_sort_label(active_sort, &s),
                    active_sort != FeedSort::Default,
                    true,
                    s.sort_label,
                    pal,
                    cx.listener(move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        shell.toggle_sort_popover(sort_target, ev.position, cx);
                    }),
                ))
                .child(
                    div()
                        .id(if square_art {
                            "lib-liked-refresh-btn"
                        } else {
                            "lib-wl-refresh-btn"
                        })
                        .flex_none()
                        .w(px(26.0))
                        .h(px(26.0))
                        .rounded_full()
                        .border_1()
                        .border_color(pal.border_hairline)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|st| st.bg(pal.plate))
                        .tooltip(move |_, cx| zeflux_tooltip(s.refresh, None, pal, cx))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.refresh_account_library(cx);
                        }))
                        .child(if syncing_library {
                            render_liquid_arc_spinner(
                                12.0,
                                1.5,
                                pal.text_secondary,
                                loading_phase,
                                reduced_motion,
                            )
                            .into_any_element()
                        } else {
                            render_icon(IconKind::Refresh, px(12.5), pal.text_secondary)
                                .into_any_element()
                        }),
                ),
        )
        .children(rows.children(|row| {
            let cells = row_cells(row, cols, items.len());
            let missing = cols - cells.len();
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .children(cells.filter_map(|idx| items.entry(idx)).map(|item| {
                    let eff_url = ZefluxAppShell::effective_thumbnail_url(&item);
                    let thumb = if square_art {
                        shell.thumbnail_circle(eff_url.as_deref())
                    } else {
                        shell.thumbnail_image(eff_url.as_deref())
                    };
                    let play_item = item.clone();
                    let radio_item = item.clone();
                    let ctx_item = item.clone();
                    let id = &item.id;

                    div()
                        .id(SharedString::from(format!("lib-sync-{id}")))
                        .flex_1()
                        .min_w_0()
                        .h(px(64.0))
                        .px(px(14.0))
                        .rounded(px(16.0))
                        .bg(pal.panel)
                        .border_1()
                        .border_color(pal.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .hover(|st| st.border_color(pal.border_strong).bg(pal.plate))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                shell.open_context_menu(
                                    MediaItem::clone(&ctx_item),
                                    ev.position,
                                    ContextMenuOrigin::General,
                                    None,
                                    cx,
                                );
                            }),
                        )
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            let mode = shell.mode_for_track_switch(default_mode);
                            shell.play_item(MediaItem::clone(&play_item), mode, true, cx);
                        }))
                        .child(if square_art {
                            div()
                                .w(px(42.0))
                                .h(px(42.0))
                                .flex_none()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(pal.plate)
                                .border_1()
                                .border_color(pal.border_hairline)
                                .when_some(thumb, |d, image| {
                                    d.child(
                                        img(image)
                                            .size_full()
                                            .rounded_full()
                                            .object_fit(ObjectFit::Contain),
                                    )
                                })
                                .into_any_element()
                        } else {
                            div()
                                .w(px(72.0))
                                .h(px(40.5))
                                .flex_none()
                                .rounded(px(8.0))
                                .overflow_hidden()
                                .bg(pal.plate)
                                .when_some(thumb, |d, image| {
                                    d.child(
                                        img(image)
                                            .size_full()
                                            .rounded(px(8.0))
                                            .object_fit(ObjectFit::Cover),
                                    )
                                })
                                .into_any_element()
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .line_clamp(1)
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.text_primary)
                                        .child(clean_clamp(
                                            &item.title,
                                            if grid_mode { 38 } else { 66 },
                                        )),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .line_clamp(1)
                                        .text_size(px(11.5))
                                        .text_color(pal.text_muted)
                                        .child(clean_clamp(
                                            &item.channel,
                                            if grid_mode { 26 } else { 42 },
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .when(!grid_mode && item.duration_sec > 0.0, |r| {
                                    r.child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(pal.text_muted)
                                            .child(format_duration(item.duration_sec)),
                                    )
                                })
                                .when(square_art, |r| {
                                    r.child(
                                        div()
                                            .id(SharedString::from(format!("lib-sync-rad-{id}")))
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(pal.border_hairline)
                                            .text_size(px(10.5))
                                            .text_color(pal.text_secondary)
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.start_radio_for_item(&radio_item, cx);
                                            }))
                                            .child(s.radio),
                                    )
                                }),
                        )
                }))
                .children((0..missing).map(|_| div().flex_1().min_w_0()))
        }))
        .into_any_element()
}

fn render_local_tab(
    shell: &ZefluxAppShell,
    cols: usize,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .w_full()
                .p(px(22.0))
                .rounded(px(20.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_strong)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child("Local Media"),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(palette.text_muted)
                                .child("FLAC, WAV, MP3, M4A, OGG, MP4, MKV, MOV"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("lib-open-files")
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
                                    shell.open_local_file_dialog(cx);
                                }))
                                .child("Open Files"),
                        )
                        .child(
                            div()
                                .id("lib-scan-folder")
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
                                .hover(|s| s.bg(palette.plate))
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.scan_local_folder_dialog(cx);
                                }))
                                .child("Scan Folder"),
                        ),
                ),
        )
        .when(!shell.local_items.is_empty(), |col| {
            let s = shell.strings();
            let active_sort = shell.library_sorts.local;
            let items = &shell.lists.local;
            let cols = cols.max(1);
            let rows = library_rows(shell, "local", cols, items.len(), 10.0, |_| 60.0);
            let pal = *palette;
            col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .child(render_sort_pill(
                        "lib-local-sort-pill",
                        local_library_sort_label(active_sort, &s),
                        active_sort != LocalLibrarySort::TitleAsc,
                        true,
                        s.sort_label,
                        pal,
                        cx.listener(|shell, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            shell.toggle_sort_popover(
                                SortMenuTarget::LibraryLocal,
                                ev.position,
                                cx,
                            );
                        }),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .children(rows.children(|row| {
                        let cells = row_cells(row, cols, items.len());
                        let missing = cols - cells.len();
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .gap(px(12.0))
                            .children(cells.filter_map(|idx| items.entry(idx)).map(|item| {
                                let play_item = item.clone();
                                let ctx_item = item.clone();
                                let is_video_file = item.video_stream.is_some();
                                let default_mode = if is_video_file {
                                    PlaybackMode::CinemaVideo
                                } else {
                                    PlaybackMode::AudioStudio
                                };
                                let id = &item.id;

                                div()
                                    .id(SharedString::from(format!("local-row-{id}")))
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(60.0))
                                    .px(px(14.0))
                                    .rounded(px(16.0))
                                    .bg(pal.panel)
                                    .border_1()
                                    .border_color(pal.border_hairline)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .cursor_pointer()
                                    .hover(|st| st.border_color(pal.border_strong).bg(pal.plate))
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(
                                            move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                shell.open_context_menu(
                                                    MediaItem::clone(&ctx_item),
                                                    ev.position,
                                                    ContextMenuOrigin::General,
                                                    None,
                                                    cx,
                                                );
                                            },
                                        ),
                                    )
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        let mode = shell.mode_for_track_switch(default_mode);
                                        shell.play_item(MediaItem::clone(&play_item), mode, true, cx);
                                    }))
                                    .child(if is_video_file {
                                        div()
                                            .w(px(56.0))
                                            .h(px(32.0))
                                            .flex_none()
                                            .rounded(px(7.0))
                                            .bg(pal.plate)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(render_icon(
                                                IconKind::CinemaLens,
                                                px(15.0),
                                                pal.text_muted,
                                            ))
                                            .into_any_element()
                                    } else {
                                        div()
                                            .w(px(36.0))
                                            .h(px(36.0))
                                            .flex_none()
                                            .rounded_full()
                                            .bg(pal.plate)
                                            .border_1()
                                            .border_color(pal.border_hairline)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(render_icon(
                                                IconKind::Music,
                                                px(15.0),
                                                pal.text_muted,
                                            ))
                                            .into_any_element()
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .line_clamp(1)
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(pal.text_primary)
                                                    .child(item.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .line_clamp(1)
                                                    .text_size(px(11.5))
                                                    .text_color(pal.text_muted)
                                                    .child(item.channel.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_size(px(11.5))
                                            .text_color(pal.text_muted)
                                            .child(format_duration(item.duration_sec)),
                                    )
                            }))
                            .children((0..missing).map(|_| div().flex_1().min_w_0()))
                    })),
            )
        })
}
