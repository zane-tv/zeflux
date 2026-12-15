use gpui::{
    fill, linear_color_stop, linear_gradient, point, px, quad, rgba, size, BorderStyle, Bounds,
    Corners, Edges, Hsla, Path, PathBuilder, Pixels, Point, RenderImage, Rgba, Window,
};
use std::sync::{Arc, OnceLock};
use zeflux_core::{
    AudioMetrics, Chapter, SponsorSegment, ZefluxPalette, LOWER_BLADE, OPTICAL_BEAM,
    OPTICAL_BEAM_MIN_PX, UPPER_BLADE,
};

/// Upper-right half of the 45-degree chromatic Fresnel beam (`#0447ff -> #ff3d8b`)
/// with a 0.25/64 overlap along the diagonal midpoint so Retina AA shows zero seam.
const OPTICAL_BEAM_UPPER_HALF: [(f32, f32); 5] = [
    (0.828125, 0.125),
    (0.875, 0.125),
    (0.875, 0.171875),
    (0.51953125, 0.52734375),
    (0.47265625, 0.48046875),
];

/// Lower-left half of the 45-degree chromatic Fresnel beam (`#ff3d8b -> #ff4704`).
const OPTICAL_BEAM_LOWER_HALF: [(f32, f32); 5] = [
    (0.48046875, 0.47265625),
    (0.52734375, 0.51953125),
    (0.171875, 0.875),
    (0.125, 0.875),
    (0.125, 0.828125),
];

/// Soft expanded beam silhouette painted behind the active Fresnel beam when `playing_glow > 0`.
const OPTICAL_BEAM_GLOW: [(f32, f32); 6] = [
    (0.808, 0.115),
    (0.885, 0.115),
    (0.885, 0.192),
    (0.192, 0.885),
    (0.115, 0.885),
    (0.115, 0.808),
];

/// Paint a `ShaderEngine` offscreen `RenderImage` directly inside a GPUI canvas/element paint pass.
pub fn paint_shader_image(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    corner_radius: Pixels,
    image: &Arc<RenderImage>,
) {
    let Some((_, _, w, h)) = valid_bounds(bounds, 1.0, 1.0) else {
        return;
    };
    let r = clamp_finite(f32::from(corner_radius), 0.0, w.min(h) * 0.5, 0.0);
    let _ = window.paint_image(bounds, Corners::all(px(r)), Arc::clone(image), 0, false);
}

fn build_normalized_poly(bounds: Bounds<Pixels>, verts: &[(f32, f32)]) -> Option<Path<Pixels>> {
    if verts.len() < 3 {
        return None;
    }
    let (ox, oy, w, h) = valid_bounds(bounds, 0.5, 0.5)?;
    let side = w.min(h);
    let ox = ox + (w - side) * 0.5;
    let oy = oy + (h - side) * 0.5;

    let mut builder = PathBuilder::fill();
    let (u0, v0) = verts[0];
    builder.move_to(point(px(ox + u0 * side), px(oy + v0 * side)));
    for &(u, v) in &verts[1..] {
        builder.line_to(point(px(ox + u * side), px(oy + v * side)));
    }
    builder.close();
    builder.build().ok()
}

/// Renders the Zeflux **Resonant Aperture "Z"** (`64x64` Euclidean dyadic vertices from
/// `zeflux_core::brand`) natively using GPUI `PathBuilder`.
///
/// - At `<= 17px` (e.g. `16px` macOS Menu Bar), renders crisp pure monochrome blades only,
///   strictly obeying `OPTICAL_BEAM_MIN_PX` silhouette discipline.
/// - At `>= 18px` with `optical_beam == true`, renders the 3-stop `#0447ff -> #ff3d8b -> #ff4704`
///   diagonal Fresnel refraction beam centered inside the `3:6:3` aperture slit, subtly
///   illuminated by `playing_glow` (`0.0..=1.0`) while keeping both prism blades static.
pub fn paint_brand_mark(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    color: Hsla,
    optical_beam: bool,
    playing_glow: f32,
) {
    let Some((_, _, w, h)) = valid_bounds(bounds, 0.5, 0.5) else {
        return;
    };
    let min_side = w.min(h);

    let glow = if playing_glow.is_finite() {
        playing_glow.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let show_beam = optical_beam && min_side >= OPTICAL_BEAM_MIN_PX;

    // Subtle chromatic bloom strictly behind the Fresnel slit during live playback
    if show_beam && glow > 0.01 {
        if let Some(glow_path) = build_normalized_poly(bounds, &OPTICAL_BEAM_GLOW) {
            let glow_alpha = (0.14 + 0.24 * glow).clamp(0.0, 0.42);
            let glow_bg = linear_gradient(
                225.0,
                linear_color_stop(with_alpha(rgb_hsla(0x0447ff), glow_alpha), 0.0),
                linear_color_stop(with_alpha(rgb_hsla(0xff4704), glow_alpha), 1.0),
            );
            window.paint_path(glow_path, glow_bg);
        }
    }

    // Two opposing 180-degree point-symmetric aperture prism blades
    if let Some(upper) = build_normalized_poly(bounds, &UPPER_BLADE) {
        window.paint_path(upper, color);
    }
    if let Some(lower) = build_normalized_poly(bounds, &LOWER_BLADE) {
        window.paint_path(lower, color);
    }

    // Diagonal 45-degree Fresnel refraction beam (#0447ff -> #ff3d8b -> #ff4704)
    if show_beam {
        let beam_alpha = (0.88 + 0.12 * glow).clamp(0.0, 1.0);
        let violet = with_alpha(rgb_hsla(0x0447ff), beam_alpha);
        let rose = with_alpha(rgb_hsla(0xff3d8b), beam_alpha);
        let ember = with_alpha(rgb_hsla(0xff4704), beam_alpha);

        if min_side >= 22.0 {
            if let Some(upper_half) = build_normalized_poly(bounds, &OPTICAL_BEAM_UPPER_HALF) {
                let grad_upper = linear_gradient(
                    225.0,
                    linear_color_stop(violet, 0.0),
                    linear_color_stop(rose, 1.0),
                );
                window.paint_path(upper_half, grad_upper);
            }
            if let Some(lower_half) = build_normalized_poly(bounds, &OPTICAL_BEAM_LOWER_HALF) {
                let grad_lower = linear_gradient(
                    225.0,
                    linear_color_stop(rose, 0.0),
                    linear_color_stop(ember, 1.0),
                );
                window.paint_path(lower_half, grad_lower);
            }
        } else if let Some(beam) = build_normalized_poly(bounds, &OPTICAL_BEAM) {
            let grad = linear_gradient(
                225.0,
                linear_color_stop(violet, 0.0),
                linear_color_stop(ember, 1.0),
            );
            window.paint_path(beam, grad);
        }
    }
}

/// High-DPI Tactile Waveform Scrubber renderer (`gpui::canvas` hardware quads).
///
/// Renders rounded amplitude bars with live acoustic playhead deflection, `#12a574`
/// SponsorBlock segment underlines, hairline chapter tick notches, hover preview highlight,
/// and a reactive `#ff4704` Ember Orange playhead spark.
///
/// When chapter/sponsor timestamps are in seconds rather than normalized `0.0..=1.0`,
/// prefer [`paint_waveform_scrubber_with_duration`] when total track duration is known;
/// this 9-argument entry point infers total duration gracefully if timestamps exceed `1.0`.
#[allow(clippy::too_many_arguments)]
pub fn paint_waveform_scrubber(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    peaks: &[f32],
    progress: f32,
    hover_progress: Option<f32>,
    chapters: &[Chapter],
    sponsors: &[SponsorSegment],
    metrics: &AudioMetrics,
    palette: &ZefluxPalette,
) {
    paint_waveform_scrubber_with_duration(
        window,
        bounds,
        peaks,
        progress,
        hover_progress,
        chapters,
        sponsors,
        None,
        metrics,
        palette,
    );
}

/// Full-precision variant of [`paint_waveform_scrubber`] accepting explicit `duration_sec`
/// for pinpoint SponsorBlock and chapter alignment on tracks of any length.
#[allow(clippy::too_many_arguments)]
pub fn paint_waveform_scrubber_with_duration(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    peaks: &[f32],
    progress: f32,
    hover_progress: Option<f32>,
    chapters: &[Chapter],
    sponsors: &[SponsorSegment],
    duration_sec: Option<f64>,
    metrics: &AudioMetrics,
    palette: &ZefluxPalette,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 8.0, 8.0) else {
        return;
    };

    let progress = clamp01(progress);
    let hover = hover_progress.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));

    let rms = clamp01(metrics.rms);
    let beat = clamp01(metrics.beat_pulse);
    let sub_bass = clamp01(metrics.sub_bass);
    let is_active = rms > 0.015 || beat > 0.015;

    let top_pad = 3.0_f32;
    let bottom_rail = 6.0_f32;
    let wave_h = (h - top_pad - bottom_rail).max(6.0);
    let center_y = oy + top_pad + wave_h * 0.5;
    let pad_x = 2.0_f32;
    let usable_w = (w - pad_x * 2.0).max(8.0);

    let desired_bars = ((usable_w / 4.2).floor() as usize).clamp(24, 180);
    let desired_bars = if peaks.is_empty() {
        desired_bars.min(96)
    } else {
        desired_bars.min(peaks.len().max(24))
    };
    let step_x = usable_w / (desired_bars as f32);
    let bar_w = (step_x * 0.56).clamp(1.5, 2.8);
    let bar_radius = Corners::all(px(bar_w * 0.5));
    let playhead_idx = progress * ((desired_bars.saturating_sub(1)) as f32);
    let inv_bars_m1 = if desired_bars > 1 {
        1.0 / ((desired_bars - 1) as f32)
    } else {
        0.0
    };
    let trail_span = (desired_bars as f32 * 0.24).clamp(6.0, 22.0);
    let inv_trail_span = 1.0 / trail_span;
    let lens_lift = if is_active {
        0.24 + beat * 0.18 + rms * 0.08
    } else {
        0.10
    };
    let ripple_gain = rms * 0.12 + sub_bass * 0.10;
    let ember_gain = if is_active {
        0.62 + beat * 0.34
    } else {
        0.38
    };
    let spark_gain = if is_active {
        0.68 + beat * 0.32
    } else {
        0.44
    };
    let base_x = ox + pad_x + (step_x - bar_w) * 0.5;
    let bar_h_scale = wave_h * 0.84;

    // Pre-convert RGBA endpoints & hoist static bar colors to skip ~180 Hsla<->Rgba conversions/frame
    let played_rgba = Rgba::from(palette.waveform_played);
    let ember_rgba = Rgba::from(palette.spark_ember);
    let played_plain_col = with_alpha(palette.waveform_played, 0.96);
    let played_hover_behind_col = with_alpha(palette.waveform_played, 0.56);
    let hover_ahead_paint = with_alpha(
        lerp_hsla(palette.waveform_unplayed, palette.waveform_played, 0.45),
        0.78,
    );
    let unplayed_paint = with_alpha(palette.waveform_unplayed, 0.88);

    // 1. Vertical rounded amplitude micro-bars with live acoustic playhead deflection
    for i in 0..desired_bars {
        let fi = i as f32;
        let frac = fi * inv_bars_m1;

        let raw_amp = if peaks.is_empty() {
            // Subtle architectural placeholder envelope while real peaks analyze asynchronously
            0.22 + 0.46 * (fi * 0.23).sin().abs() * (0.45 + 0.55 * (fi * 0.09).cos().abs())
        } else {
            // Peak-max downsample across the bin window so sharp transients are preserved
            let start_idx = (i * peaks.len()) / desired_bars;
            let end_idx = (((i + 1) * peaks.len()) / desired_bars)
                .max(start_idx + 1)
                .min(peaks.len());
            let mut max_v = 0.0_f32;
            for &v in &peaks[start_idx..end_idx] {
                if v.is_finite() && v > max_v {
                    max_v = v;
                }
            }
            max_v
        };
        let amp = if raw_amp.is_finite() {
            raw_amp.clamp(0.08, 1.0)
        } else {
            0.15
        };

        let dist = (fi - playhead_idx).abs();
        // Optical lens magnifier ripple within +/-4 slots of playhead (1.0 -> 1.24 + beat*0.18)
        let lens_scale = if dist < 4.5 {
            let u = (dist * (1.0 / 4.5)).clamp(0.0, 1.0);
            let bell = 0.5 * (1.0 + (u * std::f32::consts::PI).cos());
            1.0 + bell * lens_lift
        } else {
            1.0
        };
        let acoustic_ripple = if is_active && dist < 6.0 {
            (-(dist * dist) * 0.1).exp() * ripple_gain
        } else {
            0.0
        };

        let bar_h = (amp * bar_h_scale * (lens_scale + acoustic_ripple)).clamp(3.0, wave_h);
        let bx = base_x + fi * step_x;
        let by = center_y - bar_h * 0.5;

        let is_played = frac <= progress;
        let is_hover_ahead = hover.is_some_and(|hp| frac > progress && frac <= hp);
        let is_hover_behind = hover.is_some_and(|hp| frac < progress && frac >= hp);

        let mut bar_col = if is_played {
            // Smooth luminous gradient along played bars warming toward Ember (#ff4704) near playhead
            let trail_delta = (playhead_idx - fi).max(0.0);
            if trail_delta >= trail_span {
                if is_hover_behind {
                    played_hover_behind_col
                } else {
                    played_plain_col
                }
            } else {
                let approach = (1.0 - trail_delta * inv_trail_span).clamp(0.0, 1.0);
                let ember_tint = (approach * approach * ember_gain).clamp(0.0, 1.0);
                let alpha = if is_hover_behind { 0.56 } else { 0.96 };
                lerp_rgba_with_alpha(played_rgba, ember_rgba, ember_tint, alpha)
            }
        } else if is_hover_ahead {
            hover_ahead_paint
        } else {
            unplayed_paint
        };

        // Crisp Ember Orange (#ff4704) ignition on bars immediately straddling the live playhead
        if dist < 1.55 {
            let spark_mix = ((1.0 - dist * (1.0 / 1.55)) * spark_gain).clamp(0.0, 1.0);
            bar_col = lerp_rgba_with_alpha(Rgba::from(bar_col), ember_rgba, spark_mix, 1.0);
        }

        let bar_bounds = Bounds::new(point(px(bx), px(by)), size(px(bar_w), px(bar_h)));
        window.paint_quad(fill(bar_bounds, bar_col).corner_radii(bar_radius));
    }

    // Resolve total duration for chapter/sponsor normalization
    let inferred_max = chapters
        .iter()
        .map(|c| c.end_sec.max(c.start_sec))
        .chain(sponsors.iter().map(|s| s.end_sec.max(s.start_sec)))
        .fold(0.0_f64, f64::max);
    let norm_denom = match duration_sec.filter(|&d| d.is_finite() && d > 0.0) {
        Some(d) => Some(d),
        None if inferred_max > 1.0 => Some(inferred_max),
        None => None, // Already normalized 0..1 ratios
    };
    let to_ratio = |sec: f64| -> f32 {
        if !sec.is_finite() || sec <= 0.0 {
            return 0.0;
        }
        match norm_denom {
            Some(d) if d > 0.0 => (sec / d).clamp(0.0, 1.0) as f32,
            _ => sec.clamp(0.0, 1.0) as f32,
        }
    };

    // 2. Chapter architectural hairline tick notches on the bottom rail
    let tick_y = oy + h - 5.0;
    for ch in chapters {
        let frac = to_ratio(ch.start_sec);
        if frac > 0.008 && frac < 0.992 {
            let tx = ox + pad_x + frac * usable_w;
            let near_hover = hover.is_some_and(|hp| (hp - frac).abs() < 0.025);
            let tick_col = if near_hover {
                with_alpha(palette.waveform_played, 0.95)
            } else {
                with_alpha(palette.text_tertiary, 0.72)
            };
            let tick_bounds = Bounds::new(point(px(tx - 0.6), px(tick_y)), size(px(1.2), px(4.2)));
            window.paint_quad(fill(tick_bounds, tick_col));
        }
    }

    // 3. SponsorBlock Mint (#12a574) 3px rounded segment underlines
    let sponsor_y = oy + h - 3.6;
    for seg in sponsors {
        let s_frac = to_ratio(seg.start_sec);
        let e_frac = to_ratio(seg.end_sec).max(s_frac);
        if e_frac > s_frac {
            let sx = ox + pad_x + s_frac * usable_w;
            let sw = ((e_frac - s_frac) * usable_w).max(4.0);
            // Soft mint aura underline
            let glow_bounds = Bounds::new(
                point(px(sx - 1.0), px(sponsor_y - 1.0)),
                size(px(sw + 2.0), px(4.8)),
            );
            window.paint_quad(
                fill(glow_bounds, with_alpha(palette.semantic_sponsor, 0.28))
                    .corner_radii(Corners::all(px(2.4))),
            );
            // Crisp 3px SponsorBlock mint indicator bar
            let bar_bounds = Bounds::new(point(px(sx), px(sponsor_y)), size(px(sw), px(2.8)));
            window.paint_quad(
                fill(bar_bounds, palette.semantic_sponsor).corner_radii(Corners::all(px(1.4))),
            );
        }
    }

    // 4. Hover ghost hairline
    if let Some(hp) = hover {
        let hx = ox + pad_x + hp * usable_w;
        let ghost = Bounds::new(
            point(px(hx - 0.5), px(oy + top_pad)),
            size(px(1.0), px(wave_h)),
        );
        window.paint_quad(fill(ghost, with_alpha(palette.waveform_played, 0.34)));
    }

    // 5. Reactive Ember Orange (#ff4704) playhead spark with layered soft radial bloom
    let px_pos = ox + pad_x + progress * usable_w;
    let bloom_base = if is_active { 1.0 } else { 0.45 };

    // Outer wide radial bloom halo flaring subtly on beat_pulse
    let outer_w = 22.0 + rms * 6.0 + beat * 12.0;
    let outer_h = wave_h + 6.0 + beat * 4.0;
    let outer_bounds = Bounds::new(
        point(px(px_pos - outer_w * 0.5), px(center_y - outer_h * 0.5)),
        size(px(outer_w), px(outer_h)),
    );
    window.paint_quad(
        fill(
            outer_bounds,
            with_alpha(
                lerp_hsla(palette.spark_ember, palette.spark_rose, 0.28),
                ((0.065 + beat * 0.085) * bloom_base).clamp(0.0, 0.20),
            ),
        )
        .corner_radii(Corners::all(px(outer_w * 0.5))),
    );

    // Mid warm radial ember bloom
    let mid_w = 12.0 + rms * 3.5 + beat * 6.5;
    let mid_h = wave_h + 4.0 + beat * 2.0;
    let mid_bounds = Bounds::new(
        point(px(px_pos - mid_w * 0.5), px(center_y - mid_h * 0.5)),
        size(px(mid_w), px(mid_h)),
    );
    window.paint_quad(
        fill(
            mid_bounds,
            with_alpha(
                palette.spark_ember,
                ((0.13 + beat * 0.16) * bloom_base).clamp(0.0, 0.34),
            ),
        )
        .corner_radii(Corners::all(px(mid_w * 0.5))),
    );

    // Tight inner spark sheath
    let halo_w = 6.0 + rms * 2.5 + beat * 4.0;
    let halo_bounds = Bounds::new(
        point(px(px_pos - halo_w * 0.5), px(oy + top_pad - 1.5)),
        size(px(halo_w), px(wave_h + 3.0)),
    );
    window.paint_quad(
        fill(
            halo_bounds,
            with_alpha(
                palette.spark_ember,
                ((0.24 + beat * 0.26) * bloom_base).clamp(0.0, 0.56),
            ),
        )
        .corner_radii(Corners::all(px(halo_w * 0.5))),
    );

    let line_bounds = Bounds::new(
        point(px(px_pos - 1.0), px(oy + top_pad - 1.0)),
        size(px(2.0), px(wave_h + 2.0)),
    );
    window.paint_quad(fill(line_bounds, palette.spark_ember).corner_radii(Corners::all(px(1.0))));

    // Glowing top spark tip + subtle hot core on beat
    let tip_r = 2.3 + beat * 1.2 + if is_active { rms * 0.55 } else { 0.0 };
    let tip_bounds = circle_bounds(px_pos, oy + top_pad + 1.0, tip_r);
    window.paint_quad(fill(tip_bounds, rgb_hsla(0xff6a2b)).corner_radii(Corners::all(px(tip_r))));
    if is_active && beat > 0.12 {
        let core_r = (tip_r * 0.48).max(1.0);
        window.paint_quad(
            fill(
                circle_bounds(px_pos, oy + top_pad + 1.0, core_r),
                with_alpha(rgb_hsla(0xfff4ea), (0.45 + beat * 0.50).clamp(0.0, 0.95)),
            )
            .corner_radii(Corners::all(px(core_r))),
        );
    }
}

