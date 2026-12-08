use crate::actions::SEARCH_KEY_CONTEXT;
use crate::loading::{render_liquid_arc_spinner, render_track_list_skeleton};
use crate::state::{ContextMenuOrigin, ZefluxAppShell};
use crate::text::clean_clamp;
use crate::views::search_sort_label;
use gpui::{
    canvas, div, img, point, prelude::*, px, rgb, rgba, BoxShadow, Context, ElementInputHandler,
    FontWeight, MouseButton, ObjectFit, SharedString, Window,
};
use zeflux_core::{
    model::format_duration, sort_media_indices_by_search, DownloadKind, PlaybackMode, SearchSort,
    ZefluxPalette,
};
use zeflux_gpu::{paint_brand_mark, paint_glass_panel_rim};
use zeflux_yt::parse_youtube_url;

/// Render the floating ⌘K Command Palette with dedicated native macOS focus + IME support
/// and Precision Spring entrance animation.
pub fn render_command_palette(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    window: &Window,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let query = shell.cmd_query.clone();
    let is_url = parse_youtube_url(query.trim()).is_some();
    let music_only = shell.cmd_music_only;
    let selected = shell.cmd_selected;
    let is_focused = shell.search_focus.is_focused(window);
    let caret_alpha = if is_focused {
        shell.caret_opacity()
    } else {
        0.0
    };
    let anim = shell.cmd_palette_spring.value.clamp(0.0, 1.0);
    let card_top = 110.0 - 14.0 * (1.0 - anim);
    let entity = cx.entity().clone();
    let search_focus_for_ime = shell.search_focus.clone();
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;
    let s = shell.strings();
    let pal = *palette;
    let active_search_sort = shell.search_sort;
    let show_sort_strip = !query.trim().is_empty() && !is_url;
    let loading_phase = shell.loading_anim_phase;
    let reduced_motion = shell.is_reduced_motion();

    let quick_actions: [(&str, &str); 9] = [
        ("Switch Video / Audio", "M"),
        ("Cycle Visualizer", "V"),
        ("Pulse Visualizer", "4"),
        ("Cycle Atmosphere (Light / Cinema / Glass)", "L"),
        ("Open Local File…", "⌘O"),
        ("Toggle Mic Input", ""),
        ("Toggle Floating PiP", "P"),
        ("Toggle Inspector", "I"),
        ("Open Settings", "⌘,"),
    ];

    div()
        .id("cmd-palette-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .bg(if shell.atmosphere_t > 0.5 {
            rgba(0x00000088)
        } else {
            rgba(0x0b0a0944)
        })
        .opacity(anim)
        .flex()
        .flex_col()
        .items_center()
        .pt(px(card_top))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, window, cx| {
                shell.dismiss_modals(window, cx);
            }),
        )
        .child(
            div()
                .id("cmd-palette-card")
                .relative()
                .track_focus(&shell.search_focus)
                .key_context(SEARCH_KEY_CONTEXT)
                .w(px(580.0))
                .max_h(px(480.0))
                .rounded(px(18.0))
                .bg(palette.canvas)
                .border_1()
                .border_color(if is_focused {
                    palette.text_primary
                } else {
                    palette.border_strong
                })
                .shadow(vec![BoxShadow {
                    color: rgba(0x00000044).into(),
                    offset: point(px(0.0), px(18.0)),
                    blur_radius: px(42.0),
                    spread_radius: px(0.0),
                }])
                .flex()
                .flex_col()
                .overflow_hidden()
                .when(glass_t > 0.01, |card| {
                    card.child(
                        div().absolute().inset_0().child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    paint_glass_panel_rim(
                                        window,
                                        bounds,
                                        px(18.0),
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
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|shell, _, window, cx| {
                        window.focus(&shell.search_focus);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                // Search / URL Input Bar with Native IME ElementInputHandler + Blinking Caret
                .child(
                    div()
                        .id("cmd-palette-input-row")
                        .h(px(54.0))
                        .px(px(16.0))
                        .rounded_t(px(17.0))
                        .border_b_1()
                        .border_color(palette.border_hairline)
                        .relative()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .cursor_text()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|shell, _, window, cx| {
                                window.focus(&shell.search_focus);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        // Register native macOS NSTextInputClient (Latin + Vietnamese Telex/VNI IME)
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .child(
                                    canvas(
                                        |_, _, _| {},
                                        move |bounds, _, window, cx| {
                                            window.handle_input(
                                                &search_focus_for_ime,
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
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .flex_row()
                                .items_center()
                                .child(if query.is_empty() {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .child(
                                            div()
                                                .w(px(1.5))
                                                .h(px(18.0))
                                                .mr(px(2.0))
                                                .bg(palette.text_primary)
                                                .opacity(caret_alpha),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(15.0))
                                                .text_color(palette.text_muted)
                                                .child("Search YouTube, Music, or paste URL…"),
                                        )
                                        .into_any_element()
                                } else {
                                    let query_overflow_tail = query.chars().count() > 42;
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .when(query_overflow_tail, |r| r.justify_end())
                                        .child(
                                            div()
                                                .flex_none()
                                                .px(if shell.input_select_all {
                                                    px(4.0)
                                                } else {
                                                    px(0.0)
                                                })
                                                .rounded(px(4.0))
                                                .bg(if shell.input_select_all {
                                                    palette.plate
                                                } else {
                                                    rgba(0x00000000).into()
                                                })
                                                .text_size(px(15.0))
                                                .text_color(palette.text_primary)
                                                .whitespace_nowrap()
                                                .child(query.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(1.5))
                                                .h(px(18.0))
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
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("cmd-scope-all")
                                        .h(px(24.0))
                                        .px(px(9.0))
                                        .rounded_full()
                                        .bg(if !music_only {
                                            palette.cta_fill
                                        } else {
                                            palette.plate
                                        })
                                        .text_color(if !music_only {
                                            palette.cta_text
                                        } else {
                                            palette.text_muted
                                        })
                                        .text_size(px(11.0))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|shell, _, window, cx| {
                                            shell.cmd_music_only = false;
                                            window.focus(&shell.search_focus);
                                            shell.trigger_command_search(cx);
                                            cx.notify();
                                        }))
                                        .child("All"),
                                )
                                .child(
                                    div()
                                        .id("cmd-scope-music")
                                        .h(px(24.0))
                                        .px(px(9.0))
                                        .rounded_full()
                                        .bg(if music_only {
                                            palette.cta_fill
                                        } else {
                                            palette.plate
                                        })
                                        .text_color(if music_only {
                                            palette.cta_text
                                        } else {
                                            palette.text_muted
                                        })
                                        .text_size(px(11.0))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|shell, _, window, cx| {
                                            shell.cmd_music_only = true;
                                            window.focus(&shell.search_focus);
                                            shell.trigger_command_search(cx);
                                            cx.notify();
                                        }))
                                        .child("Music"),
                                )
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(6.0))
                                        .bg(palette.plate)
                                        .text_size(px(10.0))
                                        .text_color(palette.text_muted)
                                        .child("ESC"),
                                ),
                        ),
                )
                // Compact 34px 1-Tap Search Sort Chip Strip (Relevance | Newest | Views | Longest | Shortest) (#412)
                .when(show_sort_strip, |card| {
                    card.child(
                        div()
                            .w_full()
                            .h(px(34.0))
                            .px(px(14.0))
                            .border_b_1()
                            .border_color(palette.border_hairline)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .children(SearchSort::ALL.into_iter().enumerate().map(|(idx, opt)| {
                                let is_sel = active_search_sort == opt;
                                div()
                                    .id(SharedString::from(format!("cmd-sort-chip-{idx}")))
                                    .flex_none()
                                    .h(px(22.0))
                                    .px(px(9.0))
                                    .rounded_full()
                                    .bg(if is_sel {
                                        pal.cta_fill
                                    } else {
                                        pal.plate
                                    })
                                    .text_color(if is_sel {
                                        pal.cta_text
                                    } else {
                                        pal.text_secondary
                                    })
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .cursor_pointer()
                                    .hover(move |st| {
                                        if is_sel {
                                            st
                                        } else {
                                            st.text_color(pal.text_primary)
                                        }
                                    })
                                    .on_click(cx.listener(move |shell, _, window, cx| {
                                        window.focus(&shell.search_focus);
                                        shell.set_search_sort(opt, cx);
                                    }))
                                    .child(search_sort_label(opt, &s))
                            })),
                    )
                })
                // Results / Actions List (with Infinite Scroll tracking)
                .child(
                    div()
                        .id("cmd-results-scroll")
                        .track_scroll(&shell.cmd_scroll)
                        .on_scroll_wheel(cx.listener(|shell, _, _, cx| {
                            shell.check_infinite_scroll(cx);
                        }))
                        .flex_1()
                        .max_h(px(370.0))
                        .overflow_y_scroll()
                        .p(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        // Direct YouTube URL detection
                        .when(is_url, |list| {
                            let url_vid = query.clone();
                            let url_aud = query.clone();
                            list.child(
                                div()
                                    .id("cmd-url-video")
                                    .h(px(42.0))
                                    .px(px(12.0))
                                    .rounded(px(10.0))
                                    .bg(if selected == 0 {
                                        palette.cta_fill
                                    } else {
                                        palette.panel
                                    })
                                    .text_color(if selected == 0 {
                                        palette.cta_text
                                    } else {
                                        palette.text_primary
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |shell, _, window, cx| {
                                        shell.dismiss_modals(window, cx);
                                        shell.play_youtube_url(
                                            &url_vid,
                                            PlaybackMode::CinemaVideo,
                                            cx,
                                        );
                                    }))
                                    .child("Play Video from URL")
                                    .child("↵"),
                            )
                            .child(
                                div()
                                    .id("cmd-url-audio")
                                    .h(px(42.0))
                                    .px(px(12.0))
                                    .rounded(px(10.0))
                                    .bg(if selected == 1 {
                                        palette.cta_fill
                                    } else {
                                        palette.panel
                                    })
                                    .text_color(if selected == 1 {
                                        palette.cta_text
                                    } else {
                                        palette.text_primary
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |shell, _, window, cx| {
                                        shell.dismiss_modals(window, cx);
                                        shell.play_youtube_url(
                                            &url_aud,
                                            PlaybackMode::AudioStudio,
                                            cx,
                                        );
                                    }))
                                    .child("Play Audio Only from URL"),
                            )
                        })
                        .when(shell.cmd_searching, |list| {
                            list.child(
                                div().p(px(4.0)).child(render_track_list_skeleton(
                                    5,
                                    false,
                                    loading_phase,
                                    reduced_motion,
                                    palette,
                                    shell.atmosphere_t,
                                )),
                            )
                        })
                        // Live YouTube/Music search results (Acoustic Circle for Music, 16:9 for Video + Infinite Scroll)
                        .when(
                            !is_url && !shell.cmd_searching && !shell.cmd_search_results.is_empty(),
                            |list| {
                                let sorted_indices = sort_media_indices_by_search(
                                    &shell.cmd_search_results,
                                    shell.search_sort,
                                );
                                list.children(sorted_indices.into_iter().enumerate().map(
                                    |(idx, orig_idx)| {
                                        let item = &shell.cmd_search_results[orig_idx];
                                    let active = selected == idx;
                                    let is_audio_res = item.is_music || music_only;
                                    let thumb = if is_audio_res {
                                        shell.thumbnail_circle(item.thumbnail_url.as_deref())
                                    } else {
                                        shell.thumbnail_image(item.thumbnail_url.as_deref())
                                    };
                                    let item_play = item.clone();
                                    let item_ctx = item.clone();
                                    let item_dl = item.clone();
                                    let default_mode = if is_audio_res {
                                        PlaybackMode::AudioStudio
                                    } else {
                                        PlaybackMode::CinemaVideo
                                    };
                                    div()
                                        .id(SharedString::from(format!("cmd-res-{idx}")))
                                        .h(px(52.0))
                                        .px(px(10.0))
                                        .rounded(px(10.0))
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
                                        .gap(px(10.0))
                                        .cursor_pointer()
                                        .hover(|st| if active { st } else { st.bg(palette.plate) })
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
                                        .on_click(cx.listener(move |shell, _, window, cx| {
                                            shell.dismiss_modals(window, cx);
                                            let mode = shell.mode_for_track_switch(default_mode);
                                            shell.play_item(item_play.clone(), mode, true, cx);
                                        }))
                                        .child(if is_audio_res {
                                            div()
                                                .w(px(36.0))
                                                .h(px(36.0))
                                                .flex_none()
                                                .rounded_full()
                                                .overflow_hidden()
                                                .bg(palette.plate)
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
                                                .w(px(52.0))
                                                .h(px(29.0))
                                                .flex_none()
                                                .rounded(px(6.0))
                                                .overflow_hidden()
                                                .bg(palette.plate)
                                                .when_some(thumb, |d, image| {
                                                    d.child(
                                                        img(image)
                                                            .size_full()
                                                            .rounded(px(6.0))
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
                                                        .text_size(px(13.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child(clean_clamp(&item.title, 56)),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .text_size(px(11.0))
                                                        .opacity(0.75)
                                                        .child(clean_clamp(
                                                            &format!(
                                                                "{} · {}",
                                                                item.channel,
                                                                format_duration(item.duration_sec)
                                                            ),
                                                            56,
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("cmd-dl-{idx}")))
                                                .flex_none()
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded_full()
                                                .bg(if active {
                                                    rgba(0xffffff22)
                                                } else {
                                                    rgba(0x00000010)
                                                })
                                                .text_size(px(10.5))
                                                .on_click(cx.listener(move |shell, _, window, cx| {
                                                    cx.stop_propagation();
                                                    shell.dismiss_modals(window, cx);
                                                    shell.open_download_picker(item_dl.clone(), cx);
                                                }))
                                                .child("↓"),
                                        )
                                },
                            ))
                            .when(shell.cmd_loading_more || shell.cmd_continuation.is_some(), |l| {
                                l.child(
                                    div()
                                        .w_full()
                                        .py(px(8.0))
                                        .flex()
                                        .justify_center()
                                        .child(
                                            div()
                                                .id("cmd-load-more-btn")
                                                .h(px(28.0))
                                                .px(px(14.0))
                                                .rounded_full()
                                                .bg(palette.panel)
                                                .border_1()
                                                .border_color(palette.border_hairline)
                                                .text_size(px(11.5))
                                                .text_color(palette.text_muted)
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .when(!shell.cmd_loading_more, |b| {
                                                    b.cursor_pointer()
                                                        .hover(|st| st.bg(palette.plate))
                                                        .on_click(cx.listener(|shell, _, _, cx| {
                                                            shell.load_more_command_search(cx);
                                                        }))
                                                })
                                                .when(shell.cmd_loading_more, |b| {
                                                    b.child(render_liquid_arc_spinner(
                                                        12.0,
                                                        1.5,
                                                        palette.text_muted,
                                                        loading_phase,
                                                        reduced_motion,
                                                    ))
                                                })
                                                .child(s.load_more),
                                        ),
                                )
                            })
                        })
                        // Quick Actions when query is empty
                        .when(
                            !is_url && shell.cmd_search_results.is_empty() && !shell.cmd_searching,
                            |list| {
                                list.children(quick_actions.into_iter().enumerate().map(
                                    |(idx, (label, key))| {
                                        let active = selected == idx;
                                        div()
                                            .id(SharedString::from(format!("cmd-act-{idx}")))
                                            .h(px(38.0))
                                            .px(px(12.0))
                                            .rounded(px(10.0))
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
                                            .on_click(cx.listener(move |shell, _, window, cx| {
                                                shell.cmd_selected = idx;
                                                shell.execute_command_palette_selection(window, cx);
                                            }))
                                            .child(div().text_size(px(13.0)).child(label))
                                            .when(!key.is_empty(), |r| {
                                                r.child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .opacity(0.65)
                                                        .child(key),
                                                )
                                            })
                                    },
                                ))
                            },
                        ),
                )
                // Clean Footer Hint
                .child(
                    div()
                        .h(px(30.0))
                        .px(px(14.0))
                        .rounded_b(px(17.0))
                        .border_t_1()
                        .border_color(palette.border_hairline)
                        .bg(palette.panel)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(11.0))
                        .text_color(palette.text_muted)
                        .child("↑↓ Navigate · ↵ Play · ⌘V Paste URL")
                        .child("ESC Close"),
                ),
        )
}

/// Compact Download Format Picker modal (Audio M4A/Opus/MP3 + Video 720p/1080p/4K).
pub fn render_download_picker(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> Option<impl IntoElement> {
    let item = shell.download_menu_item.clone()?;
    let anim = shell.modal_spring.value.clamp(0.0, 1.0);
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;

    Some(
        div()
            .id("download-picker-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .bg(rgba(0x0b0a0944))
            .opacity(anim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, window, cx| {
                    shell.dismiss_modals(window, cx);
                }),
            )
            .child(
                div()
                    .id("download-picker-card")
                    .relative()
                    .w(px(360.0))
                    .mt(px(-10.0 * (1.0 - anim)))
                    .p(px(18.0))
                    .rounded(px(18.0))
                    .bg(palette.canvas)
                    .border_1()
                    .border_color(palette.border_strong)
                    .shadow(vec![BoxShadow {
                        color: rgba(0x00000044).into(),
                        offset: point(px(0.0), px(14.0)),
                        blur_radius: px(32.0),
                        spread_radius: px(0.0),
                    }])
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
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
                                            px(18.0),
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
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.text_primary)
                                    .child("Download"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .text_color(palette.text_muted)
                                    .child(clean_clamp(&item.title, 44)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .children(DownloadKind::ALL.into_iter().map(|kind| {
                                let item_dl = item.clone();
                                let dest = if kind.is_audio_only() {
                                    "~/Music/Zeflux"
                                } else {
                                    "~/Movies/Zeflux"
                                };
                                div()
                                    .id(SharedString::from(format!("dl-kind-{}", kind.label())))
                                    .h(px(38.0))
                                    .px(px(14.0))
                                    .rounded_full()
                                    .bg(palette.panel)
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.border_color(palette.border_strong).bg(palette.plate)
                                    })
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.start_download(&item_dl, kind, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_primary)
                                            .child(kind.label()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(palette.text_muted)
                                            .child(dest),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .child(
                                div()
                                    .id("dl-picker-cancel")
                                    .h(px(30.0))
                                    .px(px(14.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .text_size(px(12.0))
                                    .text_color(palette.text_secondary)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|shell, _, window, cx| {
                                        shell.dismiss_modals(window, cx);
                                    }))
                                    .child("Cancel"),
                            ),
                    ),
            ),
    )
}

/// Compact Save-to-Playlist picker modal.
pub fn render_playlist_picker(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> Option<impl IntoElement> {
    let item = shell.playlist_picker_item.clone()?;
    let anim = shell.modal_spring.value.clamp(0.0, 1.0);
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;

    Some(
        div()
            .id("playlist-picker-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .bg(rgba(0x0b0a0944))
            .opacity(anim)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, window, cx| {
                    shell.dismiss_modals(window, cx);
                }),
            )
            .child(
                div()
                    .id("playlist-picker-card")
                    .relative()
                    .w(px(340.0))
                    .mt(px(-10.0 * (1.0 - anim)))
                    .p(px(18.0))
                    .rounded(px(18.0))
                    .bg(palette.canvas)
                    .border_1()
                    .border_color(palette.border_strong)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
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
                                            px(18.0),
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
                            .text_size(px(15.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.text_primary)
                            .child("Save to Playlist"),
                    )
                    .when(shell.playlists.is_empty(), |col| {
                        let item_new = item.clone();
                        col.child(
                            div()
                                .id("pl-quick-create")
                                .h(px(36.0))
                                .px(px(14.0))
                                .rounded_full()
                                .bg(palette.cta_fill)
                                .text_color(palette.cta_text)
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    if let Ok(pl) =
                                        shell.services.store.create_playlist("Favorites", None)
                                    {
                                        shell.add_item_to_playlist(&pl.id, &item_new, cx);
                                    }
                                }))
                                .child("Create \"Favorites\" & Save"),
                        )
                    })
                    .children(shell.playlists.iter().map(|pl| {
                        let pid = pl.id.clone();
                        let item_add = item.clone();
                        div()
                            .id(SharedString::from(format!("pl-pick-{}", pl.id)))
                            .h(px(36.0))
                            .px(px(14.0))
                            .rounded_full()
                            .bg(palette.panel)
                            .border_1()
                            .border_color(palette.border_hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.plate))
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.add_item_to_playlist(&pid, &item_add, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(palette.text_primary)
                                    .child(pl.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(palette.text_muted)
                                    .child(pl.item_count.to_string()),
                            )
                    })),
            ),
    )
}

/// Clean minimal About sheet — ZERO design-spec or tech jargon.
pub fn render_about_modal(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let brand_color = palette.text_primary;
    let anim = shell.modal_spring.value.clamp(0.0, 1.0);
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;

    div()
        .id("about-modal-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .bg(rgba(0x0b0a0944))
        .opacity(anim)
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, window, cx| {
                shell.dismiss_modals(window, cx);
            }),
        )
        .child(
            div()
                .id("about-modal-card")
                .relative()
                .w(px(320.0))
                .mt(px(-10.0 * (1.0 - anim)))
                .p(px(24.0))
                .rounded(px(20.0))
                .bg(palette.canvas)
                .border_1()
                .border_color(palette.border_strong)
                .shadow(vec![BoxShadow {
                    color: rgba(0x00000044).into(),
                    offset: point(px(0.0), px(16.0)),
                    blur_radius: px(36.0),
                    spread_radius: px(0.0),
                }])
                .flex()
                .flex_col()
                .items_center()
                .gap(px(16.0))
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
                                        px(20.0),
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
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            paint_brand_mark(window, bounds, brand_color, true, 0.35);
                        },
                    )
                    .w(px(44.0))
                    .h(px(44.0)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(22.0))
                                .font_weight(FontWeight::LIGHT)
                                .text_color(palette.text_primary)
                                .child("Zeflux"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(palette.text_muted)
                                .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(14.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .w(px(58.0))
                                        .h(px(58.0))
                                        .rounded(px(14.0))
                                        .bg(rgb(0x0b0a09))
                                        .border_1()
                                        .border_color(rgb(0x2a2723))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            canvas(
                                                |_, _, _| {},
                                                |bounds, _, window, _| {
                                                    paint_brand_mark(
                                                        window,
                                                        bounds,
                                                        rgb(0xf7f5f2).into(),
                                                        true,
                                                        0.5,
                                                    );
                                                },
                                            )
                                            .w(px(34.0))
                                            .h(px(34.0)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(palette.text_muted)
                                        .child("Obsidian"),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .w(px(58.0))
                                        .h(px(58.0))
                                        .rounded(px(14.0))
                                        .bg(rgb(0xfdfcfc))
                                        .border_1()
                                        .border_color(rgb(0xdcd8d2))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            canvas(
                                                |_, _, _| {},
                                                |bounds, _, window, _| {
                                                    paint_brand_mark(
                                                        window,
                                                        bounds,
                                                        rgb(0x000000).into(),
                                                        true,
                                                        0.4,
                                                    );
                                                },
                                            )
                                            .w(px(34.0))
                                            .h(px(34.0)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(palette.text_muted)
                                        .child("Light"),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("about-done-btn")
                        .h(px(34.0))
                        .px(px(24.0))
                        .rounded_full()
                        .bg(palette.cta_fill)
                        .text_color(palette.cta_text)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.dismiss_modals(window, cx);
                        }))
                        .child("Done"),
                ),
        )
}
