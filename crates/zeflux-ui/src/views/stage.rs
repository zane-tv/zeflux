use crate::icons::{render_icon, IconKind};
use crate::loading::{render_liquid_arc_spinner, render_stage_loading_backdrop};
use crate::marquee::{render_marquee, MarqueeConfig};
use crate::motion::ease_out_cubic;
use crate::state::{ActiveRoute, VideoHudMenu, VideoHudRippleKind, ZefluxAppShell};
use crate::text::clean_clamp;
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, img, point, prelude::*, px, quad, rgb, rgba, size, transparent_black, BorderStyle,
    Bounds, BoxShadow, ContentMask, Context, Corners, Edges, FontWeight, Hsla, MouseButton,
    MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, Rgba, SharedString, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use zeflux_core::{
    model::format_duration, PlaybackMode, RepeatMode, VideoQuality, VisualizerMode, ZefluxPalette,
};
use zeflux_gpu::{
    paint_glass_panel_rim, paint_mini_orb_with_phase, paint_pulse_visualizer, paint_shader_image,
    paint_vinyl_halo, paint_waveform_scrubber_with_duration,
};

/// Compute exact uncropped natural aspect-ratio bounds (`contain` / Fit) centered inside `container`
/// so Cinema Video displays 100% of its `16:9` (or portrait) picture with zero edge cropping.
fn fit_aspect_bounds(container: Bounds<Pixels>, img_w: f32, img_h: f32) -> Bounds<Pixels> {
    let cw = f32::from(container.size.width).max(1.0);
    let ch = f32::from(container.size.height).max(1.0);
    if img_w <= 0.0 || img_h <= 0.0 {
        return container;
    }
    let scale = (cw / img_w).min(ch / img_h);
    let dw = (img_w * scale).round();
    let dh = (img_h * scale).round();
    let ox = f32::from(container.origin.x) + (cw - dw) * 0.5;
    let oy = f32::from(container.origin.y) + (ch - dh) * 0.5;
    Bounds::new(point(px(ox), px(oy)), size(px(dw), px(dh)))
}

/// Compute edge-to-edge aspect-preserved cover bounds (`Fill` mode) centered inside `container`
/// for zero distortion when the user toggles Aspect Fill on the On-Video HUD (#176).
fn fill_aspect_bounds(container: Bounds<Pixels>, img_w: f32, img_h: f32) -> Bounds<Pixels> {
    let cw = f32::from(container.size.width).max(1.0);
    let ch = f32::from(container.size.height).max(1.0);
    if img_w <= 0.0 || img_h <= 0.0 {
        return container;
    }
    let scale = (cw / img_w).max(ch / img_h);
    let dw = (img_w * scale).round();
    let dh = (img_h * scale).round();
    let ox = f32::from(container.origin.x) + (cw - dw) * 0.5;
    let oy = f32::from(container.origin.y) + (ch - dh) * 0.5;
    Bounds::new(point(px(ox), px(oy)), size(px(dw), px(dh)))
}

/// Paint a feathered Ambient Cinema Aura glowing organically behind the uncropped video edges
/// with zero outer container box or hard border.
fn paint_ambient_video_aura(
    window: &mut gpui::Window,
    video_bounds: Bounds<Pixels>,
    corner_radius: Pixels,
    aura_rgb: [f32; 3],
    atmosphere_t: f32,
) {
    let ox = f32::from(video_bounds.origin.x);
    let oy = f32::from(video_bounds.origin.y);
    let bw = f32::from(video_bounds.size.width);
    let bh = f32::from(video_bounds.size.height);
    if bw <= 8.0 || bh <= 8.0 {
        return;
    }
    let r = f32::from(corner_radius);
    let atm = atmosphere_t.clamp(0.0, 1.0);
    // Subtle luminous presence in Editorial Light, deeper cinema aura in Obsidian Cinema
    let intensity = 0.22 + 0.78 * atm;
    let rings: [(f32, f32); 4] = [
        (54.0, 0.045),
        (32.0, 0.075),
        (16.0, 0.115),
        (6.0, 0.155),
    ];
    for (expand, weight) in rings {
        let a = (weight * intensity).clamp(0.0, 0.22);
        let col: Hsla = Rgba {
            r: aura_rgb[0].clamp(0.0, 1.0),
            g: aura_rgb[1].clamp(0.0, 1.0),
            b: aura_rgb[2].clamp(0.0, 1.0),
            a,
        }
        .into();
        let glow_bounds = Bounds::new(
            point(px(ox - expand), px(oy - expand * 0.85)),
            size(px(bw + expand * 2.0), px(bh + expand * 1.7)),
        );
        window.paint_quad(quad(
            glow_bounds,
            Corners::all(px(r + expand * 0.65)),
            col,
            Edges::all(px(0.0)),
            col,
            BorderStyle::Solid,
        ));
    }
}

/// Render the Unified Seamless Stage (Cinema Video <-> Audio Studio morph).
pub fn render_stage_view(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    window: &Window,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let is_video = shell.playback_mode == PlaybackMode::CinemaVideo;
    let has_video = shell.snapshot.has_video || shell.is_resolving_stream;
    let current = shell.current_item.clone();

    let Some(item) = current else {
        return div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.0))
            .pb(px(96.0))
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(FontWeight::LIGHT)
                    .text_color(palette.text_primary)
                    .child(s.nothing_on_stage),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(10.0))
                    .child(
                        div()
                            .id("stage-empty-watch")
                            .h(px(36.0))
                            .px(px(18.0))
                            .rounded_full()
                            .bg(palette.cta_fill)
                            .text_color(palette.cta_text)
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.navigate(ActiveRoute::Watch, cx);
                            }))
                            .child("Watch"),
                    )
                    .child(
                        div()
                            .id("stage-empty-listen")
                            .h(px(36.0))
                            .px(px(18.0))
                            .rounded_full()
                            .border_1()
                            .border_color(palette.border_strong)
                            .text_color(palette.text_primary)
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.plate))
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.navigate(ActiveRoute::Listen, cx);
                            }))
                            .child("Listen"),
                    )
                    .child(
                        div()
                            .id("stage-empty-local")
                            .h(px(36.0))
                            .px(px(18.0))
                            .rounded_full()
                            .border_1()
                            .border_color(palette.border_strong)
                            .text_color(palette.text_primary)
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.plate))
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.open_local_file_dialog(cx);
                            }))
                            .child("Open File"),
                    ),
            )
            .into_any_element();
    };

    let is_subbed = shell.is_item_channel_subscribed(&item);
    let is_liked = item
        .source
        .youtube_id()
        .is_some_and(|vid| shell.liked_video_ids.contains(vid));
    let item_dl = item.clone();
    let item_sub = item.clone();
    let item_pl = item.clone();
    let item_like = item.clone();
    let item_radio = item.clone();

    let top_controls = render_stage_top_controls(
        shell,
        &item,
        is_video,
        has_video,
        is_subbed,
        is_liked,
        item_dl,
        item_sub,
        item_pl,
        item_like,
        item_radio,
        palette,
        cx,
    );

    if is_video {
        // 100% borderless, full-bleed edge-to-edge Cinema Video Stage (#99, #176, #217)
        render_cinema_video_stage(shell, &item, top_controls, palette, window, false, cx)
            .into_any_element()
    } else {
        // 100% borderless, full-bleed edge-to-edge Audio Studio (#75)
        render_audio_studio_stage(shell, &item, top_controls, palette, cx).into_any_element()
    }
}

