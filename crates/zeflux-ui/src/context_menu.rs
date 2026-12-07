use crate::icons::{render_icon, IconKind};
use crate::motion::ease_out_cubic;
use crate::state::{ContextMenuOrigin, ContextMenuSubmenu, ZefluxAppShell};
use crate::text::clean_clamp;
use gpui::{
    canvas, div, point, prelude::*, px, rgba, BoxShadow, Context, FontWeight, Hsla, MouseButton,
    Rgba, SharedString, Window,
};
use zeflux_core::{AppLanguage, DownloadKind, PlaybackMode, ZefluxPalette};
use zeflux_gpu::paint_glass_panel_rim;

/// Concrete action triggered by a Context Menu row (also used by keyboard `↑/↓/Enter`).
#[derive(Clone, Debug)]
pub enum ContextAction {
    WatchVideo,
    ListenAudio,
    PlayNext,
    AddToQueue,
    StartRadio,
    OpenPlaylistSubmenu,
    SaveWatchLater,
    ToggleLike,
    ToggleSubscribe,
    MarkInboxSeen,
    OpenDownloadSubmenu,
    RevealOffline,
    DeleteOffline(String),
    SearchChannel,
    CopyUrl,
    CopyUrlAtTime(f64),
    OpenBrowser,
    RemoveQueue(usize),
    RemoveHistory,
    RemoveFromPlaylist(String),
}

struct MenuRow {
    id: &'static str,
    icon: IconKind,
    label: String,
    shortcut: &'static str,
    submenu: Option<ContextMenuSubmenu>,
    destructive: bool,
    action: ContextAction,
}