/// Renders a crisp 5-bar live acoustic micro-spectrum for the Custom App Bar and Menu Bar.
///
/// Honors `color` (97% achromatic chrome discipline) while subtly warming extreme peaks
/// (`> 0.66`) toward Zeflux's Violet/Ember acoustic sparks.
pub fn paint_mini_bars(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    metrics: &AudioMetrics,
    color: Hsla,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 6.0, 4.0) else {
        return;
    };

    let vals = [
        (clamp01(metrics.sub_bass) * 1.05).clamp(0.14, 1.0),
        (clamp01(metrics.bass) * 1.08).clamp(0.18, 1.0),
        (clamp01(metrics.mid) * 1.15).clamp(0.22, 1.0),
        (clamp01(metrics.vocal) * 1.18).clamp(0.18, 1.0),
        (clamp01(metrics.treble) * 1.12).clamp(0.14, 1.0),
    ];

    let count = vals.len();
    let gap = (w * 0.08).max(1.5);
    let bar_w = ((w - gap * ((count - 1) as f32) - 2.0) / (count as f32)).max(1.8);
    let total_w = (count as f32) * bar_w + ((count - 1) as f32) * gap;
    let start_x = ox + (w - total_w) * 0.5;
    let max_bar_h = (h - 2.0).max(2.5);
    let violet = rgb_hsla(0x0447ff);
    let ember = rgb_hsla(0xff4704);

    for (i, &v) in vals.iter().enumerate() {
        let bh = (v * max_bar_h).clamp(2.5, max_bar_h);
        let bx = start_x + (i as f32) * (bar_w + gap);
        let by = oy + (h - bh) * 0.5;

        let peak_blend = if v > 0.66 {
            ((v - 0.66) * 2.2).clamp(0.0, 0.78)
        } else {
            0.0
        };
        let accent = if i < 2 { violet } else { ember };
        let bar_col = with_alpha(lerp_hsla(color, accent, peak_blend), 0.94);

        let bar_bounds = Bounds::new(point(px(bx), px(by)), size(px(bar_w), px(bh)));
        window.paint_quad(fill(bar_bounds, bar_col).corner_radii(Corners::all(px(bar_w * 0.5))));
    }
}

/// Renders a crisp multi-layer ElevenLabs-style Audio Sphere for Listen Quick Picks.
pub fn paint_mini_orb(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    palette_colors: [Hsla; 3],
    energy: f32,
) {
    paint_mini_orb_with_phase(window, bounds, palette_colors, energy, 0.0);
}

/// Animated phase variant of [`paint_mini_orb`] allowing gentle continuous internal caustic drift.
pub fn paint_mini_orb_with_phase(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    palette_colors: [Hsla; 3],
    energy: f32,
    phase: f32,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 6.0, 6.0) else {
        return;
    };
    let min_side = w.min(h);
    let phase = if phase.is_finite() { phase } else { 0.0 };

    let eng = if energy.is_finite() {
        energy.clamp(0.0, 1.0)
    } else {
        0.15
    };
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    let base_r = min_side * 0.40 * (1.0 + eng * 0.055);
    let [c_a, c_b, c_c] = palette_colors;

    // 1. Soft outer optical whisper halo
    let halo_r = base_r * 1.24;
    let halo_bounds = circle_bounds(cx, cy, halo_r);
    let halo_grad = linear_gradient(
        135.0 + phase.to_degrees() * 0.15,
        linear_color_stop(with_alpha(c_a, 0.22 + eng * 0.14), 0.0),
        linear_color_stop(with_alpha(c_c, 0.14 + eng * 0.10), 1.0),
    );
    window.paint_quad(fill(halo_bounds, halo_grad).corner_radii(Corners::all(px(halo_r))));

    // 2. Main spherical glass body with deep diagonal luminous gradient
    let body_bounds = circle_bounds(cx, cy, base_r);
    let body_grad = linear_gradient(
        135.0,
        linear_color_stop(lerp_hsla(c_a, rgb_hsla(0xffffff), 0.18), 0.0),
        linear_color_stop(lerp_hsla(c_a, rgb_hsla(0x0b0a14), 0.48), 1.0),
    );
    window.paint_quad(fill(body_bounds, body_grad).corner_radii(Corners::all(px(base_r))));

    // 3. Secondary orbiting chromatic caustic lobe (kept strictly inside sphere radius)
    let lobe1_r = base_r * 0.76;
    let lobe1_cx = cx + phase.cos() * (base_r - lobe1_r) * 0.85;
    let lobe1_cy = cy + (phase * 0.85 + 0.9).sin() * (base_r - lobe1_r) * 0.85;
    let lobe1_bounds = circle_bounds(lobe1_cx, lobe1_cy, lobe1_r);
    let lobe1_grad = linear_gradient(
        45.0,
        linear_color_stop(with_alpha(c_c, 0.86), 0.0),
        linear_color_stop(with_alpha(c_b, 0.18), 1.0),
    );
    window.paint_quad(fill(lobe1_bounds, lobe1_grad).corner_radii(Corners::all(px(lobe1_r))));

    // 4. Third rose-harmonic iridescent pocket
    let lobe2_r = base_r * 0.56;
    let lobe2_cx = cx + (-phase * 0.75 + 2.6).cos() * (base_r - lobe2_r) * 0.78;
    let lobe2_cy = cy + (phase * 1.1 + 2.2).sin() * (base_r - lobe2_r) * 0.78;
    let lobe2_bounds = circle_bounds(lobe2_cx, lobe2_cy, lobe2_r);
    let lobe2_grad = linear_gradient(
        215.0,
        linear_color_stop(
            with_alpha(lerp_hsla(c_b, rgb_hsla(0xfff8f4), 0.32), 0.68 + eng * 0.22),
            0.0,
        ),
        linear_color_stop(with_alpha(c_b, 0.0), 1.0),
    );
    window.paint_quad(fill(lobe2_bounds, lobe2_grad).corner_radii(Corners::all(px(lobe2_r))));

    // 5. Crisp top-left studio softbox specular crescent
    let spec_r = base_r * 0.34;
    let spec_cx = cx - base_r * 0.30;
    let spec_cy = cy - base_r * 0.32;
    let spec_bounds = circle_bounds(spec_cx, spec_cy, spec_r);
    let spec_grad = linear_gradient(
        135.0,
        linear_color_stop(rgba(0xfffdfab8), 0.0),
        linear_color_stop(rgba(0xfffdfa00), 1.0),
    );
    window.paint_quad(fill(spec_bounds, spec_grad).corner_radii(Corners::all(px(spec_r))));

    // 6. Delicate inner Fresnel glass rim
    let rim_w = (base_r * 0.045).clamp(0.8, 1.6);
    window.paint_quad(quad(
        body_bounds,
        Corners::all(px(base_r)),
        gpui::transparent_black(),
        Edges::all(px(rim_w)),
        rgba(0xfffcf858),
        BorderStyle::Solid,
    ));
}

/// Renders a smooth 10-band Parametric EQ Catmull-Rom spline curve directly on `gpui::canvas`.
///
/// Expects `gains_db` in `-12.0..=+12.0` dB across the 10 bands (`32Hz..16kHz`).
pub fn paint_eq_curve(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    gains_db: &[f32; 10],
    palette: &ZefluxPalette,
) {
    paint_eq_curve_pro(window, bounds, gains_db, 0.0, false, None, palette);
}

