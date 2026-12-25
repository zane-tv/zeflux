use crate::chrome_pane::recorded;
use crate::icons::{render_icon, IconKind};
use crate::loading::{
    render_comments_skeleton, render_liquid_arc_spinner, render_track_list_skeleton,
};
use crate::state::{
    format_queue_subtitle, format_views, ContextMenuOrigin, InspectorTab, ZefluxAppShell,
};
use crate::text::{clean_clamp, DEFAULT_LINE_HEIGHT};
use crate::tooltip::zeflux_tooltip;
use crate::views::row_window::ListViewport;
use gpui::{
    canvas, div, img, point, prelude::*, px, quad, rgb, rgba, size, AnyElement, App, BorderStyle,
    Bounds, BoxShadow, Context, Corners, Edges, ElementInputHandler, FontWeight, Hsla, MouseButton,
    MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, Render, RenderImage, Rgba, SharedString,
    StyleRefinement, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use zeflux_core::{
    lerp_palette, model::format_duration, parse_rich_text, theme::lerp_hsla_via_rgba, CommentSort,
    EqPreset, MediaItem, PlaybackMode, RepeatMode, RichTextSegment, VideoComment, ZefluxPalette,
    EQ_BAND_LABELS,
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

/// Render the Toggleable 340px Right Inspector: the glass rim and the loudness readout follow the
/// sound every frame, everything else is a recorded pane.
pub fn render_inspector(shell: &ZefluxAppShell, palette: &ZefluxPalette) -> impl IntoElement {
    let anim_w = shell.inspector_width_spring.value.clamp(0.0, 340.0);
    let opacity = (anim_w / 340.0).clamp(0.0, 1.0);
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;
    let loudness = (shell.inspector_tab == InspectorTab::Info && shell.current_item.is_some())
        .then(|| live_loudness_text(shell))
        .flatten()
        .map(|text| (shell.live.loudness.clone(), text, palette.text_primary));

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
        .child(recorded(&shell.chrome.inspector, StyleRefinement::default().size_full()))
        .when_some(loudness, |insp, (slot, text, color)| {
            insp.child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, cx| {
                        slot.paint(window, |bounds, window| {
                            paint_telemetry_value(bounds, text, color, window, cx);
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
        })
}

/// Tab bar and body: `Info · Queue · Lyrics · Chapters · EQ · Ambient` (#199).
pub fn render_inspector_content(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> AnyElement {
    let s = shell.strings();
    let pal = *palette;
    let active_tab = shell.inspector_tab;
    let tab_spring = shell.inspector_tab_spring.value.clamp(0.0, 5.0);
    let thumb_fill = palette.cta_fill;

    div()
        .size_full()
        .min_w_0()
        .flex()
        .flex_col()
        // Top 6-Tab Expandable Vector Icon Bar with 120Hz Liquid Spring Sliding Pill (#199)
        .child(
            div()
                .h(px(52.0))
                .px(px(10.0))
                .border_b_1()
                .border_color(palette.border_hairline)
                .flex()
                .items_center()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(34.0))
                        .p(px(3.0))
                        .rounded_full()
                        .bg(palette.plate)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(3.0))
                        .child(
                            div().absolute().inset_0().child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let pad = 3.0_f32;
                                        let gap = 3.0_f32;
                                        let inactive_w = 34.0_f32;
                                        let inner_w =
                                            (f32::from(bounds.size.width) - pad * 2.0).max(60.0);
                                        let active_w =
                                            (inner_w - 5.0 * inactive_w - 5.0 * gap).max(56.0);
                                        let thumb_x = f32::from(bounds.origin.x)
                                            + pad
                                            + tab_spring * (inactive_w + gap);
                                        let thumb_y = f32::from(bounds.origin.y) + 3.0;
                                        let pill = Bounds::new(
                                            point(px(thumb_x), px(thumb_y)),
                                            size(px(active_w), px(28.0)),
                                        );
                                        window.paint_quad(quad(
                                            pill,
                                            Corners::all(px(14.0)),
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
                            let tip_label = tab.label_i18n(&s);
                            let icon_col = if active {
                                palette.cta_text
                            } else {
                                palette.text_secondary
                            };
                            let mut pill = div()
                                .id(SharedString::from(format!("insp-tab-{}", tab.label())))
                                .h(px(28.0))
                                .rounded_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .tooltip(move |_, cx| zeflux_tooltip(tip_label, None, pal, cx))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.select_inspector_tab(tab, cx);
                                }));
                            if active {
                                pill = pill
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(8.0))
                                    .gap(px(5.0))
                                    .text_color(palette.cta_text)
                                    .child(render_icon(tab.icon(), px(14.0), icon_col))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(tip_label),
                                    );
                            } else {
                                pill = pill
                                    .w(px(34.0))
                                    .flex_none()
                                    .hover(|st| st.bg(rgba(0xffffff10)))
                                    .child(render_icon(tab.icon(), px(15.0), icon_col));
                            }
                            pill
                        })),
                ),
        )
        // Scrollable Inspector Body
        .child(
            div()
                .id("inspector-body-scroll")
                .track_scroll(&shell.inspector_scroll)
                .flex_1()
                // Without a definite width taffy lays the body out at two widths and keeps stale
                // sizes for whatever fills a fixed-size box, such as the EQ faders.
                .w_full()
                .min_w_0()
                .overflow_y_scroll()
                .on_scroll_wheel(cx.listener(|shell, _, _, cx| {
                    let max_y = f32::from(shell.inspector_scroll.max_offset().height);
                    let scrolled = -f32::from(shell.inspector_scroll.offset().y);
                    if max_y > 40.0 && scrolled >= max_y - 220.0 {
                        if shell.inspector_tab == InspectorTab::Info {
                            shell.load_more_comments(cx);
                        } else if shell.inspector_tab == InspectorTab::Queue {
                            shell.load_more_autoplay_suggestions(cx);
                        }
                    }
                }))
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
                            InspectorTab::Info => {
                                render_info_tab(shell, palette, cx).into_any_element()
                            }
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
        .into_any_element()
}

/// Momentary level of the output, or `None` while a fixed loudness target is in force.
fn live_loudness_text(shell: &ZefluxAppShell) -> Option<SharedString> {
    if shell.snapshot.dsp.lufs_normalize {
        None
    } else if shell.metrics.rms > 0.0005 {
        Some(format!("{:.1} dBFS", 20.0 * shell.metrics.rms.log10()).into())
    } else {
        Some(SharedString::new_static("Direct"))
    }
}

