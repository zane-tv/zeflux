use crate::macos_window;
use crate::marquee::{render_marquee, MarqueeConfig};
use crate::state::ZefluxServices;
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, img, prelude::*, px, Bounds, Context, FontWeight, MouseButton, ObjectFit, Pixels,
    Render, RenderImage, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeflux_core::{lerp_palette, model::format_duration, PlaybackMode};
use zeflux_gpu::{
    paint_brand_mark, paint_mini_orb_with_phase, paint_shader_image,
    paint_waveform_scrubber_with_duration, replace_render_image_slot,
};

/// Native floating always-on-top macOS GPUI Mini-Player / Picture-in-Picture window.
pub struct PipWindow {
    services: Arc<ZefluxServices>,
    video_slot: Option<Arc<RenderImage>>,
    video_gen: u64,
    started_at: Instant,
}

impl PipWindow {
    pub fn new(services: Arc<ZefluxServices>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        macos_window::configure_floating_pip_window(window);

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                let alive = this.update(cx, |_, cx| cx.notify()).is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        Self {
            services,
            video_slot: None,
            video_gen: 0,
            started_at: Instant::now(),
        }
    }
}

impl Render for PipWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bridge = self.services.shared_bridge.read().clone();
        let snap = self.services.media.snapshot();
        let metrics = self.services.media.latest_metrics();
        let palette = lerp_palette(bridge.atmosphere_t.max(0.85));

        if bridge.playback_mode == PlaybackMode::CinemaVideo {
            if let Some(frame) = self.services.media.latest_video_frame() {
                if frame.generation != self.video_gen {
                    self.video_gen = frame.generation;
                    replace_render_image_slot(
                        window,
                        &mut self.video_slot,
                        Some(Arc::clone(&frame.render_image)),
                    );
                }
            }
        }

        let title = bridge
            .current_item
            .as_ref()
            .map(|i| i.title.clone())
            .unwrap_or_else(|| "Zeflux".to_string());
        let artist = bridge
            .current_item
            .as_ref()
            .map(|i| crate::text::clean_clamp(&i.channel, 28))
            .unwrap_or_else(|| "Idle".to_string());
        let pip_marquee_animate = bridge.marquee_enabled && bridge.current_item.is_some();
        let pip_marquee_speed = if bridge.marquee_speed_px_sec > 8.0 {
            bridge.marquee_speed_px_sec
        } else {
            36.0
        };
        let pip_marquee_elapsed = self.started_at.elapsed().as_secs_f32();
        let duration_sec = if snap.duration_sec > 0.0 {
            snap.duration_sec
        } else {
            bridge
                .current_item
                .as_ref()
                .map(|i| i.duration_sec)
                .unwrap_or(0.0)
        };
        let progress = if duration_sec > 0.0 {
            (snap.position_sec / duration_sec).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };

        let scrub_bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let scrub_paint = Rc::clone(&scrub_bounds);
        let scrub_down = Rc::clone(&scrub_bounds);

        let video_img = self.video_slot.clone();
        let audio_circle_art = bridge
            .current_item
            .as_ref()
            .and_then(|i| i.thumbnail_url.as_deref())
            .and_then(|u| self.services.thumbnails.get_circle(u));
        let orb_colors = [palette.spark_violet, palette.spark_rose, palette.spark_ember];
        let orb_energy = (metrics.rms * 0.8 + metrics.beat_pulse * 0.4).clamp(0.0, 1.0);
        let orb_phase = self.started_at.elapsed().as_secs_f32() * 0.7;
        let is_video = bridge.playback_mode == PlaybackMode::CinemaVideo && video_img.is_some();

        let peaks = bridge.peaks;
        let chapters = bridge.chapters;
        let sponsors = bridge.sponsors;
        let brand_color = palette.text_primary;

        div()
            .id("zeflux-pip-root")
            .size_full()
            .overflow_hidden()
            .rounded(px(16.0))
            .bg(palette.canvas)
            .border_1()
            .border_color(palette.border_hairline)
            .p(px(10.0))
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(8.0))
            // Top drag header + Morph / Stage / Close buttons
            .child(
                div()
                    .id("pip-drag-bar")
                    .w_full()
                    .h(px(24.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        macos_window::perform_window_drag(window);
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        paint_brand_mark(window, bounds, brand_color, false, 0.0);
                                    },
                                )
                                .w(px(14.0))
                                .h(px(14.0))
                                .flex_none(),
                            )
                            .child(
                                div().flex_1().min_w_0().child(render_marquee(MarqueeConfig {
                                    text: title,
                                    font_size: px(12.0),
                                    line_height: px(16.0),
                                    font_weight: FontWeight::MEDIUM,
                                    color: palette.text_primary,
                                    fade_bg: palette.canvas,
                                    centered_when_fits: false,
                                    animate: pip_marquee_animate,
                                    elapsed_sec: pip_marquee_elapsed,
                                    speed_px_sec: pip_marquee_speed,
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .id("pip-morph")
                                    .h(px(20.0))
                                    .px(px(6.0))
                                    .rounded_full()
                                    .bg(palette.plate)
                                    .text_size(px(10.0))
                                    .text_color(palette.text_secondary)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.services.shared_bridge.write().request_morph = true;
                                    }))
                                    .child("M"),
                            )
                            .child(
                                div()
                                    .id("pip-expand")
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .rounded_full()
                                    .bg(palette.plate)
                                    .text_size(px(10.0))
                                    .text_color(palette.text_secondary)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .tooltip({
                                        let pal = palette;
                                        move |_, cx| zeflux_tooltip("Stage", None, pal, cx)
                                    })
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.services.shared_bridge.write().request_focus_stage =
                                            true;
                                    }))
                                    .child("↗"),
                            )
                            .child(
                                div()
                                    .id("pip-close")
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .rounded_full()
                                    .bg(palette.plate)
                                    .text_size(px(11.0))
                                    .text_color(palette.text_secondary)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .tooltip({
                                        let pal = palette;
                                        move |_, cx| zeflux_tooltip("Close", Some("P"), pal, cx)
                                    })
                                    .on_click(cx.listener(|this, _, window, _| {
                                        this.services.shared_bridge.write().request_close_pip =
                                            true;
                                        window.remove_window();
                                    }))
                                    .child("×"),
                            ),
                    ),
            )
            // Center: Live Video surface or Compact Audio Orb + Transport
            .child(if is_video {
                let img_ref = video_img.unwrap();
                div()
                    .flex_1()
                    .w_full()
                    .rounded(px(10.0))
                    .overflow_hidden()
                    .bg(palette.panel)
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                paint_shader_image(window, bounds, px(10.0), &img_ref);
                            },
                        )
                        .size_full(),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex_1()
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
                            .overflow_hidden()
                            .child(
                                div()
                                    .w(px(44.0))
                                    .h(px(44.0))
                                    .flex_none()
                                    .rounded_full()
                                    .overflow_hidden()
                                    .bg(palette.plate)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(if let Some(circle) = audio_circle_art {
                                        img(circle)
                                            .size_full()
                                            .rounded_full()
                                            .object_fit(ObjectFit::Contain)
                                            .into_any_element()
                                    } else {
                                        canvas(
                                            |_, _, _| {},
                                            move |bounds, _, window, _| {
                                                paint_mini_orb_with_phase(
                                                    window, bounds, orb_colors, orb_energy, orb_phase,
                                                );
                                            },
                                        )
                                        .w(px(36.0))
                                        .h(px(36.0))
                                        .into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .line_clamp(1)
                                    .text_size(px(12.0))
                                    .text_color(palette.text_muted)
                                    .child(artist),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("pip-prev")
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_size(px(11.0))
                                    .text_color(palette.text_secondary)
                                    .hover(|s| s.bg(palette.plate))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.services.shared_bridge.write().request_prev = true;
                                    }))
                                    .child("⏮"),
                            )
                            .child(
                                div()
                                    .id("pip-play")
                                    .w(px(34.0))
                                    .h(px(34.0))
                                    .rounded_full()
                                    .bg(palette.cta_fill)
                                    .text_color(palette.cta_text)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.services.media.toggle_play();
                                        cx.notify();
                                    }))
                                    .child(if snap.is_playing { "❚❚" } else { "▶" }),
                            )
                            .child(
                                div()
                                    .id("pip-next")
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_size(px(11.0))
                                    .text_color(palette.text_secondary)
                                    .hover(|s| s.bg(palette.plate))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.services.shared_bridge.write().request_next = true;
                                    }))
                                    .child("⏭"),
                            ),
                    )
                    .into_any_element()
            })
            // Bottom: Interactive Mini Waveform Scrubber + Timecode
            .child(
                div()
                    .w_full()
                    .h(px(26.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .when(is_video, |row| {
                        row.child(
                            div()
                                .id("pip-vid-play")
                                .w(px(24.0))
                                .h(px(24.0))
                                .rounded_full()
                                .bg(palette.cta_fill)
                                .text_color(palette.cta_text)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(10.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.services.media.toggle_play();
                                    cx.notify();
                                }))
                                .child(if snap.is_playing { "❚❚" } else { "▶" }),
                        )
                    })
                    .child(
                        div()
                            .id("pip-wave-hit")
                            .flex_1()
                            .h(px(24.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    let b = scrub_down.get();
                                    let w = f32::from(b.size.width);
                                    if w > 4.0 && duration_sec > 0.0 {
                                        let frac = ((f32::from(ev.position.x)
                                            - f32::from(b.origin.x))
                                            / w)
                                            .clamp(0.0, 1.0);
                                        this.services.media.seek(duration_sec * frac as f64);
                                        cx.notify();
                                    }
                                }),
                            )
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        scrub_paint.set(bounds);
                                        let dur_opt = (duration_sec > 0.0).then_some(duration_sec);
                                        paint_waveform_scrubber_with_duration(
                                            window,
                                            bounds,
                                            &peaks,
                                            progress,
                                            None,
                                            &chapters,
                                            &sponsors,
                                            dur_opt,
                                            &metrics,
                                            &palette,
                                        );
                                    },
                                )
                                .size_full(),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(palette.text_muted)
                            .child(format_duration(snap.position_sec)),
                    ),
            )
    }
}