/// Build the context-aware list of action groups for the active `ContextMenuState`.
fn build_menu_groups(shell: &ZefluxAppShell) -> Vec<Vec<MenuRow>> {
    let Some(ref menu) = shell.context_menu else {
        return Vec::new();
    };
    let vi = shell.settings.language == AppLanguage::Vi;
    let item = &menu.item;
    let is_yt = item.source.is_youtube();
    let is_liked = item
        .source
        .youtube_id()
        .is_some_and(|vid| shell.liked_video_ids.contains(vid));
    let is_subbed = shell.is_item_channel_subscribed(item);
    let offline = shell.completed_download_for(&item.id);

    let effective_time = menu.resume_sec.or_else(|| {
        shell
            .current_item
            .as_ref()
            .filter(|c| c.id == item.id && shell.snapshot.position_sec >= 1.0)
            .map(|_| shell.snapshot.position_sec)
    });

    let mut groups: Vec<Vec<MenuRow>> = Vec::new();

    // Group 1: Playback & Queue
    let mut g1 = vec![
        MenuRow {
            id: "ctx-watch",
            icon: IconKind::Play,
            label: if vi { "Xem Video Cinema" } else { "Watch Cinema Video" }.into(),
            shortcut: "↵",
            submenu: None,
            destructive: false,
            action: ContextAction::WatchVideo,
        },
        MenuRow {
            id: "ctx-audio",
            icon: IconKind::Music,
            label: if vi { "Nghe Audio Studio" } else { "Listen Audio Studio" }.into(),
            shortcut: "M",
            submenu: None,
            destructive: false,
            action: ContextAction::ListenAudio,
        },
        MenuRow {
            id: "ctx-play-next",
            icon: IconKind::PlayNext,
            label: if vi { "Phát tiếp theo" } else { "Play Next" }.into(),
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::PlayNext,
        },
        MenuRow {
            id: "ctx-add-queue",
            icon: IconKind::QueueAdd,
            label: if vi { "Thêm vào hàng đợi" } else { "Add to Queue" }.into(),
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::AddToQueue,
        },
    ];
    if is_yt {
        g1.push(MenuRow {
            id: "ctx-radio",
            icon: IconKind::Radio,
            label: if vi { "Phát Radio tự động" } else { "Start Radio" }.into(),
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::StartRadio,
        });
    }
    groups.push(g1);

    // Group 2: Library & Sync
    let mut g2 = vec![
        MenuRow {
            id: "ctx-add-playlist",
            icon: IconKind::PlaylistAdd,
            label: if vi { "Thêm vào danh sách" } else { "Add to Playlist" }.into(),
            shortcut: "",
            submenu: Some(ContextMenuSubmenu::AddToPlaylist),
            destructive: false,
            action: ContextAction::OpenPlaylistSubmenu,
        },
        MenuRow {
            id: "ctx-watch-later",
            icon: IconKind::WatchLater,
            label: if vi { "Lưu vào Xem sau" } else { "Save to Watch Later" }.into(),
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::SaveWatchLater,
        },
    ];
    if is_yt {
        g2.push(MenuRow {
            id: "ctx-like",
            icon: if is_liked {
                IconKind::HeartFilled
            } else {
                IconKind::HeartOutline
            },
            label: if is_liked {
                if vi { "Bỏ thích" } else { "Unlike" }
            } else if vi {
                "Thích"
            } else {
                "Like"
            }
            .into(),
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::ToggleLike,
        });
        g2.push(MenuRow {
            id: "ctx-sub",
            icon: if is_subbed {
                IconKind::BellSubscribed
            } else {
                IconKind::BellOutline
            },
            label: if is_subbed {
                if vi { "Hủy đăng ký kênh" } else { "Unsubscribe Channel" }
            } else if vi {
                "Đăng ký kênh"
            } else {
                "Subscribe Channel"
            }
            .into(),
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::ToggleSubscribe,
        });
    }
    if menu.origin == ContextMenuOrigin::Inbox {
        g2.push(MenuRow {
            id: "ctx-mark-seen",
            icon: IconKind::Check,
            label: if vi { "Đánh dấu đã xem" } else { "Mark as Seen" }.into(),
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::MarkInboxSeen,
        });
    }
    groups.push(g2);

    // Group 3: Download & Offline
    if let Some(rec) = offline {
        groups.push(vec![
            MenuRow {
                id: "ctx-reveal",
                icon: IconKind::Folder,
                label: if vi { "Mở trong Finder" } else { "Reveal in Finder" }.into(),
                shortcut: "",
                submenu: None,
                destructive: false,
                action: ContextAction::RevealOffline,
            },
            MenuRow {
                id: "ctx-del-dl",
                icon: IconKind::Trash,
                label: if vi { "Xóa bản tải xuống" } else { "Delete Download" }.into(),
                shortcut: "",
                submenu: None,
                destructive: true,
                action: ContextAction::DeleteOffline(rec.id),
            },
        ]);
    } else if is_yt {
        groups.push(vec![MenuRow {
            id: "ctx-download",
            icon: IconKind::Download,
            label: if vi { "Tải xuống" } else { "Download" }.into(),
            shortcut: "",
            submenu: Some(ContextMenuSubmenu::Download),
            destructive: false,
            action: ContextAction::OpenDownloadSubmenu,
        }]);
    }

    // Group 4: Channel & Share
    let mut g4 = Vec::new();
    if !item.channel.trim().is_empty() {
        g4.push(MenuRow {
            id: "ctx-search-channel",
            icon: IconKind::Search,
            label: if vi {
                format!("Tìm thêm từ {}", clean_clamp(&item.channel, 16))
            } else {
                format!("More from {}", clean_clamp(&item.channel, 16))
            },
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::SearchChannel,
        });
    }
    if is_yt {
        g4.push(MenuRow {
            id: "ctx-copy-url",
            icon: IconKind::Link,
            label: if vi { "Sao chép liên kết YouTube" } else { "Copy YouTube URL" }.into(),
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::CopyUrl,
        });
        if let Some(ts) = effective_time {
            g4.push(MenuRow {
                id: "ctx-copy-url-ts",
                icon: IconKind::Timestamp,
                label: if vi {
                    "Sao chép kèm mốc thời gian"
                } else {
                    "Copy URL at Timestamp"
                }
                .into(),
                shortcut: "",
                submenu: None,
                destructive: false,
                action: ContextAction::CopyUrlAtTime(ts),
            });
        }
        g4.push(MenuRow {
            id: "ctx-open-browser",
            icon: IconKind::External,
            label: if vi { "Mở trong trình duyệt" } else { "Open in Browser" }.into(),
            shortcut: "",
            submenu: None,
            destructive: false,
            action: ContextAction::OpenBrowser,
        });
    }
    if !g4.is_empty() {
        groups.push(g4);
    }

    // Group 5: Contextual Cleanup
    let mut g5 = Vec::new();
    match &menu.origin {
        ContextMenuOrigin::Queue(idx) => {
            g5.push(MenuRow {
                id: "ctx-rm-queue",
                icon: IconKind::Trash,
                label: if vi { "Xóa khỏi hàng đợi" } else { "Remove from Queue" }.into(),
                shortcut: "⌫",
                submenu: None,
                destructive: true,
                action: ContextAction::RemoveQueue(*idx),
            });
        }
        ContextMenuOrigin::History => {
            g5.push(MenuRow {
                id: "ctx-rm-history",
                icon: IconKind::Trash,
                label: if vi { "Xóa khỏi lịch sử" } else { "Remove from History" }.into(),
                shortcut: "⌫",
                submenu: None,
                destructive: true,
                action: ContextAction::RemoveHistory,
            });
        }
        ContextMenuOrigin::Playlist(pl_id) => {
            g5.push(MenuRow {
                id: "ctx-rm-playlist",
                icon: IconKind::Trash,
                label: if vi {
                    "Xóa khỏi danh sách phát"
                } else {
                    "Remove from Playlist"
                }
                .into(),
                shortcut: "⌫",
                submenu: None,
                destructive: true,
                action: ContextAction::RemoveFromPlaylist(pl_id.clone()),
            });
        }
        _ => {}
    }
    if !g5.is_empty() {
        groups.push(g5);
    }

    groups
}

