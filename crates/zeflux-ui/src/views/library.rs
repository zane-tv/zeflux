use crate::icons::{render_icon, IconKind};
use crate::state::{ContextMenuOrigin, LibraryTab, ZefluxAppShell};
use crate::text::clean_clamp;
use crate::tooltip::zeflux_tooltip;
use crate::views::{inner_content_w, responsive_list_cols};
use gpui::{
    canvas, div, img, prelude::*, px, rgba, Context, ElementInputHandler, FontWeight, MouseButton,
    ObjectFit, SharedString,
};
use zeflux_core::{
    model::format_duration, DownloadStatus, MediaItem, MediaSource, PlaybackMode, ZefluxPalette,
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

    div()
        .id("library-view-scroll")
        .size_full()
        .min_w_0()
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .min_w_0()
                .px(px(32.0))
                .pt(px(24.0))
                .pb(px(120.0))
                .flex()
                .flex_col()
                .gap(px(24.0))
                // Header + Tab Pills
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                .child(
                    div()
                        .text_size(px(34.0))
                        .font_weight(FontWeight::LIGHT)
                        .text_color(palette.text_primary)
                        .child(s.library),
                )
                .child(
                    div()
                        .min_h(px(34.0))
                        .p(px(3.0))
                        .rounded_full()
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
                                .h(px(26.0))
                                .px(px(11.0))
                                .rounded_full()
                                .flex()
                                .items_center()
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
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.library_tab = tab;
                                    shell.reload_library_data();
                                    if matches!(tab, LibraryTab::WatchLater | LibraryTab::LikedMusic)
                                        && shell.active_account.is_some()
                                        && !shell.incognito_mode
                                    {
                                        shell.refresh_account_library(cx);
                                    }
                                    cx.notify();
                                }))
                                .child(label)
                        })),
                ),
        )
        // Active Tab Body
        .child(match active_tab {
            LibraryTab::History => {
                render_history_tab(shell, list_cols, palette, cx).into_any_element()
            }
            LibraryTab::Downloads => render_downloads_tab(shell, palette, cx).into_any_element(),
            LibraryTab::Playlists => render_playlists_tab(shell, palette, cx).into_any_element(),
            LibraryTab::Subscriptions => {
                render_subscriptions_tab(shell, list_cols, palette, cx).into_any_element()
            }
            LibraryTab::WatchLater => render_synced_media_tab(
                shell,
                &shell.watch_later_items,
                PlaybackMode::CinemaVideo,
                false,
                list_cols,
                palette,
                cx,
            )
            .into_any_element(),
            LibraryTab::LikedMusic => render_synced_media_tab(
                shell,
                &shell.liked_music_items,
                PlaybackMode::AudioStudio,
                true,
                list_cols,
                palette,
                cx,
            )
            .into_any_element(),
            LibraryTab::Local => render_local_tab(shell, list_cols, palette, cx).into_any_element(),
        }),
    )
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
                .justify_end()
                .child(
                    div()
                        .id("lib-clear-history")
                        .h(px(28.0))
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
            let hist_len = shell.history.len();
            let s = shell.strings();
            let pal_copy = *palette;
            let grid_mode = cols >= 2;
            let rows: Vec<Vec<(usize, zeflux_core::HistoryEntry)>> = shell
                .history
                .iter()
                .cloned()
                .enumerate()
                .collect::<Vec<_>>()
                .chunks(cols.max(1))
                .map(|c| c.to_vec())
                .collect();

            let build_row = |idx: usize,
                             entry: zeflux_core::HistoryEntry,
                             cx: &mut Context<ZefluxAppShell>| {
                let item_play = entry.item.clone();
                let item_ctx = entry.item.clone();
                let resume_sec = entry.position_sec;
                let item_id = entry.item.id.clone();
                let is_audio = entry.item.is_music;
                let mode = if is_audio {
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
                                item_ctx.clone(),
                                ev.position,
                                ContextMenuOrigin::History,
                                (resume_sec >= 1.0).then_some(resume_sec),
                                cx,
                            );
                        }),
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.play_item(item_play.clone(), mode, true, cx);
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
                                    .child(entry.item.channel),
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
                                shell.delete_history_entry(&item_id, cx);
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
                    .children(rows.into_iter().map(|row_items| {
                        let missing = cols.saturating_sub(row_items.len());
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .gap(px(12.0))
                            .children(
                                row_items
                                    .into_iter()
                                    .map(|(idx, entry)| build_row(idx, entry, cx))
                                    .collect::<Vec<_>>(),
                            )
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
                    .children(
                        rows.into_iter()
                            .flatten()
                            .map(|(idx, entry)| build_row(idx, entry, cx))
                            .collect::<Vec<_>>(),
                    )
                    .into_any_element()
            }
        })
        .into_any_element()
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

    div()
        .w_full()
        .rounded(px(20.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_col()
        .children(shell.downloads.iter().cloned().enumerate().map(move |(idx, job)| {
            let job_id_cancel = job.id.clone();
            let job_id_del = job.id.clone();
            let job_play = job.clone();
            let path_finder = job.output_path.clone();
            let is_active = job.status.is_active();
            let is_completed = job.status == DownloadStatus::Completed && job.output_path.is_some();
            let pct = job.progress_pct.clamp(0.0, 100.0);
            let is_audio = job.kind.is_audio_only();
            let thumb = if is_audio {
                shell.thumbnail_circle(job.thumbnail_url.as_deref())
            } else {
                shell.thumbnail_image(job.thumbnail_url.as_deref())
            };
            let ctx_item = MediaItem {
                id: job.media_id.clone(),
                source: if let Some(ref path) = job.output_path {
                    MediaSource::LocalFile(path.clone())
                } else {
                    MediaSource::YouTube(job.media_id.clone())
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
                is_music: is_audio,
                audio_stream: None,
                video_stream: None,
                chapters: Vec::new(),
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
                            ctx_item.clone(),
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
                                .when_some(path_finder, |r, path| {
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
                                                shell.reveal_download(&path);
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
                                                shell.cancel_download(&job_id_cancel, cx);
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
                                                shell.delete_download(&job_id_del, cx);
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
        .into_any_element()
}

fn render_playlists_tab(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let selected_id = shell.selected_playlist_id.clone();
    let s = shell.strings();
    let pal_copy = *palette;

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        // Create new playlist row
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id("lib-new-playlist")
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
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.open_new_playlist_input(window, cx);
                        }))
                        .child("New Playlist"),
                )
                .when(shell.new_playlist_input_open, |row| {
                    let entity = cx.entity().clone();
                    let focus_ime = shell.inline_input_focus.clone();
                    let caret_alpha = shell.caret_opacity();
                    row.child(
                        div()
                            .id("lib-new-playlist-input")
                            .track_focus(&shell.inline_input_focus)
                            .h(px(34.0))
                            .w(px(240.0))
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
                                gpui::MouseButton::Left,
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
                                                ElementInputHandler::new(bounds, entity.clone()),
                                                cx,
                                            );
                                        },
                                    )
                                    .size_full(),
                                ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(if shell.new_playlist_name_input.is_empty() {
                                        palette.text_muted
                                    } else {
                                        palette.text_primary
                                    })
                                    .child(if shell.new_playlist_name_input.is_empty() {
                                        "Playlist name…".to_string()
                                    } else {
                                        shell.new_playlist_name_input.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .w(px(1.5))
                                    .h(px(14.0))
                                    .ml(px(1.0))
                                    .bg(palette.text_primary)
                                    .opacity(caret_alpha),
                            ),
                    )
                    .child(
                        div()
                            .id("lib-create-playlist-confirm")
                            .h(px(34.0))
                            .px(px(14.0))
                            .rounded_full()
                            .border_1()
                            .border_color(palette.border_strong)
                            .text_size(px(12.5))
                            .text_color(palette.text_primary)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.plate))
                            .on_click(cx.listener(|shell, _, window, cx| {
                                shell.create_playlist_from_input(window, cx);
                            }))
                            .child("Create"),
                    )
                }),
        )
        .child(if shell.playlists.is_empty() {
            div()
                .w_full()
                .p(px(28.0))
                .rounded(px(20.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .text_size(px(14.0))
                .text_color(palette.text_muted)
                .child("No playlists yet")
                .into_any_element()
        } else {
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(18.0))
                // Left playlist list
                .child(
                    div()
                        .w(px(210.0))
                        .min_w_0()
                        .flex_none()
                        .overflow_hidden()
                        .rounded(px(20.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .p(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(
                            shell
                                .playlists
                                .iter()
                                .cloned()
                                .map(|pl| {
                                    let active = selected_id.as_deref() == Some(pl.id.as_str());
                                    let pid = pl.id.clone();
                                    let pid_del = pl.id.clone();
                                    div()
                                        .id(SharedString::from(format!("pl-sel-{}", pl.id)))
                                        .h(px(38.0))
                                        .px(px(12.0))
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
                                        .cursor_pointer()
                                        .hover(|s| if active { s } else { s.bg(palette.plate) })
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.select_playlist(pid.clone(), cx);
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .line_clamp(1)
                                                .text_size(px(13.0))
                                                .child(format!("{} ({})", pl.name, pl.item_count)),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("pl-del-{}", pl.id)))
                                                .flex_none()
                                                .px(px(6.0))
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
                        ),
                )
                // Right selected playlist items
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .rounded(px(20.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_col()
                        .when(shell.selected_playlist_items.is_empty(), |col| {
                            col.p(px(24.0))
                                .text_size(px(13.0))
                                .text_color(palette.text_muted)
                                .child("No tracks in this playlist")
                        })
                        .children({
                            let pl_len = shell.selected_playlist_items.len();
                            let s = shell.strings();
                            let pal_copy = *palette;
                            shell.selected_playlist_items.iter().cloned().enumerate().map(
                            move |(idx, item)| {
                                let play_item = item.clone();
                                let ctx_item = item.clone();
                                let item_id = item.id.clone();
                                let pl_id = selected_id.clone().unwrap_or_default();
                                let pl_id_ctx = pl_id.clone();
                                let is_audio = item.is_music;
                                let mode = if is_audio {
                                    PlaybackMode::AudioStudio
                                } else {
                                    PlaybackMode::CinemaVideo
                                };
                                let thumb = if is_audio {
                                    shell.thumbnail_circle(item.thumbnail_url.as_deref())
                                } else {
                                    shell.thumbnail_image(item.thumbnail_url.as_deref())
                                };

                                div()
                                    .id(SharedString::from(format!("pl-item-{item_id}")))
                                    .h(px(58.0))
                                    .px(px(14.0))
                                    .when(idx == 0, |r| r.rounded_t(px(19.0)))
                                    .when(idx + 1 == pl_len, |r| r.rounded_b(px(19.0)))
                                    .when(idx > 0, |r| {
                                        r.border_t_1().border_color(palette.border_hairline)
                                    })
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(palette.plate))
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(
                                            move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                shell.open_context_menu(
                                                    ctx_item.clone(),
                                                    ev.position,
                                                    ContextMenuOrigin::Playlist(pl_id_ctx.clone()),
                                                    None,
                                                    cx,
                                                );
                                            },
                                        ),
                                    )
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.play_item(play_item.clone(), mode, true, cx);
                                    }))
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
                                                render_icon(
                                                    IconKind::Music,
                                                    px(15.0),
                                                    palette.text_muted,
                                                )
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
                                                render_icon(
                                                    IconKind::CinemaLens,
                                                    px(15.0),
                                                    palette.text_muted,
                                                )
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
                                                    .child(item.title),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .line_clamp(1)
                                                    .text_size(px(11.5))
                                                    .text_color(palette.text_muted)
                                                    .child(item.channel),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("pl-rm-{item_id}")))
                                            .px(px(6.0))
                                            .text_size(px(12.0))
                                            .text_color(palette.text_tertiary)
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(s.tt_remove, None, pal_copy, cx)
                                            })
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.remove_item_from_playlist(&pl_id, &item_id, cx);
                                            }))
                                            .child("×"),
                                    )
                            },
                        )
                        }),
                )
                .into_any_element()
        })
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
    let rows: Vec<Vec<zeflux_core::ChannelSubscription>> = shell
        .subscriptions
        .chunks(cols.max(1))
        .map(|c| c.to_vec())
        .collect();
    let pal = *palette;

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(rows.into_iter().map(|row_subs| {
            let missing = cols.saturating_sub(row_subs.len());
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .children(row_subs.into_iter().map(|sub| {
                    let cid = sub.channel_id.clone();
                    let sub_open = sub.clone();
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
                            shell.open_channel(sub_open.clone(), cx);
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
                                    shell.remove_subscription(&cid, cx);
                                }))
                                .child(s.unsubscribe),
                        )
                }))
                .children((0..missing).map(|_| div().flex_1().min_w_0()))
        }))
        .into_any_element()
}

