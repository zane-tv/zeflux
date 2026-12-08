use crate::icons::{render_icon, IconKind};
use crate::loading::render_capsule_play_ring;
use crate::marquee::{render_marquee, MarqueeConfig};
use crate::state::{ActiveRoute, ContextMenuOrigin, ZefluxAppShell};
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, img, point, prelude::*, px, quad, rgb, rgba, size, BorderStyle, BoxShadow, Bounds,
    Context, Corners, Edges, FontWeight, Hsla, MouseButton, MouseMoveEvent, ObjectFit, Pixels,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use zeflux_core::{model::format_duration, EcoRenderPolicy, PlaybackMode, RepeatMode, ZefluxPalette};
use zeflux_gpu::{
    paint_island_aura_and_rim, paint_mini_orb_with_phase, paint_vinyl_halo,
    paint_waveform_scrubber_with_duration,
};

/// Render the **Cinematic Split Dual-Island Playbar** (`#117`) anchored above the workspace bottom:
/// - **Left Island (`64px`):** Spinning Vinyl Disc (`44×44` circular mask + `paint_vinyl_halo` + center
///   spindle ring), Pause-Glide Marquee Title, Artist + Codec pill, and Crisp Hardware Vector Transport
///   (`Prev`, tactile `40px` beat-pulsing `Play/Pause`, `Next`). Right-click opens Custom GPUI Glass Context Menu.
/// - **Right Island (`64px`):** Generous Luminous Tactile Waveform Scrubber (Ember gradient, magnifier ripple,
///   playhead bloom, SponsorBlock markers & chapter hover tooltip) + 100% Hardware `PathBuilder` Vector Icons
///   (`Video ↔ Audio M`, `Visualizer V`, dynamic `Volume` + hover-knob slider, `PiP P`, `Inspector I`) with
///   Dual-Atmosphere `ZefluxTooltip` badges.
/// - **Synchronized Aura, Specular Rim & Cinema Auto-Fade Whisper Mode:** Both islands float with `12px`
///   open air between them, breathing sub-bass aura under-glow, specular glass top rim sweep, and smooth
///   Cinema Whisper auto-fade (`opacity -> 0.24` + bottom luminous progress hairline) after 3.0s idle.
pub fn render_capsule(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let duration_sec = shell.effective_duration_sec();
    let position_sec = shell.snapshot.position_sec;
    let progress = if duration_sec > 0.0 {
        (position_sec / duration_sec).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    let peaks = shell.effective_peaks();
    let chapters = shell
        .current_item
        .as_ref()
        .map(|i| i.chapters.clone())
        .unwrap_or_default();
    let sponsors = Arc::clone(&shell.sponsors);
    let metrics = shell.metrics;
    let pal_copy = *palette;
    let hover_prog = shell.scrubber_hover_progress;

    let thumb_img = shell
        .current_item
        .as_ref()
        .and_then(|i| shell.thumbnail_circle(i.thumbnail_url.as_deref()));

    let s = shell.strings();
    let title = shell
        .current_item
        .as_ref()
        .map(|i| i.title.clone())
        .unwrap_or_else(|| s.nothing_playing.to_string());
    let channel = shell
        .current_item
        .as_ref()
        .map(|i| crate::text::clean_clamp(&i.channel, 20))
        .unwrap_or_else(|| s.press_cmd_k.to_string());
    let marquee_animate = shell.should_animate_marquee(shell.capsule_title_hovered);
    let marquee_elapsed = shell.marquee_elapsed_sec();
    let marquee_speed = shell.settings.marquee_speed_px_sec;

    let badge = shell.current_item.as_ref().and_then(|item| {
        if shell.playing_offline_file {
            Some("OFFLINE".to_string())
        } else if shell.playback_mode == PlaybackMode::CinemaVideo {
            item.video_stream
                .as_ref()
                .or(item.audio_stream.as_ref())
                .map(|st| st.badge_label())
        } else {
            item.audio_stream.as_ref().map(|st| st.badge_label())
        }
    });

    // Hover tooltip timecode + active chapter name floating above the scrubber
    let hover_tooltip = hover_prog.and_then(|hp| {
        if duration_sec <= 0.0 {
            return None;
        }
        let t = (hp as f64) * duration_sec;
        let chapter_title = chapters
            .iter()
            .find(|c| t >= c.start_sec && t <= c.end_sec)
            .map(|c| c.title.as_str());
        Some(match chapter_title {
            Some(ch) => format!("{} · {}", format_duration(t), ch),
            None => format_duration(t),
        })
    });

    let scrub_bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let scrub_bounds_paint = Rc::clone(&scrub_bounds);
    let scrub_bounds_down = Rc::clone(&scrub_bounds);
    let scrub_bounds_move = Rc::clone(&scrub_bounds);

    let vol_bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let vol_bounds_paint = Rc::clone(&vol_bounds);
    let vol_bounds_down = Rc::clone(&vol_bounds);
    let vol_bounds_move = Rc::clone(&vol_bounds);

    let volume_pct = shell.snapshot.volume.clamp(0.0, 1.0);
    let is_playing = shell.snapshot.is_playing;
    let is_video = shell.playback_mode == PlaybackMode::CinemaVideo;
    let has_video = shell.snapshot.has_video;
    let pip_open = shell.pip_window.is_some();
    let inspector_open = shell.inspector_open;
    let volume_hovered = shell.volume_hovered || shell.volume_dragging;

    let orb_colors = [palette.spark_violet, palette.spark_rose, palette.spark_ember];
    let orb_energy = (metrics.rms * 0.8 + metrics.beat_pulse * 0.4).clamp(0.0, 1.0);
    let orb_phase = shell.shader_start.elapsed().as_secs_f32() * 0.6;
    let aura_rgb = shell.active_lighting_aura_rgb();
    let atmo_t = shell.atmosphere_t.clamp(0.0, 1.0);
    let glass_t = shell.glass_t.clamp(0.0, 1.0);
    let eco_suspended = shell.eco_policy == EcoRenderPolicy::Suspended0Fps;
    let shimmer_t = if is_playing && !eco_suspended {
        (shell.shader_start.elapsed().as_secs_f32() * 0.14).fract()
    } else {
        0.5
    };
    let shimmer_t_right = (shimmer_t + 0.38).fract();
    let vinyl_phase = shell.vinyl_angle_rad;
    let hud_opacity = shell.cinema_hud_spring.value.clamp(0.24, 1.0);
    let hud_sink_y = (1.0 - hud_opacity) * 7.0;
    let whisper_line_alpha = if hud_opacity < 0.78 && duration_sec > 0.0 {
        ((0.78 - hud_opacity) / 0.54).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // Tactile beat micro-pulse + 120Hz spring micro-press (`0.93 -> 1.0`) on the 40px Play/Pause centerpiece
    let beat_extra = if is_playing && !eco_suspended {
        (metrics.beat_pulse * 2.4).clamp(0.0, 2.4)
    } else {
        0.0
    };
    let press_scale = shell.play_press_spring.value.clamp(0.88, 1.05);
    let play_btn_size = (40.0 + beat_extra) * press_scale;

    let shadow_color: Hsla = if atmo_t > 0.5 {
        rgba(0x00000099).into()
    } else {
        rgba(0x1814101e).into()
    };

    // Optical-glass floating island fill (balanced translucent smoked glass in DarkGlass, crisp alabaster/obsidian otherwise)
    let island_bg = palette.capsule_glass_surface(atmo_t, glass_t);

    let vol_icon = if volume_pct <= 0.01 {
        IconKind::VolumeMuted
    } else if volume_pct < 0.55 {
        IconKind::VolumeLow
    } else {
        IconKind::VolumeHigh
    };
    let morph_tooltip = if is_video {
        s.tt_switch_to_audio
    } else {
        s.tt_switch_to_video
    };
    let viz_tooltip = format!("{}: {}", s.tt_visualizer, shell.visualizer_mode.label());
    let mute_tooltip = if volume_pct <= 0.01 {
        s.tt_unmute
    } else {
        s.tt_mute
    };
    let play_tooltip = if is_playing { s.tt_pause } else { s.tt_play };

    div()
        .id("zeflux-dual-island-dock")
        .w_full()
        .px(px(16.0))
        .pb(px(14.0))
        .relative()
        .flex()
        .flex_col()
        .items_center()
        .on_hover(cx.listener(|shell, over: &bool, _, cx| {
            if shell.capsule_hovered != *over {
                shell.capsule_hovered = *over;
                if *over {
                    shell.note_pointer_activity(cx);
                }
                cx.notify();
            }
        }))
        // Optional hover timecode/chapter pill floating directly above the scrubber
        .when_some(hover_tooltip, |col, tip| {
            col.child(
                div()
                    .mb(px(6.0))
                    .px(px(10.0))
                    .py(px(3.0))
                    .rounded_full()
                    .bg(palette.cta_fill)
                    .text_size(px(11.0))
                    .text_color(palette.cta_text)
                    .child(tip),
            )
        })
        // Split Dual-Island Horizontal Dock (`gap: 12px` open air between Left & Right Islands!)
        .child(
            div()
                .w_full()
                .max_w(px(940.0))
                .min_w_0()
                .mt(px(hud_sink_y))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .opacity(hud_opacity)
                // =============================================================
                // LEFT ISLAND: Spinning Acoustic Vinyl Disc + Title + Transport
                // =============================================================
                .child(
                    div()
                        .id("capsule-left-island")
                        .w(px(406.0))
                        .min_w(px(304.0))
                        .flex_shrink()
                        .h(px(64.0))
                        .p(px(1.0))
                        .relative()
                        .rounded_full()
                        .shadow(vec![BoxShadow {
                            color: shadow_color,
                            offset: point(px(0.0), px(10.0)),
                            blur_radius: px(26.0),
                            spread_radius: px(0.0),
                        }])
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |shell, ev: &gpui::MouseDownEvent, _, cx| {
                                if let Some(cur) = shell.current_item.clone() {
                                    cx.stop_propagation();
                                    let pos = (shell.snapshot.position_sec >= 1.0)
                                        .then_some(shell.snapshot.position_sec);
                                    shell.open_context_menu(
                                        cur,
                                        ev.position,
                                        ContextMenuOrigin::Capsule,
                                        pos,
                                        cx,
                                    );
                                }
                            }),
                        )
                        // Synchronized Sub-Bass Aura Under-Glow + 1px Optical Rim + Top Specular Sweep
                        .child(
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        if !eco_suspended {
                                            paint_island_aura_and_rim(
                                                window,
                                                bounds,
                                                px(32.0),
                                                aura_rgb,
                                                metrics.sub_bass,
                                                metrics.beat_pulse,
                                                shimmer_t,
                                                atmo_t,
                                                is_playing,
                                            );
                                        }
                                    },
                                )
                                .size_full(),
                            ),
                        )
                        // Frosted Glass Inner Body (`1px` inset so the optical rim & shimmer shine uncovered!)
                        .child(
                            div()
                                .size_full()
                                .px(px(10.0))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(island_bg)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                // Clickable Vinyl Disc + Title / Artist Anchor -> opens Stage
                                .child(
                                    div()
                                        .id("capsule-media-anchor")
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|shell, _, _, cx| {
                                            shell.navigate(ActiveRoute::Stage, cx);
                                        }))
                                        // Spinning 44×44 Circular Vinyl Platter + Breathing Vocal Halo
                                        .child(
                                            div()
                                                .w(px(46.0))
                                                .h(px(46.0))
                                                .flex_none()
                                                .relative()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                // Circular artwork disc (anti-aliased pixel mask -> ZERO square corners!)
                                                .child(
                                                    div()
                                                        .w(px(44.0))
                                                        .h(px(44.0))
                                                        .rounded_full()
                                                        .overflow_hidden()
                                                        .bg(palette.plate)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .relative()
                                                        .child(if let Some(image) = thumb_img {
                                                            img(image)
                                                                .size_full()
                                                                .rounded_full()
                                                                .object_fit(ObjectFit::Contain)
                                                                .into_any_element()
                                                        } else {
                                                            canvas(
                                                                |_, _, _| {},
                                                                move |bounds, _, window, _| {
                                                                    paint_mini_orb_with_phase(
                                                                        window, bounds, orb_colors,
                                                                        orb_energy, orb_phase,
                                                                    );
                                                                },
                                                            )
                                                            .w(px(36.0))
                                                            .h(px(36.0))
                                                            .into_any_element()
                                                        })
                                                        // Subtle tactile vinyl spindle ring at center
                                                        .when(shell.current_item.is_some(), |d| {
                                                            d.child(
                                                                div()
                                                                    .absolute()
                                                                    .w(px(10.0))
                                                                    .h(px(10.0))
                                                                    .rounded_full()
                                                                    .bg(rgba(0x0b0a0988))
                                                                    .border_1()
                                                                    .border_color(rgba(0xffffff38))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .child(
                                                                        div()
                                                                            .w(px(3.5))
                                                                            .h(px(3.5))
                                                                            .rounded_full()
                                                                            .bg(rgba(0xf7f5f2cc)),
                                                                    ),
                                                            )
                                                        }),
                                                )
                                                // Luminous Acoustic Halo Ring + Orbiting Specular Vinyl Glint
                                                .child(
                                                    div().absolute().inset(px(1.0)).child(
                                                        canvas(
                                                            |_, _, _| {},
                                                            move |bounds, _, window, _| {
                                                                paint_vinyl_halo(
                                                                    window,
                                                                    bounds,
                                                                    metrics.vocal,
                                                                    metrics.rms,
                                                                    metrics.beat_pulse,
                                                                    aura_rgb,
                                                                    vinyl_phase,
                                                                    is_playing,
                                                                );
                                                            },
                                                        )
                                                        .size_full(),
                                                    ),
                                                ),
                                        )
                                        // Title (Transparent Pause-Glide Marquee) + Artist & Compact Codec Pill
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
                                                        .id("capsule-title-marquee")
                                                        .w_full()
                                                        .min_w_0()
                                                        .on_hover(cx.listener(
                                                            |shell, over: &bool, _, cx| {
                                                                if shell.capsule_title_hovered
                                                                    != *over
                                                                {
                                                                    shell.capsule_title_hovered =
                                                                        *over;
                                                                    cx.notify();
                                                                }
                                                            },
                                                        ))
                                                        .child(render_marquee(MarqueeConfig {
                                                            text: title,
                                                            font_size: px(13.0),
                                                            line_height: px(18.0),
                                                            font_weight: FontWeight::MEDIUM,
                                                            color: palette.text_primary,
                                                            fade_bg: rgba(0x00000000).into(),
                                                            centered_when_fits: false,
                                                            animate: marquee_animate,
                                                            elapsed_sec: marquee_elapsed,
                                                            speed_px_sec: marquee_speed,
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(5.0))
                                                        .overflow_hidden()
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .line_clamp(1)
                                                                .text_size(px(11.5))
                                                                .text_color(palette.text_muted)
                                                                .child(channel),
                                                        )
                                                        .when_some(badge, |r, b| {
                                                            r.child(
                                                                div()
                                                                    .flex_none()
                                                                    .px(px(5.0))
                                                                    .py(px(1.0))
                                                                    .rounded(px(4.0))
                                                                    .bg(palette.plate)
                                                                    .text_size(px(9.0))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(palette.text_muted)
                                                                    .whitespace_nowrap()
                                                                    .child(b),
                                                            )
                                                        }),
                                                ),
                                        ),
                                )
                                // Crisp Hardware Vector Transport Cluster (Shuffle · Prev · Play-Pause · Next · Repeat)
                                .child({
                                    let shuffle_on = shell.shuffle_enabled;
                                    let repeat_mode = shell.repeat_mode;
                                    let shuffle_tip = if shuffle_on {
                                        s.tt_shuffle_on
                                    } else {
                                        s.tt_shuffle_off
                                    };
                                    let repeat_tip = match repeat_mode {
                                        RepeatMode::Off => s.tt_repeat_off,
                                        RepeatMode::All => s.tt_repeat_all,
                                        RepeatMode::One => s.tt_repeat_one,
                                    };
                                    div()
                                        .flex_none()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .id("capsule-shuffle")
                                                .w(px(26.0))
                                                .h(px(26.0))
                                                .relative()
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|st| st.bg(palette.plate))
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(
                                                        shuffle_tip,
                                                        Some("S"),
                                                        pal_copy,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    shell.toggle_shuffle(cx);
                                                }))
                                                .child(render_icon(
                                                    IconKind::Shuffle,
                                                    px(12.5),
                                                    if shuffle_on {
                                                        palette.spark_violet
                                                    } else {
                                                        palette.text_tertiary
                                                    },
                                                ))
                                                .when(shuffle_on, |b| {
                                                    b.child(
                                                        div()
                                                            .absolute()
                                                            .bottom(px(1.5))
                                                            .w(px(3.5))
                                                            .h(px(3.5))
                                                            .rounded_full()
                                                            .bg(palette.spark_violet),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .id("capsule-prev")
                                                .w(px(26.0))
                                                .h(px(26.0))
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|st| st.bg(palette.plate))
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(
                                                        s.tt_previous,
                                                        None,
                                                        pal_copy,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    shell.play_prev(cx);
                                                }))
                                                .child(render_icon(
                                                    IconKind::Prev,
                                                    px(13.0),
                                                    palette.text_secondary,
                                                )),
                                        )
                                        .child({
                                            let play_loading = shell.current_item.is_some()
                                                && (shell.is_resolving_stream
                                                    || shell.snapshot.state
                                                        == zeflux_media::PlaybackState::Buffering);
                                            let loading_phase = shell.loading_anim_phase;
                                            let reduced_motion = shell.is_reduced_motion();
                                            let ring_color = if shell.atmosphere_t > 0.45 {
                                                palette.spark_violet
                                            } else {
                                                palette.text_primary
                                            };
                                            div()
                                                .w(px(44.0))
                                                .h(px(44.0))
                                                .relative()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .when(play_loading, |wrap| {
                                                    wrap.child(render_capsule_play_ring(
                                                        loading_phase,
                                                        reduced_motion,
                                                        ring_color,
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .id("capsule-play-pause")
                                                        .w(px(play_btn_size))
                                                        .h(px(play_btn_size))
                                                        .rounded_full()
                                                        .bg(palette.cta_fill)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .tooltip(move |_, cx| {
                                                            zeflux_tooltip(
                                                                play_tooltip,
                                                                Some("Space"),
                                                                pal_copy,
                                                                cx,
                                                            )
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|shell, _, _, cx| {
                                                                shell.press_play_button(true, cx);
                                                            }),
                                                        )
                                                        .on_hover(cx.listener(
                                                            |shell, over: &bool, _, cx| {
                                                                if !*over {
                                                                    shell.press_play_button(
                                                                        false, cx,
                                                                    );
                                                                }
                                                            },
                                                        ))
                                                        .on_click(cx.listener(|shell, _, _, cx| {
                                                            shell.press_play_button(false, cx);
                                                            shell.toggle_play_pause(cx);
                                                        }))
                                                        .child(render_icon(
                                                            if is_playing {
                                                                IconKind::Pause
                                                            } else {
                                                                IconKind::Play
                                                            },
                                                            px(15.0),
                                                            palette.cta_text,
                                                        )),
                                                )
                                        })
                                        .child(
                                            div()
                                                .id("capsule-next")
                                                .w(px(26.0))
                                                .h(px(26.0))
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|st| st.bg(palette.plate))
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(s.tt_next, None, pal_copy, cx)
                                                })
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    shell.play_next(cx);
                                                }))
                                                .child(render_icon(
                                                    IconKind::Next,
                                                    px(13.0),
                                                    palette.text_secondary,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id("capsule-repeat")
                                                .w(px(26.0))
                                                .h(px(26.0))
                                                .relative()
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|st| st.bg(palette.plate))
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(
                                                        repeat_tip,
                                                        Some("R"),
                                                        pal_copy,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    shell.cycle_repeat_mode(cx);
                                                }))
                                                .child(render_icon(
                                                    IconKind::Loop,
                                                    px(12.5),
                                                    if repeat_mode.is_active() {
                                                        palette.spark_violet
                                                    } else {
                                                        palette.text_tertiary
                                                    },
                                                ))
                                                .when(repeat_mode == RepeatMode::One, |b| {
                                                    b.child(
                                                        div()
                                                            .absolute()
                                                            .top(px(1.0))
                                                            .right(px(1.5))
                                                            .w(px(10.0))
                                                            .h(px(10.0))
                                                            .rounded_full()
                                                            .bg(palette.spark_violet)
                                                            .text_size(px(7.5))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(rgba(0xffffffff))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .child("1"),
                                                    )
                                                })
                                                .when(repeat_mode.is_active(), |b| {
                                                    b.child(
                                                        div()
                                                            .absolute()
                                                            .bottom(px(1.5))
                                                            .w(px(3.5))
                                                            .h(px(3.5))
                                                            .rounded_full()
                                                            .bg(palette.spark_violet),
                                                    )
                                                }),
                                        )
                                }),
                        ),
                )
                // =============================================================
                // RIGHT ISLAND: Luminous Waveform + 100% Hardware Vector Icons
                // =============================================================
                .child(
                    div()
                        .id("capsule-right-island")
                        .flex_1()
                        .min_w(px(300.0))
                        .h(px(64.0))
                        .p(px(1.0))
                        .relative()
                        .rounded_full()
                        .shadow(vec![BoxShadow {
                            color: shadow_color,
                            offset: point(px(0.0), px(10.0)),
                            blur_radius: px(26.0),
                            spread_radius: px(0.0),
                        }])
                        // Synchronized Sub-Bass Aura Under-Glow + 1px Optical Rim + Top Specular Sweep
                        .child(
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        if !eco_suspended {
                                            paint_island_aura_and_rim(
                                                window,
                                                bounds,
                                                px(32.0),
                                                aura_rgb,
                                                metrics.sub_bass,
                                                metrics.beat_pulse,
                                                shimmer_t_right,
                                                atmo_t,
                                                is_playing,
                                            );
                                        }
                                    },
                                )
                                .size_full(),
                            ),
                        )
                        // Frosted Glass Inner Body
                        .child(
                            div()
                                .size_full()
                                .px(px(14.0))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(island_bg)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                // Wide Luminous Tactile Waveform Scrubber flanked by tabular timestamps
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(116.0))
                                        .overflow_hidden()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(7.0))
                                        .child(
                                            div()
                                                .min_w(px(34.0))
                                                .flex_none()
                                                .whitespace_nowrap()
                                                .text_right()
                                                .text_size(px(11.0))
                                                .text_color(palette.text_muted)
                                                .child(format_duration(position_sec)),
                                        )
                                        .child(
                                            div()
                                                .id("capsule-waveform-hit")
                                                .flex_1()
                                                .min_w(px(64.0))
                                                .h(px(44.0))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(
                                                        move |shell,
                                                              ev: &gpui::MouseDownEvent,
                                                              _,
                                                              cx| {
                                                            let b = scrub_bounds_down.get();
                                                            let w = f32::from(b.size.width);
                                                            if w > 4.0 {
                                                                let frac = ((f32::from(
                                                                    ev.position.x,
                                                                ) - f32::from(b.origin.x))
                                                                    / w)
                                                                    .clamp(0.0, 1.0);
                                                                shell.scrubber_dragging = true;
                                                                let dur =
                                                                    shell.effective_duration_sec();
                                                                if dur > 0.0 {
                                                                    shell.seek_to(
                                                                        dur * frac as f64,
                                                                        cx,
                                                                    );
                                                                }
                                                            }
                                                        },
                                                    ),
                                                )
                                                .on_mouse_move(cx.listener(
                                                    move |shell, ev: &MouseMoveEvent, _, cx| {
                                                        let b = scrub_bounds_move.get();
                                                        let w = f32::from(b.size.width);
                                                        if w > 4.0 {
                                                            let frac = ((f32::from(ev.position.x)
                                                                - f32::from(b.origin.x))
                                                                / w)
                                                                .clamp(0.0, 1.0);
                                                            shell.scrubber_hover_progress =
                                                                Some(frac);
                                                            if shell.scrubber_dragging
                                                                && ev.dragging()
                                                            {
                                                                let dur =
                                                                    shell.effective_duration_sec();
                                                                if dur > 0.0 {
                                                                    shell.seek_to(
                                                                        dur * frac as f64,
                                                                        cx,
                                                                    );
                                                                }
                                                            } else if shell.scrubber_dragging {
                                                                shell.scrubber_dragging = false;
                                                            }
                                                            cx.notify();
                                                        }
                                                    },
                                                ))
                                                .on_hover(cx.listener(|shell, over: &bool, _, cx| {
                                                    if !*over {
                                                        shell.scrubber_hover_progress = None;
                                                        shell.scrubber_dragging = false;
                                                        cx.notify();
                                                    }
                                                }))
                                                .child(
                                                    canvas(
                                                        |_, _, _| {},
                                                        move |bounds, _, window, _| {
                                                            scrub_bounds_paint.set(bounds);
                                                            let dur_opt = (duration_sec > 0.0)
                                                                .then_some(duration_sec);
                                                            paint_waveform_scrubber_with_duration(
                                                                window,
                                                                bounds,
                                                                &peaks,
                                                                progress,
                                                                hover_prog,
                                                                &chapters,
                                                                &sponsors,
                                                                dur_opt,
                                                                &metrics,
                                                                &pal_copy,
                                                            );
                                                        },
                                                    )
                                                    .w_full()
                                                    .h(px(36.0)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .min_w(px(36.0))
                                                .flex_none()
                                                .whitespace_nowrap()
                                                .text_size(px(11.0))
                                                .text_color(palette.text_muted)
                                                .child(format_duration(duration_sec)),
                                        ),
                                )
                                // Subtle vertical hairline separator
                                .child(
                                    div()
                                        .w(px(1.0))
                                        .h(px(20.0))
                                        .flex_none()
                                        .bg(palette.border_hairline),
                                )
                                // 100% Hardware PathBuilder Vector Icon Cluster (ZERO raw text!)
                                .child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        // Video <-> Audio Morph (M)
                                        .child(
                                            div()
                                                .id("capsule-morph-btn")
                                                .w(px(30.0))
                                                .h(px(30.0))
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .opacity(if has_video || !is_video {
                                                    1.0
                                                } else {
                                                    0.45
                                                })
                                                .hover(|st| st.bg(palette.plate))
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(
                                                        morph_tooltip,
                                                        Some("M"),
                                                        pal_copy,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    shell.morph_playback_mode(cx);
                                                }))
                                                .child(render_icon(
                                                    if is_video {
                                                        IconKind::CinemaLens
                                                    } else {
                                                        IconKind::AudioWave
                                                    },
                                                    px(15.5),
                                                    palette.text_primary,
                                                )),
                                        )
                                        // Visualizer Cycle (V)
                                        .child(
                                            div()
                                                .id("capsule-viz-btn")
                                                .w(px(30.0))
                                                .h(px(30.0))
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|st| st.bg(palette.plate))
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(
                                                        viz_tooltip.clone(),
                                                        Some("V"),
                                                        pal_copy,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    shell.cycle_visualizer(cx);
                                                }))
                                                .child(render_icon(
                                                    IconKind::VisualizerSpark,
                                                    px(15.0),
                                                    palette.text_secondary,
                                                )),
                                        )
                                        // Dynamic Volume Speaker Icon (0/1/2 arcs) + Hover-Knob Slider
                                        .child(
                                            div()
                                                .id("capsule-volume-cluster")
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.0))
                                                .on_hover(cx.listener(|shell, over: &bool, _, cx| {
                                                    if shell.volume_hovered != *over {
                                                        shell.volume_hovered = *over;
                                                        if !*over {
                                                            shell.volume_dragging = false;
                                                        }
                                                        cx.notify();
                                                    }
                                                }))
                                                .child(
                                                    div()
                                                        .id("capsule-mute-btn")
                                                        .w(px(28.0))
                                                        .h(px(28.0))
                                                        .rounded_full()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .hover(|st| st.bg(palette.plate))
                                                        .tooltip(move |_, cx| {
                                                            zeflux_tooltip(
                                                                mute_tooltip,
                                                                None,
                                                                pal_copy,
                                                                cx,
                                                            )
                                                        })
                                                        .on_click(cx.listener(
                                                            |shell, _, _, cx| {
                                                                shell.toggle_mute_volume(cx);
                                                            },
                                                        ))
                                                        .child(render_icon(
                                                            vol_icon,
                                                            px(15.0),
                                                            palette.text_secondary,
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .id("capsule-volume-track")
                                                        .w(px(52.0))
                                                        .h(px(24.0))
                                                        .flex()
                                                        .items_center()
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(
                                                                move |shell,
                                                                      ev: &gpui::MouseDownEvent,
                                                                      _,
                                                                      cx| {
                                                                    let b = vol_bounds_down.get();
                                                                    let w = f32::from(b.size.width);
                                                                    if w > 4.0 {
                                                                        let frac = ((f32::from(
                                                                            ev.position.x,
                                                                        ) - f32::from(b.origin.x))
                                                                            / w)
                                                                            .clamp(0.0, 1.0);
                                                                        shell.volume_dragging =
                                                                            true;
                                                                        shell.set_volume(frac, cx);
                                                                    }
                                                                },
                                                            ),
                                                        )
                                                        .on_mouse_move(cx.listener(
                                                            move |shell,
                                                                  ev: &MouseMoveEvent,
                                                                  _,
                                                                  cx| {
                                                                if shell.volume_dragging
                                                                    && ev.dragging()
                                                                {
                                                                    let b = vol_bounds_move.get();
                                                                    let w = f32::from(b.size.width);
                                                                    if w > 4.0 {
                                                                        let frac = ((f32::from(
                                                                            ev.position.x,
                                                                        ) - f32::from(b.origin.x))
                                                                            / w)
                                                                            .clamp(0.0, 1.0);
                                                                        shell.set_volume(frac, cx);
                                                                    }
                                                                } else if shell.volume_dragging {
                                                                    shell.volume_dragging = false;
                                                                }
                                                            },
                                                        ))
                                                        .child(
                                                            canvas(
                                                                |_, _, _| {},
                                                                move |bounds, _, window, _| {
                                                                    vol_bounds_paint.set(bounds);
                                                                    let w =
                                                                        f32::from(bounds.size.width);
                                                                    let cy = f32::from(
                                                                        bounds.origin.y,
                                                                    ) + f32::from(
                                                                        bounds.size.height,
                                                                    ) * 0.5;
                                                                    let ox =
                                                                        f32::from(bounds.origin.x);
                                                                    let track_h =
                                                                        if volume_hovered {
                                                                            3.5
                                                                        } else {
                                                                            3.0
                                                                        };
                                                                    // Base track
                                                                    window.paint_quad(quad(
                                                                        Bounds::new(
                                                                            point(
                                                                                px(ox),
                                                                                px(cy
                                                                                    - track_h
                                                                                        * 0.5),
                                                                            ),
                                                                            size(
                                                                                px(w),
                                                                                px(track_h),
                                                                            ),
                                                                        ),
                                                                        Corners::all(px(
                                                                            track_h * 0.5
                                                                        )),
                                                                        pal_copy.border_strong,
                                                                        Edges::all(px(0.0)),
                                                                        pal_copy.border_strong,
                                                                        BorderStyle::Solid,
                                                                    ));
                                                                    // Filled level
                                                                    let fill_w =
                                                                        (w * volume_pct).max(2.0);
                                                                    window.paint_quad(quad(
                                                                        Bounds::new(
                                                                            point(
                                                                                px(ox),
                                                                                px(cy
                                                                                    - track_h
                                                                                        * 0.5),
                                                                            ),
                                                                            size(
                                                                                px(fill_w),
                                                                                px(track_h),
                                                                            ),
                                                                        ),
                                                                        Corners::all(px(
                                                                            track_h * 0.5
                                                                        )),
                                                                        pal_copy.text_primary,
                                                                        Edges::all(px(0.0)),
                                                                        pal_copy.text_primary,
                                                                        BorderStyle::Solid,
                                                                    ));
                                                                    // Crisp hover-knob thumb
                                                                    if volume_hovered {
                                                                        let knob_r = 4.5_f32;
                                                                        let kx = (ox + fill_w)
                                                                            .clamp(
                                                                                ox + knob_r,
                                                                                ox + w - knob_r,
                                                                            );
                                                                        window.paint_quad(quad(
                                                                            Bounds::new(
                                                                                point(
                                                                                    px(kx - knob_r),
                                                                                    px(cy - knob_r),
                                                                                ),
                                                                                size(
                                                                                    px(knob_r
                                                                                        * 2.0),
                                                                                    px(knob_r
                                                                                        * 2.0),
                                                                                ),
                                                                            ),
                                                                            Corners::all(px(
                                                                                knob_r,
                                                                            )),
                                                                            pal_copy.text_primary,
                                                                            Edges::all(px(1.0)),
                                                                            pal_copy.canvas,
                                                                            BorderStyle::Solid,
                                                                        ));
                                                                    }
                                                                },
                                                            )
                                                            .w_full()
                                                            .h(px(18.0)),
                                                        ),
                                                ),
                                        )
                                        // Picture-in-Picture (P)
                                        .child(
                                            div()
                                                .id("capsule-pip-btn")
                                                .w(px(30.0))
                                                .h(px(30.0))
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .bg(if pip_open {
                                                    palette.cta_fill
                                                } else {
                                                    rgba(0x00000000).into()
                                                })
                                                .hover(|st| {
                                                    if pip_open {
                                                        st
                                                    } else {
                                                        st.bg(palette.plate)
                                                    }
                                                })
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(
                                                        s.tt_pip_full,
                                                        Some("P"),
                                                        pal_copy,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    shell.toggle_pip_window(cx);
                                                }))
                                                .child(render_icon(
                                                    IconKind::Pip,
                                                    px(15.0),
                                                    if pip_open {
                                                        palette.cta_text
                                                    } else {
                                                        palette.text_secondary
                                                    },
                                                )),
                                        )
                                        // Inspector Drawer (I)
                                        .child(
                                            div()
                                                .id("capsule-inspector-btn")
                                                .w(px(30.0))
                                                .h(px(30.0))
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .bg(if inspector_open {
                                                    palette.cta_fill
                                                } else {
                                                    rgba(0x00000000).into()
                                                })
                                                .hover(|st| {
                                                    if inspector_open {
                                                        st
                                                    } else {
                                                        st.bg(palette.plate)
                                                    }
                                                })
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(
                                                        s.tt_inspector_full,
                                                        Some("I"),
                                                        pal_copy,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    shell.toggle_inspector(cx);
                                                }))
                                                .child(render_icon(
                                                    if inspector_open {
                                                        IconKind::InspectorFilled
                                                    } else {
                                                        IconKind::Inspector
                                                    },
                                                    px(15.0),
                                                    if inspector_open {
                                                        palette.cta_text
                                                    } else {
                                                        palette.text_secondary
                                                    },
                                                )),
                                        ),
                                ),
                        ),
                ),
        )
        // Whisper-thin luminous progress line visible along bottom when Cinema Auto-Fade Whisper Mode engages
        .when(whisper_line_alpha > 0.02, |col| {
            col.child(
                div()
                    .absolute()
                    .bottom(px(4.0))
                    .w_full()
                    .max_w(px(680.0))
                    .h(px(2.0))
                    .rounded_full()
                    .bg(rgba(0xffffff26))
                    .opacity(whisper_line_alpha)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(progress))
                            .rounded_full()
                            .bg(rgb(0xff4704)),
                    ),
            )
        })
}