/// Inspector `Info` Tab (#199): 4 editorial blocks (HD Thumbnail & Channel Header,
/// Smart Description with clickable timestamps/URLs, Stream Telemetry & Tags, Real YouTube Comments).
fn render_info_tab(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let pal = *palette;

    let Some(item) = shell.current_item.clone() else {
        return div()
            .w_full()
            .py(px(36.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .child(render_icon(IconKind::InfoCircle, px(22.0), palette.text_tertiary))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.text_secondary)
                    .child(s.nothing_playing),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(palette.text_muted)
                    .child(s.press_cmd_k),
            )
            .into_any_element();
    };

    let youtube_id = item.source.youtube_id().map(ToString::to_string);
    let cached_entry = shell.active_video_info().cloned();
    let details = cached_entry.as_ref().and_then(|e| e.details.clone());
    let is_loading_details = youtube_id.is_some()
        && shell.video_info_loading_for.as_deref() == youtube_id.as_deref();
    let info_err = shell
        .video_info_error
        .as_ref()
        .filter(|(vid, _)| Some(vid.as_str()) == youtube_id.as_deref())
        .map(|(_, msg)| msg.clone());

    // Block A data: HD thumbnail, full title, stats, clickable channel avatar & subscribe pill
    let thumb_url = details
        .as_ref()
        .and_then(|d| d.thumbnail_hd_url.clone())
        .or_else(|| ZefluxAppShell::effective_thumbnail_url(&item));
    let thumb_img = shell
        .thumbnail_image(thumb_url.as_deref())
        .or_else(|| {
            let fallback = ZefluxAppShell::effective_thumbnail_url(&item);
            shell.thumbnail_image(fallback.as_deref())
        });

    let full_title = details
        .as_ref()
        .map(|d| d.title.clone())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| item.title.clone());

    let mut stat_parts: Vec<String> = Vec::new();
    if let Some(ref v) = details
        .as_ref()
        .and_then(|d| d.view_count_text.clone())
        .filter(|t| !t.trim().is_empty())
    {
        stat_parts.push(v.clone());
    } else if let Some(v) = item.view_count {
        stat_parts.push(format!("{} views", format_views(v)));
    }
    if let Some(ref pub_d) = details
        .as_ref()
        .and_then(|d| d.publish_date_text.clone())
        .or_else(|| item.published_text.clone())
        .filter(|t| !t.trim().is_empty())
    {
        stat_parts.push(pub_d.clone());
    }
    if let Some(ref likes) = details
        .as_ref()
        .and_then(|d| d.like_count_text.clone())
        .filter(|t| !t.trim().is_empty())
    {
        stat_parts.push(format!("♥ {likes}"));
    }
    let stats_line = stat_parts.join(" · ");

    let ch_name = details
        .as_ref()
        .map(|d| d.channel.clone())
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| item.channel.clone());
    let ch_subs = details
        .as_ref()
        .and_then(|d| d.subscriber_count_text.clone())
        .filter(|t| !t.trim().is_empty());
    let ch_avatar_url = details
        .as_ref()
        .and_then(|d| ZefluxAppShell::normalize_https_url(d.channel_avatar_url.as_deref()))
        .or_else(|| shell.channel_avatar_for_item(&item));
    let ch_avatar_img = shell.thumbnail_avatar(ch_avatar_url.as_deref());
    let ch_initial = ch_name
        .chars()
        .next()
        .unwrap_or('·')
        .to_uppercase()
        .to_string();
    let is_subbed = shell.is_item_channel_subscribed(&item);
    let item_for_sub = item.clone();

    // Block B data: Smart Description
    let desc_text = details
        .as_ref()
        .map(|d| d.description.clone())
        .unwrap_or_default();
    let desc_is_long = desc_text.lines().count() > 4 || desc_text.chars().count() > 220;
    let desc_display = if !shell.description_expanded && desc_is_long {
        truncate_description_preview(&desc_text, 4, 220)
    } else {
        desc_text.clone()
    };

    // Block C data: Real Active Stream Telemetry + Share Actions + Clickable Tags
    let video_telemetry = if let Some(ref vs) = shell.active_video_stream {
        let codec = vs
            .codec
            .split('.')
            .next()
            .unwrap_or(&vs.codec)
            .to_ascii_uppercase();
        let res = match vs.height {
            Some(h) if h >= 2160 => "4K".to_string(),
            Some(h) if h >= 1440 => "1440p".to_string(),
            Some(h) if h > 0 => format!("{h}p"),
            _ => vs.badge_label(),
        };
        let fps = vs
            .fps
            .filter(|&f| f > 1.0)
            .map(|f| format!("{}", f.round() as u32))
            .unwrap_or_default();
        let res_fps = if fps.is_empty() {
            res
        } else {
            format!("{res}{fps}")
        };
        if codec.is_empty() {
            res_fps
        } else {
            format!("{codec} · {res_fps}")
        }
    } else if shell.playing_offline_file {
        if shell.snapshot.has_video {
            "Local Video".to_string()
        } else {
            "Local Audio".to_string()
        }
    } else if shell.playback_mode == PlaybackMode::AudioStudio {
        "Audio Studio".to_string()
    } else {
        "—".to_string()
    };

    let audio_telemetry = if let Some(ref a) = shell.active_audio_stream {
        let codec = a
            .codec
            .split('.')
            .next()
            .unwrap_or(&a.codec)
            .to_ascii_uppercase();
        let kbps = a
            .bitrate_kbps
            .filter(|&k| k > 0)
            .map(|k| format!(" · {k} kbps"))
            .unwrap_or_default();
        if codec.is_empty() {
            a.badge_label()
        } else {
            format!("{codec}{kbps}")
        }
    } else if shell.playing_offline_file {
        item.source
            .local_path()
            .and_then(|p| p.extension().and_then(|e| e.to_str()))
            .map(|e| e.to_ascii_uppercase())
            .unwrap_or_else(|| "PCM".to_string())
    } else {
        "—".to_string()
    };

    let dev_sr_khz = shell.services.media.sample_rate() as f32 / 1000.0;
    let output_telemetry = format!("{dev_sr_khz:.1} kHz · 1:1");
    let loudness_telemetry = shell
        .snapshot
        .dsp
        .lufs_normalize
        .then(|| format!("{:.1} LUFS", shell.snapshot.dsp.target_lufs));

    let cur_pos_sec = shell.snapshot.position_sec.max(0.0);
    let cur_pos_label = format!("{} {}", s.copy_at, format_duration(cur_pos_sec));
    let tags: Vec<String> = details
        .as_ref()
        .map(|d| d.tags.iter().take(12).cloned().collect())
        .unwrap_or_default();

    // Block D data: Real YouTube Comments
    let active_sort = shell.comment_sort;
    let total_comments_header = cached_entry
        .as_ref()
        .and_then(|e| e.total_count_text.clone())
        .or_else(|| details.as_ref().and_then(|d| d.comment_count_text.clone()))
        .unwrap_or_else(|| s.comments_label.to_string());
    let comments: Vec<VideoComment> = cached_entry
        .as_ref()
        .map(|e| e.comments_for(active_sort).to_vec())
        .unwrap_or_default();
    let has_more_comments = cached_entry
        .as_ref()
        .and_then(|e| e.next_continuation_for(active_sort))
        .is_some();
    let can_post_comment = youtube_id.is_some()
        && shell.active_account.is_some()
        && !shell.incognito_mode
        && cached_entry
            .as_ref()
            .and_then(|e| e.effective_create_comment_params())
            .is_some();

    let focus_ime = shell.comment_input_focus.clone();
    let entity = cx.entity();
    let caret_alpha = shell.caret_opacity();
    let comment_text_empty = shell.comment_input_text.is_empty();
    let comment_text_trimmed_empty = shell.comment_input_text.trim().is_empty();
    let comment_input_display = if comment_text_empty {
        s.comment_placeholder.to_string()
    } else {
        shell.comment_input_text.clone()
    };
    let comment_posting = shell.comment_posting;
    let comment_active = shell.comment_input_active;

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, window, cx| {
                if shell.comment_input_active {
                    shell.blur_comment_input(window, cx);
                }
            }),
        )
        // =====================================================================
        // BLOCK A — Full-Bleed 16:9 HD Thumbnail + Title, Stats & Channel Header
        // =====================================================================
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.0))
                // 16:9 HD Thumbnail Card with floating glass Save Thumbnail HD button
                .child(
                    div()
                        .w_full()
                        .h(px(174.0))
                        .rounded(px(14.0))
                        .overflow_hidden()
                        .bg(palette.plate)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .relative()
                        .when_some(thumb_img, |box_el, image| {
                            box_el.child(
                                img(image)
                                    .absolute()
                                    .inset_0()
                                    .size_full()
                                    .rounded(px(14.0))
                                    .object_fit(ObjectFit::Cover),
                            )
                        })
                        .when(youtube_id.is_some(), |box_el| {
                            box_el.child(
                                div()
                                    .id("info-save-thumb-hd")
                                    .absolute()
                                    .bottom(px(8.0))
                                    .right(px(8.0))
                                    .w(px(30.0))
                                    .h(px(30.0))
                                    .rounded_full()
                                    .bg(rgba(0x0b0a09cc))
                                    .border_1()
                                    .border_color(rgba(0xffffff38))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(rgba(0x0b0a09ee)))
                                    .tooltip(move |_, cx| {
                                        zeflux_tooltip(s.save_thumbnail_hd, None, pal, cx)
                                    })
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        cx.stop_propagation();
                                        shell.save_hd_thumbnail(cx);
                                    }))
                                    .child(render_icon(
                                        IconKind::Download,
                                        px(14.0),
                                        rgba(0xfdfcfcff).into(),
                                    )),
                            )
                        }),
                )
                // Full Video Title
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(px(14.5))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(full_title),
                )
                // Quiet Stats Line (`views · date · ♥ likes`)
                .when(!stats_line.is_empty(), |col| {
                    col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(11.5))
                            .text_color(palette.text_muted)
                            .child(stats_line),
                    )
                })
                // Channel Row: Clickable 32×32 Circular Avatar + Name/Subs + Subscribe Toggle
                .when(!ch_name.trim().is_empty(), |col| {
                    let sub_label = if is_subbed { s.subscribed } else { s.subscribe };
                    col.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .pt(px(2.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("info-channel-link")
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(9.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.open_channel_from_active_info(cx);
                                    }))
                                    .child(
                                        div()
                                            .w(px(32.0))
                                            .h(px(32.0))
                                            .flex_none()
                                            .rounded_full()
                                            .overflow_hidden()
                                            .bg(palette.plate)
                                            .border_1()
                                            .border_color(palette.border_hairline)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(if let Some(av) = ch_avatar_img {
                                                img(av)
                                                    .size_full()
                                                    .rounded_full()
                                                    .object_fit(ObjectFit::Contain)
                                                    .into_any_element()
                                            } else {
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(palette.text_secondary)
                                                    .child(ch_initial)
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
                                                    .w_full()
                                                    .min_w_0()
                                                    .line_clamp(1)
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(palette.text_primary)
                                                    .child(clean_clamp(&ch_name, 30)),
                                            )
                                            .when_some(ch_subs, |c, subs| {
                                                c.child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .line_clamp(1)
                                                        .text_size(px(10.5))
                                                        .text_color(palette.text_muted)
                                                        .child(subs),
                                                )
                                            }),
                                    ),
                            )
                            .when(youtube_id.is_some(), |row| {
                                row.child(
                                    div()
                                        .id("info-sub-toggle")
                                        .h(px(28.0))
                                        .px(px(11.0))
                                        .flex_none()
                                        .rounded_full()
                                        .bg(if is_subbed {
                                            palette.plate
                                        } else {
                                            palette.cta_fill
                                        })
                                        .border_1()
                                        .border_color(if is_subbed {
                                            palette.border_strong
                                        } else {
                                            palette.cta_fill
                                        })
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if is_subbed {
                                            palette.text_primary
                                        } else {
                                            palette.cta_text
                                        })
                                        .flex()
                                        .items_center()
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.toggle_subscription_for_item(&item_for_sub, cx);
                                        }))
                                        .child(sub_label),
                                )
                            }),
                    )
                }),
        )
        // Error banner with Retry (only if YouTube details fetch failed)
        .when_some(info_err, |col, err| {
            col.child(
                div()
                    .w_full()
                    .p(px(10.0))
                    .rounded(px(12.0))
                    .bg(palette.plate)
                    .border_1()
                    .border_color(palette.border_hairline)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.0))
                            .text_color(palette.text_muted)
                            .child(clean_clamp(&err, 80)),
                    )
                    .child(
                        div()
                            .id("info-retry-btn")
                            .px(px(9.0))
                            .py(px(3.0))
                            .rounded_full()
                            .bg(palette.cta_fill)
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.cta_text)
                            .cursor_pointer()
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.retry_video_info(cx);
                            }))
                            .child(s.retry),
                    ),
            )
        })
        // =====================================================================
        // BLOCK B — Smart Collapsible Description (Timestamps + Clickable URLs)
        // =====================================================================
        .when(youtube_id.is_some(), |col| {
            col.child(
                div()
                    .w_full()
                    .min_w_0()
                    .p(px(11.0))
                    .rounded(px(14.0))
                    .bg(palette.plate)
                    .border_1()
                    .border_color(palette.border_hairline)
                    .flex()
                    .flex_col()
                    .gap(px(7.0))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.text_tertiary)
                            .child(s.description_label.to_uppercase()),
                    )
                    .child(if is_loading_details && desc_text.is_empty() {
                        render_comments_skeleton(
                            0,
                            true,
                            shell.loading_anim_phase,
                            shell.is_reduced_motion(),
                            palette,
                            shell.atmosphere_t,
                        )
                        .into_any_element()
                    } else if desc_text.trim().is_empty() {
                        div()
                            .text_size(px(11.5))
                            .text_color(palette.text_muted)
                            .child(s.no_description)
                            .into_any_element()
                    } else {
                        render_rich_text_body(&desc_display, "desc", palette, cx).into_any_element()
                    })
                    .when(desc_is_long, |card| {
                        let expanded = shell.description_expanded;
                        card.child(
                            div()
                                .id("info-desc-toggle")
                                .pt(px(2.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.description_expanded = !shell.description_expanded;
                                    cx.notify();
                                }))
                                .child(if expanded { s.show_less } else { s.show_more })
                                .child(render_icon(
                                    if expanded {
                                        IconKind::ChevronUp
                                    } else {
                                        IconKind::ChevronDown
                                    },
                                    px(12.0),
                                    palette.text_secondary,
                                )),
                        )
                    }),
            )
        })
        // =====================================================================
        // BLOCK C — Compact Stream Telemetry (Geist Mono), Share Links & Tags
        // =====================================================================
        .child(
            div()
                .w_full()
                .min_w_0()
                .p(px(11.0))
                .rounded(px(14.0))
                .bg(palette.plate)
                .border_1()
                .border_color(palette.border_hairline)
                .flex()
                .flex_col()
                .gap(px(9.0))
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_tertiary)
                        .child(s.telemetry_label.to_uppercase()),
                )
                // 2×2 Monospace Telemetry Grid
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .gap(px(6.0))
                                .child(render_telemetry_cell(s.video, video_telemetry, palette))
                                .child(render_telemetry_cell(s.audio, audio_telemetry, palette)),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .gap(px(6.0))
                                .child(render_telemetry_cell(
                                    s.output_rate,
                                    output_telemetry,
                                    palette,
                                ))
                                .child(render_telemetry_cell(
                                    s.loudness_label,
                                    match loudness_telemetry {
                                        Some(target) => target.into_any_element(),
                                        None => shell
                                            .live
                                            .loudness
                                            .placeholder()
                                            .w_full()
                                            .h(px(TELEMETRY_SIZE * DEFAULT_LINE_HEIGHT))
                                            .into_any_element(),
                                    },
                                    palette,
                                )),
                        ),
                )
                // Copy Link & Copy at MM:SS Quick Pills
                .when(youtube_id.is_some(), |card| {
                    card.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("info-copy-link")
                                    .h(px(26.0))
                                    .px(px(10.0))
                                    .rounded_full()
                                    .bg(palette.canvas)
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.text_primary)
                                    .cursor_pointer()
                                    .hover(|st| st.border_color(palette.border_strong))
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.copy_short_youtube_link(None, cx);
                                    }))
                                    .child(render_icon(
                                        IconKind::Link,
                                        px(12.0),
                                        palette.text_secondary,
                                    ))
                                    .child(s.copy_link),
                            )
                            .child(
                                div()
                                    .id("info-copy-link-ts")
                                    .h(px(26.0))
                                    .px(px(10.0))
                                    .rounded_full()
                                    .bg(palette.canvas)
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(px(11.0))
                                    .font_family("Geist Mono")
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.text_primary)
                                    .cursor_pointer()
                                    .hover(|st| st.border_color(palette.border_strong))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.copy_short_youtube_link(Some(cur_pos_sec), cx);
                                    }))
                                    .child(render_icon(
                                        IconKind::Timestamp,
                                        px(12.0),
                                        rgb(0xff4704).into(),
                                    ))
                                    .child(cur_pos_label),
                            ),
                    )
                })
                // Clickable Tag Pills (clicking searches that tag inside Zeflux)
                .when(!tags.is_empty(), |card| {
                    card.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(palette.text_tertiary)
                                    .child(s.tags_label.to_uppercase()),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .children(tags.into_iter().enumerate().map(|(ti, tag)| {
                                        let label = format!("#{}", clean_clamp(&tag, 22));
                                        div()
                                            .id(SharedString::from(format!("info-tag-{ti}")))
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded_full()
                                            .bg(palette.canvas)
                                            .border_1()
                                            .border_color(palette.border_hairline)
                                            .text_size(px(10.5))
                                            .text_color(palette.text_secondary)
                                            .cursor_pointer()
                                            .hover(|st| {
                                                st.border_color(palette.border_strong)
                                                    .text_color(palette.text_primary)
                                            })
                                            .on_click(cx.listener(
                                                move |shell, _, window, cx| {
                                                    shell.search_tag(tag.clone(), window, cx);
                                                },
                                            ))
                                            .child(label)
                                    })),
                            ),
                    )
                }),
        )
        // =====================================================================
        // BLOCK D — Real YouTube Comments (Sort, Inline IME Composer, Replies)
        // =====================================================================
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.0))
                // Comments Header + Top/Newest Switch
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .line_clamp(1)
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(total_comments_header),
                        )
                        .when(youtube_id.is_some(), |hdr| {
                            hdr.child(
                                div()
                                    .flex_none()
                                    .p(px(2.0))
                                    .rounded_full()
                                    .bg(palette.plate)
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .flex()
                                    .flex_row()
                                    .gap(px(2.0))
                                    .children([
                                        (CommentSort::Top, s.sort_top),
                                        (CommentSort::Newest, s.sort_newest),
                                    ]
                                    .into_iter()
                                    .map(|(sort, lbl)| {
                                        let active = active_sort == sort;
                                        div()
                                            .id(SharedString::from(format!(
                                                "info-sort-{}",
                                                sort.label()
                                            )))
                                            .h(px(22.0))
                                            .px(px(8.0))
                                            .rounded_full()
                                            .bg(if active {
                                                palette.cta_fill
                                            } else {
                                                rgba(0x00000000).into()
                                            })
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if active {
                                                palette.cta_text
                                            } else {
                                                palette.text_secondary
                                            })
                                            .flex()
                                            .items_center()
                                            .whitespace_nowrap()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                shell.set_comment_sort(sort, cx);
                                            }))
                                            .child(lbl)
                                    })),
                            )
                        }),
                )
                // Inline Authenticated Comment Composer (Vietnamese Telex/VNI IME) OR Subtle Hint
                .child(if youtube_id.is_none() {
                    div()
                        .text_size(px(11.5))
                        .text_color(palette.text_muted)
                        .child(s.local_file_no_comments)
                        .into_any_element()
                } else if can_post_comment {
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("info-comment-composer")
                                .track_focus(&shell.comment_input_focus)
                                .flex_1()
                                .min_w_0()
                                .min_h(px(32.0))
                                .px(px(11.0))
                                .py(px(6.0))
                                .rounded(px(16.0))
                                .bg(palette.canvas)
                                .border_1()
                                .border_color(if comment_active {
                                    palette.text_primary
                                } else {
                                    palette.border_hairline
                                })
                                .relative()
                                .flex()
                                .flex_row()
                                .items_center()
                                .cursor_text()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|shell, _, window, cx| {
                                        cx.stop_propagation();
                                        shell.dismiss_video_hud(cx);
                                        shell.focus_comment_input(window, cx);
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
                                .child(if comment_text_empty {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .when(comment_active, |input| {
                                            input.child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(13.0))
                                                    .mr(px(1.5))
                                                    .flex_none()
                                                    .bg(palette.text_primary)
                                                    .opacity(caret_alpha),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_size(px(11.5))
                                                .line_height(px(16.0))
                                                .text_color(palette.text_muted)
                                                .child(comment_input_display),
                                        )
                                        .into_any_element()
                                } else {
                                    let comment_overflow_tail =
                                        comment_input_display.chars().count() > 26;
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .when(comment_overflow_tail, |r| r.justify_end())
                                        .child(
                                            div()
                                                .flex_none()
                                                .whitespace_nowrap()
                                                .text_size(px(11.5))
                                                .line_height(px(16.0))
                                                .text_color(palette.text_primary)
                                                .child(comment_input_display),
                                        )
                                        .when(comment_active, |input| {
                                            input.child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(13.0))
                                                    .ml(px(1.0))
                                                    .flex_none()
                                                    .bg(palette.text_primary)
                                                    .opacity(caret_alpha),
                                            )
                                        })
                                        .into_any_element()
                                }),
                        )
                        .child(
                            div()
                                .id("info-comment-post")
                                .h(px(32.0))
                                .px(px(11.0))
                                .flex_none()
                                .rounded_full()
                                .bg(if comment_text_trimmed_empty || comment_posting {
                                    palette.plate
                                } else {
                                    palette.cta_fill
                                })
                                .text_color(if comment_text_trimmed_empty || comment_posting {
                                    palette.text_muted
                                } else {
                                    palette.cta_text
                                })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .when(!comment_text_trimmed_empty && !comment_posting, |btn| {
                                    btn.cursor_pointer().on_click(cx.listener(
                                        |shell, _, window, cx| {
                                            cx.stop_propagation();
                                            shell.submit_comment(window, cx);
                                        },
                                    ))
                                })
                                .child(render_icon(
                                    IconKind::Send,
                                    px(11.5),
                                    if comment_text_trimmed_empty || comment_posting {
                                        palette.text_muted
                                    } else {
                                        palette.cta_text
                                    },
                                ))
                                .child(if comment_posting {
                                    s.posting_comment
                                } else {
                                    s.post_comment
                                }),
                        )
                        .into_any_element()
                } else if shell.incognito_mode {
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(10.0))
                        .bg(palette.plate)
                        .text_size(px(11.0))
                        .text_color(palette.text_muted)
                        .child(s.incognito_comment_disabled)
                        .into_any_element()
                } else if shell.active_account.is_none() {
                    div()
                        .id("info-signin-comment-hint")
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(10.0))
                        .bg(palette.plate)
                        .text_size(px(11.0))
                        .text_color(palette.text_muted)
                        .cursor_pointer()
                        .hover(|st| st.text_color(palette.text_primary))
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.open_sign_in_modal(cx);
                        }))
                        .child(s.sign_in_to_comment)
                        .into_any_element()
                } else {
                    div().into_any_element()
                })
                // Comments Loading / Error / Empty / List
                .when(youtube_id.is_some(), |col| {
                    if shell.comments_loading && comments.is_empty() {
                        col.child(render_comments_skeleton(
                            4,
                            false,
                            shell.loading_anim_phase,
                            shell.is_reduced_motion(),
                            palette,
                            shell.atmosphere_t,
                        ))
                    } else if let Some(ref cerr) = shell.comments_error {
                        col.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(palette.text_muted)
                                .child(clean_clamp(cerr, 90)),
                        )
                    } else if comments.is_empty() && !is_loading_details {
                        col.child(
                            div()
                                .py(px(10.0))
                                .text_size(px(11.5))
                                .text_color(palette.text_muted)
                                .child(s.no_comments_yet),
                        )
                    } else {
                        col.children(comments.into_iter().enumerate().map(|(idx, comment)| {
                            render_comment_card(shell, &comment, idx, palette, cx)
                        }))
                        .when(has_more_comments || shell.comments_loading_more, |c| {
                            let loading_more = shell.comments_loading_more;
                            c.child(
                                div()
                                    .w_full()
                                    .pt(px(4.0))
                                    .flex()
                                    .justify_center()
                                    .child(
                                        div()
                                            .id("info-comments-load-more")
                                            .h(px(28.0))
                                            .px(px(14.0))
                                            .rounded_full()
                                            .bg(palette.plate)
                                            .border_1()
                                            .border_color(palette.border_hairline)
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_secondary)
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .when(!loading_more, |b| {
                                                b.cursor_pointer()
                                                    .hover(|st| {
                                                        st.border_color(palette.border_strong)
                                                            .text_color(palette.text_primary)
                                                    })
                                                    .on_click(cx.listener(|shell, _, _, cx| {
                                                        shell.load_more_comments(cx);
                                                    }))
                                            })
                                            .when(loading_more, |b| {
                                                b.child(render_liquid_arc_spinner(
                                                    12.0,
                                                    1.5,
                                                    palette.text_secondary,
                                                    shell.loading_anim_phase,
                                                    shell.is_reduced_motion(),
                                                ))
                                            })
                                            .child(s.load_more),
                                    ),
                            )
                        })
                    }
                }),
        )
        .into_any_element()
}

