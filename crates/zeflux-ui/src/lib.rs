pub mod account_ui;
pub mod actions;
pub mod app_bar;
pub mod capsule;
pub mod command_palette;
pub mod context_menu;
pub mod dynamic_island;
pub mod i18n;
pub mod icons;
pub mod image_cache;
pub mod inspector;
pub mod loading;
pub mod macos_window;
pub mod marquee;
pub mod motion;
pub mod pip;
pub mod rail;
pub mod settings_modal;
pub mod state;
pub mod text;
pub mod tooltip;
pub mod update_modal;
pub mod views;

pub use actions::{register_keybindings, SEARCH_KEY_CONTEXT, SHELL_KEY_CONTEXT};
pub use dynamic_island::{DynamicIslandWindow, IslandCommand};
pub use macos_window::{
    configure_dynamic_island_window, configure_floating_pip_window,
    configure_frameless_macos_window, show_main_window,
};
pub use state::{ActiveRoute, InspectorTab, LibraryTab, SettingsTab, ZefluxAppShell, ZefluxServices};

use crate::actions::{
    CycleRepeatMode, CycleVisualizer, DismissModal, FocusSearch, MorphPlaybackMode, NavLibrary,
    NavListen, NavStage, NavWatch, OpenSettings, QuitApp, SeekBackward, SeekForward,
    ToggleAtmosphere, ToggleCommandPalette, ToggleDynamicIsland, ToggleFullscreen, ToggleInspector,
    ToggleMute, TogglePip, TogglePlayPause, ToggleRail, ToggleShuffle, UndoSponsorSkip, VizAurora,
    VizLyrics,
    VizOrb, VizPulse, VizSilk, VolumeDown, VolumeUp,
};
use gpui::{canvas, div, prelude::*, px, rgb, Context, Hsla, MouseButton, Render, Rgba, Window};
use zeflux_core::{
    lerp_palette, theme::lerp_hsla_via_rgba, EcoRenderPolicy, PlaybackMode, VisualizerMode,
};
use zeflux_gpu::paint_cinematic_lighting;

