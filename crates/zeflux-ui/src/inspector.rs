use crate::icons::{render_icon, IconKind};
use crate::state::{ContextMenuOrigin, InspectorTab, ZefluxAppShell};
use crate::text::clean_clamp;
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, img, point, prelude::*, px, quad, rgba, size, BorderStyle, Bounds, BoxShadow,
    Context, Corners, Edges, ElementInputHandler, FontWeight, Hsla, MouseButton, MouseDownEvent,
    MouseMoveEvent, ObjectFit, Pixels, Render, RenderImage, Rgba, SharedString, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use zeflux_core::{
    lerp_palette, model::format_duration, theme::lerp_hsla_via_rgba, EqPreset, PlaybackMode,
    ZefluxPalette, EQ_BAND_LABELS,
};
use zeflux_gpu::{
    eq_curve_hit_test, paint_eq_curve_pro, paint_glass_panel_rim, paint_mini_orb_with_phase,
};

#[derive(Clone)]
struct QueueDragPayload {
    from_idx: usize,
    title: String,
    circle_art: Option<Arc<RenderImage>>,
    bg: Hsla,
    border: Hsla,
    text: Hsla,
    plate: Hsla,
}

struct QueueDragGhost(QueueDragPayload);

impl Render for QueueDragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = &self.0;
        div()
            .w(px(270.0))
            .h(px(48.0))
            .px(px(10.0))
            .rounded(px(14.0))
            .bg(p.bg)
            .opacity(0.92)
            .border_1()
            .border_color(p.border)
            .shadow(vec![BoxShadow {
                color: rgba(0x00000055).into(),
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(24.0),
                spread_radius: px(0.0),
            }])
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .w(px(30.0))
                    .h(px(30.0))
                    .flex_none()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(p.plate)
                    .when_some(p.circle_art.clone(), |d, image| {
                        d.child(
                            img(image)
                                .size_full()
                                .rounded_full()
                                .object_fit(ObjectFit::Contain),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text)
                    .child(clean_clamp(&p.title, 28)),
            )
    }
}

/// Render the Toggleable 340px Right Inspector with 5 tabs (`Queue`, `Lyrics`, `Chapters`, `EQ`, `Ambient`).
pub fn render_inspector(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let active_tab = shell.inspector_tab;
    let anim_w = shell.inspector_width_spring.value.clamp(0.0, 340.0);
    let opacity = (anim_w / 340.0).clamp(0.0, 1.0);
    let tab_spring = shell.inspector_tab_spring.value.clamp(0.0, 4.0);
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;
    let thumb_fill = palette.cta_fill;

    // Translucent smoked glass Right Inspector (`alpha 0.52`) in Dark Glass so Cinematic
    // Lighting & macOS vibrancy unify the entire window edge-to-edge (#181).
    let inspector_bg = if glass_t > 0.001 {
        let base = lerp_palette(shell.atmosphere_t).panel;
        let smoked_insp: Hsla = Rgba {
            r: 16.0 / 255.0,
            g: 15.0 / 255.0,
            b: 20.0 / 255.0,
            a: 0.52,
        }
        .into();
        lerp_hsla_via_rgba(base, smoked_insp, glass_t)
    } else {
        palette.panel
    };

    div()
        .id("zeflux-inspector")
        .relative()
        .w(px(anim_w))
        .min_w_0()
        .h_full()
        .flex_none()
        .overflow_hidden()
        .opacity(opacity)
        .bg(inspector_bg)
        .border_l_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_col()
        .when(glass_t > 0.01, |insp| {
            insp.child(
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
        // Top Segmented 5-Tab Pill Switcher with 120Hz Liquid Spring Sliding Thumb (#158)
        .child(
            div()
                .h(px(52.0))
                .px(px(12.0))
                .border_b_1()
                .border_color(palette.border_hairline)
                .flex()
                .items_center()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(32.0))
                        .p(px(2.0))
                        .rounded_full()
                        .bg(palette.plate)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let pad = 2.0_f32;
                                        let gap = 2.0_f32;
                                        let inner_w =
                                            (f32::from(bounds.size.width) - pad * 2.0).max(20.0);
                                        let slot_w = (inner_w - gap * 4.0) / 5.0;
                                        let thumb_x = f32::from(bounds.origin.x)
                                            + pad
                                            + tab_spring * (slot_w + gap);
                                        let thumb_y = f32::from(bounds.origin.y) + 3.0;
                                        let pill = Bounds::new(
                                            point(px(thumb_x), px(thumb_y)),
                                            size(px(slot_w), px(26.0)),
                                        );
                                        window.paint_quad(quad(
                                            pill,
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
                        .children(InspectorTab::ALL.into_iter().map(|tab| {
                            let active = tab == active_tab;
                            div()
                                .id(SharedString::from(format!("insp-tab-{}", tab.label())))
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
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.select_inspector_tab(tab, cx);
                                }))
                                .child(tab.label())
                        })),
                ),
        )
        // Scrollable Inspector Body
        .child(
            div()
                .id("inspector-body-scroll")
                .track_scroll(&shell.inspector_scroll)
                .flex_1()
                .min_w_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .p(px(14.0))
                        .pb(px(96.0))
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .child(match active_tab {
                            InspectorTab::Queue => {
                                render_queue_tab(shell, palette, cx).into_any_element()
                            }
                            InspectorTab::Lyrics => {
                                render_lyrics_tab(shell, palette, cx).into_any_element()
                            }
                            InspectorTab::Chapters => {
                                render_chapters_tab(shell, palette, cx).into_any_element()
                            }
                            InspectorTab::Eq => {
                                render_eq_tab(shell, palette, cx).into_any_element()
                            }
                            InspectorTab::Ambient => {
                                render_ambient_tab(shell, palette, cx).into_any_element()
                            }
                        }),
                ),
        )
}