const TELEMETRY_SIZE: f32 = 10.5;
const TELEMETRY_FONT: &str = "Geist Mono";

/// Paint a telemetry value the way `render_telemetry_cell` sets it.
fn paint_telemetry_value(
    bounds: Bounds<Pixels>,
    text: SharedString,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let mut style = window.text_style();
    style.font_family = TELEMETRY_FONT.into();
    style.font_weight = FontWeight::MEDIUM;
    style.color = color;
    let run = style.to_run(text.len());
    let line = window.text_system().shape_line(text, px(TELEMETRY_SIZE), &[run], None);
    let _ = line.paint(bounds.origin, px(TELEMETRY_SIZE * DEFAULT_LINE_HEIGHT), window, cx);
}

fn render_telemetry_cell(
    label: &str,
    value: impl IntoElement,
    palette: &ZefluxPalette,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .px(px(9.0))
        .py(px(6.0))
        .rounded(px(9.0))
        .bg(palette.canvas)
        .border_1()
        .border_color(palette.border_hairline)
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(9.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_tertiary)
                .child(label.to_string()),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .pr(px(2.0))
                .line_clamp(1)
                .text_size(px(TELEMETRY_SIZE))
                .font_family(TELEMETRY_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_primary)
                .child(value),
        )
}

fn truncate_description_preview(text: &str, max_lines: usize, max_chars: usize) -> String {
    let mut out = String::new();
    let mut chars_used = 0usize;
    for (idx, line) in text.lines().enumerate() {
        if idx >= max_lines {
            break;
        }
        if idx > 0 {
            out.push('\n');
            chars_used += 1;
        }
        for ch in line.chars() {
            if chars_used >= max_chars {
                out.push('…');
                return out;
            }
            out.push(ch);
            chars_used += 1;
        }
    }
    if text.len() > out.len() && !out.ends_with('…') {
        out.push('…');
    }
    out
}