/// Interactive Pro 10-Band EQ curve renderer supporting Pre-Amp offset visualization,
/// click-free Bypass dimming, and active hovered/dragged band highlighting.
#[allow(clippy::too_many_arguments)]
pub fn paint_eq_curve_pro(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    gains_db: &[f32; 10],
    preamp_db: f32,
    bypass: bool,
    active_band: Option<usize>,
    palette: &ZefluxPalette,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 24.0, 20.0) else {
        return;
    };

    let (pad_x, pad_y, inner_w, inner_h, zero_y) = eq_curve_layout(ox, oy, w, h);
    let y_min = oy + pad_y;
    let y_max = y_min + inner_h;
    let inv_12_half_h = (inner_h * 0.5) / 12.0;
    let grid_strong = with_alpha(palette.border_strong, 0.85);
    let grid_hair = with_alpha(palette.border_hairline, 0.65);
    let vtick_col = with_alpha(palette.border_hairline, 0.35);

    // 1. Architectural hairline dB gridlines (+12, +6, 0, -6, -12 dB)
    for step in 0..=4 {
        let frac = (step as f32) * 0.25;
        let gy = y_min + frac * inner_h;
        let col = if step == 2 { grid_strong } else { grid_hair };
        let line_bounds = Bounds::new(
            point(px(ox + pad_x), px(gy - 0.5)),
            size(px(inner_w), px(1.0)),
        );
        window.paint_quad(fill(line_bounds, col));
    }

    // Subtle Pre-Amp reference offset hairline when non-zero
    let preamp = if preamp_db.is_finite() {
        preamp_db.clamp(-12.0, 12.0)
    } else {
        0.0
    };
    if preamp.abs() > 0.15 {
        let preamp_y = zero_y - preamp * inv_12_half_h;
        let preamp_bounds = Bounds::new(
            point(px(ox + pad_x), px(preamp_y - 0.5)),
            size(px(inner_w), px(1.0)),
        );
        let alpha = if bypass { 0.18 } else { 0.42 };
        window.paint_quad(fill(preamp_bounds, with_alpha(palette.spark_ember, alpha)));
    }

    // Compute 10 band control points (visualized including preamp shift clamped to -12..+12)
    let mut pts: [(f32, f32); 10] = [(0.0, 0.0); 10];
    for (i, (pt, &gain)) in pts.iter_mut().zip(gains_db.iter()).enumerate() {
        let t = (i as f32) * (1.0 / 9.0);
        let db = if gain.is_finite() {
            gain.clamp(-12.0, 12.0)
        } else {
            0.0
        };
        let effective_db = (db + preamp * 0.5).clamp(-12.0, 12.0);
        let x = ox + pad_x + t * inner_w;
        let y = zero_y - effective_db * inv_12_half_h;
        *pt = (x, y);

        // Subtle vertical band hairline
        let vtick = Bounds::new(point(px(x - 0.5), px(y_min)), size(px(1.0), px(inner_h)));
        window.paint_quad(fill(vtick, vtick_col));
    }

    // 2. Sample smooth Catmull-Rom spline into a zero-alloc fixed stack array (91 points)
    let samples = sample_catmull_rom_eq_stack(&pts);
    let curve_opacity = if bypass { 0.32 } else { 1.0 };

    // 3. Soft translucent tinted area fill between spline and 0 dB center axis
    {
        let mut area_builder = PathBuilder::fill();
        area_builder.move_to(point(px(samples[0].0), px(zero_y)));
        for &(sx, sy) in &samples {
            area_builder.line_to(point(px(sx), px(sy.clamp(y_min, y_max))));
        }
        let last = samples[EQ_SPLINE_POINTS - 1];
        area_builder.line_to(point(px(last.0), px(zero_y)));
        area_builder.close();
        if let Ok(area_path) = area_builder.build() {
            let fill_alpha = if bypass { 0.05 } else { 0.16 };
            let area_grad = linear_gradient(
                90.0,
                linear_color_stop(with_alpha(palette.spark_violet, fill_alpha), 0.0),
                linear_color_stop(with_alpha(palette.spark_ember, fill_alpha), 1.0),
            );
            window.paint_path(area_path, area_grad);
        }

        // 4. Crisp 2.0px stroked spline curve
        let mut stroke_builder = PathBuilder::stroke(px(2.0));
        stroke_builder.move_to(point(px(samples[0].0), px(samples[0].1.clamp(y_min, y_max))));
        for &(sx, sy) in &samples[1..] {
            stroke_builder.line_to(point(px(sx), px(sy.clamp(y_min, y_max))));
        }
        if let Ok(stroke_path) = stroke_builder.build() {
            let curve_grad = if bypass {
                linear_gradient(
                    90.0,
                    linear_color_stop(with_alpha(palette.text_muted, 0.45), 0.0),
                    linear_color_stop(with_alpha(palette.text_muted, 0.45), 1.0),
                )
            } else {
                linear_gradient(
                    90.0,
                    linear_color_stop(
                        with_alpha(
                            lerp_hsla(palette.text_primary, palette.spark_violet, 0.45),
                            curve_opacity,
                        ),
                        0.0,
                    ),
                    linear_color_stop(
                        with_alpha(
                            lerp_hsla(palette.text_primary, palette.spark_ember, 0.45),
                            curve_opacity,
                        ),
                        1.0,
                    ),
                )
            };
            window.paint_path(stroke_path, curve_grad);
        }
    }

    // 5. Architectural tactile control nodes at each of the 10 bands
    for (i, &(nx, ny)) in pts.iter().enumerate() {
        let is_selected = active_band == Some(i);
        let active_offset = gains_db[i].abs() > 0.25;
        let dot_col = if i < 5 {
            palette.spark_violet
        } else {
            palette.spark_ember
        };

        if is_selected && !bypass {
            let halo_r = 8.0;
            window.paint_quad(
                fill(circle_bounds(nx, ny, halo_r), with_alpha(dot_col, 0.22))
                    .corner_radii(Corners::all(px(halo_r))),
            );
        }

        let r = if is_selected {
            4.8
        } else if active_offset {
            3.8
        } else {
            3.0
        };
        let node_bounds = circle_bounds(nx, ny, r);
        let border_col = if bypass {
            with_alpha(palette.text_muted, 0.45)
        } else if is_selected || active_offset {
            palette.text_primary
        } else {
            palette.text_muted
        };
        window.paint_quad(quad(
            node_bounds,
            Corners::all(px(r)),
            palette.canvas,
            Edges::all(px(if is_selected { 2.0 } else { 1.5 })),
            border_col,
            BorderStyle::Solid,
        ));

        if (active_offset || is_selected) && !bypass {
            let dot_r = if is_selected { 1.9 } else { 1.4 };
            window.paint_quad(
                fill(circle_bounds(nx, ny, dot_r), dot_col).corner_radii(Corners::all(px(dot_r))),
            );
        }
    }
}

/// Maps a pointer coordinate inside `paint_eq_curve` bounds to `(band_index 0..10, gain_db -12..=12)`
/// for direct mouse click/drag EQ node manipulation on `gpui::canvas`.
pub fn eq_curve_hit_test(bounds: Bounds<Pixels>, pos: Point<Pixels>) -> Option<(usize, f32)> {
    let (ox, oy, w, h) = valid_bounds(bounds, 24.0, 20.0)?;
    let px_x = f32::from(pos.x);
    let px_y = f32::from(pos.y);
    if !px_x.is_finite() || !px_y.is_finite() {
        return None;
    }

    let (pad_x, _pad_y, inner_w, inner_h, zero_y) = eq_curve_layout(ox, oy, w, h);
    let norm_x = ((px_x - (ox + pad_x)) / inner_w).clamp(0.0, 1.0);
    let band = (norm_x * 9.0).round() as usize;
    let gain_db = (((zero_y - px_y) / (inner_h * 0.5)) * 12.0).clamp(-12.0, 12.0);
    Some((band.min(9), (gain_db * 2.0).round() * 0.5))
}

#[inline]
fn eq_curve_layout(ox: f32, oy: f32, w: f32, h: f32) -> (f32, f32, f32, f32, f32) {
    let pad_x = 12.0_f32.min(w * 0.08);
    let pad_y = 10.0_f32.min(h * 0.14);
    let inner_w = (w - pad_x * 2.0).max(8.0);
    let inner_h = (h - pad_y * 2.0).max(8.0);
    let zero_y = oy + pad_y + inner_h * 0.5;
    let _ = ox;
    (pad_x, pad_y, inner_w, inner_h, zero_y)
}

const EQ_SPLINE_SUBDIVISIONS: usize = 10;
pub(crate) const EQ_SPLINE_POINTS: usize = 9 * EQ_SPLINE_SUBDIVISIONS + 1;

/// Evaluate a zero-allocation stack-resident Catmull-Rom spline across the 10 EQ control points
/// (`91` vertices at 10 subdivisions/segment) for 120Hz spring-animated EQ rendering.
pub(crate) fn sample_catmull_rom_eq_stack(pts: &[(f32, f32); 10]) -> [(f32, f32); EQ_SPLINE_POINTS] {
    let mut out = [(0.0_f32, 0.0_f32); EQ_SPLINE_POINTS];
    let inv_steps = 1.0 / (EQ_SPLINE_SUBDIVISIONS as f32);
    let mut write_idx = 0usize;
    for seg in 0usize..9 {
        let p0 = pts[seg.saturating_sub(1)];
        let p1 = pts[seg];
        let p2 = pts[seg + 1];
        let p3 = pts[(seg + 2).min(9)];

        let ax = 2.0 * p1.0;
        let bx = -p0.0 + p2.0;
        let cx = 2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0;
        let dx = -p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0;

        let ay = 2.0 * p1.1;
        let by = -p0.1 + p2.1;
        let cy = 2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1;
        let dy = -p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1;

        for s in 0..EQ_SPLINE_SUBDIVISIONS {
            let t = (s as f32) * inv_steps;
            let t2 = t * t;
            let t3 = t2 * t;
            out[write_idx] = (
                0.5 * (ax + bx * t + cx * t2 + dx * t3),
                0.5 * (ay + by * t + cy * t2 + dy * t3),
            );
            write_idx += 1;
        }
    }
    out[EQ_SPLINE_POINTS - 1] = pts[9];
    out
}

/// Evaluate a centripetal-like clamped Catmull-Rom spline across the 10 EQ control points.
#[cfg(test)]
pub(crate) fn sample_catmull_rom_eq(pts: &[(f32, f32); 10], subdivisions: usize) -> Vec<(f32, f32)> {
    let steps = subdivisions.max(1);
    let inv_steps = 1.0 / (steps as f32);
    let mut out = Vec::with_capacity(9 * steps + 1);
    for seg in 0usize..9 {
        let p0 = pts[seg.saturating_sub(1)];
        let p1 = pts[seg];
        let p2 = pts[seg + 1];
        let p3 = pts[(seg + 2).min(9)];

        for s in 0..steps {
            let t = (s as f32) * inv_steps;
            let t2 = t * t;
            let t3 = t2 * t;
            let x = 0.5
                * ((2.0 * p1.0)
                    + (-p0.0 + p2.0) * t
                    + (2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0) * t2
                    + (-p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0) * t3);
            let y = 0.5
                * ((2.0 * p1.1)
                    + (-p0.1 + p2.1) * t
                    + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
                    + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3);
            out.push((x, y));
        }
    }
    out.push(pts[9]);
    out
}

/// Paints the **Breathing Sub-Bass Aura Under-Glow** and **Specular Glass Top Rim + Beat Shimmer**
/// around a `9999px` floating optical-glass playbar island (zero heap allocations).
///
/// - Blends artwork/video `aura_rgb` with subtle `#0447ff` / `#ff4704` chromatic accents on
///   beat onset, expanding smoothly with `sub_bass` and settling calmly when paused.
/// - Adapts feathered optical opacity cleanly across Dual-Atmosphere (`atmosphere_t`:
///   `0.0` Editorial Light ↔ `1.0` Obsidian Cinema).
/// - Draws a razor-crisp `1.0px` glass rim plus a traveling specular highlight sweep (`shimmer_t`)
///   along the upper pill arc.
#[allow(clippy::too_many_arguments)]
pub fn paint_island_aura_and_rim(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    corner_radius: Pixels,
    aura_rgb: [f32; 3],
    sub_bass: f32,
    beat_pulse: f32,
    shimmer_t: f32,
    atmosphere_t: f32,
    is_playing: bool,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 12.0, 12.0) else {
        return;
    };
    let r = clamp_finite(f32::from(corner_radius), 0.0, h * 0.5, 0.0);

    let sub = clamp01(sub_bass);
    let beat = clamp01(beat_pulse);
    let atm = clamp01(atmosphere_t);
    let shimmer = if shimmer_t.is_finite() {
        shimmer_t.rem_euclid(1.0)
    } else {
        0.5
    };
    let live = if is_playing { 1.0_f32 } else { 0.28_f32 };

    let violet = rgb_hsla(0x0447ff);
    let ember = rgb_hsla(0xff4704);
    let base_aura = aura_rgb_to_hsla(aura_rgb);
    let left_aura = lerp_hsla(base_aura, violet, (0.28 + beat * 0.28) * live);
    let right_aura = lerp_hsla(base_aura, ember, (0.26 + beat * 0.34) * live);

    // 1. Layered Breathing Sub-Bass Aura Under-Glow (3 soft concentric feathered pill rings)
    let base_alpha = (0.055 + 0.145 * atm) * live * (0.78 + sub * 0.48 + beat * 0.36);
    let rings: [(f32, f32, f32); 3] = [
        (7.0 + sub * 9.0 + beat * 5.0, 3.0, 0.36),
        (4.0 + sub * 5.5 + beat * 3.0, 2.0, 0.62),
        (1.5 + sub * 2.5 + beat * 1.5, 1.0, 0.90),
    ];

    for (expand, y_bias, weight) in rings {
        let a = (base_alpha * weight).clamp(0.0, 0.38);
        if a <= 0.002 {
            continue;
        }
        let glow_bounds = Bounds::new(
            point(px(ox - expand), px(oy - expand * 0.55 + y_bias)),
            size(px(w + expand * 2.0), px(h + expand * 1.45)),
        );
        let glow_r = r + expand;
        let grad = linear_gradient(
            90.0,
            linear_color_stop(with_alpha(left_aura, a), 0.0),
            linear_color_stop(with_alpha(right_aura, a), 1.0),
        );
        window.paint_quad(fill(glow_bounds, grad).corner_radii(Corners::all(px(glow_r))));
    }

    // 2. Crisp 1px Optical Glass Perimeter Rim
    let rim_col = lerp_hsla(
        with_alpha(rgb_hsla(0x000000), 0.075),
        with_alpha(rgb_hsla(0xfffaf4), 0.12 + beat * 0.06 * live),
        atm,
    );
    window.paint_quad(quad(
        bounds,
        Corners::all(px(r)),
        gpui::transparent_black(),
        Edges::all(px(1.0)),
        rim_col,
        BorderStyle::Solid,
    ));

    // 3. Specular Glass Top Rim Hairline & Traveling Beat Shimmer Sweep
    let inset_x = (r * 0.72).min(w * 0.35);
    let track_w = (w - inset_x * 2.0).max(8.0);
    let top_y = oy + 0.5;

    // Quiet static top glass catch-light
    let catch_col = lerp_hsla(
        with_alpha(rgb_hsla(0xffffff), 0.68),
        with_alpha(rgb_hsla(0xfffcf8), 0.18 + beat * 0.08 * live),
        atm,
    );
    let catch_bounds = Bounds::new(point(px(ox + inset_x), px(top_y)), size(px(track_w), px(1.0)));
    window.paint_quad(fill(catch_bounds, catch_col).corner_radii(Corners::all(px(0.5))));

    // Traveling specular shimmer glint sweeping smoothly across top rim
    let shimmer_w = (track_w * 0.30).clamp(24.0, 128.0);
    let shimmer_cx = ox + inset_x + shimmer * track_w;
    let sx0 = (shimmer_cx - shimmer_w * 0.5).max(ox + inset_x);
    let sx1 = (shimmer_cx + shimmer_w * 0.5).min(ox + inset_x + track_w);
    let sw = (sx1 - sx0).max(0.0);
    if sw > 4.0 {
        let shimmer_intensity = ((0.18 + beat * 0.52) * live).clamp(0.05, 0.78);
        let shimmer_tint = lerp_hsla(
            rgb_hsla(0xfffcf8),
            lerp_hsla(left_aura, right_aura, shimmer),
            0.35 + beat * 0.30,
        );
        // Feathered specular halo along the rim
        let halo_b = Bounds::new(point(px(sx0), px(top_y - 0.5)), size(px(sw), px(2.5)));
        let halo_grad = linear_gradient(
            90.0,
            linear_color_stop(with_alpha(shimmer_tint, 0.0), 0.0),
            linear_color_stop(with_alpha(shimmer_tint, shimmer_intensity * 0.45), 0.5),
        );
        window.paint_quad(fill(halo_b, halo_grad).corner_radii(Corners::all(px(1.25))));

        // Razor-crisp bright glint core at center of sweep
        let core_w = (sw * 0.55).max(4.0);
        let core_x = sx0 + (sw - core_w) * 0.5;
        let core_b = Bounds::new(point(px(core_x), px(top_y)), size(px(core_w), px(1.2)));
        let core_grad = linear_gradient(
            90.0,
            linear_color_stop(with_alpha(rgb_hsla(0xfffcf8), shimmer_intensity * 0.25), 0.0),
            linear_color_stop(with_alpha(shimmer_tint, shimmer_intensity * 0.92), 1.0),
        );
        window.paint_quad(fill(core_b, core_grad).corner_radii(Corners::all(px(0.6))));
    }
}