fn render_queue_tab(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let crossfade = shell.snapshot.dsp.crossfade_sec.clamp(0.0, 12.0);
    let current_id = shell.current_item.as_ref().map(|i| i.id.clone());

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        // Header + Clear / Save
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_secondary)
                        .child(format!("Up Next ({})", shell.queue.len())),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .when(!shell.queue.is_empty(), |r| {
                            r.child(
                                div()
                                    .id("insp-queue-save")
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .text_size(px(11.0))
                                    .text_color(palette.text_secondary)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(palette.plate))
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.save_queue_as_playlist(cx);
                                    }))
                                    .child("Save"),
                            )
                            .child(
                                div()
                                    .id("insp-queue-clear")
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .text_size(px(11.0))
                                    .text_color(palette.text_muted)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(palette.plate))
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.queue.clear();
                                        shell.queue_index = None;
                                        cx.notify();
                                    }))
                                    .child("Clear"),
                            )
                        }),
                ),
        )
        // Crossfade slider
        .child(render_horizontal_slider(
            "insp-crossfade",
            "Crossfade",
            format!("{crossfade:.1}s"),
            crossfade / 12.0,
            palette,
            cx,
            |shell, frac, cx| {
                let mut dsp = shell.snapshot.dsp.clone();
                dsp.crossfade_sec = (frac * 12.0).round() * 1.0;
                shell.apply_dsp(dsp, cx);
            },
        ))
        // Queue rows
        .when(shell.queue.is_empty(), |col| {
            col.child(
                div()
                    .p(px(16.0))
                    .rounded(px(14.0))
                    .bg(palette.canvas)
                    .border_1()
                    .border_color(palette.border_hairline)
                    .text_size(px(12.5))
                    .text_color(palette.text_muted)
                    .child("Queue is empty"),
            )
        })
        .children(shell.queue.iter().cloned().enumerate().map(|(idx, item)| {
            let is_cur = current_id.as_deref() == Some(item.id.as_str());
            let play_item = item.clone();
            let ctx_item = item.clone();
            let circle_art = shell.thumbnail_circle(item.thumbnail_url.as_deref());
            let mode = if item.is_music {
                PlaybackMode::AudioStudio
            } else {
                PlaybackMode::CinemaVideo
            };
            let orb_colors = [palette.spark_violet, palette.spark_rose, palette.spark_ember];
            let orb_phase = idx as f32 * 0.9;
            let drag_payload = QueueDragPayload {
                from_idx: idx,
                title: item.title.clone(),
                circle_art: circle_art.clone(),
                bg: palette.canvas,
                border: palette.border_strong,
                text: palette.text_primary,
                plate: palette.plate,
            };
            let drop_line_color = palette.text_primary;

            div()
                .id(SharedString::from(format!("insp-q-row-{idx}")))
                .px(px(8.0))
                .py(px(7.0))
                .rounded(px(12.0))
                .bg(if is_cur {
                    palette.plate
                } else {
                    palette.canvas
                })
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|s| s.border_color(palette.border_strong))
                .on_drag(drag_payload, |p, _, _, cx| {
                    cx.new(|_| QueueDragGhost(p.clone()))
                })
                .drag_over::<QueueDragPayload>(move |style, dragged, _, _| {
                    if dragged.from_idx == idx {
                        style
                    } else if dragged.from_idx > idx {
                        style.border_t_2().border_color(drop_line_color)
                    } else {
                        style.border_b_2().border_color(drop_line_color)
                    }
                })
                .on_drop(cx.listener(move |shell, dragged: &QueueDragPayload, _, cx| {
                    let dest = if dragged.from_idx < idx {
                        idx + 1
                    } else {
                        idx
                    };
                    shell.reorder_queue(dragged.from_idx, dest, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |shell, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        shell.open_context_menu(
                            ctx_item.clone(),
                            ev.position,
                            ContextMenuOrigin::Queue(idx),
                            None,
                            cx,
                        );
                    }),
                )
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.queue_index = Some(idx);
                    shell.play_item(play_item.clone(), mode, true, cx);
                }))
                // Subtle 6-dot drag grip
                .child(
                    div()
                        .flex_none()
                        .opacity(0.55)
                        .child(render_icon(IconKind::Grip, px(12.0), palette.text_tertiary)),
                )
                // 36×36 Anti-aliased Circular Artwork (zero square corners!)
                .child(
                    div()
                        .w(px(36.0))
                        .h(px(36.0))
                        .flex_none()
                        .rounded_full()
                        .overflow_hidden()
                        .bg(palette.plate)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if let Some(image) = circle_art {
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
                                        window, bounds, orb_colors, 0.25, orb_phase,
                                    );
                                },
                            )
                            .w(px(28.0))
                            .h(px(28.0))
                            .into_any_element()
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(12.5))
                                .line_height(px(17.0))
                                .font_weight(if is_cur {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(palette.text_primary)
                                .child(clean_clamp(&item.title, 26)),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(11.0))
                                .line_height(px(15.0))
                                .text_color(palette.text_muted)
                                .child(clean_clamp(
                                    &format!(
                                        "{} · {}",
                                        item.channel,
                                        format_duration(item.duration_sec)
                                    ),
                                    26,
                                )),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("insp-q-rm-{idx}")))
                        .w(px(22.0))
                        .h(px(22.0))
                        .flex_none()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.0))
                        .text_color(palette.text_tertiary)
                        .hover(|s| s.bg(palette.plate))
                        .tooltip({
                            let pal = *palette;
                            let lbl = shell.strings().tt_remove;
                            move |_, cx| zeflux_tooltip(lbl, None, pal, cx)
                        })
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            shell.remove_from_queue(idx, cx);
                        }))
                        .child("×"),
                )
        }))
}