/// Render parsed rich text (`zeflux_core::parse_rich_text`) with clickable Ember `#ff4704`
/// `Geist Mono` timestamps (seek active track) and safe clickable `http(s)://` URLs (#199).
fn render_rich_text_body(
    input: &str,
    id_prefix: &str,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let pal = *palette;
    let lines: Vec<&str> = input.split('\n').collect();
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .children(lines.into_iter().enumerate().map(|(li, line)| {
            if line.trim().is_empty() {
                return div().h(px(4.0)).into_any_element();
            }
            let segments = parse_rich_text(line);
            let has_interactive = segments
                .iter()
                .any(|seg| !matches!(seg, RichTextSegment::Text(_)));
            if !has_interactive {
                return div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(12.0))
                    .line_height(px(17.5))
                    .text_color(palette.text_secondary)
                    .child(line.to_string())
                    .into_any_element();
            }
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_x(px(3.0))
                .gap_y(px(2.0))
                .children(segments.into_iter().enumerate().flat_map(|(si, seg)| {
                    match seg {
                        RichTextSegment::Text(txt) => {
                            let mut chunks: Vec<gpui::AnyElement> = Vec::new();
                            for word in txt.split_whitespace() {
                                chunks.push(
                                    div()
                                        .text_size(px(12.0))
                                        .line_height(px(17.5))
                                        .text_color(palette.text_secondary)
                                        .child(word.to_string())
                                        .into_any_element(),
                                );
                            }
                            chunks
                        }
                        RichTextSegment::Timestamp { label, seconds } => {
                            vec![div()
                                .id(SharedString::from(format!("{id_prefix}-ts-{li}-{si}")))
                                .px(px(4.0))
                                .py(px(1.0))
                                .rounded(px(5.0))
                                .bg(rgba(0xff47041a))
                                .hover(|st| st.bg(rgba(0xff470430)))
                                .text_size(px(11.0))
                                .font_family("Geist Mono")
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0xff4704))
                                .cursor_pointer()
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.seek_to(seconds, cx);
                                }))
                                .child(label)
                                .into_any_element()]
                        }
                        RichTextSegment::Url(url) => {
                            let display = url
                                .strip_prefix("https://")
                                .or_else(|| url.strip_prefix("http://"))
                                .unwrap_or(&url);
                            let short = clean_clamp(display, 34);
                            let tip_url = clean_clamp(&url, 72);
                            vec![div()
                                .id(SharedString::from(format!("{id_prefix}-url-{li}-{si}")))
                                .text_size(px(11.5))
                                .line_height(px(17.0))
                                .text_color(palette.text_primary)
                                .underline()
                                .cursor_pointer()
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(tip_url.clone(), None, pal, cx)
                                })
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    let _ = shell.open_external_url(&url);
                                }))
                                .child(short)
                                .into_any_element()]
                        }
                    }
                }))
                .into_any_element()
        }))
}