/// Paints a razor-fine luminous acoustic halo ring and rotating vinyl specular glint
/// around a circular `44x44` artwork disc (zero heap allocations).
///
/// - Outer acoustic aura and fine rim breathe organically with `vocal`, `rms`, and `beat_pulse`.
/// - Orbiting specular glints follow `phase_rad` smoothly as the disc rotates during playback.
#[allow(clippy::too_many_arguments)]
pub fn paint_vinyl_halo(
    window: &mut Window,
    center_bounds: Bounds<Pixels>,
    vocal: f32,
    rms: f32,
    beat_pulse: f32,
    aura_rgb: [f32; 3],
    phase_rad: f32,
    is_playing: bool,
) {
    let Some((ox, oy, w, h)) = valid_bounds(center_bounds, 8.0, 8.0) else {
        return;
    };
    let min_side = w.min(h);
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    let disc_r = min_side * 0.5;

    let voc = clamp01(vocal);
    let energy = clamp01(rms);
    let beat = clamp01(beat_pulse);
    let breath = voc * 0.58 + energy * 0.42;
    let live = if is_playing { 1.0_f32 } else { 0.28_f32 };
    let angle = if phase_rad.is_finite() { phase_rad } else { 0.0 };

    let base_aura = aura_rgb_to_hsla(aura_rgb);
    let vocal_col = lerp_hsla(base_aura, rgb_hsla(0xff3d8b), (0.28 + voc * 0.36) * live);
    let beat_col = lerp_hsla(vocal_col, rgb_hsla(0xff4704), (beat * 0.48) * live);

    // 1. Soft breathing outer vocal halo ring
    let outer_r = disc_r + 2.6 + (breath * 3.4 + beat * 2.2) * live;
    let outer_alpha = ((0.14 + breath * 0.22 + beat * 0.16) * live).clamp(0.03, 0.48);
    window.paint_quad(quad(
        circle_bounds(cx, cy, outer_r),
        Corners::all(px(outer_r)),
        with_alpha(vocal_col, outer_alpha * 0.32),
        Edges::all(px(1.5)),
        with_alpha(beat_col, outer_alpha),
        BorderStyle::Solid,
    ));

    // 2. Razor-fine luminous acoustic ring hugging the vinyl disc perimeter
    let ring_r = disc_r + 1.0 + (breath * 1.1 + beat * 0.6) * live;
    let ring_alpha = (0.30 + (breath * 0.42 + beat * 0.24) * live).clamp(0.18, 0.94);
    window.paint_quad(quad(
        circle_bounds(cx, cy, ring_r),
        Corners::all(px(ring_r)),
        gpui::transparent_black(),
        Edges::all(px(1.15)),
        with_alpha(lerp_hsla(beat_col, rgb_hsla(0xfffaf4), 0.34), ring_alpha),
        BorderStyle::Solid,
    ));

    // 3. Rotating liquid-glass specular glint arc orbiting the spinning vinyl edge (`phase_rad`)
    let glint_offsets: [(f32, f32, f32); 5] = [
        (0.0, 2.1, 0.95),
        (-0.15, 1.65, 0.62),
        (-0.30, 1.25, 0.34),
        (0.14, 1.45, 0.46),
        (std::f32::consts::PI, 1.55, 0.42), // 180-deg counterweight reflection glint
    ];

    let glint_col = lerp_hsla(rgb_hsla(0xfffdf9), beat_col, 0.24);
    for (d_ang, base_sz, falloff) in glint_offsets {
        let a = angle + d_ang;
        let gx = cx + a.cos() * ring_r;
        let gy = cy + a.sin() * ring_r;
        let r_dot = (base_sz + beat * 0.65 * live) * (0.78 + 0.22 * live);
        let alpha = (falloff * (0.45 + 0.55 * live) * (0.72 + beat * 0.28)).clamp(0.08, 0.96);
        window.paint_quad(
            fill(circle_bounds(gx, gy, r_dot), with_alpha(glint_col, alpha))
                .corner_radii(Corners::all(px(r_dot))),
        );
    }
}

/// Paints Zeflux's **3-Layer Dark Glass Cinematic Lighting** atmosphere behind smoked-glass chrome
/// (zero heap allocations, pure hardware quads).
///
/// - No-op when `glass_t <= 0.01` so Editorial Light & Obsidian Cinema pay zero render cost.
/// - **Layer 1 — Overhead Cinema Projector Wash:** Layered conical/elliptical volumetric wash
///   radiating downward from the top center of `bounds`, tinted with active Hero/Video/Track
///   `aura_rgb` blended with warm projection white and breathing subtly with `sub_bass`.
/// - **Layer 2 — Reactive Ambient Corner Spotlights:** Upper-left Cobalt (`#0447ff` × `aura_rgb`)
///   and lower-right Ember (`#ff4704` × `aura_rgb`) multi-ring ambient pools softly pulsing with
///   `vocal` and `beat_pulse` while preserving full Chalk text contrast.
/// - **Layer 3 — Pointer Flashlight Hover Specular:** When `allow_pointer_glow` is true and
///   `pointer_pos` is `Some(pt)`, paints a delicate architectural optical bloom (`radius ~130px`)
///   centered at `pt` so gliding across smoked glass catches light organically.
#[allow(clippy::too_many_arguments)]
pub fn paint_cinematic_lighting(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    aura_rgb: [f32; 3],
    sub_bass: f32,
    vocal: f32,
    beat_pulse: f32,
    glass_t: f32,
    pointer_pos: Option<Point<Pixels>>,
    allow_pointer_glow: bool,
    is_playing: bool,
) {
    let gt = clamp01(glass_t);
    if gt <= 0.01 {
        return;
    }

    let Some((ox, oy, w, h)) = valid_bounds(bounds, 32.0, 32.0) else {
        return;
    };
    let sub = clamp01(sub_bass);
    let voc = clamp01(vocal);
    let beat = clamp01(beat_pulse);
    let live = if is_playing { 1.0_f32 } else { 0.35_f32 };

    let aura = aura_rgb_to_hsla(aura_rgb);
    let cobalt = rgb_hsla(0x0447ff);
    let ember = rgb_hsla(0xff4704);
    let warm_white = rgb_hsla(0xfaf6f0);

    // -------------------------------------------------------------------------
    // Layer 1: Overhead Cinema Projector Wash (conical top-center volumetric falloff)
    // -------------------------------------------------------------------------
    let proj_tint = lerp_hsla(aura, warm_white, 0.42);
    let proj_crown = lerp_hsla(aura, warm_white, 0.68);
    let proj_breath = 0.86 + (sub * 0.28 + beat * 0.12) * live;
    let cx = ox + w * 0.5;

    let wash_layers: [(f32, f32, f32, Hsla); 4] = [
        (0.88 + sub * 0.07 * live, 0.56 + sub * 0.06 * live, 0.040, proj_tint),
        (0.60 + sub * 0.05 * live, 0.40 + sub * 0.05 * live, 0.050, proj_tint),
        (0.36 + sub * 0.04 * live, 0.25 + sub * 0.03 * live, 0.056, proj_crown),
        (0.20 + sub * 0.02 * live, 0.12 + beat * 0.02 * live, 0.052, warm_white),
    ];

    for (w_frac, h_frac, base_a, tint) in wash_layers {
        let ew = w * w_frac;
        let eh = h * h_frac;
        let a = (base_a * gt * proj_breath).clamp(0.0, 0.12);
        if a <= 0.002 {
            continue;
        }
        let wash_bounds = Bounds::new(
            point(px(cx - ew * 0.5), px(oy - eh * 0.48)),
            size(px(ew), px(eh)),
        );
        let grad = linear_gradient(
            180.0,
            linear_color_stop(with_alpha(tint, a), 0.18),
            linear_color_stop(with_alpha(tint, 0.0), 1.0),
        );
        window.paint_quad(
            fill(wash_bounds, grad).corner_radii(Corners::all(px(eh * 0.5))),
        );
    }

    // -------------------------------------------------------------------------
    // Layer 2: Reactive Ambient Corner Spotlights (Upper-Left Cobalt & Lower-Right Ember)
    // -------------------------------------------------------------------------
    let min_dim = w.min(h);
    let spot_ul_col = lerp_hsla(cobalt, aura, 0.50);
    let spot_lr_col = lerp_hsla(ember, aura, 0.50);

    // Upper-left Cobalt spotlight softly breathing with vocal + beat_pulse
    let ul_cx = ox + w * 0.09;
    let ul_cy = oy + h * 0.14;
    let ul_base_r = min_dim * (0.46 + voc * 0.08 * live + beat * 0.04 * live);
    let ul_gain = gt * (0.84 + (voc * 0.34 + beat * 0.16) * live);
    let ul_rings: [(f32, f32); 3] = [(1.0, 0.036), (0.64, 0.046), (0.34, 0.044)];
    for (r_scale, base_a) in ul_rings {
        let r = ul_base_r * r_scale;
        let a = (base_a * ul_gain).clamp(0.0, 0.095);
        if a <= 0.002 {
            continue;
        }
        let grad = linear_gradient(
            135.0,
            linear_color_stop(with_alpha(spot_ul_col, a), 0.0),
            linear_color_stop(with_alpha(spot_ul_col, a * 0.15), 1.0),
        );
        window.paint_quad(
            fill(circle_bounds(ul_cx, ul_cy, r), grad).corner_radii(Corners::all(px(r))),
        );
    }

    // Lower-right Ember spotlight softly pulsing with beat_pulse + vocal
    let lr_cx = ox + w * 0.91;
    let lr_cy = oy + h * 0.88;
    let lr_base_r = min_dim * (0.44 + beat * 0.09 * live + voc * 0.05 * live);
    let lr_gain = gt * (0.82 + (beat * 0.38 + voc * 0.18) * live);
    let lr_rings: [(f32, f32); 3] = [(1.0, 0.034), (0.62, 0.044), (0.32, 0.040)];
    for (r_scale, base_a) in lr_rings {
        let r = lr_base_r * r_scale;
        let a = (base_a * lr_gain).clamp(0.0, 0.09);
        if a <= 0.002 {
            continue;
        }
        let grad = linear_gradient(
            315.0,
            linear_color_stop(with_alpha(spot_lr_col, a), 0.0),
            linear_color_stop(with_alpha(spot_lr_col, a * 0.15), 1.0),
        );
        window.paint_quad(
            fill(circle_bounds(lr_cx, lr_cy, r), grad).corner_radii(Corners::all(px(r))),
        );
    }

    // -------------------------------------------------------------------------
    // Layer 3: Pointer Flashlight Hover Specular (architectural smoked-glass sheen)
    // -------------------------------------------------------------------------
    if allow_pointer_glow {
        if let Some(pt) = pointer_pos {
            let px_x = f32::from(pt.x);
            let px_y = f32::from(pt.y);
            if pointer_within_glow_margin(bounds, px_x, px_y, 148.0) {
                let outer_tint = lerp_hsla(warm_white, aura, 0.22);
                let mid_tint = lerp_hsla(warm_white, aura, 0.12);
                let spec_rings: [(f32, f32, Hsla); 4] = [
                    (132.0, 0.018, outer_tint),
                    (86.0, 0.024, mid_tint),
                    (46.0, 0.026, warm_white),
                    (18.0, 0.020, rgb_hsla(0xffffff)),
                ];
                for (r, base_a, tint) in spec_rings {
                    let a = (base_a * gt).clamp(0.0, 0.065);
                    if a <= 0.0015 {
                        continue;
                    }
                    window.paint_quad(
                        fill(circle_bounds(px_x, px_y, r), with_alpha(tint, a))
                            .corner_radii(Corners::all(px(r))),
                    );
                }
            }
        }
    }
}

