use crate::chrome_pane::recorded;
use crate::icons::{render_icon, IconKind};
use crate::macos_window;
use crate::state::{ActiveRoute, LibraryTab, UpdateUiState, ZefluxAppShell};
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, point, prelude::*, px, quad, rgb, rgba, size, AnyElement, BorderStyle, Bounds,
    Context, Corners, Edges, FontWeight, Hsla, MouseButton, Rgba, StyleRefinement,
    WindowControlArea,
};
use zeflux_core::{
    theme::lerp_hsla_via_rgba, Atmosphere, EcoRenderPolicy, PlaybackMode, ZefluxPalette,
};
use zeflux_gpu::{paint_brand_mark, paint_glass_panel_rim, paint_mini_bars};

/// Height of the bar above every page.
pub const APP_BAR_H: f32 = 52.0;

/// Render the 52px Custom Frameless Desktop App Bar (`WindowDecorations::Client`): the glass rim,
/// brand beam and live bars follow the sound every frame, everything else is a recorded pane.
pub fn render_app_bar(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let cinema_video_active = shell.route == ActiveRoute::Stage
        && shell.playback_mode == PlaybackMode::CinemaVideo
        && shell.atmosphere_t > 0.7
        && shell.snapshot.is_playing;
    let bar_opacity = if cinema_video_active && !shell.appbar_hovered {
        0.78
    } else {
        1.0
    };

    // Translucent smoked glass App Bar (`alpha 0.42`) in Dark Glass so the Overhead Cinema
    // Projector Wash & macOS vibrancy shine seamlessly edge-to-edge across the Top Bar (#181).
    let bg = if shell.glass_t > 0.001 {
        let base = palette.appbar_translucent(shell.atmosphere_t);
        let smoked_bar: Hsla = Rgba {
            r: 14.0 / 255.0,
            g: 13.0 / 255.0,
            b: 18.0 / 255.0,
            a: 0.42,
        }
        .into();
        lerp_hsla_via_rgba(base, smoked_bar, shell.glass_t)
    } else {
        palette.appbar_translucent(shell.atmosphere_t)
    };
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let metrics = shell.metrics;
    let beat_pulse = metrics.beat_pulse;
    let is_playing = shell.snapshot.is_playing || shell.snapshot.mic_active;
    let beam_energy = if is_playing {
        (metrics.rms * 0.7 + metrics.beat_pulse * 0.5).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let brand_color = palette.text_primary;
    let brand_slot = shell.live.app_bar_brand.clone();
    let bars_slot = shell.live.app_bar_bars.clone();

    div()
        .id("zeflux-appbar")
        .h(px(APP_BAR_H))
        .w_full()
        .min_w_0()
        .flex_none()
        .relative()
        .overflow_hidden()
        .bg(bg)
        .border_b_1()
        .border_color(palette.border_hairline)
        .opacity(bar_opacity)
        .when(glass_t > 0.01, |bar| {
            bar.child(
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
        .on_hover(cx.listener(|shell, hovered: &bool, _, cx| {
            if shell.appbar_hovered != *hovered {
                shell.appbar_hovered = *hovered;
                cx.notify();
            }
        }))
        // GPUI does not replay the native caption areas Windows hit-tests against.
        .child(if cfg!(target_os = "windows") {
            render_app_bar_content(shell, palette, cx)
        } else {
            recorded(&shell.chrome.app_bar, StyleRefinement::default().size_full())
                .into_any_element()
        })
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    brand_slot.paint(window, |bounds, window| {
                        paint_brand_mark(window, bounds, brand_color, true, beam_energy);
                    });
                    if is_playing {
                        bars_slot.paint(window, |bounds, window| {
                            paint_mini_bars(window, bounds, &metrics, brand_color);
                        });
                    }
                },
            )
            .absolute()
            .size_full(),
        )
}

/// Everything in the app bar that only changes with the shell state.
pub fn render_app_bar_content(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> AnyElement {
    let active_downloads = shell.active_downloads_count();

    // Real dynamic codec / resolution + refresh telemetry (zero fake spec jargon)
    let codec_label = shell
        .current_item
        .as_ref()
        .and_then(|item| {
            if shell.playback_mode == PlaybackMode::CinemaVideo {
                item.video_stream
                    .as_ref()
                    .or(item.audio_stream.as_ref())
                    .map(|s| s.badge_label())
            } else {
                item.audio_stream.as_ref().map(|s| s.badge_label())
            }
        })
        .or_else(|| {
            shell
                .current_item
                .as_ref()
                .filter(|i| i.source.is_local())
                .map(|_| "LOCAL".to_string())
        });

    let eco_suffix = if shell.eco_policy == EcoRenderPolicy::Eco30Fps {
        " ECO"
    } else {
        ""
    };
    let telemetry_text = match codec_label {
        Some(c) => format!("{c} · {}{eco_suffix}", shell.eco_policy.label()),
        None => format!("{}{eco_suffix}", shell.eco_policy.label()),
    };

    let s = shell.strings();
    let route_context = match &shell.route {
        ActiveRoute::Watch => s.watch.to_string(),
        ActiveRoute::Listen => s.listen.to_string(),
        ActiveRoute::Library => s.library.to_string(),
        ActiveRoute::Channel(ch) => crate::text::clean_clamp(&ch.name, 20),
        ActiveRoute::Stage => match shell.playback_mode {
            PlaybackMode::CinemaVideo => format!("{} · {}", s.stage, s.video),
            PlaybackMode::AudioStudio => format!("{} · {}", s.stage, shell.visualizer_mode.label()),
        },
    };

    let can_back = !shell.history_back.is_empty();
    let can_forward = !shell.history_forward.is_empty();
    let controls_hovered = shell.window_controls_hovered;
    let is_dark = shell.atmosphere_t > 0.5;
    let is_playing = shell.snapshot.is_playing || shell.snapshot.mic_active;
    let muted_color = palette.text_muted;
    let active_atmo = shell.effective_atmosphere();
    let is_light = active_atmo == Atmosphere::EditorialLight;
    let is_cinema = active_atmo == Atmosphere::ObsidianCinema;
    let is_glass = active_atmo == Atmosphere::DarkGlass;
    let atmo_slot = shell.atmo_pill_spring.value.clamp(0.0, 2.0);
    let pip_open = shell.pip_window.is_some();
    let island_open = shell.settings.dynamic_island_enabled && shell.dynamic_island_window.is_some();
    let close_hides_to_bg =
        shell.settings.dynamic_island_enabled && shell.settings.dynamic_island_close_to_background;
    let inspector_open = shell.inspector_open;
    let pal_copy = *palette;

    div()
        .size_full()
        .min_w_0()
        .overflow_hidden()
        .px(px(14.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        // ZONE 1 (LEFT): Monochrome-Until-Hover Window Controls | Hairline | Rail + History + Monogram
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .flex_none()
                .child(render_window_controls(
                    controls_hovered,
                    is_dark,
                    close_hides_to_bg,
                    s,
                    palette,
                    cx,
                ))
                .child(div().w(px(1.0)).h(px(14.0)).bg(palette.border_hairline))
                // Rail collapse toggle
                .child(
                    div()
                        .id("appbar-rail-toggle")
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(palette.text_secondary)
                        .hover(|st| st.bg(palette.plate))
                        .tooltip(move |_, cx| {
                            zeflux_tooltip(s.tt_toggle_rail, Some("⌘\\"), pal_copy, cx)
                        })
                        .on_click(cx.listener(|shell, _, _, cx| shell.toggle_rail(cx)))
                        .child("◧"),
                )
                // Back / Forward history capsule
                .child(
                    div()
                        .h(px(28.0))
                        .px(px(4.0))
                        .rounded_full()
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .id("appbar-back")
                                .w(px(22.0))
                                .h(px(22.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(if can_back {
                                    palette.text_primary
                                } else {
                                    palette.text_tertiary
                                })
                                .when(can_back, |d| d.cursor_pointer().hover(|s| s.bg(palette.plate)))
                                .tooltip(move |_, cx| zeflux_tooltip(s.tt_back, None, pal_copy, cx))
                                .on_click(cx.listener(|shell, _, _, cx| shell.navigate_back(cx)))
                                .child("‹"),
                        )
                        .child(
                            div()
                                .id("appbar-forward")
                                .w(px(22.0))
                                .h(px(22.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(if can_forward {
                                    palette.text_primary
                                } else {
                                    palette.text_tertiary
                                })
                                .when(can_forward, |d| {
                                    d.cursor_pointer().hover(|s| s.bg(palette.plate))
                                })
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_forward, None, pal_copy, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| shell.navigate_forward(cx)))
                                .child("›"),
                        ),
                )
                // Workspace context pill with Resonant Aperture monogram
                .child(
                    div()
                        .id("appbar-context-pill")
                        .h(px(28.0))
                        .px(px(10.0))
                        .rounded_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.plate))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.navigate(ActiveRoute::Watch, cx);
                        }))
                        .child(shell.live.app_bar_brand.placeholder().w(px(18.0)).h(px(18.0)))
                        .child(
                            div()
                                .max_w(px(140.0))
                                .line_clamp(1)
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(route_context),
                        ),
                ),
        )
        // ZONE 2 (CENTER): Native Drag Spacer wrapping Sculpted 34px ⌘K Command & Live-Signal Pill
        .child(
            div()
                .id("appbar-drag-center")
                .flex_1()
                .min_w_0()
                .h_full()
                .px(px(6.0))
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(MouseButton::Left, |ev, window, _| {
                    if ev.click_count >= 2 {
                        window.titlebar_double_click();
                    } else {
                        macos_window::perform_window_drag(window);
                    }
                })
                .child(
                    div()
                        .id("appbar-command-pill")
                        .w_full()
                        .max_w(px(380.0))
                        .min_w(px(140.0))
                        .h(px(34.0))
                        .px(px(12.0))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(|s| s.border_color(palette.border_strong))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|shell, _, _, cx| {
                                shell.dismiss_video_hud(cx);
                                cx.stop_propagation();
                            }),
                        )
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.open_command_palette(None, window, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .overflow_hidden()
                                .child(if is_playing {
                                    shell
                                        .live
                                        .app_bar_bars
                                        .placeholder()
                                        .w(px(14.0))
                                        .h(px(12.0))
                                        .flex_none()
                                        .into_any_element()
                                } else {
                                    div()
                                        .flex_none()
                                        .text_size(px(12.0))
                                        .text_color(muted_color)
                                        .child("⌕")
                                        .into_any_element()
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.5))
                                        .text_color(palette.text_muted)
                                        .line_clamp(1)
                                        .child(
                                            shell
                                                .current_item
                                                .as_ref()
                                                .filter(|_| is_playing)
                                                .map(|i| crate::text::clean_clamp(&i.title, 38))
                                                .unwrap_or_else(|| {
                                                    s.search_placeholder.to_string()
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(6.0))
                                .bg(palette.plate)
                                .text_size(px(10.5))
                                .text_color(palette.text_muted)
                                .whitespace_nowrap()
                                .child("⌘K"),
                        ),
                ),
        )
        // ZONE 3 (RIGHT): Incognito dot, Downloads badge, Telemetry Chip, Sliding Atmosphere Switch, Companion Pill
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .flex_none()
                .when(shell.incognito_mode, |d| {
                    d.child(
                        div()
                            .id("appbar-incognito-chip")
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded_full()
                            .bg(palette.cta_fill)
                            .text_color(palette.cta_text)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.toggle_incognito(cx);
                            }))
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(palette.cta_text),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(s.incognito),
                            ),
                    )
                })
                .when_some(
                    match &shell.update_state {
                        UpdateUiState::Available(r) => Some(format!("v{}", r.version)),
                        UpdateUiState::Downloading { progress, .. } => {
                            let pct = (progress.fraction() * 100.0).clamp(0.0, 100.0);
                            Some(format!("{pct:.0}%"))
                        }
                        UpdateUiState::Verifying(_) => Some("SHA…".to_string()),
                        UpdateUiState::Installing(_) | UpdateUiState::ReadyToRestart(_) => {
                            Some("…".to_string())
                        }
                        _ => None,
                    },
                    |d, label| {
                        let ember = rgb(0xff4704);
                        d.child(
                            div()
                                .id("appbar-update-pill")
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded_full()
                                .bg(rgba(0xff47041f))
                                .border_1()
                                .border_color(rgba(0xff470466))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .hover(|st| {
                                    st.bg(rgba(0xff470430))
                                        .border_color(rgba(0xff470499))
                                })
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.update_available, None, pal_copy, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.open_update_modal(cx);
                                }))
                                .child(render_icon(IconKind::ArrowUp, px(11.5), ember.into()))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .font_family("Geist Mono")
                                        .text_color(ember)
                                        .whitespace_nowrap()
                                        .child(label),
                                ),
                        )
                    },
                )
                .when(active_downloads > 0, |d| {
                    d.child(
                        div()
                            .id("appbar-downloads-chip")
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded_full()
                            .bg(palette.panel)
                            .border_1()
                            .border_color(palette.border_hairline)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(palette.border_strong))
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.library_tab = LibraryTab::Downloads;
                                shell.navigate(ActiveRoute::Library, cx);
                            }))
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(palette.semantic_sponsor),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(palette.text_secondary)
                                    .child(format!("↓ {active_downloads}")),
                            ),
                    )
                })
                // Real Codec / FPS telemetry chip (click cycles Eco mode)
                .child(
                    div()
                        .id("appbar-telemetry-chip")
                        .h(px(28.0))
                        .px(px(10.0))
                        .rounded_full()
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .hover(|s| s.border_color(palette.border_strong))
                        .tooltip(move |_, cx| zeflux_tooltip(s.tt_cycle_fps, None, pal_copy, cx))
                        .on_click(cx.listener(|shell, _, _, cx| shell.cycle_eco_policy(cx)))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(palette.text_muted)
                                .child(telemetry_text),
                        ),
                )
                // Tri-Atmosphere 3-Icon Vector Segmented Pill with 120Hz Liquid Spring Sliding Thumb (#151, #158)
                .child(
                    div()
                        .id("appbar-atmosphere-pill")
                        .relative()
                        .h(px(28.0))
                        .p(px(2.0))
                        .rounded_full()
                        .bg(pal_copy.panel)
                        .border_1()
                        .border_color(pal_copy.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        // 120Hz critically-damped sliding thumb behind the 3 vector icons
                        .child(
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let inner_x = f32::from(bounds.origin.x) + 3.0;
                                        let inner_y = f32::from(bounds.origin.y) + 3.0;
                                        let thumb_x = inner_x + atmo_slot * 28.0;
                                        let thumb = Bounds::new(
                                            point(px(thumb_x), px(inner_y)),
                                            size(px(26.0), px(22.0)),
                                        );
                                        window.paint_quad(quad(
                                            thumb,
                                            Corners::all(px(11.0)),
                                            pal_copy.cta_fill,
                                            Edges::all(px(0.0)),
                                            pal_copy.cta_fill,
                                            BorderStyle::Solid,
                                        ));
                                    },
                                )
                                .size_full(),
                            ),
                        )
                        .child(
                            div()
                                .id("appbar-atmo-editorial")
                                .w(px(26.0))
                                .h(px(22.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|st| if is_light { st } else { st.bg(pal_copy.plate) })
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_light_theme, Some("L"), pal_copy, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.set_user_atmosphere(Atmosphere::EditorialLight, cx);
                                }))
                                .child(render_icon(
                                    IconKind::Sun,
                                    px(13.0),
                                    if is_light {
                                        pal_copy.cta_text
                                    } else {
                                        pal_copy.text_muted
                                    },
                                )),
                        )
                        .child(
                            div()
                                .id("appbar-atmo-cinema")
                                .w(px(26.0))
                                .h(px(22.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|st| if is_cinema { st } else { st.bg(pal_copy.plate) })
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_dark_theme, Some("L"), pal_copy, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.set_user_atmosphere(Atmosphere::ObsidianCinema, cx);
                                }))
                                .child(render_icon(
                                    IconKind::Moon,
                                    px(12.5),
                                    if is_cinema {
                                        pal_copy.cta_text
                                    } else {
                                        pal_copy.text_muted
                                    },
                                )),
                        )
                        .child(
                            div()
                                .id("appbar-atmo-glass")
                                .w(px(26.0))
                                .h(px(22.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|st| if is_glass { st } else { st.bg(pal_copy.plate) })
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_glass_theme, Some("L"), pal_copy, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.set_user_atmosphere(Atmosphere::DarkGlass, cx);
                                }))
                                .child(render_icon(
                                    IconKind::DiamondPrism,
                                    px(12.5),
                                    if is_glass {
                                        pal_copy.cta_text
                                    } else {
                                        pal_copy.text_muted
                                    },
                                )),
                        ),
                )
                // Unified Companion Cluster (Island ⌘⇧I + PiP P + Inspector I in one hairline pill)
                .child(
                    div()
                        .h(px(28.0))
                        .p(px(2.0))
                        .rounded_full()
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .id("appbar-island-btn")
                                .h(px(22.0))
                                .px(px(8.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .bg(if island_open {
                                    palette.cta_fill
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .text_color(if island_open {
                                    palette.cta_text
                                } else {
                                    palette.text_secondary
                                })
                                .hover(|st| {
                                    if island_open {
                                        st
                                    } else {
                                        st.bg(palette.plate)
                                    }
                                })
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_dynamic_island, Some("⌘⇧I"), pal_copy, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.toggle_dynamic_island(cx);
                                }))
                                .child(s.island_pill),
                        )
                        .child(
                            div()
                                .id("appbar-pip-btn")
                                .h(px(22.0))
                                .px(px(8.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .bg(if pip_open {
                                    palette.cta_fill
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .text_color(if pip_open {
                                    palette.cta_text
                                } else {
                                    palette.text_secondary
                                })
                                .hover(|s| {
                                    if pip_open {
                                        s
                                    } else {
                                        s.bg(palette.plate)
                                    }
                                })
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_pip_full, Some("P"), pal_copy, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| shell.toggle_pip_window(cx)))
                                .child(s.pip),
                        )
                        .child(
                            div()
                                .id("appbar-inspector-btn")
                                .h(px(22.0))
                                .px(px(8.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .bg(if inspector_open {
                                    palette.cta_fill
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .text_color(if inspector_open {
                                    palette.cta_text
                                } else {
                                    palette.text_secondary
                                })
                                .hover(|s| {
                                    if inspector_open {
                                        s
                                    } else {
                                        s.bg(palette.plate)
                                    }
                                })
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_inspector_full, Some("I"), pal_copy, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.toggle_inspector(cx);
                                }))
                                .child(s.inspector),
                        ),
                ),
        )
        .into_any_element()
}

fn render_window_controls(
    hovered: bool,
    is_dark: bool,
    close_hides_to_bg: bool,
    s: crate::i18n::Strings,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let pal = *palette;
    let rest_fill: Hsla = if is_dark {
        rgb(0x33302c).into()
    } else {
        rgb(0xdcd8d2).into()
    };
    let close_bg: Hsla = if hovered {
        rgb(0xd9534f).into()
    } else {
        rest_fill
    };
    let min_bg: Hsla = if hovered {
        rgb(0xd4a038).into()
    } else {
        rest_fill
    };
    let max_bg: Hsla = if hovered {
        rgb(0x4f9c6b).into()
    } else {
        rest_fill
    };
    let glyph_color: Hsla = if hovered {
        rgba(0x0b0a09cc).into()
    } else {
        rgba(0x00000000).into()
    };

    div()
        .id("appbar-window-controls")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .on_hover(cx.listener(|shell, is_over: &bool, _, cx| {
            if shell.window_controls_hovered != *is_over {
                shell.window_controls_hovered = *is_over;
                cx.notify();
            }
        }))
        // Close
        .child(
            div()
                .id("win-ctrl-close")
                .w(px(18.0))
                .h(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .window_control_area(WindowControlArea::Close)
                .tooltip(move |_, cx| {
                    if close_hides_to_bg {
                        zeflux_tooltip(s.tt_hide_to_island, None, pal, cx)
                    } else {
                        zeflux_tooltip(s.tt_close, Some("⌘Q"), pal, cx)
                    }
                })
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.handle_main_window_close_button(window, cx);
                }))
                .child(
                    div()
                        .w(px(11.0))
                        .h(px(11.0))
                        .rounded_full()
                        .bg(close_bg)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(8.0))
                        .text_color(glyph_color)
                        .child(if hovered { "×" } else { "" }),
                ),
        )
        // Minimize
        .child(
            div()
                .id("win-ctrl-min")
                .w(px(18.0))
                .h(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .window_control_area(WindowControlArea::Min)
                .tooltip(move |_, cx| zeflux_tooltip(s.tt_minimize, None, pal, cx))
                .on_click(|_, window, _| {
                    window.minimize_window();
                })
                .child(
                    div()
                        .w(px(11.0))
                        .h(px(11.0))
                        .rounded_full()
                        .bg(min_bg)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(8.0))
                        .text_color(glyph_color)
                        .child(if hovered { "–" } else { "" }),
                ),
        )
        // Maximize / Zoom
        .child(
            div()
                .id("win-ctrl-max")
                .w(px(18.0))
                .h(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .window_control_area(WindowControlArea::Max)
                .tooltip(move |_, cx| zeflux_tooltip(s.tt_maximize, None, pal, cx))
                .on_click(|_, window, _| {
                    window.zoom_window();
                })
                .child(
                    div()
                        .w(px(11.0))
                        .h(px(11.0))
                        .rounded_full()
                        .bg(max_bg)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(8.0))
                        .text_color(glyph_color)
                        .child(if hovered { "+" } else { "" }),
                ),
        )
}
