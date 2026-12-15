use crate::i18n::format_bytes;
use crate::icons::{render_icon, IconKind};
use crate::loading::render_liquid_arc_spinner;
use crate::state::{SettingsTab, UpdateUiState, ZefluxAppShell, CREATOR_AVATAR_URL};
use crate::text::clean_clamp;
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, img, point, prelude::*, px, quad, rgba, size, BorderStyle, Bounds, BoxShadow,
    Context, Corners, Edges, FontWeight, MouseButton, ObjectFit, SharedString,
};
use zeflux_core::{
    AppLanguage, Atmosphere, DownloadKind, DynamicIslandDisplayMode, DynamicIslandHoverMode,
    EcoRenderPolicy, SponsorCategory, VideoQuality, VisualizerMode, ZefluxPalette,
};
use zeflux_gpu::{paint_brand_mark, paint_glass_panel_rim};

/// Render the centered ~760×560px Floating Settings Modal (`⌘,`) with left category rail
/// and 6 scrollable preference panes. Zero corner bleed, zero design-spec jargon.
pub fn render_settings_modal(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let anim = shell.modal_spring.value.clamp(0.0, 1.0);
    let active_tab = shell.settings_tab;
    let tab_spring = shell.settings_tab_spring.value.clamp(0.0, 5.0);
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;
    let thumb_fill = palette.cta_fill;

    div()
        .id("settings-modal-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .bg(if shell.atmosphere_t > 0.5 {
            rgba(0x0000008c)
        } else {
            rgba(0x0b0a0948)
        })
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
                .id("settings-modal-card")
                .relative()
                .w(px(760.0))
                .h(px(560.0))
                .max_w(px(780.0))
                .mt(px(-12.0 * (1.0 - anim)))
                .rounded(px(22.0))
                .overflow_hidden()
                .bg(palette.canvas)
                .border_1()
                .border_color(palette.border_strong)
                .shadow(vec![BoxShadow {
                    color: rgba(0x00000055).into(),
                    offset: point(px(0.0), px(22.0)),
                    blur_radius: px(48.0),
                    spread_radius: px(0.0),
                }])
                .flex()
                .flex_row()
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
                                        px(22.0),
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
                // LEFT CATEGORY RAIL (matching left radius 21px -> zero corner bleed)
                .child(
                    div()
                        .w(px(196.0))
                        .h_full()
                        .flex_none()
                        .rounded_l(px(21.0))
                        .bg(palette.panel)
                        .border_r_1()
                        .border_color(palette.border_hairline)
                        .p(px(14.0))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(14.0))
                                .child(
                                    div()
                                        .px(px(10.0))
                                        .pt(px(4.0))
                                        .text_size(px(18.0))
                                        .font_weight(FontWeight::LIGHT)
                                        .text_color(palette.text_primary)
                                        .child(s.settings_title),
                                )
                                .child(
                                    div()
                                        .relative()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        // 120Hz Apple ProMotion Liquid Spring Sliding Pill Indicator
                                        .child(
                                            div().absolute().inset_0().child(
                                                canvas(
                                                    |_, _, _| {},
                                                    move |bounds, _, window, _| {
                                                        let y = f32::from(bounds.origin.y)
                                                            + tab_spring * 40.0;
                                                        let pill = Bounds::new(
                                                            point(bounds.origin.x, px(y)),
                                                            size(bounds.size.width, px(36.0)),
                                                        );
                                                        window.paint_quad(quad(
                                                            pill,
                                                            Corners::all(px(18.0)),
                                                            thumb_fill,
                                                            Edges::all(px(0.0)),
                                                            thumb_fill,
                                                            BorderStyle::Solid,
                                                        ));
                                                    },
                                                )
                                                .size_full(),
                                            ),
                                        )
                                        .children(SettingsTab::ALL.into_iter().map(|tab| {
                                            let active = tab == active_tab;
                                            div()
                                                .id(SharedString::from(format!(
                                                    "settings-tab-{tab:?}"
                                                )))
                                                .h(px(36.0))
                                                .px(px(12.0))
                                                .rounded_full()
                                                .text_color(if active {
                                                    palette.cta_text
                                                } else {
                                                    palette.text_secondary
                                                })
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .hover(|st| {
                                                    if active {
                                                        st
                                                    } else {
                                                        st.bg(palette.plate)
                                                    }
                                                })
                                                .on_click(cx.listener(move |shell, _, _, cx| {
                                                    shell.select_settings_tab(tab, cx);
                                                }))
                                                .child(tab.label_i18n(&s))
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .px(px(10.0))
                                .pb(px(2.0))
                                .text_size(px(11.0))
                                .text_color(palette.text_tertiary)
                                .child(format!("Zeflux v{} · ⌘,", env!("CARGO_PKG_VERSION"))),
                        ),
                )
                // RIGHT SCROLLABLE CONTENT PANE
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .rounded_r(px(21.0))
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        // Header row with title + close button
                        .child(
                            div()
                                .h(px(54.0))
                                .px(px(24.0))
                                .flex_none()
                                .border_b_1()
                                .border_color(palette.border_hairline)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child(active_tab.label_i18n(&s)),
                                )
                                .child(
                                    div()
                                        .id("settings-close-btn")
                                        .w(px(28.0))
                                        .h(px(28.0))
                                        .rounded_full()
                                        .bg(palette.plate)
                                        .text_size(px(13.0))
                                        .text_color(palette.text_secondary)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(palette.border_strong))
                                        .tooltip({
                                            let pal = *palette;
                                            move |_, cx| {
                                                zeflux_tooltip(s.tt_close, Some("Esc"), pal, cx)
                                            }
                                        })
                                        .on_click(cx.listener(|shell, _, window, cx| {
                                            shell.dismiss_modals(window, cx);
                                        }))
                                        .child("×"),
                                ),
                        )
                        // Scrollable settings body
                        .child(
                            div()
                                .id("settings-pane-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .p(px(24.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(18.0))
                                        .child(match active_tab {
                                            SettingsTab::Appearance => {
                                                render_appearance_pane(shell, palette, cx)
                                                    .into_any_element()
                                            }
                                            SettingsTab::Playback => {
                                                render_playback_pane(shell, palette, cx)
                                                    .into_any_element()
                                            }
                                            SettingsTab::Downloads => {
                                                render_downloads_pane(shell, palette, cx)
                                                    .into_any_element()
                                            }
                                            SettingsTab::Accounts => {
                                                render_accounts_pane(shell, palette, cx)
                                                    .into_any_element()
                                            }
                                            SettingsTab::Shortcuts => {
                                                render_shortcuts_pane(shell, palette)
                                                    .into_any_element()
                                            }
                                            SettingsTab::About => {
                                                render_about_pane(shell, palette, cx)
                                                    .into_any_element()
                                            }
                                        }),
                                ),
                        ),
                ),
        )
}