/// Paints a razor-fine **Dark Glass Specular Rim & Chromatic Backlight Bevel** along a panel's
/// top and left glass edges (zero heap allocations, pure hardware quads).
///
/// - No-op when `glass_t <= 0.01`.
/// - Draws a `1px` top-edge specular catch-light hairline (`rgba(255, 255, 255, 0.16 * glass_t)`)
///   and a whisper-soft chromatic backlight kiss along the top/left glass bevel tinted by
///   `aura_rgb` and `beat_pulse`.
pub fn paint_glass_panel_rim(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    corner_radius: Pixels,
    aura_rgb: [f32; 3],
    glass_t: f32,
    beat_pulse: f32,
) {
    let gt = clamp01(glass_t);
    if gt <= 0.01 {
        return;
    }

    let Some((ox, oy, w, h)) = valid_bounds(bounds, 8.0, 8.0) else {
        return;
    };
    let r = clamp_finite(f32::from(corner_radius), 0.0, w.min(h) * 0.5, 0.0);
    let beat = clamp01(beat_pulse);

    let aura = aura_rgb_to_hsla(aura_rgb);
    let white = rgb_hsla(0xffffff);
    let warm_spec = rgb_hsla(0xfffcf8);

    // 1. Subtle perimeter bevel hairline on rounded glass surfaces
    if r > 0.5 {
        let rim_a = (0.095 * gt).clamp(0.0, 0.14);
        window.paint_quad(quad(
            bounds,
            Corners::all(px(r)),
            gpui::transparent_black(),
            Edges::all(px(1.0)),
            with_alpha(white, rim_a),
            BorderStyle::Solid,
        ));
    }

    // 2. Razor-fine top-edge specular catch-light hairline (`rgba(255,255,255, 0.16 * glass_t)`)
    let inset_x = (r * 0.65).min(w * 0.30);
    let span_w = (w - inset_x * 2.0).max(4.0);
    let top_spec_a = ((0.16 + beat * 0.045) * gt).clamp(0.0, 0.24);
    let top_spec_bounds = Bounds::new(point(px(ox + inset_x), px(oy + 0.5)), size(px(span_w), px(1.0)));
    let top_spec_grad = linear_gradient(
        90.0,
        linear_color_stop(with_alpha(white, top_spec_a), 0.0),
        linear_color_stop(with_alpha(warm_spec, top_spec_a * 0.42), 1.0),
    );
    window.paint_quad(
        fill(top_spec_bounds, top_spec_grad).corner_radii(Corners::all(px(0.5))),
    );

    // 3. Whisper-soft chromatic backlight kiss directly beneath the top specular bevel
    let top_kiss_a = ((0.075 + beat * 0.065) * gt).clamp(0.0, 0.16);
    let top_kiss_tint = lerp_hsla(aura, warm_spec, 0.28);
    let top_kiss_bounds = Bounds::new(point(px(ox + inset_x), px(oy + 1.2)), size(px(span_w), px(2.0)));
    let top_kiss_grad = linear_gradient(
        90.0,
        linear_color_stop(with_alpha(top_kiss_tint, top_kiss_a), 0.0),
        linear_color_stop(with_alpha(aura, top_kiss_a * 0.18), 1.0),
    );
    window.paint_quad(
        fill(top_kiss_bounds, top_kiss_grad).corner_radii(Corners::all(px(1.0))),
    );

    // 4. Delicate left-edge vertical glass bevel & chromatic backlight kiss
    let inset_y = (r * 0.65).min(h * 0.30);
    let span_h = (h - inset_y * 2.0).max(0.0);
    if span_h >= 6.0 {
        let left_spec_a = ((0.12 + beat * 0.04) * gt).clamp(0.0, 0.18);
        let left_spec_tint = lerp_hsla(white, aura, 0.22);
        let left_spec_bounds = Bounds::new(point(px(ox + 0.5), px(oy + inset_y)), size(px(1.0), px(span_h)));
        let left_spec_grad = linear_gradient(
            180.0,
            linear_color_stop(with_alpha(left_spec_tint, left_spec_a), 0.0),
            linear_color_stop(with_alpha(aura, 0.0), 1.0),
        );
        window.paint_quad(
            fill(left_spec_bounds, left_spec_grad).corner_radii(Corners::all(px(0.5))),
        );

        let left_kiss_a = ((0.055 + beat * 0.045) * gt).clamp(0.0, 0.12);
        let left_kiss_bounds = Bounds::new(point(px(ox + 1.5), px(oy + inset_y)), size(px(2.0), px(span_h)));
        let left_kiss_grad = linear_gradient(
            180.0,
            linear_color_stop(with_alpha(aura, left_kiss_a), 0.0),
            linear_color_stop(with_alpha(aura, 0.0), 1.0),
        );
        window.paint_quad(
            fill(left_kiss_bounds, left_kiss_grad).corner_radii(Corners::all(px(1.0))),
        );
    }
}

/// Checks whether a finite pointer coordinate sits within `margin` px of `bounds`.
#[inline]
pub(crate) fn pointer_within_glow_margin(
    bounds: Bounds<Pixels>,
    px_x: f32,
    px_y: f32,
    margin: f32,
) -> bool {
    if !px_x.is_finite() || !px_y.is_finite() || !margin.is_finite() {
        return false;
    }
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 0.0, 0.0) else {
        return false;
    };
    px_x >= ox - margin && px_x <= ox + w + margin && px_y >= oy - margin && px_y <= oy + h + margin
}