fn render_lyrics_tab(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    if shell.lyrics.is_empty() {
        return div()
            .w_full()
            .p(px(18.0))
            .rounded(px(14.0))
            .bg(palette.canvas)
            .border_1()
            .border_color(palette.border_hairline)
            .text_size(px(12.5))
            .text_color(palette.text_muted)
            .child("No synced lyrics available for this track")
            .into_any_element();
    }

    let active_idx = shell.active_lyric_index();
    let offset_sec = shell.lyrics_offset_sec;

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        // Compact Lyrics Sync Offset (-0.5s / 0.0s / +0.5s) micro-bar
        .child(
            div()
                .pb(px(4.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(palette.text_muted)
                        .child("Sync"),
                )
                .child(
                    div()
                        .h(px(24.0))
                        .px(px(3.0))
                        .rounded_full()
                        .bg(palette.canvas)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .id("insp-lyric-offset-minus")
                                .px(px(7.0))
                                .py(px(1.0))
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
                                .id("insp-lyric-offset-reset")
                                .px(px(6.0))
                                .py(px(1.0))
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
                                .id("insp-lyric-offset-plus")
                                .px(px(7.0))
                                .py(px(1.0))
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
                ),
        )
        .children(shell.lyrics.iter().enumerate().map(|(idx, line)| {
            let active = active_idx == Some(idx);
            let ts = line.time_sec;
            let text = line.text.clone();
            div()
                .id(SharedString::from(format!("insp-lyric-{idx}")))
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(10.0))
                .bg(if active {
                    palette.plate
                } else {
                    rgba(0x00000000).into()
                })
                .cursor_pointer()
                .hover(|s| s.bg(palette.plate))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.seek_to((ts - shell.lyrics_offset_sec).max(0.0), cx);
                }))
                .child(
                    div()
                        .text_size(if active { px(14.5) } else { px(13.0) })
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            palette.text_primary
                        } else {
                            palette.text_muted
                        })
                        .child(text),
                )
        }))
        .into_any_element()
}