/// Count flat selectable rows inside the active Context Menu (for keyboard `↑/↓`).
pub fn context_menu_row_count(shell: &ZefluxAppShell) -> usize {
    build_menu_groups(shell).iter().map(Vec::len).sum()
}

/// Execute the currently selected keyboard row inside the Context Menu (`Enter`).
pub fn execute_selected_context_action(
    shell: &mut ZefluxAppShell,
    window: &mut Window,
    cx: &mut Context<ZefluxAppShell>,
) {
    let Some(selected) = shell.context_menu.as_ref().map(|m| m.selected) else {
        return;
    };
    let groups = build_menu_groups(shell);
    let mut flat = groups.into_iter().flatten();
    if let Some(row) = flat.nth(selected) {
        execute_context_action(shell, row.action, window, cx);
    }
}

pub fn execute_context_action(
    shell: &mut ZefluxAppShell,
    action: ContextAction,
    window: &mut Window,
    cx: &mut Context<ZefluxAppShell>,
) {
    let Some(menu) = shell.context_menu.clone() else {
        return;
    };
    let item = menu.item;
    match action {
        ContextAction::WatchVideo => {
            shell.context_menu = None;
            shell.play_item(item, PlaybackMode::CinemaVideo, true, cx);
        }
        ContextAction::ListenAudio => {
            shell.context_menu = None;
            shell.play_item(item, PlaybackMode::AudioStudio, true, cx);
        }
        ContextAction::PlayNext => {
            shell.context_menu = None;
            shell.play_next_item(item, cx);
        }
        ContextAction::AddToQueue => {
            shell.context_menu = None;
            shell.enqueue_item(item, cx);
        }
        ContextAction::StartRadio => {
            shell.context_menu = None;
            shell.start_radio_for_item(&item, cx);
        }
        ContextAction::OpenPlaylistSubmenu => {
            if let Some(ref mut cm) = shell.context_menu {
                cm.submenu = Some(ContextMenuSubmenu::AddToPlaylist);
            }
            cx.notify();
        }
        ContextAction::SaveWatchLater => {
            shell.context_menu = None;
            shell.save_to_watch_later(&item, cx);
        }
        ContextAction::ToggleLike => {
            shell.context_menu = None;
            shell.toggle_like_item(&item, cx);
        }
        ContextAction::ToggleSubscribe => {
            shell.context_menu = None;
            shell.toggle_subscription_for_item(&item, cx);
        }
        ContextAction::MarkInboxSeen => {
            shell.context_menu = None;
            shell.mark_inbox_item_seen(&item.id, cx);
        }
        ContextAction::OpenDownloadSubmenu => {
            if let Some(ref mut cm) = shell.context_menu {
                cm.submenu = Some(ContextMenuSubmenu::Download);
            }
            cx.notify();
        }
        ContextAction::RevealOffline => {
            shell.context_menu = None;
            if let Some(path) = shell
                .completed_download_for(&item.id)
                .and_then(|d| d.output_path)
            {
                shell.reveal_download(&path);
            }
            cx.notify();
        }
        ContextAction::DeleteOffline(job_id) => {
            shell.context_menu = None;
            shell.delete_download(&job_id, cx);
        }
        ContextAction::SearchChannel => {
            shell.context_menu = None;
            let _ = window;
            shell.open_channel_for_item(&item, cx);
        }
        ContextAction::CopyUrl => {
            shell.context_menu = None;
            shell.copy_youtube_url(&item, None, cx);
        }
        ContextAction::CopyUrlAtTime(sec) => {
            shell.context_menu = None;
            shell.copy_youtube_url(&item, Some(sec), cx);
        }
        ContextAction::OpenBrowser => {
            shell.context_menu = None;
            shell.open_in_browser(&item);
            cx.notify();
        }
        ContextAction::RemoveQueue(idx) => {
            shell.context_menu = None;
            shell.remove_from_queue(idx, cx);
        }
        ContextAction::RemoveHistory => {
            shell.context_menu = None;
            shell.delete_history_entry(&item.id, cx);
        }
        ContextAction::RemoveFromPlaylist(pl_id) => {
            shell.context_menu = None;
            shell.remove_item_from_playlist(&pl_id, &item.id, cx);
        }
    }
}