/// Paints Zeflux's **Zero-Shader Pure-Vector `Pulse` Acoustic Instrument Visualizer** directly
/// via GPUI native Retina vectors & hardware quads (`0 MB` `wgpu` VRAM, `<0.2 ms/frame`).
///
/// Art-directed as a Braun / Dieter Rams precision acoustic dial × Bauhaus geometry instrument
/// with a **transparent backdrop** so it adapts seamlessly across all 3 atmospheres:
/// - **Editorial Light (`atmosphere_t = 0.0`):** Crisp architectural ink/cobalt/ember drafting print
///   over Eggshell (`#fdfcfc`).
/// - **Obsidian Cinema (`atmosphere_t = 1.0, glass_t = 0.0`):** Luminous jewel precision optics.
/// - **Dark Glass (`glass_t = 1.0`):** Floats cleanly over native macOS frosted vibrancy & 4-layer
///   Cinematic Lighting without filling an opaque background.
///
/// Framed around a centered `176x176` (`r = 88px`) spinning circular album artwork disc.
#[allow(clippy::too_many_arguments)]
pub fn paint_pulse_visualizer(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    metrics: &AudioMetrics,
    aura_rgb: [f32; 3],
    time_sec: f32,
    vinyl_angle_rad: f32,
    atmosphere_t: f32,
    glass_t: f32,
    is_playing: bool,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 64.0, 64.0) else {
        return;
    };
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    let min_side = w.min(h);
    // Exact 1:1 scale on standard desktop Stage heights (>= 420px) so r=98..168px hugs a 176px disc;
    // scales down gracefully on compact split viewports.
    let scale = (min_side / 420.0).clamp(0.42, 1.0);

    let t = if time_sec.is_finite() { time_sec } else { 0.0 };
    let angle_base = if vinyl_angle_rad.is_finite() {
        vinyl_angle_rad
    } else {
        0.0
    };
    let atm = clamp01(atmosphere_t);
    let gt = clamp01(glass_t);
    let live = if is_playing { 1.0_f32 } else { 0.22_f32 };

    let sub = clamp01(metrics.sub_bass);
    let low_mid = clamp01(metrics.low_mid);
    let mid = clamp01(metrics.mid);
    let vocal = clamp01(metrics.vocal);
    let treble = clamp01(metrics.treble);
    let rms = clamp01(metrics.rms);
    let beat = clamp01(metrics.beat_pulse);

    let cobalt = rgb_hsla(0x0447ff);
    let rose = rgb_hsla(0xff3d8b);
    let ember = rgb_hsla(0xff4704);
    let aura = aura_rgb_to_hsla(aura_rgb);
    let ink_dark = rgb_hsla(0x161514);
    let chalk = rgb_hsla(0xf7f5f2);
    let white = rgb_hsla(0xffffff);

    // Chromatic anchors delicately harmonized with active track aura_rgb
    let c_low = lerp_hsla(cobalt, aura, 0.30);
    let c_mid = lerp_hsla(rose, aura, 0.28);
    let c_high = lerp_hsla(ember, aura, 0.28);
    let chrome_line = lerp_hsla(
        ink_dark,
        lerp_hsla(chalk, white, gt * 0.55),
        atm,
    );

    // -------------------------------------------------------------------------
    // 0. Whisper Focal Aura behind center 176x176 artwork disc (transparent canvas!)
    // -------------------------------------------------------------------------
    let aura_r_outer = (156.0 + (sub * 22.0 + beat * 12.0) * live) * scale;
    let aura_r_inner = (112.0 + (sub * 10.0 + beat * 6.0) * live) * scale;
    let aura_a_outer = ((0.032 + 0.036 * atm + 0.014 * gt) * (0.65 + rms * 0.55) * live).clamp(0.01, 0.11);
    let aura_a_inner = ((0.045 + 0.055 * atm + 0.018 * gt) * (0.70 + beat * 0.45) * live).clamp(0.015, 0.15);

    let outer_grad = linear_gradient(
        135.0,
        linear_color_stop(with_alpha(c_low, aura_a_outer), 0.0),
        linear_color_stop(with_alpha(c_high, aura_a_outer * 0.82), 1.0),
    );
    window.paint_quad(
        fill(circle_bounds(cx, cy, aura_r_outer), outer_grad)
            .corner_radii(Corners::all(px(aura_r_outer))),
    );
    let inner_grad = linear_gradient(
        225.0,
        linear_color_stop(with_alpha(c_mid, aura_a_inner), 0.0),
        linear_color_stop(with_alpha(aura, aura_a_inner * 0.60), 1.0),
    );
    window.paint_quad(
        fill(circle_bounds(cx, cy, aura_r_inner), inner_grad)
            .corner_radii(Corners::all(px(aura_r_inner))),
    );

    // -------------------------------------------------------------------------
    // 1. Architectural Horizon Datum Hairline + Twin Harmonic Vector Curves
    // -------------------------------------------------------------------------
    let ring3_r = (168.0 + (sub * 11.0 + beat * 5.0) * live) * scale;
    let axis_margin = (w * 0.06).clamp(16.0, 56.0);
    let left_end = (cx - ring3_r - 14.0 * scale).max(ox + axis_margin);
    let right_start = (cx + ring3_r + 14.0 * scale).min(ox + w - axis_margin);
    let axis_alpha = (0.09 + 0.06 * atm + 0.04 * gt).clamp(0.05, 0.22);

    if left_end > ox + axis_margin + 8.0 {
        let b = Bounds::new(
            point(px(ox + axis_margin), px(cy - 0.5)),
            size(px(left_end - (ox + axis_margin)), px(1.0)),
        );
        let grad = linear_gradient(
            90.0,
            linear_color_stop(with_alpha(chrome_line, 0.0), 0.0),
            linear_color_stop(with_alpha(chrome_line, axis_alpha), 1.0),
        );
        window.paint_quad(fill(b, grad));
    }
    if ox + w - axis_margin > right_start + 8.0 {
        let b = Bounds::new(
            point(px(right_start), px(cy - 0.5)),
            size(px((ox + w - axis_margin) - right_start), px(1.0)),
        );
        let grad = linear_gradient(
            90.0,
            linear_color_stop(with_alpha(chrome_line, axis_alpha), 0.0),
            linear_color_stop(with_alpha(chrome_line, 0.0), 1.0),
        );
        window.paint_quad(fill(b, grad));
    }

    // Twin delicate multi-harmonic sine/spline curves sweeping horizontally behind focal center.
    // Uses precomputed envelope LUT + angle-addition phasor stepping to replace 390 trig & 65 powf
    // calls per frame with 12 sin_cos calls + pure FMA multiplies!
    let wave_x0 = ox + axis_margin * 0.5;
    let wave_w = (w - axis_margin).max(32.0);
    const SEGMENTS: usize = 64;
    let inv_segments = 1.0 / (SEGMENTS as f32);
    let max_amp = (h * 0.14).clamp(18.0, 74.0) * scale;
    let amp_primary = max_amp * (0.14 + (vocal * 0.56 + mid * 0.30 + beat * 0.14) * live);
    let amp_secondary = max_amp * (0.10 + (mid * 0.44 + low_mid * 0.28 + treble * 0.24) * live);

    let wave_env = pulse_wave_envelope_lut();
    let step_x = wave_w * inv_segments;

    // 6 harmonic phasors: (sin_cur, cos_cur, sin_step, cos_step)
    let mut ph_1a = Phasor::new(-t * 1.45, std::f32::consts::TAU * 2.0 * inv_segments);
    let mut ph_1b = Phasor::new(t * 2.10, std::f32::consts::TAU * 4.5 * inv_segments);
    let mut ph_1c = Phasor::new(-t * 2.85, std::f32::consts::TAU * 7.0 * inv_segments);
    let mut ph_2a = Phasor::new(t * 1.18 + 1.15, std::f32::consts::TAU * 2.5 * inv_segments);
    let mut ph_2b = Phasor::new(-t * 1.92, std::f32::consts::TAU * 5.5 * inv_segments);
    let mut ph_2c = Phasor::new(t * 2.60, std::f32::consts::TAU * 9.0 * inv_segments);

    let mut primary_curve = PathBuilder::stroke(px(1.55));
    let mut secondary_curve = PathBuilder::stroke(px(1.10));
    for (i, &env) in wave_env.iter().enumerate() {
        let x = wave_x0 + (i as f32) * step_x;
        let band_idx = ((i * 3) / 4).min(63);
        let band_v = clamp01(metrics.bands[band_idx]) * live;

        let p1 = ph_1a.sin * 0.62 + ph_1b.sin * 0.24 + ph_1c.cos * (0.14 + band_v * 0.28);
        let y1 = cy + p1 * amp_primary * env;

        let p2 = ph_2a.sin * 0.58 + ph_2b.cos * 0.28 + ph_2c.sin * (0.14 + band_v * 0.22);
        let y2 = cy + p2 * amp_secondary * env;

        let pt1 = point(px(x), px(y1));
        let pt2 = point(px(x), px(y2));
        if i == 0 {
            primary_curve.move_to(pt1);
            secondary_curve.move_to(pt2);
        } else {
            primary_curve.line_to(pt1);
            secondary_curve.line_to(pt2);
        }

        ph_1a.step();
        ph_1b.step();
        ph_1c.step();
        ph_2a.step();
        ph_2b.step();
        ph_2c.step();
    }

    if let Ok(path1) = primary_curve.build() {
        let a1 = (0.34 + (0.28 + vocal * 0.26) * live + atm * 0.10 + gt * 0.08).clamp(0.22, 0.88);
        let c1_start = lerp_hsla(c_low, ink_dark, (1.0 - atm) * 0.18);
        let c1_end = lerp_hsla(c_mid, c_high, 0.35);
        let grad1 = linear_gradient(
            90.0,
            linear_color_stop(with_alpha(c1_start, a1), 0.0),
            linear_color_stop(with_alpha(c1_end, a1), 1.0),
        );
        window.paint_path(path1, grad1);
    }

    if let Ok(path2) = secondary_curve.build() {
        let a2 = (0.20 + (0.22 + mid * 0.22) * live + atm * 0.08 + gt * 0.06).clamp(0.14, 0.66);
        let grad2 = linear_gradient(
            90.0,
            linear_color_stop(with_alpha(c_mid, a2), 0.0),
            linear_color_stop(with_alpha(c_high, a2), 1.0),
        );
        window.paint_path(path2, grad2);
    }

    // -------------------------------------------------------------------------
    // 2. Expanding Beat-Onset Resonance Ripples
    // -------------------------------------------------------------------------
    let ripple_span = 112.0 * scale;
    let ripple_start = 96.0 * scale;

    // Immediate beat-onset pulse ring expanding outward as beat_pulse decays
    if beat > 0.04 {
        let p_beat = (1.0 - beat).clamp(0.0, 1.0);
        let r_beat = ripple_start + p_beat * ripple_span * 0.92;
        let fade = (1.0 - p_beat) * (1.0 - p_beat);
        let a_beat = (fade * (0.44 + 0.16 * atm + 0.10 * gt) * live).clamp(0.0, 0.62);
        if a_beat > 0.01 {
            let ripple_col = lerp_hsla(c_high, c_mid, p_beat);
            window.paint_quad(quad(
                circle_bounds(cx, cy, r_beat),
                Corners::all(px(r_beat)),
                gpui::transparent_black(),
                Edges::all(px(1.35)),
                with_alpha(ripple_col, a_beat),
                BorderStyle::Solid,
            ));
        }
    }

    // Continuous dual-phase harmonic breathing ripple rings driven by live rms & beat
    for k in 0..2 {
        let phase = (t * 0.42 + (k as f32) * 0.50).rem_euclid(1.0);
        let r_rip = ripple_start + phase * ripple_span;
        let env = (1.0 - phase) * (1.0 - phase) * (phase * 4.0).clamp(0.0, 1.0);
        let energy_gate = (rms * 0.65 + beat * 0.55) * live;
        let a_rip = (env * energy_gate * (0.34 + 0.14 * atm + 0.08 * gt)).clamp(0.0, 0.46);
        if a_rip > 0.008 {
            let col_rip = if k == 0 {
                lerp_hsla(c_low, c_mid, phase)
            } else {
                lerp_hsla(c_mid, c_high, phase)
            };
            window.paint_quad(quad(
                circle_bounds(cx, cy, r_rip),
                Corners::all(px(r_rip)),
                gpui::transparent_black(),
                Edges::all(px(1.0)),
                with_alpha(col_rip, a_rip),
                BorderStyle::Solid,
            ));
        }
    }

    // -------------------------------------------------------------------------
    // 3. Precision Concentric Orbital Rings & Rotating Dieter Rams Compass Ticks
    // -------------------------------------------------------------------------
    let ring1_r = (104.0 + sub * 5.0 * live) * scale;
    let ring2_r = (134.0 + (sub * 8.5 + beat * 3.0) * live) * scale;
    let orbital_rings: [(f32, f32, f32); 3] = [
        (ring1_r, 1.15, (0.20 + 0.10 * atm + 0.08 * gt + beat * 0.10 * live).clamp(0.12, 0.48)),
        (ring2_r, 1.00, (0.13 + 0.06 * atm + 0.06 * gt).clamp(0.08, 0.30)),
        (ring3_r, 1.00, (0.09 + 0.05 * atm + 0.05 * gt).clamp(0.06, 0.22)),
    ];

    for (r, stroke_w, alpha) in orbital_rings {
        window.paint_quad(quad(
            circle_bounds(cx, cy, r),
            Corners::all(px(r)),
            gpui::transparent_black(),
            Edges::all(px(stroke_w)),
            with_alpha(chrome_line, alpha),
            BorderStyle::Solid,
        ));
    }

    // Slowly rotating compass vernier ticks (`vinyl_angle_rad * 0.25`) using 1 sin_cos + 12-entry LUT
    let compass_rot = angle_base * 0.25 - std::f32::consts::FRAC_PI_2;
    let (comp_s, comp_c) = compass_rot.sin_cos();
    let compass_lut = pulse_compass_unit_lut();
    let mut minor_ticks = PathBuilder::stroke(px(1.0));
    let mut major_ticks = PathBuilder::stroke(px(1.45));
    let maj_a = ring2_r - 4.0 * scale;
    let maj_b = ring3_r + 7.0 * scale;
    let min_a = ring3_r - 4.5 * scale;
    let min_b = ring3_r + 3.5 * scale;
    for (i, &(uc, us)) in compass_lut.iter().enumerate() {
        let cos_t = uc * comp_c - us * comp_s;
        let sin_t = us * comp_c + uc * comp_s;
        if i.is_multiple_of(3) {
            major_ticks.move_to(point(px(cx + cos_t * maj_a), px(cy + sin_t * maj_a)));
            major_ticks.line_to(point(px(cx + cos_t * maj_b), px(cy + sin_t * maj_b)));
        } else {
            minor_ticks.move_to(point(px(cx + cos_t * min_a), px(cy + sin_t * min_a)));
            minor_ticks.line_to(point(px(cx + cos_t * min_b), px(cy + sin_t * min_b)));
        }
    }
    if let Ok(path) = minor_ticks.build() {
        window.paint_path(path, with_alpha(chrome_line, (0.18 + 0.08 * atm + 0.08 * gt).clamp(0.12, 0.38)));
    }
    if let Ok(path) = major_ticks.build() {
        window.paint_path(path, with_alpha(chrome_line, (0.34 + 0.14 * atm + 0.10 * gt).clamp(0.22, 0.62)));
    }

    // Precision Ember index jewel pip at 0-degree north compass pointer (reuses comp_c/comp_s!)
    let pip_r = ring3_r + 11.0 * scale;
    let pip_x = cx + comp_c * pip_r;
    let pip_y = cy + comp_s * pip_r;
    let pip_sz = (2.3 + beat * 0.9 * live) * scale;
    window.paint_quad(
        fill(
            circle_bounds(pip_x, pip_y, pip_sz),
            with_alpha(ember, (0.76 + beat * 0.24).clamp(0.65, 1.0)),
        )
        .corner_radii(Corners::all(px(pip_sz))),
    );

    // -------------------------------------------------------------------------
    // 4. 64-Band Bark Radial Harmonic Crown (`r = 98..162px`, Cobalt -> Rose -> Ember)
    // Uses 1 sin_cos + 64-entry unit-circle LUT, fast sqrt curve (0 powf calls), pre-converted
    // RGBA color anchors, and 16 chromatic sector PathBuilders (4x fewer allocations than 64
    // per-needle paths when playing, <=3 sector paths when paused/idle!).
    // -------------------------------------------------------------------------
    let inner_base = (98.0 + sub * 3.8 * live) * scale;
    let max_reach = 64.0 * scale;
    let reach_scale = max_reach * (0.90 + beat * 0.16 * live);
    let min_needle_len = 4.5 * scale;
    let r1_cap = 172.0 * scale;
    let crown_theta0 = angle_base * 0.08 - std::f32::consts::FRAC_PI_2;
    let (crown_s, crown_c) = crown_theta0.sin_cos();
    let needle_w = (2.15 * scale).clamp(1.3, 2.4);
    let cap_r = needle_w * 0.56;
    let cap_radii = Corners::all(px(cap_r));
    let unit64 = pulse_crown_unit_lut();

    let ink_rgba = Rgba::from(ink_dark);
    let white_rgba = Rgba::from(white);
    let c_low_rgba = Rgba::from(c_low);
    let c_mid_rgba = Rgba::from(c_mid);
    let c_high_rgba = Rgba::from(c_high);
    let tip_white_mix = (0.28 + gt * 0.24) * atm;
    let beat_alpha_boost = beat * 0.08 * live;

    // 3 quiet baseline sector builders for paused/silent frequency bands
    let mut quiet_low = PathBuilder::stroke(px(needle_w));
    let mut quiet_mid = PathBuilder::stroke(px(needle_w));
    let mut quiet_high = PathBuilder::stroke(px(needle_w));
    let mut has_quiet_low = false;
    let mut has_quiet_mid = false;
    let mut has_quiet_high = false;

    // 16 chromatic sectors (4 adjacent Bark bands per sector) -> max 16 PathBuilders instead of 64!
    for sector in 0usize..16 {
        let base_i = sector * 4;
        let mut active_builder: Option<PathBuilder> = None;
        let mut sector_peak_energy = 0.0_f32;

        // Precompute the sector's midpoint hue once (4 adjacent needles span only 22.5 deg)
        let sector_frac = ((base_i as f32) + 1.5) * (1.0 / 64.0);
        let sector_hue_rgba = pulse_crown_rgba(sector_frac, c_low_rgba, c_mid_rgba, c_high_rgba);

        for offset in 0usize..4 {
            let i = base_i + offset;
            let prev = clamp01(metrics.bands[(i + 63) & 63]);
            let cur = clamp01(metrics.bands[i]);
            let next = clamp01(metrics.bands[(i + 1) & 63]);
            // Gentle 3-tap acoustic smoothing for sculptural harmonic sweep
            let smoothed = prev * 0.20 + cur * 0.60 + next * 0.20;
            let energy = if is_playing {
                (smoothed * 0.92 + rms * 0.08).clamp(0.05, 1.0)
            } else {
                0.06 + 0.04 * (t * 1.4 + (i as f32) * 0.35).sin().abs()
            };

            // Fast monotonic x^0.88 curve via single-cycle fsqrt (eliminates 64 powf/frame)
            let curved = energy * 0.76 + energy.sqrt() * 0.24;
            let r1 = (inner_base + min_needle_len + curved * reach_scale).min(r1_cap);

            let (uc, us) = unit64[i];
            let cos_t = uc * crown_c - us * crown_s;
            let sin_t = us * crown_c + uc * crown_s;

            let p0 = point(px(cx + cos_t * inner_base), px(cy + sin_t * inner_base));
            let p1_x = cx + cos_t * r1;
            let p1_y = cy + sin_t * r1;
            let p1 = point(px(p1_x), px(p1_y));

            if energy <= 0.14 {
                if i < 22 {
                    quiet_low.move_to(p0);
                    quiet_low.line_to(p1);
                    has_quiet_low = true;
                } else if i < 43 {
                    quiet_mid.move_to(p0);
                    quiet_mid.line_to(p1);
                    has_quiet_mid = true;
                } else {
                    quiet_high.move_to(p0);
                    quiet_high.line_to(p1);
                    has_quiet_high = true;
                }
                continue;
            }

            if energy > sector_peak_energy {
                sector_peak_energy = energy;
            }
            let builder = active_builder.get_or_insert_with(|| PathBuilder::stroke(px(needle_w)));
            builder.move_to(p0);
            builder.line_to(p1);

            // Crisp rounded optical tip bead on energetic harmonic peaks
            if energy > 0.24 {
                let needle_rgba =
                    pulse_needle_rgba(sector_hue_rgba, ink_rgba, white_rgba, energy, atm, gt);
                let alpha = (0.34 + energy * 0.62 + beat_alpha_boost).clamp(0.28, 0.96);
                let tip_col = lerp_rgba_with_alpha(needle_rgba, white_rgba, tip_white_mix, alpha);
                window.paint_quad(
                    fill(circle_bounds(p1_x, p1_y, cap_r), tip_col).corner_radii(cap_radii),
                );
            }
        }

        if let Some(builder) = active_builder {
            if let Ok(path) = builder.build() {
                let sector_rgba = pulse_needle_rgba(
                    sector_hue_rgba,
                    ink_rgba,
                    white_rgba,
                    sector_peak_energy,
                    atm,
                    gt,
                );
                let alpha =
                    (0.34 + sector_peak_energy * 0.62 + beat_alpha_boost).clamp(0.28, 0.96);
                let col: Hsla = Rgba {
                    a: alpha,
                    ..sector_rgba
                }
                .into();
                window.paint_path(path, col);
            }
        }
    }

    let quiet_alpha = (0.36 + 0.08 * atm + 0.06 * gt).clamp(0.28, 0.56);
    for (has_any, builder, sector_rgba) in [
        (has_quiet_low, quiet_low, c_low_rgba),
        (has_quiet_mid, quiet_mid, c_mid_rgba),
        (has_quiet_high, quiet_high, c_high_rgba),
    ] {
        if has_any {
            if let Ok(path) = builder.build() {
                let col = if atm < 0.5 {
                    let ink_mix = lerp_rgba_raw(ink_rgba, sector_rgba, 0.42);
                    lerp_rgba_with_alpha(ink_mix, sector_rgba, atm * 2.0, quiet_alpha)
                } else {
                    lerp_rgba_with_alpha(sector_rgba, white_rgba, gt * 0.12, quiet_alpha)
                };
                window.paint_path(path, col);
            }
        }
    }
}

/// Seamless periodic 3-stop harmonic color ring: Cobalt (`#0447ff`) -> Rose (`#ff3d8b`) ->
/// Ember (`#ff4704`) -> Cobalt so there is zero color seam at 12 o'clock on the 64-band crown.
#[cfg(test)]
#[inline]
pub(crate) fn pulse_crown_color(frac: f32, c_low: Hsla, c_mid: Hsla, c_high: Hsla) -> Hsla {
    pulse_crown_rgba(
        frac,
        Rgba::from(c_low),
        Rgba::from(c_mid),
        Rgba::from(c_high),
    )
    .into()
}