/// True Video-Only Fullscreen View (#217): renders ONLY the edge-to-edge video canvas on pure `#000000`
/// with the On-Video Hover Glass HUD (built-in timeline scrubber, elapsed/duration, mute toggle, and
/// Exit Fullscreen) — completely hiding Top Bar, Sidebar, Inspector, and Bottom Floating Playbar!
pub fn render_fullscreen_video_view(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    window: &Window,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let Some(item) = shell.current_item.clone() else {
        return div().size_full().bg(rgb(0x000000)).into_any_element();
    };
    render_cinema_video_stage(shell, &item, div(), palette, window, true, cx).into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_stage_top_controls(
    shell: &ZefluxAppShell,
    item: &zeflux_core::MediaItem,
    is_video: bool,
    has_video: bool,
    is_subbed: bool,
    is_liked: bool,
    item_dl: zeflux_core::MediaItem,
    item_sub: zeflux_core::MediaItem,
    item_pl: zeflux_core::MediaItem,
    item_like: zeflux_core::MediaItem,
    item_radio: zeflux_core::MediaItem,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let mode_slot = shell.stage_mode_spring.value.clamp(0.0, 1.0);
    let viz_slot = shell.stage_viz_spring.value.clamp(0.0, 4.0);
    let thumb_fill = palette.cta_fill;
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
                // Left: Video / Audio Morph Switch (M) with 120Hz Liquid Spring Sliding Thumb (#158)
                .child(
                    div()
                        .relative()
                        .w(px(124.0))
                        .h(px(32.0))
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
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let pad = 3.0_f32;
                                        let gap = 2.0_f32;
                                        let inner_w =
                                            (f32::from(bounds.size.width) - pad * 2.0).max(20.0);
                                        let slot_w = (inner_w - gap) * 0.5;
                                        let tx = f32::from(bounds.origin.x)
                                            + pad
                                            + mode_slot * (slot_w + gap);
                                        let ty = f32::from(bounds.origin.y) + 3.0;
                                        window.paint_quad(quad(
                                            Bounds::new(
                                                point(px(tx), px(ty)),
                                                size(px(slot_w), px(26.0)),
                                            ),
                                            Corners::all(px(13.0)),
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
                        .child(
                            div()
                                .id("stage-mode-video")
                                .flex_1()
                                .h(px(26.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .opacity(if has_video { 1.0 } else { 0.45 })
                                .text_color(if is_video {
                                    palette.cta_text
                                } else {
                                    palette.text_secondary
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.set_playback_mode(PlaybackMode::CinemaVideo, cx);
                                }))
                                .child("Video"),
                        )
                        .child(
                            div()
                                .id("stage-mode-audio")
                                .flex_1()
                                .h(px(26.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(if !is_video {
                                    palette.cta_text
                                } else {
                                    palette.text_secondary
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.set_playback_mode(PlaybackMode::AudioStudio, cx);
                                }))
                                .child("Audio"),
                        ),
                )
                // Center: Visualizer Scene Selector (Orb / Silk / Aurora / Pulse / Lyrics) with 120Hz Sliding Thumb (#158, #162)
                .child(if !is_video {
                    let viz_count = VisualizerMode::ALL.len() as f32;
                    div()
                        .relative()
                        .w(px(310.0))
                        .h(px(32.0))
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
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let pad = 3.0_f32;
                                        let gap = 2.0_f32;
                                        let inner_w =
                                            (f32::from(bounds.size.width) - pad * 2.0).max(20.0);
                                        let slot_w =
                                            (inner_w - gap * (viz_count - 1.0)) / viz_count;
                                        let tx = f32::from(bounds.origin.x)
                                            + pad
                                            + viz_slot * (slot_w + gap);
                                        let ty = f32::from(bounds.origin.y) + 3.0;
                                        window.paint_quad(quad(
                                            Bounds::new(
                                                point(px(tx), px(ty)),
                                                size(px(slot_w), px(26.0)),
                                            ),
                                            Corners::all(px(13.0)),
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
                        .children(VisualizerMode::ALL.into_iter().map(|mode| {
                            let active = shell.visualizer_mode == mode;
                            div()
                                .id(SharedString::from(format!("stage-viz-{}", mode.label())))
                                .flex_1()
                                .h(px(26.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(if active {
                                    palette.cta_text
                                } else {
                                    palette.text_secondary
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.set_visualizer_mode(mode, cx);
                                }))
                                .child(mode.label())
                        }))
                        .into_any_element()
                } else {
                    div().into_any_element()
                })
                // Right: Cohesive Frosted Pill Group of 6 Crisp PathBuilder Vector Icons with ZefluxTooltip (#109, #118)
                .child({
                    let pal = *palette;
                    div()
                        .h(px(36.0))
                        .p(px(2.0))
                        .rounded_full()
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .when(item.source.is_youtube(), |r| {
                            let tip_like = if is_liked { s.liked } else { s.like };
                            let tip_sub = if is_subbed { s.subscribed } else { s.subscribe };
                            r.child(
                                div()
                                    .id("stage-radio-btn")
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .tooltip(move |_, cx| {
                                        zeflux_tooltip(s.start_radio, None, pal, cx)
                                    })
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.start_radio_for_item(&item_radio, cx);
                                    }))
                                    .child(render_icon(
                                        IconKind::Radio,
                                        px(15.0),
                                        palette.text_secondary,
                                    )),
                            )
                            .child(
                                div()
                                    .id("stage-like-btn")
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .bg(if is_liked {
                                        palette.cta_fill
                                    } else {
                                        rgba(0x00000000).into()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| if is_liked { st } else { st.bg(palette.plate) })
                                    .tooltip(move |_, cx| zeflux_tooltip(tip_like, None, pal, cx))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.toggle_like_item(&item_like, cx);
                                    }))
                                    .child(render_icon(
                                        if is_liked {
                                            IconKind::HeartFilled
                                        } else {
                                            IconKind::HeartOutline
                                        },
                                        px(15.0),
                                        if is_liked {
                                            palette.cta_text
                                        } else {
                                            palette.text_secondary
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("stage-download-btn")
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .tooltip(move |_, cx| zeflux_tooltip(s.download, None, pal, cx))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.open_download_picker(item_dl.clone(), cx);
                                    }))
                                    .child(render_icon(
                                        IconKind::Download,
                                        px(15.0),
                                        palette.text_secondary,
                                    )),
                            )
                            .child(
                                div()
                                    .id("stage-sub-btn")
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .bg(if is_subbed {
                                        palette.cta_fill
                                    } else {
                                        rgba(0x00000000).into()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| if is_subbed { st } else { st.bg(palette.plate) })
                                    .tooltip(move |_, cx| zeflux_tooltip(tip_sub, None, pal, cx))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.toggle_subscription_for_item(&item_sub, cx);
                                    }))
                                    .child(render_icon(
                                        if is_subbed {
                                            IconKind::BellSubscribed
                                        } else {
                                            IconKind::BellOutline
                                        },
                                        px(15.0),
                                        if is_subbed {
                                            palette.cta_text
                                        } else {
                                            palette.text_secondary
                                        },
                                    )),
                            )
                        })
                        .child(
                            div()
                                .id("stage-save-pl-btn")
                                .w(px(32.0))
                                .h(px(32.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|st| st.bg(palette.plate))
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_save_to_playlist, None, pal, cx)
                                })
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.open_playlist_picker(item_pl.clone(), cx);
                                }))
                                .child(render_icon(
                                    IconKind::PlaylistAdd,
                                    px(15.0),
                                    palette.text_secondary,
                                )),
                        )
                        .child(
                            div()
                                .id("stage-fullscreen-btn")
                                .w(px(32.0))
                                .h(px(32.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|st| st.bg(palette.plate))
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_fullscreen, Some("F"), pal, cx)
                                })
                                .on_click(cx.listener(move |shell, _, window, cx| {
                                    if is_video {
                                        shell.toggle_video_fullscreen(window, cx);
                                    } else {
                                        window.toggle_fullscreen();
                                    }
                                }))
                                .child(render_icon(
                                    IconKind::Fullscreen,
                                    px(14.5),
                                    palette.text_secondary,
                                )),
                        )
                })
}