/// Render the floating Dual-Atmosphere GPUI Glass Context Menu with smart viewport clamping,
/// <140ms optical entrance, keyboard selection highlight, and hover submenus.
pub fn render_context_menu(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    window: &Window,
    cx: &mut Context<ZefluxAppShell>,
) -> Option<impl IntoElement> {
    let menu = shell.context_menu.clone()?;
    let groups = build_menu_groups(shell);
    if groups.is_empty() {
        return None;
    }

    let total_rows: usize = groups.iter().map(Vec::len).sum();
    let sep_count = groups.len().saturating_sub(1);
    let menu_w = 248.0_f32;
    let est_h = (total_rows as f32 * 31.0 + sep_count as f32 * 9.0 + 14.0).min(520.0);

    let vp = window.viewport_size();
    let vp_w = f32::from(vp.width).max(640.0);
    let vp_h = f32::from(vp.height).max(480.0);
    let margin = 12.0_f32;

    let raw_x = f32::from(menu.position.x);
    let raw_y = f32::from(menu.position.y);
    let x = raw_x.min(vp_w - menu_w - margin).max(margin);
    let y = raw_y.min(vp_h - est_h - margin).max(58.0);

    let anim_t = (menu.opened_at.elapsed().as_secs_f32() / 0.125).clamp(0.0, 1.0);
    let anim = ease_out_cubic(anim_t);
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;

    // Balanced frosted glass surface (high readability, zero background muddiness)
    let glass_bg: Hsla = if glass_t > 0.05 {
        Rgba {
            r: 0.075,
            g: 0.072,
            b: 0.068,
            a: 0.90,
        }
        .into()
    } else if shell.atmosphere_t > 0.5 {
        Rgba {
            r: 0.105,
            g: 0.098,
            b: 0.090,
            a: 0.96,
        }
        .into()
    } else {
        Rgba {
            r: 0.992,
            g: 0.988,
            b: 0.984,
            a: 0.97,
        }
        .into()
    };

    let sub_w = 216.0_f32;
    let sub_open_left = (x + menu_w + 6.0 + sub_w + margin) > vp_w;
    let sub_x = if sub_open_left {
        (x - sub_w - 6.0).max(margin)
    } else {
        x + menu_w + 6.0
    };

    let active_submenu = menu.submenu;
    let selected = menu.selected;
    let vi = shell.settings.language == AppLanguage::Vi;
    let mut flat_idx = 0usize;

    let mut panel = div()
        .id("zeflux-context-menu-card")
        .absolute()
        .left(px(x))
        .top(px(y + 7.0 * (1.0 - anim)))
        .w(px(menu_w))
        .p(px(6.0))
        .rounded(px(14.0))
        .bg(glass_bg)
        .border_1()
        .border_color(palette.border_strong)
        .opacity(anim)
        .shadow(vec![BoxShadow {
            color: rgba(0x00000050).into(),
            offset: point(px(0.0), px(14.0)),
            blur_radius: px(34.0),
            spread_radius: px(0.0),
        }])
        .flex()
        .flex_col()
        .gap(px(1.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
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
        });

    for (g_idx, group) in groups.into_iter().enumerate() {
        if g_idx > 0 {
            panel = panel.child(
                div()
                    .w_full()
                    .h(px(1.0))
                    .my(px(4.0))
                    .bg(palette.border_hairline),
            );
        }
        for row in group {
            let idx = flat_idx;
            flat_idx += 1;
            let is_sel = selected == idx;
            let has_sub = row.submenu.is_some();
            let sub_kind = row.submenu;
            let action = row.action;
            let text_col = if is_sel {
                palette.cta_text
            } else if row.destructive {
                palette.semantic_live
            } else {
                palette.text_primary
            };
            let icon_col = if is_sel {
                palette.cta_text
            } else if row.destructive {
                palette.semantic_live
            } else {
                palette.text_secondary
            };

            panel = panel.child(
                div()
                    .id(SharedString::from(row.id))
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded(px(9.0))
                    .bg(if is_sel {
                        palette.cta_fill
                    } else {
                        rgba(0x00000000).into()
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .on_hover(cx.listener(move |shell, over: &bool, _, cx| {
                        if *over {
                            if let Some(ref mut cm) = shell.context_menu {
                                cm.selected = idx;
                                cm.submenu = sub_kind;
                            }
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        execute_context_action(shell, action.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(9.0))
                            .child(render_icon(row.icon, px(13.5), icon_col))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.5))
                                    .font_weight(if is_sel {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(text_col)
                                    .child(row.label),
                            ),
                    )
                    .child(if has_sub {
                        render_icon(IconKind::ChevronRight, px(11.0), icon_col).into_any_element()
                    } else if !row.shortcut.is_empty() {
                        div()
                            .text_size(px(10.5))
                            .text_color(if is_sel {
                                palette.cta_text
                            } else {
                                palette.text_tertiary
                            })
                            .child(row.shortcut)
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    }),
            );
        }
    }

    // Optional hover Submenu (Download formats OR Local + YouTube Playlists)
    let submenu_el = active_submenu.map(|sub| {
        let sub_y = (y + 120.0).min(vp_h - 260.0).max(58.0);
        let item_for_sub = menu.item.clone();

        let mut sub_card = div()
            .id("zeflux-context-submenu")
            .absolute()
            .left(px(sub_x))
            .top(px(sub_y))
            .w(px(sub_w))
            .p(px(6.0))
            .rounded(px(14.0))
            .bg(glass_bg)
            .border_1()
            .border_color(palette.border_strong)
            .shadow(vec![BoxShadow {
                color: rgba(0x00000050).into(),
                offset: point(px(0.0), px(12.0)),
                blur_radius: px(28.0),
                spread_radius: px(0.0),
            }])
            .flex()
            .flex_col()
            .gap(px(2.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
            });

        match sub {
            ContextMenuSubmenu::Download => {
                for kind in DownloadKind::ALL {
                    let it = item_for_sub.clone();
                    sub_card = sub_card.child(
                        div()
                            .id(SharedString::from(format!("ctx-sub-dl-{kind:?}")))
                            .h(px(30.0))
                            .px(px(10.0))
                            .rounded(px(9.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.plate))
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.context_menu = None;
                                shell.start_download(&it, kind, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(palette.text_primary)
                                    .child(kind.label()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(palette.text_muted)
                                    .child(if kind.is_audio_only() { "Audio" } else { "Video" }),
                            ),
                    );
                }
            }
            ContextMenuSubmenu::AddToPlaylist => {
                if shell.playlists.is_empty() && shell.remote_playlists.is_empty() {
                    let it = item_for_sub.clone();
                    sub_card = sub_card.child(
                        div()
                            .id("ctx-sub-pl-fav")
                            .h(px(30.0))
                            .px(px(10.0))
                            .rounded(px(9.0))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.plate))
                            .text_size(px(12.0))
                            .text_color(palette.text_primary)
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.context_menu = None;
                                if let Ok(pl) = shell.services.store.create_playlist("Favorites", None) {
                                    shell.add_item_to_playlist(&pl.id, &it, cx);
                                }
                            }))
                            .child(if vi {
                                "+ Tạo \"Favorites\""
                            } else {
                                "+ Create \"Favorites\""
                            }),
                    );
                }
                for pl in shell.playlists.iter().take(8) {
                    let pid = pl.id.clone();
                    let it = item_for_sub.clone();
                    sub_card = sub_card.child(
                        div()
                            .id(SharedString::from(format!("ctx-sub-pl-{}", pl.id)))
                            .h(px(30.0))
                            .px(px(10.0))
                            .rounded(px(9.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.plate))
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.context_menu = None;
                                shell.add_item_to_playlist(&pid, &it, cx);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .text_color(palette.text_primary)
                                    .child(clean_clamp(&pl.name, 20)),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(palette.text_muted)
                                    .child(pl.item_count.to_string()),
                            ),
                    );
                }
                if !shell.remote_playlists.is_empty() && !shell.incognito_mode {
                    if !shell.playlists.is_empty() {
                        sub_card = sub_card.child(
                            div()
                                .w_full()
                                .h(px(1.0))
                                .my(px(3.0))
                                .bg(palette.border_hairline),
                        );
                    }
                    for rpl in shell.remote_playlists.iter().take(6) {
                        let rpid = rpl.id.clone();
                        let rtitle = rpl.title.clone();
                        let vid = item_for_sub.source.youtube_id().map(ToString::to_string);
                        sub_card = sub_card.child(
                            div()
                                .id(SharedString::from(format!("ctx-sub-rpl-{}", rpl.id)))
                                .h(px(30.0))
                                .px(px(10.0))
                                .rounded(px(9.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|st| st.bg(palette.plate))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.context_menu = None;
                                    if let Some(ref v) = vid {
                                        let yt = shell.services.yt.clone();
                                        let pid_c = rpid.clone();
                                        let v_c = v.clone();
                                        shell.services.runtime.spawn(async move {
                                            let _ = yt.add_to_youtube_playlist(&pid_c, &v_c).await;
                                        });
                                        shell.set_notice(format!("Added to {rtitle}"), cx);
                                    }
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.0))
                                        .text_color(palette.text_primary)
                                        .child(clean_clamp(&rpl.title, 20)),
                                )
                                .child(
                                    div()
                                        .text_size(px(9.5))
                                        .text_color(palette.text_tertiary)
                                        .child("YT"),
                                ),
                        );
                    }
                }
            }
        }
        sub_card
    });

    Some(
        div()
            .id("zeflux-context-menu-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| shell.close_context_menu(cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|shell, _, _, cx| shell.close_context_menu(cx)),
            )
            .child(panel)
            .when_some(submenu_el, |wrap, sub| wrap.child(sub)),
    )
}