/// Pure-RGBA periodic 3-stop harmonic ring (zero intermediate `Hsla` conversions in hot loops).
#[inline]
fn pulse_crown_rgba(frac: f32, c_low: Rgba, c_mid: Rgba, c_high: Rgba) -> Rgba {
    let f = if frac.is_finite() {
        frac.rem_euclid(1.0)
    } else {
        0.0
    };
    if f < (1.0 / 3.0) {
        lerp_rgba_raw(c_low, c_mid, f * 3.0)
    } else if f < (2.0 / 3.0) {
        lerp_rgba_raw(c_mid, c_high, (f - 1.0 / 3.0) * 3.0)
    } else {
        lerp_rgba_raw(c_high, c_low, (f - 2.0 / 3.0) * 3.0)
    }
}

#[inline]
fn pulse_needle_rgba(
    base_hue: Rgba,
    ink_dark: Rgba,
    white: Rgba,
    energy: f32,
    atm: f32,
    gt: f32,
) -> Rgba {
    if atm < 0.5 {
        let ignite = (0.35 + energy * 0.65).clamp(0.0, 1.0);
        let ink_to_hue = lerp_rgba_raw(ink_dark, base_hue, ignite);
        lerp_rgba_raw(ink_to_hue, base_hue, atm * 2.0)
    } else {
        lerp_rgba_raw(base_hue, white, (energy * 0.22 + gt * 0.12).clamp(0.0, 0.36))
    }
}

/// Angle-addition unit phasor for zero-trig harmonic curve stepping.
struct Phasor {
    sin: f32,
    cos: f32,
    d_sin: f32,
    d_cos: f32,
}

impl Phasor {
    #[inline]
    fn new(start_rad: f32, step_rad: f32) -> Self {
        let (sin, cos) = start_rad.sin_cos();
        let (d_sin, d_cos) = step_rad.sin_cos();
        Self {
            sin,
            cos,
            d_sin,
            d_cos,
        }
    }

    #[inline]
    fn step(&mut self) {
        let next_cos = self.cos * self.d_cos - self.sin * self.d_sin;
        let next_sin = self.sin * self.d_cos + self.cos * self.d_sin;
        self.cos = next_cos;
        self.sin = next_sin;
    }
}

/// One-time precomputed `sin(pi * u)^1.35` wave envelope LUT (`65` vertices).
pub(crate) fn pulse_wave_envelope_lut() -> &'static [f32; 65] {
    static LUT: OnceLock<[f32; 65]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [0.0_f32; 65];
        for (i, slot) in table.iter_mut().enumerate() {
            let u = (i as f32) * (1.0 / 64.0);
            *slot = (u * std::f32::consts::PI).sin().max(0.0).powf(1.35);
        }
        table
    })
}

/// One-time precomputed 12-point unit circle `(cos, sin)` LUT for rotating compass ticks.
fn pulse_compass_unit_lut() -> &'static [(f32, f32); 12] {
    static LUT: OnceLock<[(f32, f32); 12]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [(0.0_f32, 0.0_f32); 12];
        for (i, slot) in table.iter_mut().enumerate() {
            let (s, c) = ((i as f32) * (std::f32::consts::TAU / 12.0)).sin_cos();
            *slot = (c, s);
        }
        table
    })
}

/// One-time precomputed 64-point unit circle `(cos, sin)` LUT for the 64-band radial crown.
pub(crate) fn pulse_crown_unit_lut() -> &'static [(f32, f32); 64] {
    static LUT: OnceLock<[(f32, f32); 64]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [(0.0_f32, 0.0_f32); 64];
        for (i, slot) in table.iter_mut().enumerate() {
            let (s, c) = ((i as f32) * (std::f32::consts::TAU / 64.0)).sin_cos();
            *slot = (c, s);
        }
        table
    })
}

/// Validate that a `Bounds<Pixels>` has finite coordinates and meets minimum dimensions,
/// returning `(origin_x, origin_y, width, height)` or `None` for collapsed/negative/NaN bounds.
#[inline]
pub(crate) fn valid_bounds(
    bounds: Bounds<Pixels>,
    min_w: f32,
    min_h: f32,
) -> Option<(f32, f32, f32, f32)> {
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if !ox.is_finite() || !oy.is_finite() || !w.is_finite() || !h.is_finite() {
        return None;
    }
    if w < min_w || h < min_h {
        return None;
    }
    Some((ox, oy, w, h))
}

/// Sanitize a scalar into `min..=max`, substituting `default` for non-finite values.
#[inline]
pub(crate) fn clamp_finite(v: f32, min: f32, max: f32, default: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max.max(min))
    } else {
        default.clamp(min, max.max(min))
    }
}

/// Sanitize a normalized scalar into `0.0..=1.0`, mapping non-finite values to `0.0`.
#[inline]
pub(crate) fn clamp01(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Convert linear/sRGB `[r, g, b]` aura tint (`0.0..=1.0`) to `Hsla`, falling back gracefully
/// to Zeflux Violet Spark `#0447ff` if the input is near-black or non-finite.
#[inline]
pub(crate) fn aura_rgb_to_hsla(rgb: [f32; 3]) -> Hsla {
    let r = clamp01(rgb[0]);
    let g = clamp01(rgb[1]);
    let b = clamp01(rgb[2]);
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luma < 0.04 {
        rgb_hsla(0x0447ff)
    } else {
        Rgba { r, g, b, a: 1.0 }.into()
    }
}

#[inline]
fn circle_bounds(cx: f32, cy: f32, radius: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(px(cx - radius), px(cy - radius)),
        size(px(radius * 2.0), px(radius * 2.0)),
    )
}

#[inline]
fn rgb_hsla(hex: u32) -> Hsla {
    gpui::rgb(hex).into()
}

#[inline]
fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    let mut c = color;
    c.a = clamp01(alpha);
    c
}

#[inline]
fn lerp_rgba_raw(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = clamp01(t);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

#[inline]
fn lerp_rgba_with_alpha(a: Rgba, b: Rgba, t: f32, alpha: f32) -> Hsla {
    let mut mixed = lerp_rgba_raw(a, b, t);
    mixed.a = clamp01(alpha);
    mixed.into()
}

#[inline]
fn lerp_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    lerp_rgba_raw(Rgba::from(a), Rgba::from(b), t).into()
}