/// Frameless Floating Cinema Video Stage (#122, #176):
/// - Displays the uncropped natural `16:9` video (`Fit`) or edge-to-edge cover (`Fill`) centered
///   directly on the open Stage surrounded by soft real-time Ambient Cinema Aura.
/// - Direct video gestures: single-click toggles Play/Pause, double-click toggles Fullscreen (`F`),
///   with a crisp `420ms` center optical feedback ripple (`0.90 -> 1.08`).
/// - Apple TV+ / IINA On-Video Hover Glass HUD auto-fading cleanly to `0.0` after `2.5s` stillness:
///   center frosted glass transport (`↺ 10s` · `Play/Pause` · `10s ↻`), optional synced `CC`
///   subtitle pill, and bottom-right Cinema Instrument Pill (`Speed`, `Quality`, `CC`, `Fit/Fill`,
///   `Loop`, `Fullscreen`).
#[allow(clippy::too_many_arguments)]
fn render_cinema_video_stage(
    shell: &ZefluxAppShell,
    item: &zeflux_core::MediaItem,
    top_controls: impl IntoElement,
    palette: &ZefluxPalette,
    window: &Window,
    is_video_fs: bool,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let pal = *palette;
    let video_img = shell.video_frame_slot.clone();
    let thumb = shell.thumbnail_image(item.thumbnail_url.as_deref());
    let is_buffering_or_resolving = shell.is_resolving_stream
        || shell.snapshot.state == zeflux_media::PlaybackState::Buffering;
    let is_video_loading =
        shell.playback_error.is_none() && (video_img.is_none() || is_buffering_or_resolving);
    let loading_phase = shell.loading_anim_phase;
    let reduced_motion = shell.is_reduced_motion();
    let aura_rgb = shell.aura_rgb_smooth;
    let atmo_t = shell.atmosphere_t;
    let beat_pulse = shell.metrics.beat_pulse;
    let is_playing = shell.snapshot.is_playing;
    let is_fullscreen = is_video_fs || shell.video_fullscreen;
    let is_os_or_video_fs = is_fullscreen || window.is_fullscreen();
    let fill_mode = shell.video_fill_mode;
    let captions_on = shell.video_captions_enabled;
    let repeat_mode = shell.repeat_mode;
    let loop_on = repeat_mode.is_active();
    let hud_opacity = shell.video_hud_opacity.value.clamp(0.0, 1.0);
    let show_hud = !is_video_loading && (hud_opacity > 0.02 || shell.video_hud_menu.is_some());
    let open_menu = shell.video_hud_menu;
    let speed = shell.playback_speed;
    let speed_label = ZefluxAppShell::format_speed_label(speed);
    let speed_active = (speed - 1.0).abs() > 0.01 || open_menu == Some(VideoHudMenu::Speed);
    let quality_label = shell.active_quality_badge();
    let quality_active = open_menu == Some(VideoHudMenu::Quality);
    let is_youtube = item.source.is_youtube();
    let active_caption = if captions_on {
        shell
            .active_lyric_index()
            .and_then(|idx| shell.lyrics.get(idx))
            .map(|l| clean_clamp(&l.text, 140))
            .filter(|t| !t.trim().is_empty())
    } else {
        None
    };

    let morph = shell.stage_morph_spring.value.clamp(0.95, 1.0);
    let morph_settle_y = if is_video_fs {
        0.0
    } else {
        (1.0 - morph) * 240.0
    };
    let morph_alpha = if is_video_fs {
        1.0
    } else {
        (0.76 + (morph - 0.95) * 4.8).clamp(0.0, 1.0)
    };
    let marquee_animate = shell.should_animate_marquee(shell.stage_title_hovered);
    let marquee_elapsed = shell.marquee_elapsed_sec();
    let marquee_speed = shell.settings.marquee_speed_px_sec;

    let ripple_state = if is_video_loading {
        None
    } else {
        shell.video_hud_ripple.map(|(kind, ts)| {
            let t = (ts.elapsed().as_secs_f32() / 0.42).clamp(0.0, 1.0);
            let scale = 0.90 + 0.18 * ease_out_cubic(t);
            let alpha = if t < 0.22 {
                (t / 0.22) * 0.94
            } else {
                ((1.0 - t) / 0.78).max(0.0).powf(1.35) * 0.94
            };
            (kind, scale, alpha)
        })
    };

    let pad_x = if is_video_fs {
        0.0
    } else if fill_mode {
        if is_os_or_video_fs {
            0.0
        } else {
            14.0
        }
    } else {
        28.0
    };
    let pad_y = if is_video_fs {
        0.0
    } else if fill_mode {
        if is_os_or_video_fs {
            0.0
        } else {
            6.0
        }
    } else {
        10.0
    };

    // Data for Fullscreen Video Bottom Glass Dock (timeline scrubber + elapsed/duration + mute)
    let position_sec = shell.snapshot.position_sec.max(0.0);
    let duration_sec = shell.effective_duration_sec();
    let progress = if duration_sec > 0.0 {
        (position_sec / duration_sec).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let hover_prog = shell.scrubber_hover_progress;
    let peaks = shell.effective_peaks();
    let chapters = item.chapters.clone();
    let sponsors = Arc::clone(&shell.sponsors);
    let metrics = shell.metrics;
    let volume = shell.snapshot.volume;
    let is_muted = volume <= 0.005;
    let fs_scrubber_pal = ZefluxPalette::obsidian_cinema();
    let scrub_bounds = Rc::new(Cell::new(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(1.0), px(1.0)),
    )));
    let scrub_bounds_paint = Rc::clone(&scrub_bounds);
    let scrub_bounds_down = Rc::clone(&scrub_bounds);
    let scrub_bounds_move = Rc::clone(&scrub_bounds);

    div()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .bg(if is_video_fs {
            rgb(0x000000).into()
        } else {
            transparent_black()
        })
        .opacity(morph_alpha)
        .pt(px(morph_settle_y))
        .relative()
        .flex()
        .flex_col()
        .justify_between()
        // 1. Top Minimal Pill Controls floating cleanly above the video (hidden in Video-Only Fullscreen!)
        .when(!is_video_fs, |stage| {
            stage.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .px(px(28.0))
                    .pt(px(14.0))
                    .child(top_controls),
            )
        })
        // 2. Interactive Frameless Cinema Video Surface + Apple TV+ / IINA Hover Glass HUD (#176, #217)
        .child(
            div()
                .id("stage-cinema-video-surface")
                .flex_1()
                .w_full()
                .min_w_0()
                .min_h_0()
                .px(px(pad_x))
                .py(px(pad_y))
                .bg(if is_video_fs {
                    rgb(0x000000).into()
                } else {
                    transparent_black()
                })
                .relative()
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .on_hover(cx.listener(|shell, over: &bool, _, cx| {
                    shell.set_video_surface_hovered(*over, cx);
                }))
                .on_mouse_move(cx.listener(|shell, _, _, cx| {
                    shell.note_video_pointer_activity(cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|shell, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        shell.handle_video_surface_click(ev.click_count, window, cx);
                    }),
                )
                // 2a. Live Video Frame Surface (`Fit` uncropped 16:9 OR `Fill` edge-to-edge cover)
                //     OR Softly Dimmed Thumbnail Backdrop + Centered 36px Liquid Arc Ring (#414)
                .child(if let Some(frame_img) = video_img {
                    let img_sz = frame_img.size(0);
                    let iw = img_sz.width.0 as f32;
                    let ih = img_sz.height.0 as f32;
                    div()
                        .size_full()
                        .relative()
                        .rounded(if is_os_or_video_fs {
                            px(0.0)
                        } else {
                            px(16.0)
                        })
                        .when(fill_mode || is_video_fs, |d| d.overflow_hidden())
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    let radius = if is_video_fs || window.is_fullscreen() {
                                        px(0.0)
                                    } else {
                                        px(16.0)
                                    };
                                    if fill_mode {
                                        if !is_video_fs {
                                            paint_ambient_video_aura(
                                                window, bounds, radius, aura_rgb, atmo_t,
                                            );
                                        }
                                        let cover = fill_aspect_bounds(bounds, iw, ih);
                                        window.with_content_mask(
                                            Some(ContentMask { bounds }),
                                            |window| {
                                                paint_shader_image(
                                                    window,
                                                    cover,
                                                    px(0.0),
                                                    &frame_img,
                                                );
                                            },
                                        );
                                        if !is_video_fs && !window.is_fullscreen() {
                                            window.paint_quad(quad(
                                                bounds,
                                                Corners::all(radius),
                                                transparent_black(),
                                                Edges::all(px(1.0)),
                                                rgba(0xffffff1a),
                                                BorderStyle::Solid,
                                            ));
                                        }
                                    } else {
                                        let fitted = fit_aspect_bounds(bounds, iw, ih);
                                        if !is_video_fs {
                                            paint_ambient_video_aura(
                                                window, fitted, radius, aura_rgb, atmo_t,
                                            );
                                        }
                                        paint_shader_image(window, fitted, radius, &frame_img);
                                    }
                                },
                            )
                            .size_full(),
                        )
                        // Mid-stream buffering / quality-switch frosted Liquid Arc Ring overlay
                        .when(is_buffering_or_resolving, |container| {
                            container.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .w(px(62.0))
                                            .h(px(62.0))
                                            .rounded_full()
                                            .bg(rgba(0x121116ad))
                                            .border_1()
                                            .border_color(rgba(0xffffff29))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(render_liquid_arc_spinner(
                                                36.0,
                                                2.6,
                                                rgba(0xfdfcfcf2).into(),
                                                loading_phase,
                                                reduced_motion,
                                            )),
                                    ),
                            )
                        })
                        .into_any_element()
                } else {
                    render_stage_loading_backdrop(thumb, loading_phase, reduced_motion, palette)
                        .into_any_element()
                })
                // 2b. Brief Center Optical Action Ripple (`420ms` fade + scale `0.90 -> 1.08`)
                .when_some(ripple_state, |container, (kind, scale, alpha)| {
                    let ring_sz = 72.0 * scale;
                    let icon_kind = match kind {
                        VideoHudRippleKind::Play => IconKind::Play,
                        VideoHudRippleKind::Pause => IconKind::Pause,
                        VideoHudRippleKind::SeekBack10 => IconKind::SeekBack10,
                        VideoHudRippleKind::SeekForward10 => IconKind::SeekForward10,
                        VideoHudRippleKind::Fullscreen => {
                            if is_fullscreen {
                                IconKind::ExitFullscreen
                            } else {
                                IconKind::Fullscreen
                            }
                        }
                    };
                    let show_10 = matches!(
                        kind,
                        VideoHudRippleKind::SeekBack10 | VideoHudRippleKind::SeekForward10
                    );
                    container.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .w(px(ring_sz))
                                    .h(px(ring_sz))
                                    .rounded_full()
                                    .bg(rgba(0x0d0c11a8))
                                    .border_1()
                                    .border_color(rgba(0xffffff42))
                                    .opacity(alpha)
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(render_icon(
                                        icon_kind,
                                        px(26.0 * scale),
                                        rgba(0xfdfcfcff).into(),
                                    ))
                                    .when(show_10, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .pt(px(2.0))
                                                .text_size(px(9.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgba(0xfdfcfcf2))
                                                .child("10"),
                                        )
                                    }),
                            ),
                    )
                })
                // 2c. Center Frosted Glass Transport Cluster (`↺ 10s` · `58px Play/Pause` · `10s ↻`)
                .when(show_hud, |container| {
                    let play_tip = if is_playing { s.tt_pause } else { s.tt_play };
                    container.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .id("stage-hud-center-cluster")
                                    .px(px(6.0))
                                    .py(px(6.0))
                                    .opacity(hud_opacity)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(22.0))
                                    .on_hover(cx.listener(|shell, over: &bool, _, cx| {
                                        if shell.video_hud_hovered != *over {
                                            shell.video_hud_hovered = *over;
                                            if *over {
                                                shell.note_video_pointer_activity(cx);
                                            }
                                            cx.notify();
                                        }
                                    }))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    // 44px Circular Frosted Glass Back 10s (`↺ 10s`)
                                    .child(
                                        div()
                                            .id("stage-hud-back10")
                                            .w(px(44.0))
                                            .h(px(44.0))
                                            .rounded_full()
                                            .relative()
                                            .bg(rgba(0x0f0e13aa))
                                            .border_1()
                                            .border_color(rgba(0xffffff32))
                                            .shadow(vec![BoxShadow {
                                                color: rgba(0x00000066).into(),
                                                offset: point(px(0.0), px(8.0)),
                                                blur_radius: px(20.0),
                                                spread_radius: px(0.0),
                                            }])
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| {
                                                st.bg(rgba(0x1f1d27d6))
                                                    .border_color(rgba(0xffffff58))
                                            })
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(
                                                    s.tt_seek_back_10,
                                                    Some("←"),
                                                    pal,
                                                    cx,
                                                )
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.seek_relative(-10.0, cx);
                                            }))
                                            .child(render_icon(
                                                IconKind::SeekBack10,
                                                px(21.0),
                                                rgba(0xfdfcfcf2).into(),
                                            ))
                                            .child(
                                                div()
                                                    .absolute()
                                                    .pt(px(2.0))
                                                    .text_size(px(8.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgba(0xfdfcfcf2))
                                                    .child("10"),
                                            ),
                                    )
                                    // 58px Radiant Frosted Glass Center Play / Pause with 1px Specular Rim
                                    .child(
                                        div()
                                            .id("stage-hud-playpause")
                                            .w(px(58.0))
                                            .h(px(58.0))
                                            .rounded_full()
                                            .relative()
                                            .overflow_hidden()
                                            .bg(rgba(0x14131ac2))
                                            .border_1()
                                            .border_color(rgba(0xffffff48))
                                            .shadow(vec![BoxShadow {
                                                color: rgba(0x0000007a).into(),
                                                offset: point(px(0.0), px(12.0)),
                                                blur_radius: px(28.0),
                                                spread_radius: px(0.0),
                                            }])
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| {
                                                st.bg(rgba(0x24222ee0))
                                                    .border_color(rgba(0xffffff70))
                                            })
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(play_tip, Some("Space"), pal, cx)
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.toggle_play_pause(cx);
                                            }))
                                            .child(
                                                div().absolute().inset_0().child(
                                                    canvas(
                                                        |_, _, _| {},
                                                        move |bounds, _, window, _| {
                                                            paint_glass_panel_rim(
                                                                window,
                                                                bounds,
                                                                px(29.0),
                                                                aura_rgb,
                                                                0.85,
                                                                beat_pulse,
                                                            );
                                                        },
                                                    )
                                                    .size_full(),
                                                ),
                                            )
                                            .child(render_icon(
                                                if is_playing {
                                                    IconKind::Pause
                                                } else {
                                                    IconKind::Play
                                                },
                                                px(22.0),
                                                rgba(0xfdfcfcff).into(),
                                            )),
                                    )
                                    // 44px Circular Frosted Glass Forward 10s (`10s ↻`)
                                    .child(
                                        div()
                                            .id("stage-hud-fwd10")
                                            .w(px(44.0))
                                            .h(px(44.0))
                                            .rounded_full()
                                            .relative()
                                            .bg(rgba(0x0f0e13aa))
                                            .border_1()
                                            .border_color(rgba(0xffffff32))
                                            .shadow(vec![BoxShadow {
                                                color: rgba(0x00000066).into(),
                                                offset: point(px(0.0), px(8.0)),
                                                blur_radius: px(20.0),
                                                spread_radius: px(0.0),
                                            }])
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| {
                                                st.bg(rgba(0x1f1d27d6))
                                                    .border_color(rgba(0xffffff58))
                                            })
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(
                                                    s.tt_seek_forward_10,
                                                    Some("→"),
                                                    pal,
                                                    cx,
                                                )
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.seek_relative(10.0, cx);
                                            }))
                                            .child(render_icon(
                                                IconKind::SeekForward10,
                                                px(21.0),
                                                rgba(0xfdfcfcf2).into(),
                                            ))
                                            .child(
                                                div()
                                                    .absolute()
                                                    .pt(px(2.0))
                                                    .text_size(px(8.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgba(0xfdfcfcf2))
                                                    .child("10"),
                                            ),
                                    ),
                            ),
                    )
                })
                // 2d. Sleek On-Video Synced Captions (`CC`) Dark Glass Subtitle Pill
                .when_some(active_caption, |container, cap_text| {
                    let lift_bottom = if is_video_fs {
                        22.0 + 104.0 * hud_opacity
                    } else {
                        18.0 + 44.0 * hud_opacity
                    };
                    container.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(lift_bottom))
                            .px(px(48.0))
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .max_w(px(680.0))
                                    .px(px(20.0))
                                    .py(px(8.0))
                                    .rounded(px(12.0))
                                    .bg(rgba(0x0b0a09d4))
                                    .border_1()
                                    .border_color(rgba(0xffffff24))
                                    .shadow(vec![BoxShadow {
                                        color: rgba(0x00000072).into(),
                                        offset: point(px(0.0), px(6.0)),
                                        blur_radius: px(18.0),
                                        spread_radius: px(0.0),
                                    }])
                                    .text_center()
                                    .text_size(px(16.5))
                                    .line_height(px(24.0))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(rgba(0xfdfcfcff))
                                    .child(cap_text),
                            ),
                    )
                })
                // 2e. Bottom-Right On-Video Cinema Instrument Pill + Upward Speed / Quality Menus
                .when(show_hud, |container| {
                    let aspect_tip = if fill_mode {
                        s.tt_aspect_fit
                    } else {
                        s.tt_aspect_fill
                    };
                    let loop_tip = match repeat_mode {
                        RepeatMode::Off => s.tt_repeat_off,
                        RepeatMode::All => s.tt_repeat_all,
                        RepeatMode::One => s.tt_repeat_one,
                    };
                    let fs_tip = if is_fullscreen {
                        s.tt_exit_fullscreen
                    } else {
                        s.tt_fullscreen
                    };
                    let menu_opacity = if open_menu.is_some() {
                        1.0
                    } else {
                        hud_opacity
                    };
                    let speed_opts: [f32; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
                    let quality_opts: [(Option<VideoQuality>, &str); 4] = [
                        (None, s.quality_auto),
                        (Some(VideoQuality::Hd720p), "720p"),
                        (Some(VideoQuality::Auto1080p), "1080p"),
                        (Some(VideoQuality::Max4k), "4K"),
                    ];

                    container.child(
                        div()
                            .id("stage-hud-bottom-right")
                            .absolute()
                            .bottom(if is_video_fs { px(18.0) } else { px(14.0) })
                            .right(if is_video_fs {
                                px(24.0)
                            } else {
                                px(pad_x.max(16.0) + 10.0)
                            })
                            .when(is_video_fs, |d| d.left(px(24.0)))
                            .opacity(menu_opacity)
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(8.0))
                            .on_hover(cx.listener(|shell, over: &bool, _, cx| {
                                if shell.video_hud_hovered != *over {
                                    shell.video_hud_hovered = *over;
                                    if *over {
                                        shell.note_video_pointer_activity(cx);
                                    }
                                    cx.notify();
                                }
                            }))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            // Upward Frosted Glass Speed Menu (`0.5× – 2×`)
                            .when(open_menu == Some(VideoHudMenu::Speed), |col| {
                                col.child(
                                    div()
                                        .id("stage-hud-speed-menu")
                                        .relative()
                                        .h(px(34.0))
                                        .p(px(3.0))
                                        .rounded_full()
                                        .bg(rgba(0x0e0d12e4))
                                        .border_1()
                                        .border_color(rgba(0xffffff32))
                                        .shadow(vec![BoxShadow {
                                            color: rgba(0x00000078).into(),
                                            offset: point(px(0.0), px(10.0)),
                                            blur_radius: px(24.0),
                                            spread_radius: px(0.0),
                                        }])
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(2.0))
                                        .child(
                                            div().absolute().inset_0().child(
                                                canvas(
                                                    |_, _, _| {},
                                                    move |bounds, _, window, _| {
                                                        paint_glass_panel_rim(
                                                            window,
                                                            bounds,
                                                            px(17.0),
                                                            aura_rgb,
                                                            0.9,
                                                            beat_pulse,
                                                        );
                                                    },
                                                )
                                                .size_full(),
                                            ),
                                        )
                                        .children(speed_opts.into_iter().map(|spd| {
                                            let is_cur = (speed - spd).abs() < 0.02;
                                            let lbl = ZefluxAppShell::format_speed_label(spd);
                                            div()
                                                .id(SharedString::from(format!(
                                                    "stage-hud-spd-{}",
                                                    (spd * 100.0).round() as u32
                                                )))
                                                .h(px(26.0))
                                                .px(px(9.0))
                                                .rounded_full()
                                                .bg(if is_cur {
                                                    rgb(0xfdfcfc)
                                                } else {
                                                    rgba(0x00000000)
                                                })
                                                .text_color(if is_cur {
                                                    rgb(0x0b0a09)
                                                } else {
                                                    rgba(0xf7f5f2d8)
                                                })
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .hover(|st| {
                                                    if is_cur {
                                                        st
                                                    } else {
                                                        st.bg(rgba(0xffffff22))
                                                    }
                                                })
                                                .on_click(cx.listener(move |shell, _, _, cx| {
                                                    cx.stop_propagation();
                                                    shell.set_playback_speed(spd, cx);
                                                }))
                                                .child(lbl)
                                        })),
                                )
                            })
                            // Upward Frosted Glass Quality Menu (`Auto · 720p · 1080p · 4K`)
                            .when(open_menu == Some(VideoHudMenu::Quality), |col| {
                                col.child(
                                    div()
                                        .id("stage-hud-quality-menu")
                                        .relative()
                                        .h(px(34.0))
                                        .p(px(3.0))
                                        .rounded_full()
                                        .bg(rgba(0x0e0d12e4))
                                        .border_1()
                                        .border_color(rgba(0xffffff32))
                                        .shadow(vec![BoxShadow {
                                            color: rgba(0x00000078).into(),
                                            offset: point(px(0.0), px(10.0)),
                                            blur_radius: px(24.0),
                                            spread_radius: px(0.0),
                                        }])
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(2.0))
                                        .child(
                                            div().absolute().inset_0().child(
                                                canvas(
                                                    |_, _, _| {},
                                                    move |bounds, _, window, _| {
                                                        paint_glass_panel_rim(
                                                            window,
                                                            bounds,
                                                            px(17.0),
                                                            aura_rgb,
                                                            0.9,
                                                            beat_pulse,
                                                        );
                                                    },
                                                )
                                                .size_full(),
                                            ),
                                        )
                                        .children(quality_opts.into_iter().map(|(q_opt, lbl)| {
                                            let is_cur = shell.video_quality_override == q_opt;
                                            div()
                                                .id(SharedString::from(format!(
                                                    "stage-hud-qual-{lbl}"
                                                )))
                                                .h(px(26.0))
                                                .px(px(10.0))
                                                .rounded_full()
                                                .bg(if is_cur {
                                                    rgb(0xfdfcfc)
                                                } else {
                                                    rgba(0x00000000)
                                                })
                                                .text_color(if is_cur {
                                                    rgb(0x0b0a09)
                                                } else {
                                                    rgba(0xf7f5f2d8)
                                                })
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .hover(|st| {
                                                    if is_cur {
                                                        st
                                                    } else {
                                                        st.bg(rgba(0xffffff22))
                                                    }
                                                })
                                                .on_click(cx.listener(move |shell, _, _, cx| {
                                                    cx.stop_propagation();
                                                    shell.switch_video_quality(q_opt, cx);
                                                }))
                                                .child(lbl)
                                        })),
                                )
                            })
                            // Main Bottom-Right On-Video Cinema Instrument Pill
                            .child(
                                div()
                                    .id("stage-hud-instrument-pill")
                                    .relative()
                                    .h(px(36.0))
                                    .px(px(5.0))
                                    .rounded_full()
                                    .bg(rgba(0x0e0d12c6))
                                    .border_1()
                                    .border_color(rgba(0xffffff2e))
                                    .shadow(vec![BoxShadow {
                                        color: rgba(0x00000070).into(),
                                        offset: point(px(0.0), px(10.0)),
                                        blur_radius: px(24.0),
                                        spread_radius: px(0.0),
                                    }])
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(3.0))
                                    .child(
                                        div().absolute().inset_0().child(
                                            canvas(
                                                |_, _, _| {},
                                                move |bounds, _, window, _| {
                                                    paint_glass_panel_rim(
                                                        window,
                                                        bounds,
                                                        px(18.0),
                                                        aura_rgb,
                                                        0.85,
                                                        beat_pulse,
                                                    );
                                                },
                                            )
                                            .size_full(),
                                        ),
                                    )
                                    // 1. Speed Pill (`1×`)
                                    .child(
                                        div()
                                            .id("stage-hud-speed-btn")
                                            .h(px(26.0))
                                            .px(px(9.0))
                                            .rounded_full()
                                            .bg(if speed_active {
                                                rgb(0xfdfcfc)
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .text_color(if speed_active {
                                                rgb(0x0b0a09)
                                            } else {
                                                rgba(0xf7f5f2e6)
                                            })
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|st| {
                                                if speed_active {
                                                    st
                                                } else {
                                                    st.bg(rgba(0xffffff22))
                                                }
                                            })
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(s.tt_playback_speed, None, pal, cx)
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.toggle_video_hud_menu(
                                                    VideoHudMenu::Speed,
                                                    cx,
                                                );
                                            }))
                                            .child(speed_label),
                                    )
                                    // 2. Live Quality Pill (`Auto` / `720p` / `1080p` / `4K`)
                                    .when(is_youtube, |pill| {
                                        pill.child(
                                            div()
                                                .id("stage-hud-quality-btn")
                                                .h(px(26.0))
                                                .px(px(9.0))
                                                .rounded_full()
                                                .bg(if quality_active {
                                                    rgb(0xfdfcfc)
                                                } else {
                                                    rgba(0x00000000)
                                                })
                                                .text_color(if quality_active {
                                                    rgb(0x0b0a09)
                                                } else {
                                                    rgba(0xf7f5f2e6)
                                                })
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .hover(|st| {
                                                    if quality_active {
                                                        st
                                                    } else {
                                                        st.bg(rgba(0xffffff22))
                                                    }
                                                })
                                                .tooltip(move |_, cx| {
                                                    zeflux_tooltip(
                                                        s.tt_video_quality,
                                                        None,
                                                        pal,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(|shell, _, _, cx| {
                                                    cx.stop_propagation();
                                                    shell.toggle_video_hud_menu(
                                                        VideoHudMenu::Quality,
                                                        cx,
                                                    );
                                                }))
                                                .child(quality_label),
                                        )
                                    })
                                    // Subtle Hairline Divider
                                    .child(
                                        div()
                                            .w(px(1.0))
                                            .h(px(15.0))
                                            .mx(px(2.0))
                                            .bg(rgba(0xffffff26)),
                                    )
                                    // 3. Captions / Subtitles (`CC`) Toggle
                                    .child(
                                        div()
                                            .id("stage-hud-cc-btn")
                                            .w(px(28.0))
                                            .h(px(26.0))
                                            .rounded_full()
                                            .bg(if captions_on {
                                                rgb(0xfdfcfc)
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| {
                                                if captions_on {
                                                    st
                                                } else {
                                                    st.bg(rgba(0xffffff22))
                                                }
                                            })
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(s.tt_captions, None, pal, cx)
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.toggle_video_captions(cx);
                                            }))
                                            .child(render_icon(
                                                IconKind::Captions,
                                                px(15.5),
                                                if captions_on {
                                                    rgb(0x0b0a09).into()
                                                } else {
                                                    rgba(0xf7f5f2e6).into()
                                                },
                                            )),
                                    )
                                    // 4. Aspect Fit / Fill Toggle
                                    .child(
                                        div()
                                            .id("stage-hud-aspect-btn")
                                            .w(px(28.0))
                                            .h(px(26.0))
                                            .rounded_full()
                                            .bg(if fill_mode {
                                                rgb(0xfdfcfc)
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| {
                                                if fill_mode {
                                                    st
                                                } else {
                                                    st.bg(rgba(0xffffff22))
                                                }
                                            })
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(aspect_tip, None, pal, cx)
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.toggle_video_fill_mode(cx);
                                            }))
                                            .child(render_icon(
                                                if fill_mode {
                                                    IconKind::AspectFit
                                                } else {
                                                    IconKind::AspectFill
                                                },
                                                px(15.0),
                                                if fill_mode {
                                                    rgb(0x0b0a09).into()
                                                } else {
                                                    rgba(0xf7f5f2e6).into()
                                                },
                                            )),
                                    )
                                    // 5. 3-State Repeat Toggle (`Off` / `All` / `One` with "1" badge, R) (#434)
                                    .child(
                                        div()
                                            .id("stage-hud-loop-btn")
                                            .w(px(28.0))
                                            .h(px(26.0))
                                            .relative()
                                            .rounded_full()
                                            .bg(if loop_on {
                                                rgb(0xfdfcfc)
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| {
                                                if loop_on {
                                                    st
                                                } else {
                                                    st.bg(rgba(0xffffff22))
                                                }
                                            })
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(loop_tip, Some("R"), pal, cx)
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.cycle_repeat_mode(cx);
                                            }))
                                            .child(render_icon(
                                                IconKind::Loop,
                                                px(14.5),
                                                if loop_on {
                                                    rgb(0x0b0a09).into()
                                                } else {
                                                    rgba(0xf7f5f2e6).into()
                                                },
                                            ))
                                            .when(repeat_mode == RepeatMode::One, |b| {
                                                b.child(
                                                    div()
                                                        .absolute()
                                                        .top(px(1.0))
                                                        .right(px(1.0))
                                                        .w(px(10.0))
                                                        .h(px(10.0))
                                                        .rounded_full()
                                                        .bg(pal.spark_violet)
                                                        .text_size(px(7.5))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(rgba(0xffffffff))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child("1"),
                                                )
                                            }),
                                    )
                                    // 6. Fullscreen (`F`) Toggle
                                    .child(
                                        div()
                                            .id("stage-hud-fs-btn")
                                            .w(px(28.0))
                                            .h(px(26.0))
                                            .rounded_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| st.bg(rgba(0xffffff22)))
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(fs_tip, Some("F"), pal, cx)
                                            })
                                            .on_click(cx.listener(|shell, _, window, cx| {
                                                cx.stop_propagation();
                                                shell.toggle_video_fullscreen(window, cx);
                                            }))
                                            .child(render_icon(
                                                if is_fullscreen {
                                                    IconKind::ExitFullscreen
                                                } else {
                                                    IconKind::Fullscreen
                                                },
                                                px(14.0),
                                                rgba(0xf7f5f2e6).into(),
                                            )),
                                    ),
                            )
                            // Built-in Fullscreen Video Timeline Scrubber + Mute + Transport Bar (#217)
                            .when(is_video_fs, |col| {
                                let play_tip = if is_playing { s.tt_pause } else { s.tt_play };
                                let mute_tip = if is_muted { s.tt_unmute } else { s.tt_mute };
                                let vol_icon = if is_muted {
                                    IconKind::VolumeMuted
                                } else if volume < 0.5 {
                                    IconKind::VolumeLow
                                } else {
                                    IconKind::VolumeHigh
                                };
                                col.child(
                                    div()
                                        .id("stage-fs-timeline-dock")
                                        .w_full()
                                        .relative()
                                        .px(px(14.0))
                                        .py(px(8.0))
                                        .rounded(px(18.0))
                                        .bg(rgba(0x0d0c11cc))
                                        .border_1()
                                        .border_color(rgba(0xffffff28))
                                        .shadow(vec![BoxShadow {
                                            color: rgba(0x00000080).into(),
                                            offset: point(px(0.0), px(12.0)),
                                            blur_radius: px(28.0),
                                            spread_radius: px(0.0),
                                        }])
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div().absolute().inset_0().child(
                                                canvas(
                                                    |_, _, _| {},
                                                    move |bounds, _, window, _| {
                                                        paint_glass_panel_rim(
                                                            window,
                                                            bounds,
                                                            px(18.0),
                                                            aura_rgb,
                                                            0.85,
                                                            beat_pulse,
                                                        );
                                                    },
                                                )
                                                .size_full(),
                                            ),
                                        )
                                        // Full-width Timeline Scrubber with Elapsed & Duration (`Geist Mono`)
                                        .child(
                                            div()
                                                .w_full()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(10.0))
                                                .child(
                                                    div()
                                                        .w(px(42.0))
                                                        .flex_none()
                                                        .text_size(px(11.0))
                                                        .font_family("Geist Mono")
                                                        .text_color(rgba(0xf7f5f2d8))
                                                        .child(format_duration(position_sec)),
                                                )
                                                .child(
                                                    div()
                                                        .id("stage-fs-scrubber-hit")
                                                        .flex_1()
                                                        .min_w(px(80.0))
                                                        .h(px(30.0))
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(
                                                                move |shell,
                                                                      ev: &MouseDownEvent,
                                                                      _,
                                                                      cx| {
                                                                    cx.stop_propagation();
                                                                    shell.note_video_pointer_activity(
                                                                        cx,
                                                                    );
                                                                    let b = scrub_bounds_down.get();
                                                                    let w = f32::from(b.size.width);
                                                                    if w > 4.0 {
                                                                        let frac = ((f32::from(
                                                                            ev.position.x,
                                                                        ) - f32::from(b.origin.x))
                                                                            / w)
                                                                            .clamp(0.0, 1.0);
                                                                        shell.scrubber_dragging =
                                                                            true;
                                                                        let dur = shell
                                                                            .effective_duration_sec(
                                                                            );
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
                                                            move |shell,
                                                                  ev: &MouseMoveEvent,
                                                                  _,
                                                                  cx| {
                                                                shell
                                                                    .note_video_pointer_activity(cx);
                                                                let b = scrub_bounds_move.get();
                                                                let w = f32::from(b.size.width);
                                                                if w > 4.0 {
                                                                    let frac = ((f32::from(
                                                                        ev.position.x,
                                                                    ) - f32::from(b.origin.x))
                                                                        / w)
                                                                        .clamp(0.0, 1.0);
                                                                    shell.scrubber_hover_progress =
                                                                        Some(frac);
                                                                    if shell.scrubber_dragging
                                                                        && ev.dragging()
                                                                    {
                                                                        let dur = shell
                                                                            .effective_duration_sec(
                                                                            );
                                                                        if dur > 0.0 {
                                                                            shell.seek_to(
                                                                                dur * frac as f64,
                                                                                cx,
                                                                            );
                                                                        }
                                                                    } else if shell
                                                                        .scrubber_dragging
                                                                    {
                                                                        shell.scrubber_dragging =
                                                                            false;
                                                                    }
                                                                    cx.notify();
                                                                }
                                                            },
                                                        ))
                                                        .on_hover(cx.listener(
                                                            |shell, over: &bool, _, cx| {
                                                                if !*over {
                                                                    shell.scrubber_hover_progress =
                                                                        None;
                                                                    shell.scrubber_dragging = false;
                                                                    cx.notify();
                                                                }
                                                            },
                                                        ))
                                                        .child(
                                                            canvas(
                                                                |_, _, _| {},
                                                                move |bounds, _, window, _| {
                                                                    scrub_bounds_paint.set(bounds);
                                                                    let dur_opt = (duration_sec
                                                                        > 0.0)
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
                                                                        &fs_scrubber_pal,
                                                                    );
                                                                },
                                                            )
                                                            .w_full()
                                                            .h(px(26.0)),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .w(px(42.0))
                                                        .flex_none()
                                                        .text_right()
                                                        .text_size(px(11.0))
                                                        .font_family("Geist Mono")
                                                        .text_color(rgba(0xf7f5f2a8))
                                                        .child(format_duration(duration_sec)),
                                                ),
                                        )
                                        // Compact Transport + Mute + Video Title Row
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
                                                        .flex_none()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(4.0))
                                                        .child(
                                                            div()
                                                                .id("stage-fs-play")
                                                                .w(px(28.0))
                                                                .h(px(28.0))
                                                                .rounded_full()
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .cursor_pointer()
                                                                .hover(|st| {
                                                                    st.bg(rgba(0xffffff22))
                                                                })
                                                                .tooltip(move |_, cx| {
                                                                    zeflux_tooltip(
                                                                        play_tip,
                                                                        Some("Space"),
                                                                        pal,
                                                                        cx,
                                                                    )
                                                                })
                                                                .on_click(cx.listener(
                                                                    |shell, _, _, cx| {
                                                                        cx.stop_propagation();
                                                                        shell.toggle_play_pause(cx);
                                                                    },
                                                                ))
                                                                .child(render_icon(
                                                                    if is_playing {
                                                                        IconKind::Pause
                                                                    } else {
                                                                        IconKind::Play
                                                                    },
                                                                    px(14.0),
                                                                    rgba(0xfdfcfcff).into(),
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("stage-fs-mute")
                                                                .w(px(28.0))
                                                                .h(px(28.0))
                                                                .rounded_full()
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .cursor_pointer()
                                                                .hover(|st| {
                                                                    st.bg(rgba(0xffffff22))
                                                                })
                                                                .tooltip(move |_, cx| {
                                                                    zeflux_tooltip(
                                                                        mute_tip,
                                                                        Some("V"),
                                                                        pal,
                                                                        cx,
                                                                    )
                                                                })
                                                                .on_click(cx.listener(
                                                                    |shell, _, _, cx| {
                                                                        cx.stop_propagation();
                                                                        shell
                                                                            .toggle_mute_volume(cx);
                                                                    },
                                                                ))
                                                                .child(render_icon(
                                                                    vol_icon,
                                                                    px(14.5),
                                                                    rgba(0xfdfcfce6).into(),
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .line_clamp(1)
                                                        .text_size(px(12.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(rgba(0xf7f5f2e6))
                                                        .child(clean_clamp(&item.title, 72)),
                                                )
                                                .child(
                                                    div()
                                                        .flex_none()
                                                        .text_size(px(11.5))
                                                        .text_color(rgba(0xf7f5f299))
                                                        .child(clean_clamp(&item.channel, 28)),
                                                ),
                                        ),
                                )
                            }),
                    )
                }),
        )
        .when_some(shell.playback_error.clone(), |stage, err| {
            let s = shell.strings();
            stage.child(
                div()
                    .absolute()
                    .bottom(px(154.0))
                    .left(px(28.0))
                    .right(px(28.0))
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .max_w(px(520.0))
                            .min_w_0()
                            .px(px(14.0))
                            .py(px(9.0))
                            .rounded(px(14.0))
                            .bg(palette.panel)
                            .border_1()
                            .border_color(rgba(0xef444466))
                            .shadow(vec![BoxShadow {
                                color: rgba(0x00000044).into(),
                                offset: point(px(0.0), px(6.0)),
                                blur_radius: px(18.0),
                                spread_radius: px(0.0),
                            }])
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .w(px(18.0))
                                    .h(px(18.0))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(rgba(0xef4444ff))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgba(0xffffffff))
                                    .child("!"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .line_clamp(2)
                                    .text_size(px(12.0))
                                    .text_color(palette.text_primary)
                                    .child(err),
                            )
                            .child(
                                div()
                                    .id("stage-retry-playback")
                                    .flex_none()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded_full()
                                    .bg(palette.plate)
                                    .hover(|st| st.bg(palette.border_strong))
                                    .border_1()
                                    .border_color(palette.border_strong)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.text_primary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.retry_current_track(cx);
                                    }))
                                    .child(s.retry),
                            )
                            .child(
                                div()
                                    .id("stage-dismiss-playback-error")
                                    .flex_none()
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(12.0))
                                    .text_color(palette.text_secondary)
                                    .hover(|st| {
                                        st.bg(palette.plate)
                                            .text_color(palette.text_primary)
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.dismiss_playback_error(cx);
                                    }))
                                    .child("×"),
                            ),
                    ),
            )
        })
        // SponsorBlock auto-skip whisper toast with Undo
        .when_some(shell.sponsor_toast.clone(), |stage, toast| {
            stage.child(
                div()
                    .absolute()
                    .bottom(px(154.0))
                    .left(px(28.0))
                    .h(px(32.0))
                    .px(px(12.0))
                    .rounded_full()
                    .bg(palette.panel)
                    .border_1()
                    .border_color(palette.border_strong)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(palette.semantic_sponsor),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(palette.text_primary)
                            .child(format!(
                                "Skipped {} · {}",
                                toast.label,
                                format_duration(toast.skipped_duration_sec)
                            )),
                    )
                    .child(
                        div()
                            .id("stage-undo-sponsor")
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(palette.plate)
                            .text_size(px(11.0))
                            .text_color(palette.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.undo_sponsor_skip(cx);
                            }))
                            .child("Undo"),
                    ),
            )
        })
        // 3. Bottom Video Title (Transparent Pause-Glide Marquee) & Channel clear of Dual-Island Playbar
        //    (Hidden in Video-Only Fullscreen where title & timeline live inside the auto-fading Glass Dock!)
        .when(!is_video_fs, |stage| {
            stage.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .px(px(32.0))
                    .pb(px(98.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .id("stage-video-title-marquee")
                            .flex_1()
                            .min_w_0()
                            .on_hover(cx.listener(|shell, over: &bool, _, cx| {
                                if shell.stage_title_hovered != *over {
                                    shell.stage_title_hovered = *over;
                                    cx.notify();
                                }
                            }))
                            .child(render_marquee(MarqueeConfig {
                                text: item.title.clone(),
                                font_size: px(20.0),
                                line_height: px(26.0),
                                font_weight: FontWeight::LIGHT,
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
                            .flex_none()
                            .text_size(px(13.0))
                            .line_height(px(20.0))
                            .text_color(palette.text_muted)
                            .child(clean_clamp(&item.channel, 32)),
                    ),
            )
        })
}

/// 100% borderless, full-bleed Audio Studio Stage (#75, #158, #162):
/// - Supports both Metal WGSL shaders (`Orb`, `Silk`, `Aurora`, `Lyrics`) with 260ms optical crossfade
///   AND the **Zero-Shader Pure-Vector `Pulse`** mode (`0 MB` wgpu VRAM, transparent over Dark Glass
///   vibrancy & 4-Layer Cinematic Lighting, with a centered `176×176` spinning circular artwork disc!).
fn render_audio_studio_stage(
    shell: &ZefluxAppShell,
    item: &zeflux_core::MediaItem,
    top_controls: impl IntoElement,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let shader_img = shell.shader_frame_slot.clone();
    let prev_shader_img = shell.prev_shader_frame_slot.clone();
    let viz_fade = shell
        .viz_fade_start
        .map(|s| ease_out_cubic((s.elapsed().as_secs_f32() / 0.26).clamp(0.0, 1.0)))
        .unwrap_or(1.0);
    let morph = shell.stage_morph_spring.value.clamp(0.95, 1.0);
    let morph_settle_y = (1.0 - morph) * 240.0;
    let morph_alpha = (0.76 + (morph - 0.95) * 4.8).clamp(0.0, 1.0);

    let is_lyrics_mode = shell.visualizer_mode == VisualizerMode::Lyrics;
    let is_pulse_mode = shell.visualizer_mode == VisualizerMode::Pulse;
    let active_lyric = shell.active_lyric_index();
    let vocal_boost = shell.metrics.vocal.clamp(0.0, 1.0);
    let metrics = shell.metrics;
    let aura_rgb = shell.active_lighting_aura_rgb();
    let time_sec = shell.shader_start.elapsed().as_secs_f32();
    let vinyl_phase = shell.vinyl_angle_rad;
    let atmo_t = shell.atmosphere_t;
    let glass_t = shell.glass_t;
    let is_playing = shell.snapshot.is_playing || shell.snapshot.mic_active;

    let disc_url = ZefluxAppShell::effective_thumbnail_url(item);
    let disc_art = if is_pulse_mode {
        shell.thumbnail_large_circle(disc_url.as_deref())
    } else {
        None
    };
    let orb_colors = [palette.spark_violet, palette.spark_rose, palette.spark_ember];
    let orb_energy = (metrics.rms * 0.8 + metrics.beat_pulse * 0.4).clamp(0.0, 1.0);

    div()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .bg(if is_pulse_mode {
            transparent_black()
        } else {
            palette.canvas
        })
        .opacity(morph_alpha)
        .pt(px(morph_settle_y))
        .relative()
        .flex()
        .flex_col()
        .items_center()
        .justify_between()
        // Outgoing visualizer optical fade-out layer during 260ms crossfade (#158)
        .when(viz_fade < 0.995, |stage| {
            stage.when_some(prev_shader_img, |st, old_img| {
                st.child(
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(1.0 - viz_fade)
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    paint_shader_image(window, bounds, px(0.0), &old_img);
                                },
                            )
                            .size_full(),
                        ),
                )
            })
        })
        // 100% Full-Bleed Edge-to-Edge wgpu/Metal GPU Shader Surface (zero frame, zero border, 0px radius)
        .when(!is_pulse_mode, |stage| {
            stage.when_some(shader_img, |st, img_ref| {
                st.child(
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(viz_fade)
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    paint_shader_image(window, bounds, px(0.0), &img_ref);
                                },
                            )
                            .size_full(),
                        ),
                )
            })
        })
        // Floating Top Minimal Mode / Visualizer Controls over the borderless canvas
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_none()
                .px(px(28.0))
                .pt(px(14.0))
                .child(top_controls),
        )
        // Centerpiece: Vocal-Reactive Kinetic Lyrics OR Exact 0.00px-Concentric Pulse Visualizer + 176×176 Disc (#181)
        .child(if is_lyrics_mode {
            render_kinetic_lyrics_overlay(shell, active_lyric, vocal_boost, palette, cx)
                .into_any_element()
        } else if is_pulse_mode {
            // BOTH `paint_pulse_visualizer` AND the `176×176` circular disc share this EXACT wrapper box
            // so `bounds.center()` == `flex().items_center().justify_center()` with mathematically 0.00px offset!
            div()
                .flex_1()
                .w_full()
                .min_h_0()
                .relative()
                .opacity(viz_fade)
                // Zero-Shader Pure-Vector `Pulse` Canvas (`0 MB` wgpu VRAM, transparent over Dark Glass!)
                .child(
                    div().absolute().inset_0().child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                paint_pulse_visualizer(
                                    window,
                                    bounds,
                                    &metrics,
                                    aura_rgb,
                                    time_sec,
                                    vinyl_phase,
                                    atmo_t,
                                    glass_t,
                                    is_playing,
                                );
                            },
                        )
                        .size_full(),
                    ),
                )
                // Exact 0.00px concentric 176×176 spinning circular album artwork disc
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(180.0))
                                .h(px(180.0))
                                .relative()
                                .flex()
                                .items_center()
                                .justify_center()
                                // Crisp 176×176 circular album artwork disc (anti-aliased 352px 2× Retina mask)
                                .child(
                                    div()
                                        .w(px(176.0))
                                        .h(px(176.0))
                                        .rounded_full()
                                        .overflow_hidden()
                                        .bg(palette.panel)
                                        .border_1()
                                        .border_color(palette.border_strong)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .relative()
                                        .child(if let Some(image) = disc_art {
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
                                                        window,
                                                        bounds,
                                                        orb_colors,
                                                        orb_energy,
                                                        time_sec * 0.6,
                                                    );
                                                },
                                            )
                                            .w(px(136.0))
                                            .h(px(136.0))
                                            .into_any_element()
                                        })
                                        // Subtle concentric vinyl groove ring
                                        .child(
                                            div()
                                                .absolute()
                                                .inset(px(18.0))
                                                .rounded_full()
                                                .border_1()
                                                .border_color(rgba(0xffffff16)),
                                        )
                                        // Tactile precision center spindle ring
                                        .child(
                                            div()
                                                .absolute()
                                                .w(px(28.0))
                                                .h(px(28.0))
                                                .rounded_full()
                                                .bg(rgba(0x0b0a09a6))
                                                .border_1()
                                                .border_color(rgba(0xffffff44))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    div()
                                                        .w(px(9.0))
                                                        .h(px(9.0))
                                                        .rounded_full()
                                                        .bg(rgba(0xf7f5f2dd)),
                                                ),
                                        ),
                                )
                                // Orbiting specular vinyl glint & vocal breathing halo synchronized to vinyl_phase
                                .child(
                                    div().absolute().inset_0().child(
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
                        ),
                )
                .into_any_element()
        } else {
            div().flex_1().into_any_element()
        })
        // Floating Bottom Track Title (Editorial Pause-Glide Marquee) & Artist with generous clearance above Capsule
        .child({
            let marquee_animate = shell.should_animate_marquee(shell.stage_title_hovered);
            let marquee_elapsed = shell.marquee_elapsed_sec();
            let marquee_speed = shell.settings.marquee_speed_px_sec;
            div()
                .w_full()
                .min_w_0()
                .flex_none()
                .px(px(40.0))
                .pt(px(8.0))
                .pb(px(108.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .id("stage-audio-title-marquee")
                        .w_full()
                        .min_w_0()
                        .max_w(px(760.0))
                        .on_hover(cx.listener(|shell, over: &bool, _, cx| {
                            if shell.stage_title_hovered != *over {
                                shell.stage_title_hovered = *over;
                                cx.notify();
                            }
                        }))
                        .child(render_marquee(MarqueeConfig {
                            text: item.title.clone(),
                            font_size: px(26.0),
                            line_height: px(34.0),
                            font_weight: FontWeight::LIGHT,
                            color: palette.text_primary,
                            // Strictly transparent over full-bleed GPU shader (zero opaque dark bars!)
                            fade_bg: rgba(0x00000000).into(),
                            centered_when_fits: true,
                            animate: marquee_animate,
                            elapsed_sec: marquee_elapsed,
                            speed_px_sec: marquee_speed,
                        })),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .max_w(px(560.0))
                        .min_h(px(22.0))
                        .text_center()
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(palette.text_muted)
                        .child(clean_clamp(&item.channel, 48)),
                )
        })
}