fn render_appearance_pane(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let is_light = shell.preferred_atmosphere == Atmosphere::EditorialLight;
    let is_cinema = shell.preferred_atmosphere == Atmosphere::ObsidianCinema;
    let is_glass = shell.preferred_atmosphere == Atmosphere::DarkGlass;
    let marquee_speeds: [(f32, &str); 4] = if shell.settings.language == AppLanguage::Vi {
        [
            (24.0, "Chậm"),
            (36.0, "Vừa"),
            (52.0, "Nhanh"),
            (68.0, "Rất nhanh"),
        ]
    } else {
        [
            (24.0, "Slow"),
            (36.0, "Medium"),
            (52.0, "Fast"),
            (68.0, "Brisk"),
        ]
    };
    let eco_opts: [(EcoRenderPolicy, &str); 3] = if shell.settings.language == AppLanguage::Vi {
        [
            (EcoRenderPolicy::Full120Fps, "120Hz"),
            (EcoRenderPolicy::Balanced60Fps, "60Hz"),
            (EcoRenderPolicy::Eco30Fps, "Tiết kiệm pin"),
        ]
    } else {
        [
            (EcoRenderPolicy::Full120Fps, "120Hz"),
            (EcoRenderPolicy::Balanced60Fps, "60Hz"),
            (EcoRenderPolicy::Eco30Fps, "30Hz Eco"),
        ]
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        // Tri-Atmosphere (Editorial Light · Obsidian Cinema · Dark Glass)
        .child(setting_row(
            s.atmosphere,
            None,
            palette,
            div()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .child(pill_choice(
                    "set-atmo-light",
                    s.editorial,
                    is_light,
                    palette,
                    cx.listener(|shell, _, _, cx| {
                        shell.set_user_atmosphere(Atmosphere::EditorialLight, cx);
                    }),
                ))
                .child(pill_choice(
                    "set-atmo-dark",
                    s.cinema,
                    is_cinema,
                    palette,
                    cx.listener(|shell, _, _, cx| {
                        shell.set_user_atmosphere(Atmosphere::ObsidianCinema, cx);
                    }),
                ))
                .child(pill_choice(
                    "set-atmo-glass",
                    s.dark_glass,
                    is_glass,
                    palette,
                    cx.listener(|shell, _, _, cx| {
                        shell.set_user_atmosphere(Atmosphere::DarkGlass, cx);
                    }),
                )),
        ))
        // Live EN / VI Language Switch
        .child(setting_row(
            s.language,
            None,
            palette,
            div()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .children(AppLanguage::ALL.into_iter().map(|lang| {
                    pill_choice(
                        SharedString::from(format!("set-lang-{}", lang.code())),
                        lang.label(),
                        shell.settings.language == lang,
                        palette,
                        cx.listener(move |shell, _, _, cx| {
                            shell.set_language(lang, cx);
                        }),
                    )
                })),
        ))
        // 4-Layer Cinematic Lighting (active in Dark Glass)
        .child(setting_row(
            s.cinematic_lighting,
            Some(s.cinematic_lighting_hint),
            palette,
            toggle_pill(
                "set-cinematic-lighting",
                shell.settings.cinematic_lighting,
                &s,
                palette,
                cx.listener(|shell, _, _, cx| {
                    shell.settings.cinematic_lighting = !shell.settings.cinematic_lighting;
                    shell.save_app_settings(cx);
                }),
            ),
        ))
        // Auto-Cinema on Video
        .child(setting_row(
            s.auto_cinema,
            Some(s.auto_cinema_hint),
            palette,
            toggle_pill(
                "set-auto-cinema",
                shell.settings.auto_cinema_on_video,
                &s,
                palette,
                cx.listener(|shell, _, _, cx| {
                    shell.settings.auto_cinema_on_video = !shell.settings.auto_cinema_on_video;
                    shell.save_app_settings(cx);
                }),
            ),
        ))
        // Editorial Pause-Glide Marquee toggle
        .child(setting_row(
            s.marquee_titles,
            Some(s.marquee_titles_hint),
            palette,
            toggle_pill(
                "set-marquee-toggle",
                shell.settings.marquee_enabled,
                &s,
                palette,
                cx.listener(|shell, _, _, cx| {
                    shell.settings.marquee_enabled = !shell.settings.marquee_enabled;
                    shell.save_app_settings(cx);
                }),
            ),
        ))
        // Marquee glide speed
        .when(shell.settings.marquee_enabled, |col| {
            col.child(setting_row(
                s.marquee_speed,
                None,
                palette,
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(marquee_speeds.into_iter().map(|(spd, lbl)| {
                        let active = (shell.settings.marquee_speed_px_sec - spd).abs() < 4.0;
                        pill_choice(
                            SharedString::from(format!("set-mq-spd-{}", spd as u32)),
                            lbl,
                            active,
                            palette,
                            cx.listener(move |shell, _, _, cx| {
                                shell.settings.marquee_speed_px_sec = spd;
                                shell.save_app_settings(cx);
                            }),
                        )
                    })),
            ))
        })
        // Eco / Frame Rate policy
        .child(setting_row(
            s.render_rate,
            None,
            palette,
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children(eco_opts.into_iter().map(|(policy, lbl)| {
                    pill_choice(
                        SharedString::from(format!("set-eco-{policy:?}")),
                        lbl,
                        shell.eco_policy == policy,
                        palette,
                        cx.listener(move |shell, _, _, cx| {
                            shell.eco_policy = policy;
                            shell.save_preferences();
                            cx.notify();
                        }),
                    )
                })),
        ))
        // System-Wide Dynamic Island Controls
        .child(setting_row(
            s.dynamic_island_title,
            Some(s.dynamic_island_hint),
            palette,
            toggle_pill(
                "set-dynamic-island-toggle",
                shell.settings.dynamic_island_enabled,
                &s,
                palette,
                cx.listener(|shell, _, _, cx| {
                    shell.toggle_dynamic_island(cx);
                }),
            ),
        ))
        .when(shell.settings.dynamic_island_enabled, |col| {
            let displays = crate::macos_window::list_connected_displays();
            let active_disp_mode = shell.settings.dynamic_island_display;
            let active_disp_name = shell.settings.dynamic_island_display_name.clone();
            col.child(setting_row_stacked(
                s.dynamic_island_display,
                Some(s.dynamic_island_display_hint),
                palette,
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(pill_choice(
                        "set-di-disp-primary",
                        s.dynamic_island_display_primary,
                        active_disp_mode == DynamicIslandDisplayMode::Primary,
                        palette,
                        cx.listener(|shell, _, _, cx| {
                            shell.set_dynamic_island_display(
                                DynamicIslandDisplayMode::Primary,
                                None,
                                cx,
                            );
                        }),
                    ))
                    .child(pill_choice(
                        "set-di-disp-cursor",
                        s.dynamic_island_display_cursor,
                        active_disp_mode == DynamicIslandDisplayMode::FollowCursor,
                        palette,
                        cx.listener(|shell, _, _, cx| {
                            shell.set_dynamic_island_display(
                                DynamicIslandDisplayMode::FollowCursor,
                                None,
                                cx,
                            );
                        }),
                    ))
                    .children(displays.into_iter().map(|disp| {
                        let selected = active_disp_mode == DynamicIslandDisplayMode::Specific
                            && active_disp_name.as_deref() == Some(disp.id_name.as_str());
                        let id_name = disp.id_name.clone();
                        let label = disp.display_label;
                        pill_choice(
                            SharedString::from(format!("set-di-disp-idx-{}", disp.index)),
                            label,
                            selected,
                            palette,
                            cx.listener(move |shell, _, _, cx| {
                                shell.set_dynamic_island_display(
                                    DynamicIslandDisplayMode::Specific,
                                    Some(id_name.clone()),
                                    cx,
                                );
                            }),
                        )
                    })),
            ))
            .child(setting_row_stacked(
                s.dynamic_island_hover,
                None,
                palette,
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(DynamicIslandHoverMode::ALL.into_iter().map(|mode| {
                        let lbl = match mode {
                            DynamicIslandHoverMode::Fast => s.dynamic_island_hover_fast,
                            DynamicIslandHoverMode::Balanced => s.dynamic_island_hover_balanced,
                            DynamicIslandHoverMode::Relaxed => s.dynamic_island_hover_relaxed,
                            DynamicIslandHoverMode::ClickOnly => s.dynamic_island_hover_click,
                        };
                        pill_choice(
                            SharedString::from(format!("set-di-hover-{mode:?}")),
                            lbl,
                            shell.settings.dynamic_island_hover_mode == mode,
                            palette,
                            cx.listener(move |shell, _, _, cx| {
                                shell.settings.dynamic_island_hover_mode = mode;
                                shell.save_app_settings(cx);
                            }),
                        )
                    })),
            ))
            .child(setting_row(
                s.dynamic_island_live_activities,
                Some(s.dynamic_island_live_activities_hint),
                palette,
                toggle_pill(
                    "set-di-live-activities",
                    shell.settings.dynamic_island_live_activities,
                    &s,
                    palette,
                    cx.listener(|shell, _, _, cx| {
                        shell.settings.dynamic_island_live_activities =
                            !shell.settings.dynamic_island_live_activities;
                        shell.save_app_settings(cx);
                    }),
                ),
            ))
            .child(setting_row(
                s.dynamic_island_close_bg,
                Some(s.dynamic_island_close_bg_hint),
                palette,
                toggle_pill(
                    "set-di-close-bg",
                    shell.settings.dynamic_island_close_to_background,
                    &s,
                    palette,
                    cx.listener(|shell, _, _, cx| {
                        shell.settings.dynamic_island_close_to_background =
                            !shell.settings.dynamic_island_close_to_background;
                        shell.save_app_settings(cx);
                    }),
                ),
            ))
        })
        // Default Visualizer
        .child(setting_row_stacked(
            s.default_visualizer,
            None,
            palette,
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children(VisualizerMode::ALL.into_iter().map(|mode| {
                    pill_choice(
                        SharedString::from(format!("set-viz-{}", mode.label())),
                        mode.label(),
                        shell.visualizer_mode == mode,
                        palette,
                        cx.listener(move |shell, _, _, cx| {
                            shell.set_visualizer_mode(mode, cx);
                        }),
                    )
                })),
        ))
        // Updates (In-App Auto-Updater #317)
        .child(render_updates_section(shell, palette, cx))
}

fn render_updates_section(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let current_ver = env!("CARGO_PKG_VERSION");
    let skipped = shell.settings.skipped_update_version.clone();
    let is_checking = matches!(shell.update_state, UpdateUiState::Checking);
    let available_ver: Option<String> = shell
        .update_state
        .release()
        .map(|r| r.version.clone());

    let status_pill = match &shell.update_state {
        UpdateUiState::Checking => Some((s.checking_updates.to_string(), palette.text_muted, false)),
        UpdateUiState::UpToDate => Some((
            format!("{} ✓", s.up_to_date),
            palette.semantic_sponsor,
            false,
        )),
        UpdateUiState::Available(r) => Some((
            format!("v{} — {}", r.version, s.update_view),
            gpui::rgb(0xff4704).into(),
            true,
        )),
        UpdateUiState::Downloading { progress, .. } => {
            let pct = (progress.fraction() * 100.0).clamp(0.0, 100.0);
            Some((
                format!("{pct:.0}% — {}", s.update_view),
                gpui::rgb(0xff4704).into(),
                true,
            ))
        }
        UpdateUiState::Verifying(_) => Some((
            s.update_verifying.to_string(),
            gpui::rgb(0xff4704).into(),
            true,
        )),
        UpdateUiState::Installing(_) | UpdateUiState::ReadyToRestart(_) => Some((
            s.update_installing.to_string(),
            gpui::rgb(0xff4704).into(),
            true,
        )),
        UpdateUiState::Error { message, .. } => Some((
            clean_clamp(message, 44),
            gpui::rgb(0xff4704).into(),
            available_ver.is_some(),
        )),
        UpdateUiState::Idle => None,
    };

    div()
        .w_full()
        .p(px(14.0))
        .rounded(px(16.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_col()
        .gap(px(12.0))
        // Row 1: Updates header + current version + Check for Updates button
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child(s.updates),
                                )
                                .child(
                                    div()
                                        .px(px(7.0))
                                        .py(px(1.0))
                                        .rounded_full()
                                        .bg(palette.plate)
                                        .text_size(px(10.5))
                                        .font_family("Geist Mono")
                                        .text_color(palette.text_secondary)
                                        .whitespace_nowrap()
                                        .child(format!("Zeflux v{current_ver}")),
                                ),
                        )
                        .when_some(status_pill, |col, (txt, color, clickable)| {
                            col.child(
                                div()
                                    .id("set-update-status-inline")
                                    .text_size(px(11.5))
                                    .text_color(color)
                                    .when(clickable, |d| {
                                        d.cursor_pointer().on_click(cx.listener(
                                            |shell, _, _, cx| {
                                                shell.open_update_modal(cx);
                                            },
                                        ))
                                    })
                                    .child(txt),
                            )
                        }),
                )
                .child(
                    div()
                        .id("set-check-updates-btn")
                        .h(px(30.0))
                        .px(px(12.0))
                        .flex_none()
                        .rounded_full()
                        .bg(if is_checking {
                            palette.plate
                        } else {
                            palette.cta_fill
                        })
                        .text_color(if is_checking {
                            palette.text_muted
                        } else {
                            palette.cta_text
                        })
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .whitespace_nowrap()
                        .when(!is_checking, |b| {
                            b.cursor_pointer().on_click(cx.listener(|shell, _, _, cx| {
                                shell.check_for_updates(true, cx);
                            }))
                        })
                        .when(is_checking, |b| {
                            b.child(render_liquid_arc_spinner(
                                13.0,
                                1.6,
                                palette.text_muted,
                                shell.loading_anim_phase,
                                shell.is_reduced_motion(),
                            ))
                        })
                        .child(s.check_for_updates),
                ),
        )
        // Hairline
        .child(div().w_full().h(px(1.0)).bg(palette.border_hairline))
        // Row 2: Automatically check for updates toggle
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(s.auto_check_updates),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(palette.text_muted)
                                .child(s.auto_check_updates_hint),
                        ),
                )
                .child(toggle_pill(
                    "set-auto-check-updates",
                    shell.settings.auto_check_updates,
                    &s,
                    palette,
                    cx.listener(|shell, _, _, cx| {
                        shell.settings.auto_check_updates = !shell.settings.auto_check_updates;
                        shell.save_app_settings(cx);
                    }),
                )),
        )
        // Row 3 (conditional): Reset skipped version link
        .when_some(skipped, |card, ver| {
            card.child(
                div()
                    .w_full()
                    .pt(px(2.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_family("Geist Mono")
                            .text_color(palette.text_tertiary)
                            .child(format!("Skipped v{ver}")),
                    )
                    .child(
                        div()
                            .id("set-reset-skipped-update")
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_full()
                            .border_1()
                            .border_color(palette.border_hairline)
                            .text_size(px(11.0))
                            .text_color(palette.text_secondary)
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.plate))
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.reset_skipped_update_version(cx);
                            }))
                            .child(s.reset_skipped_version),
                    ),
            )
        })
}

