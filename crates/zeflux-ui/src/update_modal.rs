use crate::i18n::format_bytes;
use crate::icons::{render_icon, IconKind};
use crate::state::{UpdateUiState, ZefluxAppShell};
use crate::tooltip::zeflux_tooltip;
use gpui::{
    canvas, div, point, prelude::*, px, quad, rgb, rgba, size, BorderStyle, Bounds, BoxShadow,
    Context, Corners, Edges, FontWeight, MouseButton,
};
use zeflux_core::{UpdateInstallMode, UpdateProgress, UpdateRelease, ZefluxPalette};
use zeflux_gpu::{paint_brand_mark, paint_glass_panel_rim};

/// Format live download telemetry cleanly (`42% · 35.4 / 84.0 MB · 12.4 MB/s`).
pub fn format_update_progress_line(progress: &UpdateProgress) -> String {
    let pct = (progress.fraction() * 100.0).clamp(0.0, 100.0);
    let done = format_bytes(progress.downloaded_bytes);
    let mut parts = vec![format!("{pct:.0}%")];
    if progress.total_bytes > 0 {
        parts.push(format!("{done} / {}", format_bytes(progress.total_bytes)));
    } else {
        parts.push(done);
    }
    if progress.speed_bps.is_finite() && progress.speed_bps > 1024.0 {
        parts.push(format!("{}/s", format_bytes(progress.speed_bps as u64)));
    }
    parts.join(" · ")
}

/// Format first 12 hex characters of a SHA-256 digest safely (never slices mid-UTF8 or out of bounds).
pub fn short_sha256_prefix(hex: &str) -> String {
    hex.chars().take(12).collect()
}

/// Parse GitHub release notes markdown lines into clean heading/bullet/body pairs without raw `#` noise.
fn parse_release_note_lines(raw: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("# "))
        {
            let clean = rest.trim().replace("**", "");
            if !clean.is_empty() {
                out.push((true, clean));
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            let clean = rest.trim().replace("**", "").replace('`', "");
            if !clean.is_empty() {
                out.push((false, format!("• {clean}")));
            }
        } else {
            let clean = trimmed.replace("**", "").replace('`', "");
            if !clean.is_empty() {
                out.push((false, clean));
            }
        }
        if out.len() >= 48 {
            break;
        }
    }
    out
}