fn render_kinetic_lyrics_overlay(
    shell: &ZefluxAppShell,
    active_idx: Option<usize>,
    vocal: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    if shell.lyrics.is_empty() {
        return div()
            .flex_1()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_size(px(18.0))
                    .font_weight(FontWeight::LIGHT)
                    .text_color(palette.text_muted)
                    .child(s.no_synced_lyrics),
            )
            .into_any_element();
    }

    let center = active_idx.unwrap_or(0);
    let start = center.saturating_sub(2);
    let end = (center + 4).min(shell.lyrics.len());
    let slice: Vec<(usize, f64, String)> = shell.lyrics[start..end]
        .iter()
        .enumerate()
        .map(|(offset, l)| (start + offset, l.time_sec, l.text.clone()))
        .collect();

    let spring_pos = shell.lyrics_scroll_spring.value;
    let spring_shift = (spring_pos - center as f32).clamp(-1.5, 1.5);
    let offset_sec = shell.lyrics_offset_sec;

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .relative()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(px(760.0))
                .px(px(36.0))
                .mt(px(-spring_shift * 34.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(16.0))
                .children(slice.into_iter().map(|(idx, ts, text)| {
                    // Continuous 120Hz focus interpolation across lines (zero discrete jump!) (#158)
                    let dist_f = (idx as f32 - spring_pos).abs();
                    let focus = (1.0 - dist_f).clamp(0.0, 1.0);
                    let near = (1.0 - (dist_f - 1.0).max(0.0)).clamp(0.0, 1.0);
                    let font_px = 19.0 + near * 4.0 + focus * (9.0 + vocal * 2.5);
                    let opacity = (0.22 + near * 0.24 + focus * 0.54).clamp(0.20, 1.0);
                    div()
                        .id(SharedString::from(format!("stage-lyric-{idx}")))
                        .w_full()
                        .min_w_0()
                        .text_center()
                        .text_size(px(font_px))
                        .line_height(px(font_px * 1.28))
                        .font_weight(FontWeight::LIGHT)
                        .text_color(palette.text_primary)
                        .opacity(opacity)
                        .cursor_pointer()
                        .hover(|st| st.opacity(0.92))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.seek_to((ts - shell.lyrics_offset_sec).max(0.0), cx);
                        }))
                        .child(clean_clamp(&text, 120))
                })),
        )
        // Subtle Lyrics Sync Offset micro-pill (-0.5s / 0.0s / +0.5s)
        .child(
            div()
                .absolute()
                .bottom(px(8.0))
                .right(px(28.0))
                .h(px(26.0))
                .px(px(4.0))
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
                        .id("stage-lyric-offset-minus")
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded_full()
                        .text_size(px(10.5))
                        .text_color(palette.text_secondary)
                        .cursor_pointer()
                        .hover(|st| st.bg(palette.plate))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.adjust_lyrics_offset(-0.5, cx);
                        }))
                        .child("−0.5s"),
                )
                .child(
                    div()
                        .id("stage-lyric-offset-reset")
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded_full()
                        .text_size(px(10.5))
                        .text_color(if offset_sec.abs() > 0.05 {
                            palette.text_primary
                        } else {
                            palette.text_muted
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.reset_lyrics_offset(cx);
                        }))
                        .child(format!("{:+.1}s", offset_sec)),
                )
                .child(
                    div()
                        .id("stage-lyric-offset-plus")
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded_full()
                        .text_size(px(10.5))
                        .text_color(palette.text_secondary)
                        .cursor_pointer()
                        .hover(|st| st.bg(palette.plate))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.adjust_lyrics_offset(0.5, cx);
                        }))
                        .child("+0.5s"),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_and_fill_aspect_bounds_preserve_16_9_without_distortion() {
        let container = Bounds::new(point(px(0.0), px(0.0)), size(px(1200.0), px(800.0)));
        let fit = fit_aspect_bounds(container, 1920.0, 1080.0);
        assert!((f32::from(fit.size.width) - 1200.0).abs() <= 1.0);
        assert!((f32::from(fit.size.height) - 675.0).abs() <= 1.0);
        assert!((f32::from(fit.origin.y) - 62.5).abs() <= 1.0);

        let fill = fill_aspect_bounds(container, 1920.0, 1080.0);
        assert!((f32::from(fill.size.height) - 800.0).abs() <= 1.0);
        assert!((f32::from(fill.size.width) - 1422.0).abs() <= 1.5);
        assert!(f32::from(fill.origin.x) < 0.0);
    }

    #[test]
    fn speed_labels_format_cleanly_for_hud_pills() {
        assert_eq!(ZefluxAppShell::format_speed_label(0.5), "0.5×");
        assert_eq!(ZefluxAppShell::format_speed_label(0.75), "0.75×");
        assert_eq!(ZefluxAppShell::format_speed_label(1.0), "1×");
        assert_eq!(ZefluxAppShell::format_speed_label(1.25), "1.25×");
        assert_eq!(ZefluxAppShell::format_speed_label(1.5), "1.5×");
        assert_eq!(ZefluxAppShell::format_speed_label(2.0), "2×");
    }
}