fn render_playback_pane(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let sb_cats: [SponsorCategory; 6] = [
        SponsorCategory::Sponsor,
        SponsorCategory::Intro,
        SponsorCategory::Outro,
        SponsorCategory::SelfPromo,
        SponsorCategory::Interaction,
        SponsorCategory::MusicOfftopic,
    ];
    let grace_opts: [u32; 3] = [0, 5, 15];
    let xfade_opts: [f32; 4] = [0.0, 2.0, 4.0, 8.0];
    let dsp = &shell.snapshot.dsp;

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        // Video Quality
        .child(setting_row_stacked(
            s.video_quality,
            None,
            palette,
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children(VideoQuality::ALL.into_iter().map(|q| {
                    pill_choice(
                        SharedString::from(format!("set-vq-{q:?}")),
                        q.label(),
                        shell.settings.preferred_video_quality == q,
                        palette,
                        cx.listener(move |shell, _, _, cx| {
                            shell.set_video_quality(q, cx);
                        }),
                    )
                })),
        ))
        // SponsorBlock master + category chips
        .child(
            div()
                .w_full()
                .p(px(14.0))
                .rounded(px(16.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(s.sponsorblock_categories),
                        )
                        .child(toggle_pill(
                            "set-sb-master",
                            shell.sponsorblock_enabled,
                            &s,
                            palette,
                            cx.listener(|shell, _, _, cx| {
                                shell.sponsorblock_enabled = !shell.sponsorblock_enabled;
                                shell.save_preferences();
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(sb_cats.into_iter().map(|cat| {
                            let active = shell.settings.sponsorblock_categories.contains(&cat);
                            let cat_lbl = match cat {
                                SponsorCategory::Sponsor => s.sponsor_cat_sponsor,
                                SponsorCategory::Intro => s.sponsor_cat_intro,
                                SponsorCategory::Outro => s.sponsor_cat_outro,
                                SponsorCategory::SelfPromo => s.sponsor_cat_selfpromo,
                                SponsorCategory::Interaction => s.sponsor_cat_interaction,
                                SponsorCategory::MusicOfftopic => s.sponsor_cat_music_offtopic,
                                _ => cat.label(),
                            };
                            pill_choice(
                                SharedString::from(format!("set-sb-cat-{cat:?}")),
                                cat_lbl,
                                active,
                                palette,
                                cx.listener(move |shell, _, _, cx| {
                                    shell.toggle_sponsorblock_category(cat, cx);
                                }),
                            )
                        })),
                ),
        )
        // Video -> Audio Morph Grace
        .child(setting_row(
            s.audio_morph_grace,
            None,
            palette,
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children(grace_opts.into_iter().map(|sec| {
                    let lbl = if sec == 0 {
                        s.instant.to_string()
                    } else {
                        format!("{sec}s")
                    };
                    pill_choice(
                        SharedString::from(format!("set-grace-{sec}")),
                        lbl,
                        shell.settings.video_morph_grace_sec == sec,
                        palette,
                        cx.listener(move |shell, _, _, cx| {
                            shell.settings.video_morph_grace_sec = sec;
                            shell.save_app_settings(cx);
                        }),
                    )
                })),
        ))
        // Crossfade
        .child(setting_row(
            s.crossfade,
            None,
            palette,
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children(xfade_opts.into_iter().map(|sec| {
                    let lbl = if sec <= 0.1 {
                        s.autoplay_off.to_string()
                    } else {
                        format!("{:.0}s", sec)
                    };
                    pill_choice(
                        SharedString::from(format!("set-xfade-{}", sec as u32)),
                        lbl,
                        (dsp.crossfade_sec - sec).abs() < 0.5,
                        palette,
                        cx.listener(move |shell, _, _, cx| {
                            let mut next = shell.snapshot.dsp.clone();
                            next.crossfade_sec = sec;
                            shell.apply_dsp(next, cx);
                        }),
                    )
                })),
        ))
        // LUFS Normalization
        .child(setting_row(
            s.loudness_norm,
            None,
            palette,
            toggle_pill(
                "set-lufs-toggle",
                dsp.lufs_normalize,
                &s,
                palette,
                cx.listener(|shell, _, _, cx| {
                    let mut next = shell.snapshot.dsp.clone();
                    next.lufs_normalize = !next.lufs_normalize;
                    shell.apply_dsp(next, cx);
                }),
            ),
        ))
}

fn render_downloads_pane(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let audio_dir = shell
        .settings
        .effective_download_dir(DownloadKind::AudioM4a)
        .to_string_lossy()
        .to_string();
    let video_dir = shell
        .settings
        .effective_download_dir(DownloadKind::Video1080p)
        .to_string_lossy()
        .to_string();
    let conc = shell.settings.clamped_max_concurrent_downloads();

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        // Audio folder
        .child(folder_picker_row(
            "set-dl-audio-dir",
            s.audio_folder,
            audio_dir,
            s.choose,
            s.reset,
            shell.settings.audio_download_dir.is_some(),
            palette,
            cx.listener(|shell, _, _, cx| shell.pick_download_folder(true, cx)),
            cx.listener(|shell, _, _, cx| {
                shell.settings.audio_download_dir = None;
                shell.save_app_settings(cx);
            }),
        ))
        // Video folder
        .child(folder_picker_row(
            "set-dl-video-dir",
            s.video_folder,
            video_dir,
            s.choose,
            s.reset,
            shell.settings.video_download_dir.is_some(),
            palette,
            cx.listener(|shell, _, _, cx| shell.pick_download_folder(false, cx)),
            cx.listener(|shell, _, _, cx| {
                shell.settings.video_download_dir = None;
                shell.save_app_settings(cx);
            }),
        ))
        // Default Download Format
        .child(
            div()
                .w_full()
                .p(px(14.0))
                .rounded(px(16.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(s.default_format),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(DownloadKind::ALL.into_iter().map(|kind| {
                            pill_choice(
                                SharedString::from(format!("set-dl-fmt-{kind:?}")),
                                kind.label(),
                                shell.settings.default_download_kind == kind,
                                palette,
                                cx.listener(move |shell, _, _, cx| {
                                    shell.settings.default_download_kind = kind;
                                    shell.save_app_settings(cx);
                                }),
                            )
                        })),
                ),
        )
        // Concurrency 1..=4
        .child(setting_row(
            s.max_concurrency,
            None,
            palette,
            div()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .children((1u8..=4u8).map(|n| {
                    pill_choice(
                        SharedString::from(format!("set-dl-conc-{n}")),
                        n.to_string(),
                        conc == n,
                        palette,
                        cx.listener(move |shell, _, _, cx| {
                            shell.settings.max_concurrent_downloads = n;
                            shell.save_app_settings(cx);
                        }),
                    )
                })),
        ))
        // Local DB Size & Clear Cache
        .child(setting_row(
            s.storage_cache,
            Some(&format_bytes(shell.db_size_bytes)),
            palette,
            div()
                .id("set-clear-cache-btn")
                .h(px(30.0))
                .px(px(14.0))
                .rounded_full()
                .border_1()
                .border_color(palette.border_strong)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_primary)
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(|st| st.bg(palette.plate))
                .on_click(cx.listener(|shell, _, _, cx| shell.clear_local_cache(cx)))
                .child(s.clear_cache),
        ))
        // Native Rust Engine & Optional yt-dlp Fallback Card (#374)
        .child(render_native_engine_card(shell, palette, cx))
}

fn render_native_engine_card(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let busy = shell.ytdlp_install_busy;
    let managed = shell.ytdlp_installed_managed;
    let any = shell.ytdlp_installed_any;
    let pct = (shell.ytdlp_install_progress * 100.0).clamp(0.0, 100.0);
    let status_text = if busy {
        format!("{} ({pct:.0}%)", s.ytdlp_installing)
    } else if managed {
        s.ytdlp_installed_managed.to_string()
    } else if any {
        s.ytdlp_installed_system.to_string()
    } else {
        s.ytdlp_not_installed.to_string()
    };
    let status_color = if busy {
        gpui::rgb(0xff4704).into()
    } else if any {
        palette.semantic_sponsor
    } else {
        palette.text_muted
    };
    let action_label = if busy {
        s.ytdlp_installing
    } else if managed {
        s.ytdlp_update_btn
    } else {
        s.ytdlp_install_btn
    };
    let err_opt = shell.ytdlp_install_error.clone();

    div()
        .w_full()
        .p(px(14.0))
        .rounded(px(16.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_col()
        .gap(px(10.0))
        // Header: Native Rust Engine + Active Badge
        .child(
            div()
                .w_full()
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
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(s.native_engine_title),
                        )
                        .child(
                            div()
                                .px(px(7.0))
                                .py(px(1.5))
                                .rounded_full()
                                .bg(palette.plate)
                                .text_size(px(10.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.semantic_sponsor)
                                .whitespace_nowrap()
                                .child(format!("● {}", s.native_engine_active)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(palette.text_muted)
                        .child(s.native_engine_hint),
                ),
        )
        .child(div().w_full().h(px(1.0)).bg(palette.border_hairline))
        // Row 2: Optional yt-dlp Fallback status + Install/Update & Remove buttons
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(160.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(s.optional_ytdlp_label),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(status_color)
                                .child(status_text),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .when(managed && !busy, |row| {
                            row.child(
                                div()
                                    .id("set-remove-ytdlp-btn")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_strong)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.text_secondary)
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate).text_color(palette.text_primary))
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.remove_optional_ytdlp_fallback(cx);
                                    }))
                                    .child(s.ytdlp_remove_btn),
                            )
                        })
                        .child(
                            div()
                                .id("set-install-ytdlp-btn")
                                .h(px(30.0))
                                .px(px(13.0))
                                .rounded_full()
                                .bg(if busy {
                                    palette.plate
                                } else {
                                    palette.cta_fill
                                })
                                .text_color(if busy {
                                    palette.text_muted
                                } else {
                                    palette.cta_text
                                })
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .when(!busy, |b| {
                                    b.cursor_pointer().on_click(cx.listener(|shell, _, _, cx| {
                                        shell.install_optional_ytdlp_fallback(cx);
                                    }))
                                })
                                .child(action_label),
                        ),
                ),
        )
        // Live SHA-256 download progress bar
        .when(busy, |card| {
            card.child(
                div()
                    .w_full()
                    .h(px(4.0))
                    .rounded_full()
                    .bg(palette.plate)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(shell.ytdlp_install_progress.clamp(0.05, 1.0)))
                            .rounded_full()
                            .bg(gpui::rgb(0xff4704)),
                    ),
            )
        })
        // Inline error message if download/SHA-256 verification fails
        .when_some(err_opt, |card, err| {
            card.child(
                div()
                    .w_full()
                    .text_size(px(11.5))
                    .text_color(gpui::rgb(0xff4704))
                    .child(clean_clamp(&err, 120)),
            )
        })
}