fn render_chapters_tab(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let chapters = shell
        .current_item
        .as_ref()
        .map(|i| i.chapters.clone())
        .unwrap_or_default();
    let pos = shell.snapshot.position_sec;
    let sb_enabled = shell.sponsorblock_enabled;

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        // SponsorBlock Toggle Row
        .child(
            div()
                .p(px(12.0))
                .rounded(px(14.0))
                .bg(palette.canvas)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded_full()
                                        .bg(palette.semantic_sponsor),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child("SponsorBlock"),
                                ),
                        )
                        .child(
                            div()
                                .id("insp-sb-toggle")
                                .h(px(24.0))
                                .px(px(10.0))
                                .rounded_full()
                                .bg(if sb_enabled {
                                    palette.cta_fill
                                } else {
                                    palette.plate
                                })
                                .text_color(if sb_enabled {
                                    palette.cta_text
                                } else {
                                    palette.text_muted
                                })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.sponsorblock_enabled = !shell.sponsorblock_enabled;
                                    shell.save_preferences();
                                    cx.notify();
                                }))
                                .child(if sb_enabled { "On" } else { "Off" }),
                        ),
                )
                .when(!shell.sponsors.is_empty(), |card| {
                    card.children(shell.sponsors.iter().cloned().enumerate().map(|(idx, seg)| {
                        div()
                            .id(SharedString::from(format!("insp-sb-seg-{idx}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.0))
                            .text_color(palette.text_muted)
                            .child(seg.category.label())
                            .child(format!(
                                "{} – {}",
                                format_duration(seg.start_sec),
                                format_duration(seg.end_sec)
                            ))
                    }))
                }),
        )
        // Chapters list
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_secondary)
                        .child(format!("Chapters ({})", chapters.len())),
                )
                .when(chapters.is_empty(), |col| {
                    col.child(
                        div()
                            .p(px(14.0))
                            .rounded(px(14.0))
                            .bg(palette.canvas)
                            .border_1()
                            .border_color(palette.border_hairline)
                            .text_size(px(12.0))
                            .text_color(palette.text_muted)
                            .child("No chapters in this video"),
                    )
                })
                .children(chapters.into_iter().enumerate().map(|(idx, ch)| {
                    let active = pos >= ch.start_sec && pos < ch.end_sec;
                    let start = ch.start_sec;
                    div()
                        .id(SharedString::from(format!("insp-ch-{idx}")))
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(12.0))
                        .bg(if active {
                            palette.plate
                        } else {
                            palette.canvas
                        })
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(|s| s.border_color(palette.border_strong))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.seek_to(start, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .line_clamp(1)
                                .text_size(px(12.5))
                                .font_weight(if active {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(palette.text_primary)
                                .child(clean_clamp(&ch.title, 32)),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(palette.text_muted)
                                .child(format_duration(start)),
                        )
                })),
        )
}