impl Render for ZefluxAppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Advance monotonic render-frame epoch BEFORE surface/LRU maintenance so active-route
        // images (seen within the last 8 frames) can NEVER be evicted or flicker (#182).
        self.services.thumbnails.begin_render_frame();

        if !self.first_frame_logged {
            self.first_frame_logged = true;
            macos_window::configure_frameless_macos_window(window);
            let elapsed_ms = self.services.app_start.elapsed().as_secs_f64() * 1000.0;
            println!("ZEFLUX_FIRST_FRAME_MS={elapsed_ms:.1}");
            tracing::info!(
                first_frame_ms = elapsed_ms,
                "ZEFLUX_FIRST_FRAME_MS={elapsed_ms:.1}"
            );
        }

        // Update zero-leak Video / Lazy Metal Shader surfaces & drain LRU-evicted thumbnails
        self.update_stage_surfaces(window);
        // Check Infinite Scroll proximity & LRU thumbnail warmth
        self.check_infinite_scroll(cx);
        // True 0 FPS idle gating: wake tick loop strictly on demand when animations/playback active
        self.ensure_tick_loop(cx);

        let palette = self.palette();
        let is_video_fs = self.is_video_fullscreen_active();
        // Edge-to-edge full-window smoked glass canvas (`alpha 0.38`) in Dark Glass so macOS
        // vibrancy & 4-Layer Cinematic Lighting flood seamlessly across App Bar, Rail & Workspace (#181).
        // True Video Fullscreen uses pure `#000000` with zero app chrome (#217).
        let root_bg = if is_video_fs {
            rgb(0x000000).into()
        } else if self.glass_t > 0.001 {
            let base = lerp_palette(self.atmosphere_t).canvas;
            let smoked_canvas: Hsla = Rgba {
                r: 12.0 / 255.0,
                g: 11.0 / 255.0,
                b: 15.0 / 255.0,
                a: 0.38,
            }
            .into();
            lerp_hsla_via_rgba(base, smoked_canvas, self.glass_t)
        } else {
            palette.canvas
        };
        let text_input_active = self.is_any_text_focused(window);
        let route_enter = self.route_enter_progress();
        let show_inspector = self.inspector_open || self.inspector_width_spring.value > 1.0;
        let content_width = (f32::from(window.viewport_size().width)
            - self.rail_width_spring.value
            - if show_inspector {
                self.inspector_width_spring.value
            } else {
                0.0
            })
        .max(320.0);

        let mut root = div()
            .id("zeflux-root-shell")
            .size_full()
            .bg(root_bg)
            .text_color(palette.text_primary)
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            // Clicking ANYWHERE outside the video stage immediately hides the on-video HUD & popovers (#217)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    shell.dismiss_video_hud(cx);
                }),
            )
            .on_mouse_move(cx.listener(|shell, ev: &gpui::MouseMoveEvent, _, cx| {
                shell.note_pointer_move(ev.position, cx);
            }))
            .on_key_down(cx.listener(Self::handle_key_down))
            // Global actions always active
            .on_action(cx.listener(|_, _: &QuitApp, _, cx| cx.quit()))
            .on_action(cx.listener(|shell, _: &ToggleCommandPalette, window, cx| {
                if shell.command_palette_open {
                    shell.dismiss_modals(window, cx);
                } else {
                    shell.open_command_palette(None, window, cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &ToggleDynamicIsland, _, cx| {
                shell.toggle_dynamic_island(cx);
            }))
            .on_action(cx.listener(|shell, _: &OpenSettings, window, cx| {
                if shell.settings_open {
                    shell.dismiss_modals(window, cx);
                } else {
                    shell.open_settings_modal(None, cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &DismissModal, window, cx| {
                if shell.context_menu.is_some() {
                    shell.close_context_menu(cx);
                } else if shell.active_sort_popover.is_some() {
                    shell.close_sort_popover(cx);
                } else if shell.video_hud_menu.is_some() {
                    shell.video_hud_menu = None;
                    cx.notify();
                } else if shell.command_palette_open
                    || shell.about_open
                    || shell.settings_open
                    || shell.update_modal_open
                    || shell.sign_in_modal_open
                    || shell.account_popover_open
                    || shell.download_menu_item.is_some()
                    || shell.playlist_picker_item.is_some()
                    || shell.eq_preset_input_open
                    || shell.new_playlist_input_open
                    || shell.playlist_import_bar_open
                    || shell.playlist_import_input_active
                    || shell.comment_input_active
                {
                    shell.dismiss_modals(window, cx);
                } else if shell.video_fullscreen {
                    shell.exit_video_fullscreen(window, cx);
                } else if window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
            }));

        // Enable single-key shell shortcuts ONLY when no search/inline text field is focused
        if !text_input_active {
            root = root
                .key_context(SHELL_KEY_CONTEXT)
                .on_action(cx.listener(|shell, _: &FocusSearch, window, cx| {
                    shell.open_command_palette(None, window, cx);
                }))
                .on_action(cx.listener(|shell, _: &TogglePlayPause, _, cx| {
                    shell.toggle_play_pause(cx);
                }))
                .on_action(cx.listener(|shell, _: &MorphPlaybackMode, _, cx| {
                    shell.morph_playback_mode(cx);
                }))
                .on_action(cx.listener(|shell, _: &CycleVisualizer, _, cx| {
                    shell.cycle_visualizer(cx);
                }))
                .on_action(cx.listener(|shell, _: &ToggleAtmosphere, _, cx| {
                    shell.toggle_atmosphere(cx);
                }))
                .on_action(cx.listener(|shell, _: &ToggleInspector, _, cx| {
                    shell.toggle_inspector(cx);
                }))
                .on_action(cx.listener(|shell, _: &TogglePip, _, cx| {
                    shell.toggle_pip_window(cx);
                }))
                .on_action(cx.listener(|shell, _: &ToggleRail, _, cx| {
                    shell.toggle_rail(cx);
                }))
                .on_action(cx.listener(|shell, _: &ToggleFullscreen, window, cx| {
                    if shell.video_fullscreen
                        || (shell.route == ActiveRoute::Stage
                            && shell.playback_mode == PlaybackMode::CinemaVideo
                            && shell.current_item.is_some())
                    {
                        shell.toggle_video_fullscreen(window, cx);
                    } else {
                        window.toggle_fullscreen();
                    }
                }))
                .on_action(cx.listener(|shell, _: &SeekBackward, _, cx| {
                    shell.seek_relative(-10.0, cx);
                }))
                .on_action(cx.listener(|shell, _: &SeekForward, _, cx| {
                    shell.seek_relative(10.0, cx);
                }))
                .on_action(cx.listener(|shell, _: &VolumeUp, _, cx| {
                    shell.set_volume(shell.snapshot.volume + 0.05, cx);
                }))
                .on_action(cx.listener(|shell, _: &VolumeDown, _, cx| {
                    shell.set_volume(shell.snapshot.volume - 0.05, cx);
                }))
                .on_action(cx.listener(|shell, _: &ToggleMute, _, cx| {
                    shell.toggle_mute_volume(cx);
                }))
                .on_action(cx.listener(|shell, _: &CycleRepeatMode, _, cx| {
                    shell.cycle_repeat_mode(cx);
                }))
                .on_action(cx.listener(|shell, _: &ToggleShuffle, _, cx| {
                    shell.toggle_shuffle(cx);
                }))
                .on_action(cx.listener(|shell, _: &UndoSponsorSkip, _, cx| {
                    shell.undo_sponsor_skip(cx);
                }))
                .on_action(cx.listener(|shell, _: &NavWatch, _, cx| {
                    shell.navigate(ActiveRoute::Watch, cx);
                }))
                .on_action(cx.listener(|shell, _: &NavListen, _, cx| {
                    shell.navigate(ActiveRoute::Listen, cx);
                }))
                .on_action(cx.listener(|shell, _: &NavStage, _, cx| {
                    shell.navigate(ActiveRoute::Stage, cx);
                }))
                .on_action(cx.listener(|shell, _: &NavLibrary, _, cx| {
                    shell.navigate(ActiveRoute::Library, cx);
                }))
                .on_action(cx.listener(|shell, _: &VizOrb, _, cx| {
                    shell.set_visualizer_mode(VisualizerMode::Orb, cx);
                }))
                .on_action(cx.listener(|shell, _: &VizSilk, _, cx| {
                    shell.set_visualizer_mode(VisualizerMode::Silk, cx);
                }))
                .on_action(cx.listener(|shell, _: &VizAurora, _, cx| {
                    shell.set_visualizer_mode(VisualizerMode::Aurora, cx);
                }))
                .on_action(cx.listener(|shell, _: &VizPulse, _, cx| {
                    shell.set_visualizer_mode(VisualizerMode::Pulse, cx);
                }))
                .on_action(cx.listener(|shell, _: &VizLyrics, _, cx| {
                    shell.set_visualizer_mode(VisualizerMode::Lyrics, cx);
                }));
        }

        if is_video_fs {
            // True Video-Only Fullscreen (#217): pure `#000000` edge-to-edge video canvas + Hover Glass HUD,
            // completely hiding App Bar, Left Sidebar, Right Inspector, and Bottom Floating Playbar!
            root = root.child(
                div()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .bg(rgb(0x000000))
                    .child(views::stage::render_fullscreen_video_view(
                        self, &palette, window, cx,
                    )),
            );
        } else {
            // 4-Layer Cinematic Lighting Backdrop behind Smoked Glass Chrome (`DarkGlass` mode)
            if self.glass_t > 0.01 && self.settings.cinematic_lighting {
                let aura_rgb = self.active_lighting_aura_rgb();
                let sub_bass = self.metrics.sub_bass;
                let vocal = self.metrics.vocal;
                let beat_pulse = self.metrics.beat_pulse;
                let glass_t = self.glass_t;
                let pointer_pos = self.pointer_pos;
                let allow_pointer_glow = !matches!(
                    self.eco_policy,
                    EcoRenderPolicy::Eco30Fps | EcoRenderPolicy::Suspended0Fps
                );
                let is_playing = self.snapshot.is_playing || self.snapshot.mic_active;
                root = root.child(
                    div().absolute().inset_0().child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                paint_cinematic_lighting(
                                    window,
                                    bounds,
                                    aura_rgb,
                                    sub_bass,
                                    vocal,
                                    beat_pulse,
                                    glass_t,
                                    pointer_pos,
                                    allow_pointer_glow,
                                    is_playing,
                                );
                            },
                        )
                        .size_full(),
                    ),
                );
            }

            // Compose 52px Custom App Bar + Body (Spring Rail | Main Workspace + Capsule | Spring Inspector)
            root = root
                .child(app_bar::render_app_bar(self, &palette, cx))
                .when(self.is_top_progress_active(), |r| {
                    r.child(
                        div()
                            .absolute()
                            .top(px(51.0))
                            .left_0()
                            .right_0()
                            .h(px(2.0))
                            .child(loading::render_top_progress_bar(
                                self.loading_anim_phase,
                                self.is_reduced_motion(),
                                &palette,
                                self.atmosphere_t,
                            )),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .flex()
                        .flex_row()
                        .overflow_hidden()
                        // Left Collapsible Editorial Rail (spring-animated 224 <-> 64px)
                        .child(rail::render_rail(self, &palette, cx))
                        // Center Main Workspace + Floating 68px Playback Capsule
                        .child(
                            div()
                                .flex_1()
                                .h_full()
                                .min_w_0()
                                .min_h_0()
                                .relative()
                                .flex()
                                .flex_col()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .flex_1()
                                        .w_full()
                                        .min_w_0()
                                        .min_h_0()
                                        .flex()
                                        .flex_col()
                                        .overflow_hidden()
                                        .pt(px(10.0 * (1.0 - route_enter)))
                                        .opacity(0.65 + 0.35 * route_enter)
                                        .child(match &self.route {
                                            ActiveRoute::Watch => views::watch::render_watch_view(
                                                self,
                                                content_width,
                                                &palette,
                                                cx,
                                            )
                                            .into_any_element(),
                                            ActiveRoute::Listen => {
                                                views::listen::render_listen_view(
                                                    self,
                                                    content_width,
                                                    &palette,
                                                    cx,
                                                )
                                                .into_any_element()
                                            }
                                            ActiveRoute::Stage => {
                                                views::stage::render_stage_view(
                                                    self, &palette, window, cx,
                                                )
                                                .into_any_element()
                                            }
                                            ActiveRoute::Library => {
                                                views::library::render_library_view(
                                                    self,
                                                    content_width,
                                                    &palette,
                                                    cx,
                                                )
                                                .into_any_element()
                                            }
                                            ActiveRoute::Channel(ch) => {
                                                let channel = ch.clone();
                                                views::channel::render_channel_view(
                                                    self,
                                                    &channel,
                                                    content_width,
                                                    &palette,
                                                    cx,
                                                )
                                                .into_any_element()
                                            }
                                        }),
                                )
                                // Floating Playback Capsule anchored 14px above workspace bottom
                                .child(
                                    div()
                                        .absolute()
                                        .bottom_0()
                                        .left_0()
                                        .right_0()
                                        .child(capsule::render_capsule(self, &palette, cx)),
                                ),
                        )
                        // Right Toggleable Inspector (spring-animated 0 <-> 340px)
                        .when(show_inspector, |row| {
                            row.child(inspector::render_inspector(self, &palette, cx))
                        }),
                );
        }

        // Refined Frosted Glass Status Toast (brief completion confirmations & real errors only, #414)
        if let Some(ref notice) = self.status_notice {
            root = root.child(loading::render_status_toast(
                notice,
                &palette,
                self.atmosphere_t,
                self.glass_t,
            ));
        }

        // Spring-Animated Modals & Popovers
        if self.account_popover_open {
            root = root.child(account_ui::render_account_popover(self, &palette, cx));
        }
        if let Some(sort_pop) = views::render_sort_popover(self, &palette, window, cx) {
            root = root.child(sort_pop);
        }
        if self.command_palette_open {
            root = root.child(command_palette::render_command_palette(
                self, &palette, window, cx,
            ));
        }
        if self.settings_open {
            root = root.child(settings_modal::render_settings_modal(self, &palette, cx));
        }
        if self.sign_in_modal_open {
            root = root.child(account_ui::render_sign_in_modal(self, &palette, cx));
        }
        if let Some(dl_modal) = command_palette::render_download_picker(self, &palette, cx) {
            root = root.child(dl_modal);
        }
        if let Some(pl_modal) = command_palette::render_playlist_picker(self, &palette, cx) {
            root = root.child(pl_modal);
        }
        if self.about_open {
            root = root.child(command_palette::render_about_modal(self, &palette, cx));
        }
        if let Some(upd_modal) = self
            .update_modal_open
            .then(|| update_modal::render_update_modal(self, &palette, cx))
            .flatten()
        {
            root = root.child(upd_modal);
        }
        if let Some(ctx_menu) = context_menu::render_context_menu(self, &palette, window, cx) {
            root = root.child(ctx_menu);
        }

        root
    }
}