fn render_accounts_pane(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        // Accounts List Card
        .child(
            div()
                .w_full()
                .p(px(14.0))
                .rounded(px(16.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(s.accounts),
                        )
                        .child(
                            div()
                                .id("set-add-account-btn")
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
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.open_sign_in_modal(cx);
                                }))
                                .child(format!("+ {}", s.add_account)),
                        ),
                )
                .when(shell.accounts.is_empty(), |col| {
                    col.child(
                        div()
                            .py(px(6.0))
                            .text_size(px(12.0))
                            .text_color(palette.text_muted)
                            .child(s.local_only),
                    )
                })
                .children(shell.accounts.iter().map(|acct| {
                    let is_active = shell
                        .active_account
                        .as_ref()
                        .is_some_and(|a| a.id == acct.id);
                    let avatar_img = shell.thumbnail_avatar(acct.avatar_url.as_deref());
                    let initial = acct
                        .display_name
                        .chars()
                        .next()
                        .unwrap_or('Z')
                        .to_uppercase()
                        .to_string();
                    let switch_id = acct.id.clone();
                    let out_id = acct.id.clone();
                    let sub_line = acct
                        .handle
                        .clone()
                        .or(acct.email.clone())
                        .unwrap_or_else(|| acct.auth_method.label().to_string());

                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(12.0))
                        .bg(palette.canvas)
                        .border_1()
                        .border_color(if is_active {
                            palette.border_strong
                        } else {
                            palette.border_hairline
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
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
                                        .w(px(32.0))
                                        .h(px(32.0))
                                        .flex_none()
                                        .rounded_full()
                                        .overflow_hidden()
                                        .bg(palette.plate)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(if let Some(image) = avatar_img {
                                            img(image)
                                                .size_full()
                                                .rounded_full()
                                                .object_fit(ObjectFit::Cover)
                                                .into_any_element()
                                        } else {
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(palette.text_primary)
                                                .child(initial)
                                                .into_any_element()
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(palette.text_primary)
                                                        .child(clean_clamp(&acct.display_name, 26)),
                                                )
                                                .when(acct.is_premium, |r| {
                                                    r.child(
                                                        div()
                                                            .px(px(6.0))
                                                            .py(px(1.0))
                                                            .rounded_full()
                                                            .bg(palette.plate)
                                                            .text_size(px(9.5))
                                                            .text_color(palette.text_secondary)
                                                            .child(s.premium),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(palette.text_muted)
                                                .child(clean_clamp(&sub_line, 34)),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_row()
                                .gap(px(6.0))
                                .when(!is_active, |r| {
                                    r.child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "set-acct-sw-{}",
                                                acct.id
                                            )))
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded_full()
                                            .bg(palette.cta_fill)
                                            .text_color(palette.cta_text)
                                            .text_size(px(11.0))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                shell.switch_account(&switch_id, cx);
                                            }))
                                            .child(s.switch_account),
                                    )
                                })
                                .child(
                                    div()
                                        .id(SharedString::from(format!("set-acct-out-{}", acct.id)))
                                        .h(px(26.0))
                                        .px(px(10.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(palette.border_hairline)
                                        .text_size(px(11.0))
                                        .text_color(palette.text_muted)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(palette.plate))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.sign_out_account(&out_id, cx);
                                        }))
                                        .child(s.sign_out),
                                ),
                        )
                })),
        )
        // Incognito Mode
        .child(setting_row(
            s.incognito_mode,
            Some(s.incognito_hint),
            palette,
            toggle_pill(
                "set-incognito-toggle",
                shell.incognito_mode,
                &s,
                palette,
                cx.listener(|shell, _, _, cx| shell.toggle_incognito(cx)),
            ),
        ))
        // Two-way Watch Progress Sync
        .child(setting_row(
            s.sync_history,
            None,
            palette,
            toggle_pill(
                "set-sync-hist",
                shell.settings.two_way_sync_history,
                &s,
                palette,
                cx.listener(|shell, _, _, cx| {
                    shell.settings.two_way_sync_history = !shell.settings.two_way_sync_history;
                    shell.save_app_settings(cx);
                }),
            ),
        ))
        // Two-way Likes & Subscriptions Sync
        .child(setting_row(
            s.sync_likes,
            None,
            palette,
            toggle_pill(
                "set-sync-likes",
                shell.settings.two_way_sync_likes,
                &s,
                palette,
                cx.listener(|shell, _, _, cx| {
                    shell.settings.two_way_sync_likes = !shell.settings.two_way_sync_likes;
                    shell.save_app_settings(cx);
                }),
            ),
        ))
        // Filter Shorts from Subscription Inbox
        .child(setting_row(
            s.filter_shorts,
            None,
            palette,
            toggle_pill(
                "set-filter-shorts",
                shell.settings.filter_shorts,
                &s,
                palette,
                cx.listener(|shell, _, _, cx| {
                    shell.settings.filter_shorts = !shell.settings.filter_shorts;
                    shell.save_app_settings(cx);
                    shell.refresh_subscription_inbox(cx);
                }),
            ),
        ))
}