/// Pro 10-Band Interactive EQ Tab (Direct-drag canvas curve + 10 vertical faders + Pre-Amp + Bypass + LUFS + Custom SQLite Presets).
fn render_eq_tab(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let dsp = shell.snapshot.dsp.clone();
    // 120Hz spring-interpolated EQ band gains & preamp (instantaneous on drag, silky glide on preset change!)
    let gains: [f32; 10] = std::array::from_fn(|i| shell.eq_display_gains[i].value);
    let preamp = shell.preamp_display_spring.value;
    let bypass = dsp.bypass;
    let active_band = shell.active_eq_band;
    let pal_copy = *palette;

    let eq_bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let eq_bounds_paint = Rc::clone(&eq_bounds);
    let eq_bounds_down = Rc::clone(&eq_bounds);
    let eq_bounds_move = Rc::clone(&eq_bounds);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        // Header Controls: Bypass 1-click pill + Reset
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child("Equalizer"),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("eq-bypass-pill")
                                .h(px(24.0))
                                .px(px(10.0))
                                .rounded_full()
                                .border_1()
                                .border_color(if bypass {
                                    palette.cta_fill
                                } else {
                                    palette.border_strong
                                })
                                .bg(if bypass {
                                    palette.cta_fill
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .text_color(if bypass {
                                    palette.cta_text
                                } else {
                                    palette.text_secondary
                                })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.toggle_eq_bypass(cx);
                                }))
                                .child(if bypass { "Bypassed" } else { "Bypass" }),
                        )
                        .child(
                            div()
                                .id("eq-reset-pill")
                                .h(px(24.0))
                                .px(px(9.0))
                                .rounded_full()
                                .border_1()
                                .border_color(palette.border_hairline)
                                .text_size(px(11.0))
                                .text_color(palette.text_muted)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(palette.plate))
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.reset_eq(cx);
                                }))
                                .child("Reset"),
                        ),
                ),
        )
        // Interactive Frequency Response Curve Canvas (click or drag frequency nodes directly!)
        .child(
            div()
                .id("eq-curve-canvas-box")
                .w_full()
                .h(px(142.0))
                .rounded(px(14.0))
                .bg(palette.canvas)
                .border_1()
                .border_color(palette.border_hairline)
                .overflow_hidden()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, ev: &MouseDownEvent, _, cx| {
                        let b = eq_bounds_down.get();
                        if let Some((band, gain)) = eq_curve_hit_test(b, ev.position) {
                            shell.active_eq_band = Some(band);
                            shell.eq_dragging = true;
                            let target = if ev.click_count >= 2 { 0.0 } else { gain };
                            shell.set_eq_band(band, target, cx);
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |shell, ev: &MouseMoveEvent, _, cx| {
                    let b = eq_bounds_move.get();
                    if let Some((band, gain)) = eq_curve_hit_test(b, ev.position) {
                        if shell.eq_dragging && ev.dragging() {
                            let target_band = shell.active_eq_band.unwrap_or(band);
                            shell.set_eq_band(target_band, gain, cx);
                        } else {
                            shell.eq_dragging = false;
                            if shell.active_eq_band != Some(band) {
                                shell.active_eq_band = Some(band);
                                cx.notify();
                            }
                        }
                    }
                }))
                .on_hover(cx.listener(|shell, over: &bool, _, cx| {
                    if !*over {
                        shell.eq_dragging = false;
                        shell.active_eq_band = None;
                        cx.notify();
                    }
                }))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            eq_bounds_paint.set(bounds);
                            paint_eq_curve_pro(
                                window,
                                bounds,
                                &gains,
                                preamp,
                                bypass,
                                active_band,
                                &pal_copy,
                            );
                        },
                    )
                    .size_full(),
                ),
        )
        // 10 Individual Interactive Vertical Faders (32Hz – 16kHz, cleanly bounded in 340px Inspector)
        .child(
            div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .p(px(8.0))
                .rounded(px(14.0))
                .bg(palette.canvas)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_row()
                .items_end()
                .justify_between()
                .gap(px(2.0))
                .children((0..10).map(|idx| {
                    let g = gains[idx];
                    let norm = ((g + 12.0) / 24.0).clamp(0.0, 1.0);
                    let fader_bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
                    let fb_paint = Rc::clone(&fader_bounds);
                    let fb_down = Rc::clone(&fader_bounds);
                    let fb_move = Rc::clone(&fader_bounds);
                    let is_active = active_band == Some(idx);

                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(8.5))
                                .text_color(if is_active {
                                    palette.text_primary
                                } else {
                                    palette.text_tertiary
                                })
                                .child(format!("{:+.0}", g)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("eq-fader-{idx}")))
                                .w_full()
                                .max_w(px(24.0))
                                .h(px(86.0))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, ev: &MouseDownEvent, _, cx| {
                                        let b = fb_down.get();
                                        let h = f32::from(b.size.height);
                                        if h > 4.0 {
                                            let target = if ev.click_count >= 2 {
                                                0.0
                                            } else {
                                                let rel = 1.0
                                                    - ((f32::from(ev.position.y)
                                                        - f32::from(b.origin.y))
                                                        / h)
                                                        .clamp(0.0, 1.0);
                                                (rel * 24.0) - 12.0
                                            };
                                            shell.active_eq_band = Some(idx);
                                            shell.set_eq_band(idx, target, cx);
                                        }
                                    }),
                                )
                                .on_mouse_move(cx.listener(
                                    move |shell, ev: &MouseMoveEvent, _, cx| {
                                        if ev.dragging() {
                                            let b = fb_move.get();
                                            let h = f32::from(b.size.height);
                                            if h > 4.0 {
                                                let rel = 1.0
                                                    - ((f32::from(ev.position.y)
                                                        - f32::from(b.origin.y))
                                                        / h)
                                                        .clamp(0.0, 1.0);
                                                shell.active_eq_band = Some(idx);
                                                shell.set_eq_band(idx, (rel * 24.0) - 12.0, cx);
                                            }
                                        }
                                    },
                                ))
                                .child(
                                    canvas(
                                        |_, _, _| {},
                                        move |bounds, _, window, _| {
                                            fb_paint.set(bounds);
                                            let cx_x = f32::from(bounds.origin.x)
                                                + f32::from(bounds.size.width) * 0.5;
                                            let oy = f32::from(bounds.origin.y) + 4.0;
                                            let track_h =
                                                (f32::from(bounds.size.height) - 8.0).max(10.0);
                                            let zero_y = oy + track_h * 0.5;
                                            let knob_y = oy + (1.0 - norm) * track_h;

                                            // Track rail
                                            window.paint_quad(quad(
                                                Bounds::new(
                                                    point(px(cx_x - 1.5), px(oy)),
                                                    size(px(3.0), px(track_h)),
                                                ),
                                                Corners::all(px(1.5)),
                                                pal_copy.border_strong,
                                                Edges::all(px(0.0)),
                                                pal_copy.border_strong,
                                                BorderStyle::Solid,
                                            ));

                                            // Active gain fill from 0dB center to knob
                                            let top_y = zero_y.min(knob_y);
                                            let fill_h = (knob_y - zero_y).abs().max(1.0);
                                            let fill_col = if bypass {
                                                pal_copy.text_tertiary
                                            } else {
                                                pal_copy.text_primary
                                            };
                                            window.paint_quad(quad(
                                                Bounds::new(
                                                    point(px(cx_x - 1.5), px(top_y)),
                                                    size(px(3.0), px(fill_h)),
                                                ),
                                                Corners::all(px(1.5)),
                                                fill_col,
                                                Edges::all(px(0.0)),
                                                fill_col,
                                                BorderStyle::Solid,
                                            ));

                                            // Thumb dot
                                            window.paint_quad(quad(
                                                Bounds::new(
                                                    point(px(cx_x - 4.5), px(knob_y - 4.5)),
                                                    size(px(9.0), px(9.0)),
                                                ),
                                                Corners::all(px(4.5)),
                                                fill_col,
                                                Edges::all(px(0.0)),
                                                fill_col,
                                                BorderStyle::Solid,
                                            ));
                                        },
                                    )
                                    .size_full(),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(9.5))
                                .text_color(palette.text_muted)
                                .child(EQ_BAND_LABELS[idx]),
                        )
                })),
        )
        // Pre-Amp Slider (-12..+12 dB)
        .child(render_horizontal_slider(
            "eq-preamp",
            "Pre-Amp",
            format!("{:+.1} dB", preamp),
            ((preamp + 12.0) / 24.0).clamp(0.0, 1.0),
            palette,
            cx,
            |shell, frac, cx| {
                shell.set_eq_preamp((frac * 24.0) - 12.0, cx);
            },
        ))
        // Built-in Presets (Flat, Studio, Warm, Bass, Vocal, Cinema)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_secondary)
                                .child("Presets"),
                        )
                        .child(
                            div()
                                .id("eq-save-custom-toggle")
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded_full()
                                .border_1()
                                .border_color(palette.border_hairline)
                                .text_size(px(10.5))
                                .text_color(palette.text_secondary)
                                .cursor_pointer()
                                .hover(|s| s.bg(palette.plate))
                                .on_click(cx.listener(|shell, _, window, cx| {
                                    shell.open_eq_preset_input(window, cx);
                                }))
                                .child("+ Save"),
                        ),
                )
                .when(shell.eq_preset_input_open, |col| {
                    let entity = cx.entity().clone();
                    let focus_ime = shell.inline_input_focus.clone();
                    let caret_alpha = shell.caret_opacity();
                    col.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("eq-preset-name-input")
                                    .track_focus(&shell.inline_input_focus)
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(30.0))
                                    .px(px(10.0))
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
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(if shell.eq_preset_name_input.is_empty() {
                                                palette.text_muted
                                            } else {
                                                palette.text_primary
                                            })
                                            .child(if shell.eq_preset_name_input.is_empty() {
                                                "Preset name…".to_string()
                                            } else {
                                                shell.eq_preset_name_input.clone()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(12.0))
                                            .ml(px(1.0))
                                            .bg(palette.text_primary)
                                            .opacity(caret_alpha),
                                    ),
                            )
                            .child(
                                div()
                                    .id("eq-save-custom-confirm")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded_full()
                                    .bg(palette.cta_fill)
                                    .text_color(palette.cta_text)
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|shell, _, window, cx| {
                                        shell.save_current_custom_eq_preset(window, cx);
                                    }))
                                    .child("Save"),
                            ),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(EqPreset::BUILTINS.into_iter().map(|preset| {
                            let active =
                                dsp.preset == preset && dsp.custom_preset_name.is_none();
                            div()
                                .id(SharedString::from(format!("eq-pre-{}", preset.label())))
                                .h(px(26.0))
                                .px(px(10.0))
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
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.apply_eq_preset(preset, cx);
                                }))
                                .child(preset.label())
                        }))
                        // User-saved custom SQLite presets with inline delete
                        .children(shell.custom_eq_presets.iter().cloned().map(|custom| {
                            let active = dsp.custom_preset_name.as_deref()
                                == Some(custom.name.as_str());
                            let load_preset = custom.clone();
                            let del_name = custom.name.clone();
                            div()
                                .id(SharedString::from(format!("eq-custom-{}", custom.name)))
                                .h(px(26.0))
                                .pl(px(10.0))
                                .pr(px(6.0))
                                .rounded_full()
                                .border_1()
                                .border_color(if active {
                                    palette.cta_fill
                                } else {
                                    palette.border_strong
                                })
                                .bg(if active {
                                    palette.cta_fill
                                } else {
                                    palette.canvas
                                })
                                .text_color(if active {
                                    palette.cta_text
                                } else {
                                    palette.text_primary
                                })
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.apply_custom_eq_preset(&load_preset, cx);
                                }))
                                .child(
                                    div()
                                        .max_w(px(140.0))
                                        .line_clamp(1)
                                        .text_size(px(11.0))
                                        .child(custom.name.clone()),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "eq-custom-del-{}",
                                            custom.name
                                        )))
                                        .text_size(px(10.5))
                                        .opacity(0.7)
                                        .tooltip({
                                            let pal = *palette;
                                            let lbl = shell.strings().tt_delete;
                                            move |_, cx| zeflux_tooltip(lbl, None, pal, cx)
                                        })
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.delete_custom_eq_preset(&del_name, cx);
                                        }))
                                        .child("×"),
                                )
                        })),
                ),
        )
        // LUFS -14 dB Toggle + Spatial Width Slider
        .child(
            div()
                .p(px(12.0))
                .rounded(px(14.0))
                .bg(palette.canvas)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child("Loudness"),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(palette.text_muted)
                                .child(format!("{:.1} LUFS", dsp.target_lufs)),
                        ),
                )
                .child(
                    div()
                        .id("eq-lufs-toggle")
                        .h(px(26.0))
                        .px(px(12.0))
                        .rounded_full()
                        .bg(if dsp.lufs_normalize {
                            palette.cta_fill
                        } else {
                            palette.plate
                        })
                        .text_color(if dsp.lufs_normalize {
                            palette.cta_text
                        } else {
                            palette.text_muted
                        })
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .on_click(cx.listener(|shell, _, _, cx| {
                            let mut d = shell.snapshot.dsp.clone();
                            d.lufs_normalize = !d.lufs_normalize;
                            shell.apply_dsp(d, cx);
                        }))
                        .child(if dsp.lufs_normalize { "On" } else { "Off" }),
                ),
        )
        .child(render_horizontal_slider(
            "eq-spatial",
            "Spatial Width",
            format!("{:.0}%", dsp.spatial_width * 100.0),
            (dsp.spatial_width / 1.5).clamp(0.0, 1.0),
            palette,
            cx,
            |shell, frac, cx| {
                let mut d = shell.snapshot.dsp.clone();
                d.spatial_width = frac * 1.5;
                shell.apply_dsp(d, cx);
            },
        ))
}

