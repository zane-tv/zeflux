use crate::account_ui::render_rail_account_row;
use crate::chrome_pane::recorded;
use crate::icons::{render_icon, IconKind};
use crate::state::{ActiveRoute, LibraryTab, ZefluxAppShell};
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, img, prelude::*, px, rgba, AnyElement, Context, FontWeight, Hsla, ObjectFit, Rgba,
    SharedString, StyleRefinement,
};
use zeflux_core::{lerp_palette, theme::lerp_hsla_via_rgba, ChannelSubscription, ZefluxPalette};
use zeflux_gpu::{paint_brand_mark, paint_glass_panel_rim, paint_mini_bars};

/// The rail shows only icons while it is narrower than this.
const COLLAPSED_BELOW_W: f32 = 130.0;

/// Render the Collapsible Editorial Rail (`224px` expanded / `64px` collapsed): the glass rim, brand
/// beam and live bars follow the sound every frame, everything else is a recorded pane.
pub fn render_rail(shell: &ZefluxAppShell, palette: &ZefluxPalette) -> impl IntoElement {
    let anim_w = shell.rail_width_spring.value.clamp(64.0, 224.0);
    let collapsed = anim_w < COLLAPSED_BELOW_W;
    let width = px(anim_w);
    let brand_color = palette.text_primary;
    let is_playing = shell.snapshot.is_playing || shell.snapshot.mic_active;
    let beam_energy = if is_playing {
        (shell.metrics.rms * 0.75 + shell.metrics.beat_pulse * 0.45).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let metrics = shell.metrics;
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;
    let brand_slot = shell.live.rail_brand.clone();
    let bars_slot = shell.live.rail_bars.clone();
    let show_live_bars = is_playing && !collapsed;
    let bars_color = if shell.route == ActiveRoute::Stage {
        palette.cta_text
    } else {
        palette.text_secondary
    };

    // Translucent smoked glass Editorial Rail (`alpha 0.46`) in Dark Glass so the Upper-Left
    // Cobalt Spotlight & macOS vibrancy glow seamlessly right through the Sidebar (#181).
    let rail_bg = if glass_t > 0.001 {
        let base = lerp_palette(shell.atmosphere_t).panel;
        let smoked_rail: Hsla = Rgba {
            r: 16.0 / 255.0,
            g: 15.0 / 255.0,
            b: 20.0 / 255.0,
            a: 0.46,
        }
        .into();
        lerp_hsla_via_rgba(base, smoked_rail, glass_t)
    } else {
        palette.panel
    };

    div()
        .id("zeflux-rail")
        .w(width)
        .h_full()
        .flex_none()
        .relative()
        .overflow_hidden()
        .bg(rail_bg)
        .border_r_1()
        .border_color(palette.border_hairline)
        .when(glass_t > 0.01, |rail| {
            rail.child(
                div().absolute().inset_0().child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            paint_glass_panel_rim(
                                window,
                                bounds,
                                px(0.0),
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
        .child(recorded(&shell.chrome.rail, StyleRefinement::default().size_full()))
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    brand_slot.paint(window, |bounds, window| {
                        paint_brand_mark(window, bounds, brand_color, !collapsed, beam_energy);
                    });
                    if show_live_bars {
                        bars_slot.paint(window, |bounds, window| {
                            paint_mini_bars(window, bounds, &metrics, bars_color);
                        });
                    }
                },
            )
            .absolute()
            .size_full(),
        )
}

/// Everything in the rail that only changes with the shell state.
pub fn render_rail_content(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> AnyElement {
    let collapsed = shell.rail_width_spring.value.clamp(64.0, 224.0) < COLLAPSED_BELOW_W;
    let is_playing = shell.snapshot.is_playing || shell.snapshot.mic_active;
    let active_downloads = shell.active_downloads_count();
    let mic_active = shell.snapshot.mic_active;

    let s = shell.strings();
    let pal = *palette;
    let nav_items: [(ActiveRoute, &str, &str, Option<&'static str>); 4] = [
        (ActiveRoute::Watch, s.watch, "▷", Some("1")),
        (ActiveRoute::Listen, s.listen, "◎", Some("2")),
        (ActiveRoute::Stage, s.stage, "◈", Some("3")),
        (ActiveRoute::Library, s.library, "▤", Some("4")),
    ];

    div()
        .size_full()
        .flex()
        .flex_col()
        .justify_between()
        // Top Brand Wordmark Header (click opens minimal About modal)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .overflow_hidden()
                .child(
                    div()
                        .id("rail-brand-header")
                        .h(px(48.0))
                        .px(if collapsed { px(0.0) } else { px(16.0) })
                        .flex()
                        .flex_row()
                        .items_center()
                        .when(collapsed, |d| d.justify_center())
                        .gap(px(9.0))
                        .cursor_pointer()
                        .when(collapsed, |d| {
                            d.tooltip(move |_, cx| zeflux_tooltip("Zeflux", None, pal, cx))
                        })
                        .on_click(cx.listener(|shell, _, _, cx| {
                            if shell.about_open {
                                shell.about_open = false;
                                cx.notify();
                            } else {
                                shell.open_about_modal(cx);
                            }
                        }))
                        .child(shell.live.rail_brand.placeholder().w(px(22.0)).h(px(22.0)))
                        .when(!collapsed, |d| {
                            d.child(
                                div()
                                    .text_size(px(16.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.text_primary)
                                    .child("Zeflux"),
                            )
                        }),
                )
                // Primary Navigation Pills
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(nav_items.into_iter().map(|(route, label, glyph, key)| {
                            let active = shell.route == route;
                            let show_live_bars = route == ActiveRoute::Stage && is_playing;
                            let show_dl_badge = route == ActiveRoute::Library && active_downloads > 0;
                            let nav_route = route.clone();
                            div()
                                .id(SharedString::from(format!("rail-nav-{label}")))
                                .h(px(36.0))
                                .px(if collapsed { px(0.0) } else { px(12.0) })
                                .rounded_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .when(collapsed, |d| {
                                    d.justify_center().tooltip(move |_, cx| {
                                        zeflux_tooltip(label, key, pal, cx)
                                    })
                                })
                                .when(!collapsed, |d| d.justify_between())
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
                                .hover(|s| if active { s } else { s.bg(palette.plate) })
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.navigate(nav_route.clone(), cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(div().text_size(px(13.0)).child(glyph))
                                        .when(!collapsed, |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(label),
                                            )
                                        }),
                                )
                                .when(!collapsed && show_live_bars, |d| {
                                    d.child(
                                        shell.live.rail_bars.placeholder().w(px(14.0)).h(px(11.0)),
                                    )
                                })
                                .when(!collapsed && show_dl_badge, |d| {
                                    d.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded_full()
                                            .bg(palette.semantic_sponsor)
                                            .text_size(px(10.0))
                                            .text_color(palette.cta_text)
                                            .child(active_downloads.to_string()),
                                    )
                                })
                        })),
                )
                // Dynamic SQLite Subscriptions & Playlists (expanded rail only)
                .when(!collapsed, |d| {
                    d.child(
                        div()
                            .id("rail-dynamic-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .px(px(10.0))
                            .py(px(10.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            // Subscriptions Section (collapsible, persisted to SQLite #448)
                            .child({
                                let subs_collapsed = shell.rail_subs_collapsed;
                                let sub_count = shell.subscriptions.len();
                                let has_unread_sub =
                                    shell.subscriptions.iter().any(|sub| sub.unread);
                                let subs_header_label = if sub_count > 0 {
                                    format!("{} · {sub_count}", s.subscriptions_caps)
                                } else {
                                    s.subscriptions_caps.to_string()
                                };
                                let toggle_tip = if subs_collapsed {
                                    s.tt_expand
                                } else {
                                    s.tt_collapse
                                };
                                let chevron_kind = if subs_collapsed {
                                    IconKind::ChevronRight
                                } else {
                                    IconKind::ChevronDown
                                };
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .id("rail-subs-collapse-toggle")
                                            .h(px(26.0))
                                            .px(px(8.0))
                                            .rounded_md()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|st| st.bg(palette.plate))
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(toggle_tip, None, pal, cx)
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                shell.toggle_rail_subs_collapsed(cx);
                                            }))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .line_clamp(1)
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(palette.text_tertiary)
                                                    .child(subs_header_label),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .flex_none()
                                                    .when(subs_collapsed && has_unread_sub, |r| {
                                                        r.child(
                                                            div()
                                                                .w(px(5.0))
                                                                .h(px(5.0))
                                                                .flex_none()
                                                                .rounded_full()
                                                                .bg(palette.spark_violet),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .w(px(20.0))
                                                            .h(px(20.0))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .child(render_icon(
                                                                chevron_kind,
                                                                px(12.0),
                                                                palette.text_tertiary,
                                                            )),
                                                    ),
                                            ),
                                    )
                                    .when(!subs_collapsed, |col| {
                                        col.when(shell.subscriptions.is_empty(), |col| {
                                            col.child(
                                                div()
                                                    .px(px(8.0))
                                                    .py(px(4.0))
                                                    .text_size(px(12.0))
                                                    .text_color(palette.text_tertiary)
                                                    .child(s.no_channels_yet),
                                            )
                                        })
                                        .children({
                                            let visible_limit = if shell.rail_subs_expanded {
                                                shell.subscriptions.len()
                                            } else {
                                                10
                                            };
                                            let active_ch_id = match &shell.route {
                                                ActiveRoute::Channel(ch) => {
                                                    Some(ch.channel_id.clone())
                                                }
                                                _ => None,
                                            };
                                            (0..visible_limit)
                                                .map_while(|idx| shell.subscriptions.entry(idx))
                                                .map(|sub| {
                                                    let initial = sub
                                                        .name
                                                        .chars()
                                                        .next()
                                                        .unwrap_or('·')
                                                        .to_uppercase()
                                                        .to_string();
                                                    let avatar_url =
                                                        ZefluxAppShell::normalize_https_url(
                                                            sub.avatar_url.as_deref(),
                                                        );
                                                    let avatar_img = shell
                                                        .thumbnail_avatar(avatar_url.as_deref());
                                                    let is_active = active_ch_id
                                                        .as_deref()
                                                        .is_some_and(|id| {
                                                            !id.is_empty() && id == sub.channel_id
                                                        });
                                                    let display_name =
                                                        crate::text::clean_clamp(&sub.name, 20);
                                                    let unread = sub.unread;
                                                    let sub_target = sub.clone();
                                                    let sub_tip = sub.clone();
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "rail-sub-{}",
                                                            sub.channel_id
                                                        )))
                                                        .h(px(32.0))
                                                        .px(px(8.0))
                                                        .rounded_full()
                                                        .bg(if is_active {
                                                            palette.plate
                                                        } else {
                                                            rgba(0x00000000).into()
                                                        })
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(8.0))
                                                        .cursor_pointer()
                                                        .hover(|st| st.bg(palette.plate))
                                                        .tooltip(move |_, cx| {
                                                            zeflux_tooltip(
                                                                sub_tip.name.clone(),
                                                                None,
                                                                pal,
                                                                cx,
                                                            )
                                                        })
                                                        .on_click(cx.listener(
                                                            move |shell, _, _, cx| {
                                                                shell.open_channel(
                                                                    ChannelSubscription::clone(
                                                                        &sub_target,
                                                                    ),
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        // Real 22×22 Circular Channel Avatar (anti-aliased pixel mask)
                                                        .child(
                                                            div()
                                                                .w(px(22.0))
                                                                .h(px(22.0))
                                                                .flex_none()
                                                                .rounded_full()
                                                                .overflow_hidden()
                                                                .bg(palette.plate)
                                                                .border_1()
                                                                .border_color(
                                                                    palette.border_hairline,
                                                                )
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .child(if let Some(image) =
                                                                    avatar_img
                                                                {
                                                                    img(image)
                                                                        .size_full()
                                                                        .rounded_full()
                                                                        .object_fit(
                                                                            ObjectFit::Contain,
                                                                        )
                                                                        .into_any_element()
                                                                } else {
                                                                    div()
                                                                        .text_size(px(10.0))
                                                                        .font_weight(
                                                                            FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(
                                                                            palette.text_secondary,
                                                                        )
                                                                        .child(initial)
                                                                        .into_any_element()
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .line_clamp(1)
                                                                .text_size(px(12.5))
                                                                .font_weight(
                                                                    if is_active || unread {
                                                                        FontWeight::MEDIUM
                                                                    } else {
                                                                        FontWeight::NORMAL
                                                                    },
                                                                )
                                                                .text_color(if is_active {
                                                                    palette.text_primary
                                                                } else {
                                                                    palette.text_secondary
                                                                })
                                                                .child(display_name),
                                                        )
                                                        .when(unread, |row| {
                                                            row.child(
                                                                div()
                                                                    .w(px(5.0))
                                                                    .h(px(5.0))
                                                                    .flex_none()
                                                                    .rounded_full()
                                                                    .bg(palette.spark_violet),
                                                            )
                                                        })
                                                })
                                                .collect::<Vec<_>>()
                                        })
                                        .when(shell.subscriptions.len() > 10, |col| {
                                            let expanded = shell.rail_subs_expanded;
                                            let remaining =
                                                shell.subscriptions.len().saturating_sub(10);
                                            let label = if expanded {
                                                s.show_less.to_string()
                                            } else {
                                                format!("{} ({remaining})", s.show_more)
                                            };
                                            col.child(
                                                div()
                                                    .id("rail-subs-toggle-more")
                                                    .h(px(28.0))
                                                    .px(px(10.0))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .text_size(px(11.5))
                                                    .text_color(palette.text_muted)
                                                    .hover(|st| st.bg(palette.plate))
                                                    .on_click(cx.listener(|shell, _, _, cx| {
                                                        shell.toggle_rail_subs_expanded(cx);
                                                    }))
                                                    .child(label),
                                            )
                                        })
                                    })
                            })
                            // Playlists Section
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .px(px(8.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(palette.text_tertiary)
                                                    .child(s.playlists_caps),
                                            )
                                            .child(
                                                div()
                                                    .id("rail-new-playlist-btn")
                                                    .w(px(20.0))
                                                    .h(px(20.0))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .text_size(px(12.0))
                                                    .text_color(palette.text_muted)
                                                    .hover(|s| s.bg(palette.plate))
                                                    .tooltip(move |_, cx| {
                                                        zeflux_tooltip(s.new_playlist, None, pal, cx)
                                                    })
                                                    .on_click(cx.listener(|shell, _, window, cx| {
                                                        shell.library_tab = LibraryTab::Playlists;
                                                        shell.navigate(ActiveRoute::Library, cx);
                                                        shell.new_playlist_input_open = true;
                                                        window.focus(&shell.inline_input_focus);
                                                        cx.notify();
                                                    }))
                                                    .child("+"),
                                            ),
                                    )
                                    .when(shell.playlists.is_empty(), |col| {
                                        col.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(4.0))
                                                .text_size(px(12.0))
                                                .text_color(palette.text_tertiary)
                                                .child(s.no_playlists_yet),
                                        )
                                    })
                                    .children(shell.playlists.iter().take(8).map(|pl| {
                                        let pl_id = pl.id.clone();
                                        let count = pl.item_count;
                                        div()
                                            .id(SharedString::from(format!("rail-pl-{}", pl.id)))
                                            .h(px(30.0))
                                            .px(px(8.0))
                                            .rounded_full()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(palette.plate))
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                shell.library_tab = LibraryTab::Playlists;
                                                shell.select_playlist(pl_id.clone(), cx);
                                                shell.navigate(ActiveRoute::Library, cx);
                                            }))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .line_clamp(1)
                                                    .text_size(px(12.5))
                                                    .text_color(palette.text_secondary)
                                                    .child(pl.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(palette.text_tertiary)
                                                    .child(count.to_string()),
                                            )
                                    })),
                            ),
                    )
                }),
        )
        // Footer: Open File (rfd) + Mic FFT toggle + Quiet Avatar Pill & Settings Gear (⌘,)
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(44.0))
                        .px(px(10.0))
                        .border_t_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("rail-open-file")
                                .flex_1()
                                .min_w_0()
                                .h(px(30.0))
                                .px(if collapsed { px(0.0) } else { px(10.0) })
                                .rounded_full()
                                .border_1()
                                .border_color(palette.border_strong)
                                .flex()
                                .items_center()
                                .justify_center()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .cursor_pointer()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .hover(|st| st.bg(palette.plate))
                                .when(collapsed, |b| {
                                    b.tooltip(move |_, cx| {
                                        zeflux_tooltip(s.open_file, None, pal, cx)
                                    })
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.open_local_file_dialog(cx);
                                }))
                                .child(if collapsed { "+" } else { s.open_file }),
                        )
                        .when(collapsed, |d| {
                            d.child(
                                div()
                                    .id("rail-mic-toggle-collapsed")
                                    .w(px(22.0))
                                    .h(px(30.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .bg(if mic_active {
                                        palette.cta_fill
                                    } else {
                                        rgba(0x00000000).into()
                                    })
                                    .text_size(px(10.5))
                                    .text_color(if mic_active {
                                        palette.cta_text
                                    } else {
                                        palette.text_secondary
                                    })
                                    .hover(|st| if mic_active { st } else { st.bg(palette.plate) })
                                    .tooltip(move |_, cx| zeflux_tooltip(s.mic, None, pal, cx))
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.toggle_mic(cx);
                                    }))
                                    .child(if mic_active { "●" } else { "◉" }),
                            )
                        })
                        .when(!collapsed, |d| {
                            d.child(
                                div()
                                    .id("rail-mic-toggle")
                                    .h(px(30.0))
                                    .px(px(10.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if mic_active {
                                        palette.cta_fill
                                    } else {
                                        palette.border_strong
                                    })
                                    .bg(if mic_active {
                                        palette.cta_fill
                                    } else {
                                        rgba(0x00000000).into()
                                    })
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if mic_active {
                                        palette.cta_text
                                    } else {
                                        palette.text_secondary
                                    })
                                    .hover(|st| if mic_active { st } else { st.bg(palette.plate) })
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.toggle_mic(cx);
                                    }))
                                    .when(mic_active, |b| {
                                        b.child(
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded_full()
                                                .bg(palette.semantic_live),
                                        )
                                    })
                                    .child(s.mic),
                            )
                        }),
                )
                .child(render_rail_account_row(shell, collapsed, palette, cx)),
        )
        .into_any_element()
}