fn render_shortcuts_pane(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
) -> impl IntoElement {
    let s = shell.strings();
    let shortcuts: [(&str, &str); 16] = [
        ("⌘K / /", s.sc_search),
        ("⌘,", s.sc_settings),
        ("⌘⇧I", s.sc_dynamic_island),
        ("Space", s.sc_play_pause),
        ("M", s.sc_switch_mode),
        ("R", s.sc_repeat),
        ("S", s.sc_shuffle),
        ("V", s.sc_visualizer),
        ("L", s.sc_theme),
        ("I", s.sc_inspector),
        ("P", s.sc_pip),
        ("F", s.sc_fullscreen),
        ("← / →", s.sc_seek),
        ("↑ / ↓", s.sc_volume),
        ("⌘\\", s.sc_sidebar),
        ("Z", s.sc_undo_skip),
    ];

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        // Keyboard Shortcuts Table
        .child(
            div()
                .w_full()
                .p(px(14.0))
                .rounded(px(16.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(s.keyboard_shortcuts),
                )
                .children(shortcuts.into_iter().map(|(key, desc)| {
                    div()
                        .h(px(30.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(palette.text_secondary)
                                .child(desc),
                        )
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(6.0))
                                .bg(palette.canvas)
                                .border_1()
                                .border_color(palette.border_hairline)
                                .text_size(px(11.0))
                                .text_color(palette.text_primary)
                                .child(key),
                        )
                })),
        )
}