fn render_ambient_tab(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let amb = shell.snapshot.ambient;
    let sleep_opts: [Option<u32>; 5] = [None, Some(15), Some(30), Some(45), Some(60)];
    let remaining = shell.snapshot.sleep_timer_remaining_sec;

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_primary)
                .child("Soundscape"),
        )
        .child(render_horizontal_slider(
            "amb-vinyl",
            "Vinyl",
            format!("{:.0}%", amb.vinyl_level * 100.0),
            amb.vinyl_level,
            palette,
            cx,
            |shell, frac, cx| {
                let mut a = shell.snapshot.ambient;
                a.vinyl_level = frac;
                shell.apply_ambient(a, cx);
            },
        ))
        .child(render_horizontal_slider(
            "amb-rain",
            "Rain",
            format!("{:.0}%", amb.rain_level * 100.0),
            amb.rain_level,
            palette,
            cx,
            |shell, frac, cx| {
                let mut a = shell.snapshot.ambient;
                a.rain_level = frac;
                shell.apply_ambient(a, cx);
            },
        ))
        .child(render_horizontal_slider(
            "amb-brown",
            "Brown Noise",
            format!("{:.0}%", amb.brown_noise_level * 100.0),
            amb.brown_noise_level,
            palette,
            cx,
            |shell, frac, cx| {
                let mut a = shell.snapshot.ambient;
                a.brown_noise_level = frac;
                shell.apply_ambient(a, cx);
            },
        ))
        // Sleep Timer Section
        .child(
            div()
                .p(px(12.0))
                .rounded(px(14.0))
                .bg(palette.canvas)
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
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child("Sleep Timer"),
                        )
                        .when_some(remaining, |row, sec| {
                            row.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(palette.text_muted)
                                    .child(format_duration(sec)),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(sleep_opts.into_iter().map(|opt| {
                            let active = amb.sleep_timer_mins == opt;
                            let label = match opt {
                                None => "Off".to_string(),
                                Some(m) => format!("{m}m"),
                            };
                            div()
                                .id(SharedString::from(format!("sleep-opt-{label}")))
                                .h(px(26.0))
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
                                    rgba(0x00000000).into()
                                })
                                .text_color(if active {
                                    palette.cta_text
                                } else {
                                    palette.text_secondary
                                })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.set_sleep_timer(opt, cx);
                                }))
                                .child(label)
                        })),
                ),
        )
}