/// Helper for building a GPUI `Point<Pixels>` from raw coordinates.
#[inline]
fn px_point(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

// =============================================================================
// System-Wide Dynamic Island Hardware-Obsidian Shell & Acoustic Visuals
// =============================================================================

/// Render parameters for the 120Hz morphing Dynamic Island shell silhouette.
#[derive(Clone, Copy, Debug)]
pub struct DynamicIslandShellStyle {
    /// Logical width of the island core body (excluding concave ears).
    pub width: f32,
    /// Logical height of the island body.
    pub height: f32,
    /// Top inset inside the fixed transparent canvas (`0.0` when notch-attached, `~8.0` when detached pill).
    pub top_offset: f32,
    /// Concave top-ear radius (`8.0..=16.0` when notch-attached, `0.0` when detached pill).
    pub ear_radius: f32,
    /// Bottom corner radius (and top corner radius when detached).
    pub corner_radius: f32,
    /// `true` when fused to the physical macOS notch bezel; `false` for detached top-center floating pill.
    pub notch_attached: bool,
    /// Overall shell opacity (`0.0..=1.0`, animated smoothly for Hidden <-> Dormant/Compact).
    pub opacity: f32,
    /// Normalized expansion progress (`0.0` = Dormant/Compact, `1.0` = Expanded Mini-Hub).
    pub expand_t: f32,
    /// Normalized DropZone highlight intensity (`0.0..=1.0`).
    pub drop_zone_t: f32,
    /// Dominant album-art RGB (`0.0..=1.0`) for subtle ambient illumination.
    pub aura_rgb: [f32; 3],
    /// Live acoustic RMS (`0.0..=1.0`).
    pub rms: f32,
    /// Live beat pulse (`0.0..=1.0`).
    pub beat_pulse: f32,
    /// Periodic `0.0..1.0` phase for the traveling specular rim shimmer & DropZone pulse.
    pub shimmer_t: f32,
    /// Whether audio is currently playing.
    pub is_playing: bool,
}

/// Build the closed filled GPUI `Path` for the Dynamic Island silhouette:
/// - When `notch_attached == true`: seamless top edge at `oy` with Cubic Bézier concave
///   inverted "ears" flaring outward by `ear_r` and rounded bottom corners `r`.
/// - When `notch_attached == false`: symmetric floating rounded capsule (`r` on all 4 corners).
pub fn build_dynamic_island_fill_path(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    ear_r: f32,
    corner_r: f32,
    notch_attached: bool,
) -> Option<Path<Pixels>> {
    if !ox.is_finite() || !oy.is_finite() || !w.is_finite() || !h.is_finite() || w < 8.0 || h < 8.0
    {
        return None;
    }
    let x0 = ox;
    let x1 = ox + w;
    let y0 = oy;
    let y1 = oy + h;
    let r = clamp_finite(corner_r, 4.0, (w * 0.5).min(h * 0.5), 12.0);

    let mut b = PathBuilder::fill();
    if notch_attached {
        let e = clamp_finite(ear_r, 0.0, (h - r).clamp(0.0, 20.0), 0.0);
        // Cubic Bézier kappa approximation for quarter-circle smooth tangents
        const K: f32 = 0.5522848;
        let ec = e * (1.0 - K);
        let rc = r * (1.0 - K);

        // Start at outer top-left flare tip
        b.move_to(px_point(x0 - e, y0));
        if e > 0.5 {
            // Left concave ear: horizontal tangent at top edge -> vertical tangent down side wall
            b.cubic_bezier_to(
                px_point(x0, y0 + e),
                px_point(x0 - ec, y0),
                px_point(x0, y0 + ec),
            );
        }
        // Left side wall down to bottom-left corner
        b.line_to(px_point(x0, y1 - r));
        // Bottom-left convex corner
        b.cubic_bezier_to(
            px_point(x0 + r, y1),
            px_point(x0, y1 - rc),
            px_point(x0 + rc, y1),
        );
        // Bottom edge
        b.line_to(px_point(x1 - r, y1));
        // Bottom-right convex corner
        b.cubic_bezier_to(
            px_point(x1, y1 - r),
            px_point(x1 - rc, y1),
            px_point(x1, y1 - rc),
        );
        // Right side wall up to right ear
        b.line_to(px_point(x1, y0 + e));
        if e > 0.5 {
            // Right concave ear: vertical tangent up wall -> horizontal tangent along top edge
            b.cubic_bezier_to(
                px_point(x1 + e, y0),
                px_point(x1, y0 + ec),
                px_point(x1 + ec, y0),
            );
        }
        b.close();
    } else {
        const K: f32 = 0.5522848;
        let rc = r * (1.0 - K);
        b.move_to(px_point(x0 + r, y0));
        b.line_to(px_point(x1 - r, y0));
        b.cubic_bezier_to(
            px_point(x1, y0 + r),
            px_point(x1 - rc, y0),
            px_point(x1, y0 + rc),
        );
        b.line_to(px_point(x1, y1 - r));
        b.cubic_bezier_to(
            px_point(x1 - r, y1),
            px_point(x1, y1 - rc),
            px_point(x1 - rc, y1),
        );
        b.line_to(px_point(x0 + r, y1));
        b.cubic_bezier_to(
            px_point(x0, y1 - r),
            px_point(x0 + rc, y1),
            px_point(x0, y1 - rc),
        );
        b.line_to(px_point(x0, y0 + r));
        b.cubic_bezier_to(
            px_point(x0 + r, y0),
            px_point(x0, y0 + rc),
            px_point(x0 + rc, y0),
        );
        b.close();
    }
    b.build().ok()
}

/// Build the open hairline stroke path hugging the visible perimeter of the Dynamic Island
/// (omitting the top edge in `notch_attached` mode so the physical MacBook notch fuses cleanly).
#[allow(clippy::too_many_arguments)]
fn build_dynamic_island_rim_path(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    ear_r: f32,
    corner_r: f32,
    notch_attached: bool,
    stroke_w: f32,
) -> Option<Path<Pixels>> {
    if !ox.is_finite() || !oy.is_finite() || !w.is_finite() || !h.is_finite() || w < 8.0 || h < 8.0
    {
        return None;
    }
    let inset = stroke_w * 0.5;
    let x0 = ox + inset;
    let x1 = ox + w - inset;
    let y0 = if notch_attached { oy } else { oy + inset };
    let y1 = oy + h - inset;
    let eff_w = (x1 - x0).max(4.0);
    let eff_h = (y1 - y0).max(4.0);
    let r = clamp_finite(corner_r - inset, 3.0, (eff_w * 0.5).min(eff_h * 0.5), 10.0);
    const K: f32 = 0.5522848;
    let rc = r * (1.0 - K);

    let mut b = PathBuilder::stroke(px(stroke_w));
    if notch_attached {
        let e = clamp_finite(ear_r, 0.0, (eff_h - r).clamp(0.0, 20.0), 0.0);
        let ec = e * (1.0 - K);
        // Trace strictly along the visible outer bevel: left ear -> left wall -> bottom -> right wall -> right ear
        b.move_to(px_point(x0 - e, y0 + 0.5));
        if e > 0.5 {
            b.cubic_bezier_to(
                px_point(x0, y0 + e),
                px_point(x0 - ec, y0 + 0.5),
                px_point(x0, y0 + ec),
            );
        }
        b.line_to(px_point(x0, y1 - r));
        b.cubic_bezier_to(
            px_point(x0 + r, y1),
            px_point(x0, y1 - rc),
            px_point(x0 + rc, y1),
        );
        b.line_to(px_point(x1 - r, y1));
        b.cubic_bezier_to(
            px_point(x1, y1 - r),
            px_point(x1 - rc, y1),
            px_point(x1, y1 - rc),
        );
        b.line_to(px_point(x1, y0 + e));
        if e > 0.5 {
            b.cubic_bezier_to(
                px_point(x1 + e, y0 + 0.5),
                px_point(x1, y0 + ec),
                px_point(x1 + ec, y0 + 0.5),
            );
        }
    } else {
        b.move_to(px_point(x0 + r, y0));
        b.line_to(px_point(x1 - r, y0));
        b.cubic_bezier_to(
            px_point(x1, y0 + r),
            px_point(x1 - rc, y0),
            px_point(x1, y0 + rc),
        );
        b.line_to(px_point(x1, y1 - r));
        b.cubic_bezier_to(
            px_point(x1 - r, y1),
            px_point(x1, y1 - rc),
            px_point(x1 - rc, y1),
        );
        b.line_to(px_point(x0 + r, y1));
        b.cubic_bezier_to(
            px_point(x0, y1 - r),
            px_point(x0 + rc, y1),
            px_point(x0, y1 - rc),
        );
        b.line_to(px_point(x0, y0 + r));
        b.cubic_bezier_to(
            px_point(x0 + r, y0),
            px_point(x0, y0 + rc),
            px_point(x0 + rc, y0),
        );
        b.close();
    }
    b.build().ok()
}

/// Paint the complete Hardware-Obsidian Dynamic Island shell centered horizontally inside
/// `canvas_bounds`, including soft ambient album-art underglow, concave Bezier notch ears
/// (or detached floating pill), hairline specular bevel, traveling light sweep, and DropZone halo.
pub fn paint_dynamic_island_shell(
    window: &mut Window,
    canvas_bounds: Bounds<Pixels>,
    style: DynamicIslandShellStyle,
) {
    let Some((cx_origin, cy_origin, canvas_w, canvas_h)) = valid_bounds(canvas_bounds, 16.0, 16.0)
    else {
        return;
    };
    let opacity = clamp01(style.opacity);
    if opacity <= 0.004 || style.width < 12.0 || style.height < 12.0 {
        return;
    }

    let w = style.width.min(canvas_w - 4.0);
    let h = style.height.min(canvas_h - 4.0);
    let ox = cx_origin + (canvas_w - w) * 0.5;
    let oy = cy_origin + if style.notch_attached { 0.0 } else { style.top_offset.max(0.0) };
    let ear_r = if style.notch_attached {
        style.ear_radius.max(0.0)
    } else {
        0.0
    };
    let corner_r = style.corner_radius.max(6.0);
    let expand_t = clamp01(style.expand_t);
    let drop_t = clamp01(style.drop_zone_t);
    let rms = clamp01(style.rms);
    let beat = clamp01(style.beat_pulse);
    let live = if style.is_playing { 1.0_f32 } else { 0.24_f32 };
    let shimmer = if style.shimmer_t.is_finite() {
        style.shimmer_t.rem_euclid(1.0)
    } else {
        0.5
    };

    let base_aura = aura_rgb_to_hsla(style.aura_rgb);
    let violet = rgb_hsla(0x0447ff);
    let rose = rgb_hsla(0xff3d8b);
    let ember = rgb_hsla(0xff4704);

    // 1. Subtle chromatic acoustic / DropZone hairline glow (soft Gaussian drop-shadow is painted
    //    natively by GPUI's hardware BoxShadow shader on the island core — zero stair-stepped rings!)
    let aura_intensity = ((0.05 + 0.08 * expand_t) * live * (0.72 + rms * 0.40 + beat * 0.32)
        + drop_t * 0.24)
        * opacity;
    if aura_intensity > 0.012 && (style.is_playing || drop_t > 0.05) {
        let left_glow = lerp_hsla(base_aura, violet, (0.35 + drop_t * 0.45).clamp(0.0, 0.85));
        let right_glow = lerp_hsla(base_aura, ember, (0.30 + beat * 0.32 + drop_t * 0.35).clamp(0.0, 0.85));
        let expand_px = 2.0 + beat * 1.5 + drop_t * 2.5;
        if let Some(glow_path) = build_dynamic_island_fill_path(
            ox - expand_px,
            oy,
            w + expand_px * 2.0,
            h + expand_px,
            (ear_r + 1.0).min(20.0),
            corner_r + expand_px * 0.5,
            style.notch_attached,
        ) {
            let glow_grad = linear_gradient(
                90.0,
                linear_color_stop(with_alpha(left_glow, aura_intensity.min(0.22)), 0.0),
                linear_color_stop(with_alpha(right_glow, aura_intensity.min(0.22)), 1.0),
            );
            window.paint_path(glow_path, glow_grad);
        }
    }

    // 2. Primary True Hardware Obsidian Body (`#000000` notch-attached, `#080707` detached pill)
    let body_hex = if style.notch_attached { 0x000000 } else { 0x080707 };
    if let Some(body_path) = build_dynamic_island_fill_path(
        ox,
        oy,
        w,
        h,
        ear_r,
        corner_r,
        style.notch_attached,
    ) {
        window.paint_path(body_path, with_alpha(rgb_hsla(body_hex), opacity));

        // 3b. Whisper-subtle internal album-art wash when expanded (keeps `#000` seamless near top notch)
        let wash_a = ((0.085 * expand_t * (0.65 + rms * 0.35)) + 0.09 * drop_t) * opacity;
        if wash_a > 0.006 {
            if let Some(wash_path) = build_dynamic_island_fill_path(
                ox,
                oy,
                w,
                h,
                ear_r,
                corner_r,
                style.notch_attached,
            ) {
                let tint = if drop_t > 0.1 {
                    lerp_hsla(violet, rose, 0.45)
                } else {
                    base_aura
                };
                let wash_grad = linear_gradient(
                    180.0,
                    linear_color_stop(with_alpha(tint, 0.0), 0.0),
                    linear_color_stop(with_alpha(tint, wash_a.min(0.16)), 1.0),
                );
                window.paint_path(wash_path, wash_grad);
            }
        }
    }

    // 4. Razor-fine 1px Hardware Specular Rim + DropZone Chromatic Halo
    let rim_alpha = (0.09 + 0.07 * expand_t + beat * 0.035 * live) * opacity;
    if let Some(rim_path) = build_dynamic_island_rim_path(
        ox,
        oy,
        w,
        h,
        ear_r,
        corner_r,
        style.notch_attached,
        if drop_t > 0.05 { 1.4 } else { 1.0 },
    ) {
        if drop_t > 0.05 {
            let sweep_angle = 65.0 + shimmer * 180.0;
            let drop_rim = linear_gradient(
                sweep_angle,
                linear_color_stop(with_alpha(violet, (0.55 + 0.35 * drop_t) * opacity), 0.0),
                linear_color_stop(with_alpha(ember, (0.55 + 0.35 * drop_t) * opacity), 1.0),
            );
            window.paint_path(rim_path, drop_rim);
        } else {
            let warm_spec = rgb_hsla(0xfffcf8);
            let tint_spec = lerp_hsla(warm_spec, base_aura, 0.24 * expand_t);
            let rim_grad = linear_gradient(
                90.0,
                linear_color_stop(with_alpha(warm_spec, rim_alpha), 0.0),
                linear_color_stop(with_alpha(tint_spec, rim_alpha * 1.15), 1.0),
            );
            window.paint_path(rim_path, rim_grad);
        }
    }

    // 5. Traveling Specular Catch-Light along the bottom edge during expansion / active playback
    if (expand_t > 0.08 || style.is_playing) && w > 64.0 && drop_t < 0.2 {
        let usable_span = (w - corner_r * 2.0).max(24.0);
        let glint_w = (usable_span * 0.34).clamp(28.0, 120.0);
        let glint_x = ox + corner_r + (usable_span - glint_w) * shimmer;
        let glint_y = oy + h - 1.5;
        let glint_a = ((0.14 + 0.14 * expand_t + 0.08 * beat) * live) * opacity;
        if glint_a > 0.01 {
            let half_w = glint_w * 0.5;
            let glint_col = lerp_hsla(rgb_hsla(0xfffcf8), base_aura, 0.32);
            let peak = with_alpha(glint_col, glint_a.min(0.36));
            let clear = with_alpha(glint_col, 0.0);
            let left_rect = Bounds::new(point(px(glint_x), px(glint_y)), size(px(half_w), px(1.2)));
            let right_rect = Bounds::new(
                point(px(glint_x + half_w), px(glint_y)),
                size(px(half_w), px(1.2)),
            );
            let left_grad = linear_gradient(
                90.0,
                linear_color_stop(clear, 0.0),
                linear_color_stop(peak, 1.0),
            );
            let right_grad = linear_gradient(
                90.0,
                linear_color_stop(peak, 0.0),
                linear_color_stop(clear, 1.0),
            );
            window.paint_quad(fill(left_rect, left_grad));
            window.paint_quad(fill(right_rect, right_grad));
        }
    }
}

/// Sleek 5-bar real-time FFT spectrum tailored for the Dynamic Island Compact right wing
/// and Expanded Now Playing header. Syncs directly with DSP `AudioMetrics` and album dominant hue.
pub fn paint_dynamic_island_spectrum(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    metrics: &AudioMetrics,
    aura_rgb: [f32; 3],
    phase_sec: f32,
    is_playing: bool,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 10.0, 6.0) else {
        return;
    };

    let t = if phase_sec.is_finite() { phase_sec } else { 0.0 };
    let beat = clamp01(metrics.beat_pulse);
    let raw = if is_playing {
        [
            (clamp01(metrics.sub_bass) * 1.12 + 0.08 * (t * 5.1).sin().abs()).clamp(0.18, 1.0),
            (clamp01(metrics.bass) * 1.18 + 0.10 * (t * 6.4 + 1.1).sin().abs()).clamp(0.24, 1.0),
            (clamp01(metrics.vocal) * 1.24 + beat * 0.22 + 0.08 * (t * 7.2 + 2.0).sin().abs())
                .clamp(0.28, 1.0),
            (clamp01(metrics.mid) * 1.16 + 0.10 * (t * 6.0 + 3.1).sin().abs()).clamp(0.22, 1.0),
            (clamp01(metrics.treble) * 1.18 + 0.08 * (t * 8.1 + 4.2).sin().abs()).clamp(0.16, 1.0),
        ]
    } else {
        [0.18, 0.20, 0.22, 0.20, 0.18]
    };

    let count = raw.len();
    let gap = (w * 0.10).clamp(1.6, 2.8);
    let bar_w = ((w - gap * (count as f32 - 1.0)) / count as f32).clamp(1.8, 3.2);
    let total_w = bar_w * count as f32 + gap * (count as f32 - 1.0);
    let start_x = ox + (w - total_w) * 0.5;
    let max_h = (h - 2.0).max(3.0);

    let base_aura = aura_rgb_to_hsla(aura_rgb);
    let violet = rgb_hsla(0x0447ff);
    let rose = rgb_hsla(0xff3d8b);
    let ember = rgb_hsla(0xff4704);
    let idle_col = with_alpha(rgb_hsla(0xb8b2aa), 0.58);

    for (i, &val) in raw.iter().enumerate() {
        let bh = if is_playing {
            (val * max_h).clamp(bar_w, max_h)
        } else {
            bar_w.min(max_h)
        };
        let bx = start_x + i as f32 * (bar_w + gap);
        let by = oy + (h - bh) * 0.5;

        let col = if !is_playing {
            idle_col
        } else {
            let spark = match i {
                0 | 1 => violet,
                2 => rose,
                _ => ember,
            };
            let energy_mix = ((val - 0.30) * 1.1 + beat * 0.28).clamp(0.15, 0.88);
            with_alpha(lerp_hsla(base_aura, spark, energy_mix), 0.96)
        };

        let bar_rect = Bounds::new(point(px(bx), px(by)), size(px(bar_w), px(bh)));
        window.paint_quad(fill(bar_rect, col).corner_radii(Corners::all(px(bar_w * 0.5))));
    }
}

/// Crisp circular progress ring (`PathBuilder` arc) for Dynamic Island download progress
/// badges and Live Activity completion pings.
pub fn paint_download_ring(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    progress_01: f32,
    completed: bool,
    accent: Hsla,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 8.0, 8.0) else {
        return;
    };
    let side = w.min(h);
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    let stroke_w = (side * 0.13).clamp(1.6, 2.6);
    let radius = (side * 0.5 - stroke_w).max(2.5);
    let prog = if completed { 1.0 } else { clamp01(progress_01) };

    // Subtle track circle
    let track = circle_bounds(cx, cy, radius + stroke_w * 0.5);
    window.paint_quad(quad(
        track,
        Corners::all(px(radius + stroke_w * 0.5)),
        gpui::transparent_black(),
        Edges::all(px(stroke_w)),
        with_alpha(rgb_hsla(0xffffff), 0.16),
        BorderStyle::Solid,
    ));

    // Active sweep arc from 12 o'clock clockwise
    if prog > 0.01 {
        let steps = ((prog * 32.0).ceil() as usize).clamp(4, 36);
        let start_angle = -std::f32::consts::FRAC_PI_2;
        let sweep = prog * std::f32::consts::TAU;
        let mut b = PathBuilder::stroke(px(stroke_w));
        for i in 0..=steps {
            let a = start_angle + sweep * (i as f32 / steps as f32);
            let pt = px_point(cx + radius * a.cos(), cy + radius * a.sin());
            if i == 0 {
                b.move_to(pt);
            } else {
                b.line_to(pt);
            }
        }
        if let Ok(path) = b.build() {
            let col = if completed {
                rgb_hsla(0x12a574)
            } else {
                accent
            };
            window.paint_path(path, col);
        }
    }
}

/// Sleek horizontal pill gauge for Dynamic Island Control HUD Peeks (Volume / Mute / EQ).
pub fn paint_island_hud_bar(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    progress_01: f32,
    muted: bool,
    aura_rgb: [f32; 3],
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 16.0, 4.0) else {
        return;
    };
    let prog = clamp01(progress_01);
    let r = (h * 0.5).max(2.0);

    // Track
    window.paint_quad(
        fill(bounds, with_alpha(rgb_hsla(0xffffff), 0.14)).corner_radii(Corners::all(px(r))),
    );

    // Fill
    let fill_w = (w * prog).clamp(0.0, w);
    if fill_w > 1.5 {
        let fill_rect = Bounds::new(point(px(ox), px(oy)), size(px(fill_w), px(h)));
        let left_col = if muted {
            rgb_hsla(0x7a746c)
        } else {
            rgb_hsla(0xf7f5f2)
        };
        let right_col = if muted {
            rgb_hsla(0x5a554e)
        } else {
            lerp_hsla(rgb_hsla(0xf7f5f2), aura_rgb_to_hsla(aura_rgb), 0.35)
        };
        let grad = linear_gradient(
            90.0,
            linear_color_stop(left_col, 0.0),
            linear_color_stop(right_col, 1.0),
        );
        window.paint_quad(fill(fill_rect, grad).corner_radii(Corners::all(px(r))));
    }
}