fn render_comment_card(
    shell: &ZefluxAppShell,
    comment: &VideoComment,
    idx: usize,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let av_url = ZefluxAppShell::normalize_https_url(comment.author_avatar_url.as_deref());
    let av_img = shell.thumbnail_avatar(av_url.as_deref());
    let initial = comment
        .author
        .trim_start_matches('@')
        .chars()
        .next()
        .unwrap_or('·')
        .to_uppercase()
        .to_string();
    let comment_id = comment.id.clone();
    let expanded = shell.expanded_reply_ids.contains(&comment.id);
    let loading_replies = shell.loading_reply_ids.contains(&comment.id);
    let has_replies_control = comment.reply_count > 0
        || !comment.replies.is_empty()
        || comment.replies_continuation.is_some();
    let reply_toggle_label = if expanded {
        s.hide_replies.to_string()
    } else if comment.reply_count > 0 {
        format!("{} {}", comment.reply_count, s.view_replies)
    } else {
        s.view_replies.to_string()
    };
    let cid_toggle = comment_id.clone();
    let cid_more = comment_id.clone();
    let replies = comment.replies.clone();
    let has_more_replies = comment.replies_continuation.is_some();

    div()
        .w_full()
        .min_w_0()
        .p(px(10.0))
        .rounded(px(12.0))
        .bg(palette.plate)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_col()
        .gap(px(6.0))
        // Author Row + Badges + Body
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(9.0))
                // 28×28 Circular Author Avatar
                .child(
                    div()
                        .w(px(28.0))
                        .h(px(28.0))
                        .flex_none()
                        .rounded_full()
                        .overflow_hidden()
                        .bg(palette.canvas)
                        .border_1()
                        .border_color(palette.border_hairline)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if let Some(img_h) = av_img {
                            img(img_h)
                                .size_full()
                                .rounded_full()
                                .object_fit(ObjectFit::Contain)
                                .into_any_element()
                        } else {
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_secondary)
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
                        .gap(px(4.0))
                        // Author + Creator/Pinned Badges + Published Time
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .px(if comment.is_channel_owner {
                                            px(6.0)
                                        } else {
                                            px(0.0)
                                        })
                                        .py(if comment.is_channel_owner {
                                            px(1.0)
                                        } else {
                                            px(0.0)
                                        })
                                        .rounded_full()
                                        .bg(if comment.is_channel_owner {
                                            palette.cta_fill
                                        } else {
                                            rgba(0x00000000).into()
                                        })
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if comment.is_channel_owner {
                                            palette.cta_text
                                        } else {
                                            palette.text_primary
                                        })
                                        .child(clean_clamp(&comment.author, 24)),
                                )
                                .when(comment.is_pinned, |row| {
                                    row.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(2.0))
                                            .text_size(px(10.0))
                                            .text_color(palette.text_tertiary)
                                            .child(render_icon(
                                                IconKind::Pin,
                                                px(10.0),
                                                palette.text_tertiary,
                                            ))
                                            .child(s.pinned_badge),
                                    )
                                })
                                .when(!comment.published_text.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(palette.text_tertiary)
                                            .child(comment.published_text.clone()),
                                    )
                                }),
                        )
                        // Rich Comment Body (clickable timestamps seek active track!)
                        .child(render_rich_text_body(
                            &comment.text,
                            &format!("c{idx}"),
                            palette,
                            cx,
                        ))
                        // Footer: Likes + Hearted + Expandable Replies Toggle
                        .child(
                            div()
                                .pt(px(2.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .when(!comment.like_count_text.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(3.0))
                                            .text_size(px(10.5))
                                            .text_color(palette.text_tertiary)
                                            .child(render_icon(
                                                IconKind::ThumbUp,
                                                px(11.0),
                                                palette.text_tertiary,
                                            ))
                                            .child(comment.like_count_text.clone()),
                                    )
                                })
                                .when(comment.is_hearted, |row| {
                                    row.child(render_icon(
                                        IconKind::HeartFilled,
                                        px(11.0),
                                        rgb(0xff4704).into(),
                                    ))
                                })
                                .when(has_replies_control, |row| {
                                    row.child(
                                        div()
                                            .id(SharedString::from(format!("c-rep-btn-{idx}")))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(3.0))
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_primary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.toggle_comment_replies(
                                                    cid_toggle.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child(reply_toggle_label)
                                            .child(render_icon(
                                                if expanded {
                                                    IconKind::ChevronUp
                                                } else {
                                                    IconKind::ChevronDown
                                                },
                                                px(11.0),
                                                palette.text_secondary,
                                            )),
                                    )
                                }),
                        ),
                ),
        )
        // Expanded Nested Replies
        .when(expanded, |card| {
            card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .pl(px(28.0))
                    .pt(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .children(replies.into_iter().enumerate().map(|(ri, rep)| {
                        let r_av =
                            ZefluxAppShell::normalize_https_url(rep.author_avatar_url.as_deref());
                        let r_img = shell.thumbnail_avatar(r_av.as_deref());
                        let r_init = rep
                            .author
                            .trim_start_matches('@')
                            .chars()
                            .next()
                            .unwrap_or('·')
                            .to_uppercase()
                            .to_string();
                        div()
                            .w_full()
                            .min_w_0()
                            .pl(px(8.0))
                            .border_l_1()
                            .border_color(palette.border_strong)
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(px(7.0))
                            .child(
                                div()
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .flex_none()
                                    .rounded_full()
                                    .overflow_hidden()
                                    .bg(palette.canvas)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(if let Some(ih) = r_img {
                                        img(ih)
                                            .size_full()
                                            .rounded_full()
                                            .object_fit(ObjectFit::Contain)
                                            .into_any_element()
                                    } else {
                                        div()
                                            .text_size(px(9.5))
                                            .text_color(palette.text_secondary)
                                            .child(r_init)
                                            .into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(palette.text_primary)
                                                    .child(clean_clamp(&rep.author, 22)),
                                            )
                                            .when(!rep.published_text.is_empty(), |r| {
                                                r.child(
                                                    div()
                                                        .text_size(px(9.5))
                                                        .text_color(palette.text_tertiary)
                                                        .child(rep.published_text.clone()),
                                                )
                                            }),
                                    )
                                    .child(render_rich_text_body(
                                        &rep.text,
                                        &format!("c{idx}r{ri}"),
                                        palette,
                                        cx,
                                    )),
                            )
                    }))
                    .when(loading_replies, |rcol| {
                        rcol.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(palette.text_muted)
                                .child(s.loading_replies),
                        )
                    })
                    .when(!loading_replies && has_more_replies, |rcol| {
                        rcol.child(
                            div()
                                .id(SharedString::from(format!("c-rep-more-{idx}")))
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.load_more_comment_replies(cid_more.clone(), cx);
                                }))
                                .child(s.load_more),
                        )
                    }),
            )
        })
}