const ZEFLUX_WEBSITE_URL: &str = "https://zane-tv.github.io/zeflux-web/";
const ZEFLUX_REPO_URL: &str = "https://github.com/zane-tv/zeflux";
const ZEFLUX_ISSUES_URL: &str = "https://github.com/zane-tv/zeflux/issues";
const CREATOR_GITHUB_URL: &str = "https://github.com/zane-tv";
const CREATOR_WEBSITE_URL: &str = "https://zanedev.pro";
const CREATOR_LINKEDIN_URL: &str = "https://www.linkedin.com/in/zane-tv";

fn render_about_pane(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let brand_color = palette.text_primary;
    let is_checking = matches!(shell.update_state, UpdateUiState::Checking);
    let available_ver: Option<String> = shell.update_state.release().map(|r| r.version.clone());
    let creator_avatar = shell.thumbnail_avatar(Some(CREATOR_AVATAR_URL));

    let status_pill = match &shell.update_state {
        UpdateUiState::Checking => Some((s.checking_updates.to_string(), palette.text_muted, false)),
        UpdateUiState::UpToDate => Some((
            format!("{} ✓", s.up_to_date),
            palette.semantic_sponsor,
            false,
        )),
        UpdateUiState::Available(r) => Some((
            format!("v{} — {}", r.version, s.update_view),
            gpui::rgb(0xff4704).into(),
            true,
        )),
        UpdateUiState::Downloading { progress, .. } => {
            let pct = (progress.fraction() * 100.0).clamp(0.0, 100.0);
            Some((
                format!("{pct:.0}% — {}", s.update_view),
                gpui::rgb(0xff4704).into(),
                true,
            ))
        }
        UpdateUiState::Verifying(_) => Some((
            s.update_verifying.to_string(),
            gpui::rgb(0xff4704).into(),
            true,
        )),
        UpdateUiState::Installing(_) | UpdateUiState::ReadyToRestart(_) => Some((
            s.update_installing.to_string(),
            gpui::rgb(0xff4704).into(),
            true,
        )),
        UpdateUiState::Error { message, .. } => Some((
            clean_clamp(message, 44),
            gpui::rgb(0xff4704).into(),
            available_ver.is_some(),
        )),
        UpdateUiState::Idle => None,
    };

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        // Card 1 — App Identity & Updates
        .child(
            div()
                .w_full()
                .p(px(16.0))
                .rounded(px(16.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .w(px(40.0))
                                        .h(px(40.0))
                                        .flex_none()
                                        .rounded(px(12.0))
                                        .bg(palette.canvas)
                                        .border_1()
                                        .border_color(palette.border_hairline)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            canvas(
                                                |_, _, _| {},
                                                move |bounds, _, window, _| {
                                                    paint_brand_mark(
                                                        window,
                                                        bounds,
                                                        brand_color,
                                                        true,
                                                        0.35,
                                                    );
                                                },
                                            )
                                            .w(px(24.0))
                                            .h(px(24.0)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .flex_wrap()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(px(15.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(palette.text_primary)
                                                        .child("Zeflux"),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(7.0))
                                                        .py(px(1.5))
                                                        .rounded_full()
                                                        .bg(palette.plate)
                                                        .text_size(px(10.5))
                                                        .font_family("Geist Mono")
                                                        .text_color(palette.text_secondary)
                                                        .whitespace_nowrap()
                                                        .child(concat!(
                                                            "v",
                                                            env!("CARGO_PKG_VERSION")
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(7.0))
                                                        .py(px(1.5))
                                                        .rounded_full()
                                                        .bg(palette.canvas)
                                                        .border_1()
                                                        .border_color(palette.border_hairline)
                                                        .text_size(px(10.5))
                                                        .text_color(palette.text_muted)
                                                        .whitespace_nowrap()
                                                        .child(s.about_mit_license),
                                                ),
                                        )
                                        .when_some(status_pill, |col, (txt, color, clickable)| {
                                            col.child(
                                                div()
                                                    .id("about-update-status-inline")
                                                    .text_size(px(11.5))
                                                    .text_color(color)
                                                    .when(clickable, |d| {
                                                        d.cursor_pointer().on_click(cx.listener(
                                                            |shell, _, _, cx| {
                                                                shell.open_update_modal(cx);
                                                            },
                                                        ))
                                                    })
                                                    .child(txt),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("about-check-updates-btn")
                                .h(px(30.0))
                                .px(px(12.0))
                                .flex_none()
                                .rounded_full()
                                .bg(if is_checking {
                                    palette.plate
                                } else {
                                    palette.cta_fill
                                })
                                .text_color(if is_checking {
                                    palette.text_muted
                                } else {
                                    palette.cta_text
                                })
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .whitespace_nowrap()
                                .when(!is_checking, |b| {
                                    b.cursor_pointer().on_click(cx.listener(|shell, _, _, cx| {
                                        shell.check_for_updates(true, cx);
                                    }))
                                })
                                .when(is_checking, |b| {
                                    b.child(render_liquid_arc_spinner(
                                        13.0,
                                        1.6,
                                        palette.text_muted,
                                        shell.loading_anim_phase,
                                        shell.is_reduced_motion(),
                                    ))
                                })
                                .child(s.check_for_updates),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(palette.text_secondary)
                        .child(s.about_tagline),
                )
                .child(div().w_full().h(px(1.0)).bg(palette.border_hairline))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(about_link_pill(
                            "about-link-website",
                            s.about_website,
                            ZEFLUX_WEBSITE_URL,
                            palette,
                            cx,
                        ))
                        .child(about_link_pill(
                            "about-link-repo",
                            "GitHub",
                            ZEFLUX_REPO_URL,
                            palette,
                            cx,
                        ))
                        .child(about_link_pill(
                            "about-link-issues",
                            s.about_report_issue,
                            ZEFLUX_ISSUES_URL,
                            palette,
                            cx,
                        )),
                ),
        )
        // Card 2 — Creator Profile (`Zane · @zane-tv`)
        .child(
            div()
                .w_full()
                .p(px(16.0))
                .rounded(px(16.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .gap(px(11.0))
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_tertiary)
                        .child(s.about_creator_label.to_uppercase()),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .w(px(44.0))
                                .h(px(44.0))
                                .flex_none()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(palette.canvas)
                                .border_1()
                                .border_color(palette.border_strong)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if let Some(image) = creator_avatar {
                                    img(image)
                                        .size_full()
                                        .rounded_full()
                                        .object_fit(ObjectFit::Contain)
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child("Z")
                                        .into_any_element()
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(14.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(palette.text_primary)
                                                .child("Zane"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_family("Geist Mono")
                                                .text_color(palette.text_muted)
                                                .child("@zane-tv"),
                                        )
                                        .child(
                                            div()
                                                .px(px(7.0))
                                                .py(px(1.5))
                                                .rounded_full()
                                                .bg(palette.canvas)
                                                .border_1()
                                                .border_color(palette.border_hairline)
                                                .text_size(px(10.5))
                                                .text_color(palette.text_secondary)
                                                .whitespace_nowrap()
                                                .child(s.about_location),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(palette.text_muted)
                                        .child(s.about_creator_roles),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(palette.text_secondary)
                        .child(s.about_creator_bio),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(about_link_pill(
                            "about-creator-github",
                            "GitHub",
                            CREATOR_GITHUB_URL,
                            palette,
                            cx,
                        ))
                        .child(about_link_pill(
                            "about-creator-web",
                            "zanedev.pro",
                            CREATOR_WEBSITE_URL,
                            palette,
                            cx,
                        ))
                        .child(about_link_pill(
                            "about-creator-linkedin",
                            "LinkedIn",
                            CREATOR_LINKEDIN_URL,
                            palette,
                            cx,
                        )),
                ),
        )
}

fn about_link_pill(
    id: &'static str,
    label: &'static str,
    url: &'static str,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(28.0))
        .px(px(11.0))
        .rounded_full()
        .bg(palette.canvas)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette.text_secondary)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|st| st.bg(palette.plate).border_color(palette.border_strong))
        .on_click(cx.listener(move |shell, _, _, _| {
            let _ = shell.open_external_url(url);
        }))
        .child(label)
        .child(render_icon(
            IconKind::External,
            px(11.0),
            palette.text_tertiary,
        ))
}

fn setting_row(
    title: &str,
    hint: Option<&str>,
    palette: &ZefluxPalette,
    control: impl IntoElement,
) -> impl IntoElement {
    div()
        .w_full()
        .p(px(14.0))
        .rounded(px(16.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w(px(170.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(title.to_string()),
                )
                .when_some(hint, |col, h| {
                    col.child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(16.0))
                            .text_color(palette.text_muted)
                            .child(h.to_string()),
                    )
                }),
        )
        .child(div().flex_none().child(control))
}

/// Stacked Settings card (full-width header + hint on top, wrapping pill controls below)
/// so multi-choice controls like connected displays or quality tiers never crush the label text.
fn setting_row_stacked(
    title: &str,
    hint: Option<&str>,
    palette: &ZefluxPalette,
    control: impl IntoElement,
) -> impl IntoElement {
    div()
        .w_full()
        .p(px(14.0))
        .rounded(px(16.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(title.to_string()),
                )
                .when_some(hint, |col, h| {
                    col.child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(16.0))
                            .text_color(palette.text_muted)
                            .child(h.to_string()),
                    )
                }),
        )
        .child(control)
}

#[allow(clippy::too_many_arguments)]
fn folder_picker_row(
    id: &'static str,
    title: &str,
    path_str: String,
    choose_lbl: &str,
    reset_lbl: &str,
    is_custom: bool,
    palette: &ZefluxPalette,
    on_pick: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    on_reset: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .w_full()
        .p(px(14.0))
        .rounded(px(16.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(palette.text_muted)
                        .child(clean_clamp(&path_str, 46)),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .when(is_custom, |row| {
                    row.child(
                        div()
                            .id(SharedString::from(format!("{id}-reset")))
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded_full()
                            .border_1()
                            .border_color(palette.border_hairline)
                            .text_size(px(11.5))
                            .text_color(palette.text_muted)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.plate))
                            .on_click(on_reset)
                            .child(reset_lbl.to_string()),
                    )
                })
                .child(
                    div()
                        .id(SharedString::from(id))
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
                        .cursor_pointer()
                        .hover(|st| st.bg(palette.plate))
                        .on_click(on_pick)
                        .child(choose_lbl.to_string()),
                ),
        )
}

fn pill_choice(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    palette: &ZefluxPalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .h(px(28.0))
        .px(px(11.0))
        .rounded_full()
        .border_1()
        .border_color(if active {
            palette.cta_fill
        } else {
            palette.border_hairline
        })
        .bg(if active {
            palette.cta_fill
        } else {
            palette.canvas
        })
        .text_color(if active {
            palette.cta_text
        } else {
            palette.text_secondary
        })
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .flex()
        .items_center()
        .cursor_pointer()
        .hover(|st| if active { st } else { st.bg(palette.plate) })
        .on_click(on_click)
        .child(label.into())
}

fn toggle_pill(
    id: &'static str,
    on: bool,
    s: &crate::i18n::UiStrings,
    palette: &ZefluxPalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(12.0))
        .rounded_full()
        .bg(if on { palette.cta_fill } else { palette.plate })
        .text_color(if on {
            palette.cta_text
        } else {
            palette.text_muted
        })
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .flex()
        .items_center()
        .cursor_pointer()
        .on_click(on_click)
        .child(if on { s.autoplay_on } else { s.autoplay_off })
}