fn render_horizontal_slider(
    id: &'static str,
    label: &'static str,
    value_text: String,
    fraction: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
    on_change: fn(&mut ZefluxAppShell, f32, &mut Context<ZefluxAppShell>),
) -> impl IntoElement {
    let clamped = fraction.clamp(0.0, 1.0);
    let pal = *palette;
    let bounds_cell: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let b_paint = Rc::clone(&bounds_cell);
    let b_down = Rc::clone(&bounds_cell);
    let b_move = Rc::clone(&bounds_cell);

    div()
        .p(px(12.0))
        .rounded(px(14.0))
        .bg(palette.canvas)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(palette.text_muted)
                        .child(value_text),
                ),
        )
        .child(
            div()
                .id(SharedString::from(id))
                .w_full()
                .h(px(20.0))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, ev: &MouseDownEvent, _, cx| {
                        let b = b_down.get();
                        let w = f32::from(b.size.width);
                        if w > 4.0 {
                            let frac = ((f32::from(ev.position.x) - f32::from(b.origin.x)) / w)
                                .clamp(0.0, 1.0);
                            on_change(shell, frac, cx);
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |shell, ev: &MouseMoveEvent, _, cx| {
                    if ev.dragging() {
                        let b = b_move.get();
                        let w = f32::from(b.size.width);
                        if w > 4.0 {
                            let frac = ((f32::from(ev.position.x) - f32::from(b.origin.x)) / w)
                                .clamp(0.0, 1.0);
                            on_change(shell, frac, cx);
                        }
                    }
                }))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            b_paint.set(bounds);
                            let w = f32::from(bounds.size.width);
                            let ox = f32::from(bounds.origin.x);
                            let cy = f32::from(bounds.origin.y)
                                + f32::from(bounds.size.height) * 0.5;
                            window.paint_quad(quad(
                                Bounds::new(point(px(ox), px(cy - 1.5)), size(px(w), px(3.0))),
                                Corners::all(px(1.5)),
                                pal.border_strong,
                                Edges::all(px(0.0)),
                                pal.border_strong,
                                BorderStyle::Solid,
                            ));
                            let fill_w = (w * clamped).max(2.0);
                            window.paint_quad(quad(
                                Bounds::new(
                                    point(px(ox), px(cy - 1.5)),
                                    size(px(fill_w), px(3.0)),
                                ),
                                Corners::all(px(1.5)),
                                pal.text_primary,
                                Edges::all(px(0.0)),
                                pal.text_primary,
                                BorderStyle::Solid,
                            ));
                            let knob_x = ox + w * clamped;
                            window.paint_quad(quad(
                                Bounds::new(
                                    point(px(knob_x - 5.0), px(cy - 5.0)),
                                    size(px(10.0), px(10.0)),
                                ),
                                Corners::all(px(5.0)),
                                pal.text_primary,
                                Edges::all(px(0.0)),
                                pal.text_primary,
                                BorderStyle::Solid,
                            ));
                        },
                    )
                    .size_full(),
                ),
        )
}