/// Queue and autoplay rows: 32px artwork, 5px padding and a hairline border on both sides.
const QUEUE_ROW_H: f32 = 44.0;
const QUEUE_ROW_GAP: f32 = 5.0;

/// 2-Section Queue (`Your Queue` + Smart `Autoplay` Up Next, #248):
/// - Compact 1-line Crossfade slider (`32px` tall) + dense `32×32` circular-art rows (`10–14` visible).
/// - Strictly omits `· 0:00` when track duration is unknown.
/// - Smart `Autoplay` section with `Auto-Mix`/`Related` badge, `On/Off` pill toggle, Refresh,
///   click-to-play, trailing `+` promote-to-queue button, right-click menu, and infinite scroll!
fn render_queue_tab(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> impl IntoElement {
    let s = shell.strings();
    let pal = *palette;
    let crossfade = shell.snapshot.dsp.crossfade_sec.clamp(0.0, 12.0);
    let current_id = shell.current_item.as_ref().map(|i| i.id.as_str());
    let has_yt_track = shell
        .current_item
        .as_ref()
        .and_then(|i| i.source.youtube_id())
        .is_some();
    let autoplay_on = shell.autoplay_enabled;
    let autoplay_badge = if shell.autoplay_prefer_music {
        s.autoplay_auto_mix
    } else {
        s.autoplay_related
    };
    let can_load_more_autoplay = autoplay_on
        && has_yt_track
        && (shell.autoplay_continuation.is_some()
            || !shell.autoplay_suggestions.is_empty()
            || shell.autoplay_loading_more);

    let queue = &shell.queue;
    let queue_rows = shell.lists.queue_anchor.window(
        &ListViewport::new(&shell.inspector_scroll, shell.view_size, "queue"),
        queue.len(),
        QUEUE_ROW_GAP,
        |_| QUEUE_ROW_H,
    );
    let suggestions = &shell.autoplay_suggestions;
    let suggestion_rows = shell.lists.autoplay_anchor.window(
        &ListViewport::new(&shell.inspector_scroll, shell.view_size, ("autoplay", queue.len())),
        suggestions.len(),
        QUEUE_ROW_GAP,
        |_| QUEUE_ROW_H,
    );
    for item in queue_rows
        .nearby()
        .filter_map(|idx| queue.get(idx))
        .chain(suggestion_rows.nearby().filter_map(|idx| suggestions.get(idx)))
    {
        shell.warm_circle(ZefluxAppShell::effective_thumbnail_url(item).as_deref());
    }

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        // =====================================================================
        // SECTION 1 — Your Queue (Header + Compact 1-Line Crossfade + Dense Rows)
        // =====================================================================
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(format!("{} ({})", s.your_queue, shell.queue.len())),
                )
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
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .id("insp-queue-shuffle")
                                .w(px(24.0))
                                .h(px(24.0))
                                .relative()
                                .rounded_full()
                                .bg(if shuffle_on {
                                    palette.plate
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .border_1()
                                .border_color(if shuffle_on {
                                    palette.border_strong
                                } else {
                                    palette.border_hairline
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|st| st.bg(palette.plate))
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(shuffle_tip, Some("S"), pal, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.toggle_shuffle(cx);
                                }))
                                .child(render_icon(
                                    IconKind::Shuffle,
                                    px(11.5),
                                    if shuffle_on {
                                        palette.spark_violet
                                    } else {
                                        palette.text_secondary
                                    },
                                )),
                        )
                        .child(
                            div()
                                .id("insp-queue-repeat")
                                .w(px(24.0))
                                .h(px(24.0))
                                .relative()
                                .rounded_full()
                                .bg(if repeat_mode.is_active() {
                                    palette.plate
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .border_1()
                                .border_color(if repeat_mode.is_active() {
                                    palette.border_strong
                                } else {
                                    palette.border_hairline
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|st| st.bg(palette.plate))
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(repeat_tip, Some("R"), pal, cx)
                                })
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.cycle_repeat_mode(cx);
                                }))
                                .child(render_icon(
                                    IconKind::Loop,
                                    px(11.5),
                                    if repeat_mode.is_active() {
                                        palette.spark_violet
                                    } else {
                                        palette.text_secondary
                                    },
                                ))
                                .when(repeat_mode == RepeatMode::One, |b| {
                                    b.child(
                                        div()
                                            .absolute()
                                            .top(px(-1.0))
                                            .right(px(-1.0))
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
                                }),
                        )
                        .when(!shell.queue.is_empty(), |r| {
                            r.child(
                                div()
                                    .id("insp-queue-save")
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .text_size(px(10.5))
                                    .text_color(palette.text_secondary)
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.save_queue_as_playlist(cx);
                                    }))
                                    .child(s.save),
                            )
                            .child(
                                div()
                                    .id("insp-queue-clear")
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .text_size(px(10.5))
                                    .text_color(palette.text_muted)
                                    .cursor_pointer()
                                    .hover(|st| st.bg(palette.plate))
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.clear_queue(cx);
                                    }))
                                    .child(s.clear),
                            )
                        })
                }),
        )
        // Compact 1-line Crossfade bar (`32px` tall)
        .child(render_compact_inline_slider(
            "insp-crossfade",
            s.crossfade,
            format!("{crossfade:.1}s"),
            crossfade / 12.0,
            palette,
            cx,
            |shell, frac, cx| {
                let mut dsp = shell.snapshot.dsp.clone();
                dsp.crossfade_sec = (frac * 12.0).round();
                shell.apply_dsp(dsp, cx);
            },
        ))
        // Dense Queue Rows (`py(5)`, `px(7)`, `gap(5)`, `32×32` circular art)
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(QUEUE_ROW_GAP))
                .when(shell.queue.is_empty(), |col| {
                    col.child(
                        div()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(12.0))
                            .bg(palette.canvas)
                            .border_1()
                            .border_color(palette.border_hairline)
                            .text_size(px(11.5))
                            .text_color(palette.text_muted)
                            .child(s.queue_empty),
                    )
                })
                .children(queue_rows.children(|idx| {
                    let Some(item) = queue.entry(idx) else {
                        return div().id("insp-q-row-gone");
                    };
                    let is_cur = current_id == Some(item.id.as_str());
                    let play_item = item.clone();
                    let ctx_item = item.clone();
                    let eff_url = ZefluxAppShell::effective_thumbnail_url(&item);
                    let circle_art = shell.thumbnail_circle(eff_url.as_deref());
                    let default_mode = if item.is_music {
                        PlaybackMode::AudioStudio
                    } else {
                        PlaybackMode::CinemaVideo
                    };
                    let orb_colors = [
                        palette.spark_violet,
                        palette.spark_rose,
                        palette.spark_ember,
                    ];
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
                    let sub_text = format_queue_subtitle(&item.channel, item.duration_sec);

                    div()
                        .id(SharedString::from(format!("insp-q-row-{idx}")))
                        .px(px(7.0))
                        .py(px(5.0))
                        .rounded(px(11.0))
                        .bg(if is_cur {
                            palette.plate
                        } else {
                            palette.canvas
                        })
                        .border_1()
                        .border_color(if is_cur {
                            palette.border_strong
                        } else {
                            palette.border_hairline
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(7.0))
                        .cursor_pointer()
                        .hover(|st| st.border_color(palette.border_strong))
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
                                    MediaItem::clone(&ctx_item),
                                    ev.position,
                                    ContextMenuOrigin::Queue(idx),
                                    None,
                                    cx,
                                );
                            }),
                        )
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.queue_index = Some(idx);
                            let mode = shell.mode_for_track_switch(default_mode);
                            shell.play_item(MediaItem::clone(&play_item), mode, true, cx);
                        }))
                        // Subtle 6-dot drag grip
                        .child(
                            div()
                                .flex_none()
                                .opacity(0.50)
                                .child(render_icon(
                                    IconKind::Grip,
                                    px(11.0),
                                    palette.text_tertiary,
                                )),
                        )
                        // 32×32 Anti-aliased Circular Artwork
                        .child(
                            div()
                                .w(px(32.0))
                                .h(px(32.0))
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
                                    .w(px(24.0))
                                    .h(px(24.0))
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
                                        .line_clamp(1)
                                        .text_size(px(12.0))
                                        .line_height(px(15.5))
                                        .font_weight(if is_cur {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(palette.text_primary)
                                        .child(clean_clamp(&item.title, 30)),
                                )
                                .when(!sub_text.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .line_clamp(1)
                                            .text_size(px(10.5))
                                            .line_height(px(14.0))
                                            .text_color(palette.text_muted)
                                            .child(clean_clamp(&sub_text, 30)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("insp-q-rm-{idx}")))
                                .w(px(20.0))
                                .h(px(20.0))
                                .flex_none()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.0))
                                .text_color(palette.text_tertiary)
                                .hover(|st| st.bg(palette.plate).text_color(palette.text_primary))
                                .tooltip(move |_, cx| {
                                    zeflux_tooltip(s.tt_remove, None, pal, cx)
                                })
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.remove_from_queue(idx, cx);
                                }))
                                .child("×"),
                        )
                })),
        )
        // Subtle Hairline Section Divider
        .child(div().w_full().h(px(1.0)).my(px(2.0)).bg(palette.border_hairline))
        // =====================================================================
        // SECTION 2 — Smart Autoplay Up Next (Auto-Mix / Related + Infinite Scroll)
        // =====================================================================
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.0))
                // Autoplay Header Row (Title + Source Badge + ON/OFF Pill + Refresh)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_none()
                                        .whitespace_nowrap()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child(s.autoplay),
                                )
                                .when(has_yt_track && autoplay_on, |r| {
                                    r.child(
                                        div()
                                            .flex_none()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded_full()
                                            .bg(palette.plate)
                                            .border_1()
                                            .border_color(palette.border_hairline)
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_tertiary)
                                            .whitespace_nowrap()
                                            .child(autoplay_badge),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .when(has_yt_track && autoplay_on, |r| {
                                    r.child(
                                        div()
                                            .id("insp-autoplay-refresh")
                                            .w(px(22.0))
                                            .h(px(22.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(palette.border_hairline)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| st.bg(palette.plate))
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(s.refresh, None, pal, cx)
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                shell.refresh_autoplay_suggestions(true, cx);
                                            }))
                                            .child(render_icon(
                                                IconKind::Refresh,
                                                px(11.0),
                                                palette.text_secondary,
                                            )),
                                    )
                                })
                                .child(
                                    div()
                                        .id("insp-autoplay-toggle")
                                        .h(px(22.0))
                                        .px(px(9.0))
                                        .rounded_full()
                                        .bg(if autoplay_on {
                                            palette.cta_fill
                                        } else {
                                            palette.canvas
                                        })
                                        .border_1()
                                        .border_color(if autoplay_on {
                                            palette.cta_fill
                                        } else {
                                            palette.border_hairline
                                        })
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if autoplay_on {
                                            palette.cta_text
                                        } else {
                                            palette.text_muted
                                        })
                                        .flex()
                                        .items_center()
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|shell, _, _, cx| {
                                            shell.toggle_autoplay(cx);
                                        }))
                                        .child(if autoplay_on {
                                            s.autoplay_on
                                        } else {
                                            s.autoplay_off
                                        }),
                                ),
                        ),
                )
                // Autoplay Body: Paused / Loading / Empty / Dense Rows + Load More
                .child(if !autoplay_on {
                    div()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(10.0))
                        .bg(palette.canvas)
                        .text_size(px(11.0))
                        .text_color(palette.text_muted)
                        .child(s.autoplay_paused_hint)
                        .into_any_element()
                } else if shell.autoplay_loading && shell.autoplay_suggestions.is_empty() {
                    render_track_list_skeleton(
                        4,
                        true,
                        shell.loading_anim_phase,
                        shell.is_reduced_motion(),
                        palette,
                        shell.atmosphere_t,
                    )
                    .into_any_element()
                } else if shell.autoplay_suggestions.is_empty() {
                    div()
                        .px(px(10.0))
                        .py(px(10.0))
                        .text_size(px(11.0))
                        .text_color(palette.text_muted)
                        .child(s.autoplay_empty)
                        .into_any_element()
                } else {
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(QUEUE_ROW_GAP))
                        .children(suggestion_rows.children(
                            |idx| {
                                let Some(item) = suggestions.entry(idx) else {
                                    return div().id("insp-auto-row-gone");
                                };
                                let ctx_item = item.clone();
                                let eff_url = ZefluxAppShell::effective_thumbnail_url(&item);
                                let circle_art = shell.thumbnail_circle(eff_url.as_deref());
                                let orb_colors = [
                                    palette.spark_violet,
                                    palette.spark_rose,
                                    palette.spark_ember,
                                ];
                                let orb_phase = (idx as f32 + 3.0) * 0.85;
                                let sub_text =
                                    format_queue_subtitle(&item.channel, item.duration_sec);

                                div()
                                    .id(SharedString::from(format!("insp-auto-row-{idx}")))
                                    .px(px(7.0))
                                    .py(px(5.0))
                                    .rounded(px(11.0))
                                    .bg(palette.canvas)
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(7.0))
                                    .cursor_pointer()
                                    .hover(|st| st.border_color(palette.border_strong))
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |shell, ev: &MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            shell.open_context_menu(
                                                MediaItem::clone(&ctx_item),
                                                ev.position,
                                                ContextMenuOrigin::General,
                                                None,
                                                cx,
                                            );
                                        }),
                                    )
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.play_autoplay_suggestion(idx, cx);
                                    }))
                                    // 32×32 Circular Art
                                    .child(
                                        div()
                                            .w(px(32.0))
                                            .h(px(32.0))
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
                                                            window, bounds, orb_colors, 0.22,
                                                            orb_phase,
                                                        );
                                                    },
                                                )
                                                .w(px(24.0))
                                                .h(px(24.0))
                                                .into_any_element()
                                            }),
                                    )
                                    // Title + Channel (no `0:00`!)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .line_clamp(1)
                                                    .text_size(px(12.0))
                                                    .line_height(px(15.5))
                                                    .text_color(palette.text_primary)
                                                    .child(clean_clamp(&item.title, 30)),
                                            )
                                            .when(!sub_text.is_empty(), |col| {
                                                col.child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .line_clamp(1)
                                                        .text_size(px(10.5))
                                                        .line_height(px(14.0))
                                                        .text_color(palette.text_muted)
                                                        .child(clean_clamp(&sub_text, 30)),
                                                )
                                            }),
                                    )
                                    // Trailing `+` Promote-to-Queue Button (GPUI vector Plus icon)
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "insp-auto-add-{idx}"
                                            )))
                                            .w(px(24.0))
                                            .h(px(24.0))
                                            .flex_none()
                                            .rounded_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|st| st.bg(palette.plate))
                                            .tooltip(move |_, cx| {
                                                zeflux_tooltip(s.tt_add_to_queue, None, pal, cx)
                                            })
                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.promote_autoplay_to_queue(idx, cx);
                                            }))
                                            .child(render_icon(
                                                IconKind::Plus,
                                                px(12.5),
                                                palette.text_secondary,
                                            )),
                                    )
                            },
                        ))
                        .when(can_load_more_autoplay, |col| {
                            let loading_more = shell.autoplay_loading_more;
                            col.child(
                                div()
                                    .w_full()
                                    .pt(px(4.0))
                                    .flex()
                                    .justify_center()
                                    .child(
                                        div()
                                            .id("insp-autoplay-load-more")
                                            .h(px(26.0))
                                            .px(px(14.0))
                                            .rounded_full()
                                            .bg(palette.plate)
                                            .border_1()
                                            .border_color(palette.border_hairline)
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_secondary)
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .when(!loading_more, |b| {
                                                b.cursor_pointer()
                                                    .hover(|st| {
                                                        st.border_color(palette.border_strong)
                                                            .text_color(palette.text_primary)
                                                    })
                                                    .on_click(cx.listener(|shell, _, _, cx| {
                                                        shell.load_more_autoplay_suggestions(cx);
                                                    }))
                                            })
                                            .when(loading_more, |b| {
                                                b.child(render_liquid_arc_spinner(
                                                    11.5,
                                                    1.5,
                                                    palette.text_secondary,
                                                    shell.loading_anim_phase,
                                                    shell.is_reduced_motion(),
                                                ))
                                            })
                                            .child(s.load_more),
                                    ),
                            )
                        })
                        .into_any_element()
                }),
        )
}