fn render_synced_media_tab(
    shell: &ZefluxAppShell,
    items: &[MediaItem],
    default_mode: PlaybackMode,
    square_art: bool,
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
    let rows: Vec<Vec<MediaItem>> = items.chunks(cols.max(1)).map(|c| c.to_vec()).collect();
    let pal = *palette;

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(rows.into_iter().map(|row_items| {
            let missing = cols.saturating_sub(row_items.len());
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .children(row_items.into_iter().map(|item| {
                    let eff_url = ZefluxAppShell::effective_thumbnail_url(&item);
                    let thumb = if square_art {
                        shell.thumbnail_circle(eff_url.as_deref())
                    } else {
                        shell.thumbnail_image(eff_url.as_deref())
                    };
                    let play_item = item.clone();
                    let radio_item = item.clone();
                    let ctx_item = item.clone();
                    let id = item.id.clone();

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
                                    ctx_item.clone(),
                                    ev.position,
                                    ContextMenuOrigin::General,
                                    None,
                                    cx,
                                );
                            }),
                        )
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.play_item(play_item.clone(), default_mode, true, cx);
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
            let rows: Vec<Vec<MediaItem>> = shell
                .local_items
                .chunks(cols.max(1))
                .map(|c| c.to_vec())
                .collect();
            let pal = *palette;
            col.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .children(rows.into_iter().map(|row_items| {
                        let missing = cols.saturating_sub(row_items.len());
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .gap(px(12.0))
                            .children(row_items.into_iter().map(|item| {
                                let play_item = item.clone();
                                let ctx_item = item.clone();
                                let is_video_file = item.video_stream.is_some();
                                let mode = if is_video_file {
                                    PlaybackMode::CinemaVideo
                                } else {
                                    PlaybackMode::AudioStudio
                                };
                                let id = item.id.clone();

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
                                                    ctx_item.clone(),
                                                    ev.position,
                                                    ContextMenuOrigin::General,
                                                    None,
                                                    cx,
                                                );
                                            },
                                        ),
                                    )
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.play_item(play_item.clone(), mode, true, cx);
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
                                                    .child(item.title),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .line_clamp(1)
                                                    .text_size(px(11.5))
                                                    .text_color(pal.text_muted)
                                                    .child(item.channel),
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