/// Smoked-Glass In-App Auto-Updater Modal (#317) harmonious across Editorial Light,
/// Obsidian Cinema, and Dark Glass atmospheres.
pub fn render_update_modal(
    shell: &ZefluxAppShell,
    palette: &ZefluxPalette,
    cx: &mut Context<ZefluxAppShell>,
) -> Option<impl IntoElement> {
    let release: &UpdateRelease = shell.update_state.release()?;
    let s = shell.strings();
    let anim = shell.modal_spring.value.clamp(0.0, 1.0);
    let glass_t = shell.glass_t;
    let lighting_aura = shell.active_lighting_aura_rgb();
    let beat_pulse = shell.metrics.beat_pulse;
    let brand_color = palette.text_primary;
    let current_ver = env!("CARGO_PKG_VERSION");
    let new_ver = release.version.clone();
    let published_date: String = release.published_at.chars().take(10).collect();
    let sha_short = short_sha256_prefix(&release.expected_sha256);
    let asset_size = if release.asset_size_bytes > 0 {
        Some(format_bytes(release.asset_size_bytes))
    } else {
        None
    };
    let is_dev_build = matches!(release.install_mode, UpdateInstallMode::DevBuild);
    let notes = parse_release_note_lines(&release.release_notes);

    let (is_busy, is_locking, progress_frac, status_text, error_text) = match &shell.update_state {
        UpdateUiState::Downloading { progress, .. } => (
            true,
            false,
            Some(progress.fraction().clamp(0.0, 1.0)),
            Some(format!(
                "{}  {}",
                s.update_downloading,
                format_update_progress_line(progress)
            )),
            None,
        ),
        UpdateUiState::Verifying(_) => (true, true, Some(1.0), Some(s.update_verifying.to_string()), None),
        UpdateUiState::Installing(_) => {
            (true, true, Some(1.0), Some(s.update_installing.to_string()), None)
        }
        UpdateUiState::ReadyToRestart(_) => {
            (true, true, Some(1.0), Some(s.update_restarting.to_string()), None)
        }
        UpdateUiState::Error { message, .. } => (false, false, None, None, Some(message.clone())),
        _ => (false, false, None, None, None),
    };

    let ember_color = rgb(0xff4704);
    let ember_badge_bg = rgba(0xff47041c);
    let ember_badge_border = rgba(0xff470455);
    let pal = *palette;

    Some(
        div()
            .id("update-modal-backdrop")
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
                cx.listener(move |shell, _, window, cx| {
                    if !is_locking {
                        shell.dismiss_modals(window, cx);
                    }
                }),
            )
            .child(
                div()
                    .id("update-modal-card")
                    .relative()
                    .w(px(520.0))
                    .max_w(px(540.0))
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
                    .flex_col()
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
                    // Header: Resonant Aperture Mark + Title + Version Transition Pill + Close
                    .child(
                        div()
                            .w_full()
                            .px(px(22.0))
                            .pt(px(20.0))
                            .pb(px(16.0))
                            .border_b_1()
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
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .w(px(38.0))
                                            .h(px(38.0))
                                            .flex_none()
                                            .rounded(px(11.0))
                                            .bg(palette.panel)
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
                                                .w(px(22.0))
                                                .h(px(22.0)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .text_size(px(16.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(palette.text_primary)
                                                    .child(s.update_available),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .px(px(8.0))
                                                            .py(px(2.0))
                                                            .rounded_full()
                                                            .bg(ember_badge_bg)
                                                            .border_1()
                                                            .border_color(ember_badge_border)
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(ember_color)
                                                            .font_family("Geist Mono")
                                                            .whitespace_nowrap()
                                                            .child(format!(
                                                                "v{current_ver} → v{new_ver}"
                                                            )),
                                                    )
                                                    .when(!published_date.is_empty(), |r| {
                                                        r.child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(palette.text_tertiary)
                                                                .font_family("Geist Mono")
                                                                .whitespace_nowrap()
                                                                .child(published_date),
                                                        )
                                                    }),
                                            ),
                                    ),
                            )
                            .when(!is_locking, |hdr| {
                                hdr.child(
                                    div()
                                        .id("update-close-btn")
                                        .w(px(28.0))
                                        .h(px(28.0))
                                        .flex_none()
                                        .rounded_full()
                                        .bg(palette.plate)
                                        .text_size(px(13.0))
                                        .text_color(palette.text_secondary)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|st| st.bg(palette.border_strong))
                                        .tooltip(move |_, cx| {
                                            zeflux_tooltip(s.tt_close, Some("Esc"), pal, cx)
                                        })
                                        .on_click(cx.listener(|shell, _, window, cx| {
                                            shell.dismiss_modals(window, cx);
                                        }))
                                        .child("×"),
                                )
                            }),
                    )
                    // Body: SHA-256 Verified Pill + Release Notes + Progress / Error
                    .child(
                        div()
                            .w_full()
                            .px(px(22.0))
                            .py(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            // Security & Package Metadata Strip
                            .child(
                                div()
                                    .w_full()
                                    .px(px(12.0))
                                    .py(px(8.0))
                                    .rounded(px(12.0))
                                    .bg(palette.panel)
                                    .border_1()
                                    .border_color(palette.border_hairline)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(render_icon(
                                                IconKind::ShieldCheck,
                                                px(13.0),
                                                palette.semantic_sponsor,
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(palette.text_secondary)
                                                    .whitespace_nowrap()
                                                    .child(s.sha256_verified),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(palette.text_tertiary)
                                                    .font_family("Geist Mono")
                                                    .whitespace_nowrap()
                                                    .child(format!("{sha_short}…")),
                                            ),
                                    )
                                    .when_some(asset_size, |r, sz| {
                                        r.child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(palette.text_muted)
                                                .font_family("Geist Mono")
                                                .whitespace_nowrap()
                                                .child(sz),
                                        )
                                    }),
                            )
                            // Scrollable Release Notes Box
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_tertiary)
                                            .child(s.release_notes),
                                    )
                                    .child(
                                        div()
                                            .id("update-notes-scroll")
                                            .w_full()
                                            .max_h(px(210.0))
                                            .overflow_y_scroll()
                                            .p(px(14.0))
                                            .rounded(px(14.0))
                                            .bg(palette.panel)
                                            .border_1()
                                            .border_color(palette.border_hairline)
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .when(notes.is_empty(), |c| {
                                                c.child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .text_color(palette.text_secondary)
                                                        .child(format!(
                                                            "Zeflux v{new_ver} is ready to install."
                                                        )),
                                                )
                                            })
                                            .children(notes.into_iter().map(
                                                |(is_heading, text)| {
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .when(is_heading, |d| d.pt(px(4.0)))
                                                        .text_size(if is_heading {
                                                            px(12.5)
                                                        } else {
                                                            px(12.0)
                                                        })
                                                        .font_weight(if is_heading {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if is_heading {
                                                            palette.text_primary
                                                        } else {
                                                            palette.text_secondary
                                                        })
                                                        .child(text)
                                                },
                                            )),
                                    ),
                            )
                            // Live Download / Verify / Install Progress Bar
                            .when_some(progress_frac, |body, frac| {
                                let track_bg = palette.plate;
                                body.child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_col()
                                        .gap(px(7.0))
                                        .child(
                                            div()
                                                .w_full()
                                                .h(px(6.0))
                                                .rounded_full()
                                                .overflow_hidden()
                                                .child(
                                                    canvas(
                                                        |_, _, _| {},
                                                        move |bounds, _, window, _| {
                                                            window.paint_quad(quad(
                                                                bounds,
                                                                Corners::all(px(3.0)),
                                                                track_bg,
                                                                Edges::all(px(0.0)),
                                                                track_bg,
                                                                BorderStyle::Solid,
                                                            ));
                                                            let fill_w = (f32::from(
                                                                bounds.size.width,
                                                            ) * frac)
                                                                .clamp(0.0, f32::from(bounds.size.width));
                                                            if fill_w > 0.5 {
                                                                let fill_bounds = Bounds::new(
                                                                    bounds.origin,
                                                                    size(
                                                                        px(fill_w),
                                                                        bounds.size.height,
                                                                    ),
                                                                );
                                                                window.paint_quad(quad(
                                                                    fill_bounds,
                                                                    Corners::all(px(3.0)),
                                                                    ember_color,
                                                                    Edges::all(px(0.0)),
                                                                    ember_color,
                                                                    BorderStyle::Solid,
                                                                ));
                                                            }
                                                        },
                                                    )
                                                    .size_full(),
                                                ),
                                        )
                                        .when_some(status_text, |col, txt| {
                                            col.child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(palette.text_muted)
                                                    .font_family("Geist Mono")
                                                    .child(txt),
                                            )
                                        }),
                                )
                            })
                            // Inline Error Banner (retryable)
                            .when_some(error_text, |body, err| {
                                body.child(
                                    div()
                                        .w_full()
                                        .px(px(12.0))
                                        .py(px(9.0))
                                        .rounded(px(12.0))
                                        .bg(ember_badge_bg)
                                        .border_1()
                                        .border_color(ember_badge_border)
                                        .text_size(px(11.5))
                                        .text_color(ember_color)
                                        .child(format!("{}: {err}", s.update_failed)),
                                )
                            }),
                    )
                    // Action Footer: Skip This Version | Later + Update Now
                    .child(
                        div()
                            .w_full()
                            .px(px(22.0))
                            .py(px(15.0))
                            .border_t_1()
                            .border_color(palette.border_hairline)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("update-skip-btn")
                                    .h(px(32.0))
                                    .px(px(10.0))
                                    .rounded_full()
                                    .text_size(px(12.0))
                                    .text_color(if is_busy {
                                        palette.text_tertiary
                                    } else {
                                        palette.text_muted
                                    })
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .when(!is_busy, |b| {
                                        b.cursor_pointer()
                                            .hover(|st| {
                                                st.bg(palette.plate)
                                                    .text_color(palette.text_primary)
                                            })
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                shell.skip_available_update(cx);
                                            }))
                                    })
                                    .child(s.skip_this_version),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("update-later-btn")
                                            .h(px(34.0))
                                            .px(px(14.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(palette.border_strong)
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if is_locking {
                                                palette.text_tertiary
                                            } else {
                                                palette.text_primary
                                            })
                                            .flex()
                                            .items_center()
                                            .whitespace_nowrap()
                                            .when(!is_locking, |b| {
                                                b.cursor_pointer()
                                                    .hover(|st| st.bg(palette.plate))
                                                    .on_click(cx.listener(|shell, _, window, cx| {
                                                        shell.dismiss_modals(window, cx);
                                                    }))
                                            })
                                            .child(s.later),
                                    )
                                    .child(
                                        div()
                                            .id("update-now-btn")
                                            .h(px(34.0))
                                            .px(px(16.0))
                                            .rounded_full()
                                            .bg(if is_busy {
                                                palette.plate
                                            } else {
                                                palette.cta_fill
                                            })
                                            .text_color(if is_busy {
                                                palette.text_muted
                                            } else {
                                                palette.cta_text
                                            })
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .whitespace_nowrap()
                                            .when(!is_busy, |b| {
                                                b.cursor_pointer().on_click(cx.listener(
                                                    |shell, _, _, cx| {
                                                        shell.start_update_install(cx);
                                                    },
                                                ))
                                            })
                                            .child(if is_busy {
                                                s.update_downloading
                                            } else if is_dev_build {
                                                s.open_release_page
                                            } else {
                                                s.update_now
                                            }),
                                    ),
                            ),
                    ),
            ),
    )
}