/// Compact 1-line horizontal slider (`32px` tall) for Queue Crossfade (`label | slider | value`, #248).
fn render_compact_inline_slider(
    id: &'static str,
    label: &'static str,
    value_text: String,
    fraction: f32,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
    on_change: impl Fn(&mut ZefluxAppShell, f32, &mut Context<ZefluxAppShell>) + Clone + 'static,
) -> impl IntoElement {
    let clamped = fraction.clamp(0.0, 1.0);
    let pal = *palette;
    let bounds_cell = Rc::new(Cell::new(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(1.0), px(1.0)),
    )));
    let b_paint = Rc::clone(&bounds_cell);
    let b_down = Rc::clone(&bounds_cell);
    let b_move = Rc::clone(&bounds_cell);
    let cb_down = on_change.clone();
    let cb_move = on_change;

    div()
        .w_full()
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(10.0))
        .bg(palette.canvas)
        .border_1()
        .border_color(palette.border_hairline)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(9.0))
        .child(
            div()
                .flex_none()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_secondary)
                .whitespace_nowrap()
                .child(label),
        )
        .child(
            div()
                .id(SharedString::from(id))
                .flex_1()
                .min_w(px(64.0))
                .h(px(22.0))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, ev: &MouseDownEvent, _, cx| {
                        let b = b_down.get();
                        let w = f32::from(b.size.width);
                        if w > 4.0 {
                            let frac = ((f32::from(ev.position.x) - f32::from(b.origin.x)) / w)
                                .clamp(0.0, 1.0);
                            cb_down(shell, frac, cx);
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
                            cb_move(shell, frac, cx);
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
                                    point(px(knob_x - 4.5), px(cy - 4.5)),
                                    size(px(9.0), px(9.0)),
                                ),
                                Corners::all(px(4.5)),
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
        .child(
            div()
                .flex_none()
                .min_w(px(30.0))
                .text_right()
                .text_size(px(10.5))
                .font_family("Geist Mono")
                .text_color(palette.text_muted)
                .whitespace_nowrap()
                .child(value_text),
        )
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
                                        .child(if shell.settings.language == zeflux_core::AppLanguage::Vi {
                                            "Tự bỏ qua quảng cáo"
                                        } else {
                                            "Auto-Skip Ads"
                                        }),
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
                    card.children(shell.sponsors.iter().enumerate().map(|(idx, seg)| {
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
                                    .overflow_hidden()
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
                                    .child(if shell.eq_preset_name_input.is_empty() {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(12.0))
                                                    .mr(px(1.5))
                                                    .flex_none()
                                                    .bg(palette.text_primary)
                                                    .opacity(caret_alpha),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_size(px(11.5))
                                                    .text_color(palette.text_muted)
                                                    .child("Preset name…"),
                                            )
                                            .into_any_element()
                                    } else {
                                        let eq_overflow_tail =
                                            shell.eq_preset_name_input.chars().count() > 20;
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .when(eq_overflow_tail, |r| r.justify_end())
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .whitespace_nowrap()
                                                    .text_size(px(11.5))
                                                    .text_color(palette.text_primary)
                                                    .child(shell.eq_preset_name_input.clone()),
                                            )
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(12.0))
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
                        .children(shell.custom_eq_presets.iter().map(|custom| {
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
