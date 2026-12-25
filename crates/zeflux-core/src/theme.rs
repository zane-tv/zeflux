use crate::model::Atmosphere;
use gpui::{rgb, rgba, Hsla, Rgba};
use std::sync::OnceLock;

static PALETTE_EDITORIAL_LIGHT: OnceLock<ZefluxPalette> = OnceLock::new();
static PALETTE_OBSIDIAN_CINEMA: OnceLock<ZefluxPalette> = OnceLock::new();
static PALETTE_DARK_GLASS: OnceLock<ZefluxPalette> = OnceLock::new();
static PALETTE_HARDWARE_OBSIDIAN: OnceLock<ZefluxPalette> = OnceLock::new();

/// Duration in milliseconds of the Editorial Light <-> Obsidian Cinema optical morph.
pub const OPTICS_ATMOSPHERE_MS: u64 = 520;

/// Spring physics parameters for GPUI 120Hz transitions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringParams {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

/// Critically damped snappy spring (~160ms): buttons, pill indicators, chapter detents.
pub const SPRING_SNAPPY: SpringParams = SpringParams {
    stiffness: 420.0,
    damping: 32.0,
    mass: 1.0,
};

/// Smooth architectural spring (~360ms): stage morphs and inspector drawer.
pub const SPRING_MORPH: SpringParams = SpringParams {
    stiffness: 240.0,
    damping: 28.0,
    mass: 1.1,
};

/// Apple Liquid Elastic spring (~4.5% controlled overshoot): Dynamic Island expansion & morph.
pub const SPRING_ISLAND_ELASTIC: SpringParams = SpringParams {
    stiffness: 360.0,
    damping: 25.5,
    mass: 1.0,
};

/// Crisp elastic-damped spring (~1.5% settle): Dynamic Island collapse back into the notch.
pub const SPRING_ISLAND_COLLAPSE: SpringParams = SpringParams {
    stiffness: 420.0,
    damping: 33.0,
    mass: 1.0,
};

/// Responsive liquid peek spring (~4.8% overshoot): Live Activity & Control HUD pop-outs.
pub const SPRING_ISLAND_PEEK: SpringParams = SpringParams {
    stiffness: 460.0,
    damping: 28.0,
    mass: 0.95,
};

/// Sliding pill spring (~2.8% settle): Dynamic Island Mini-Hub tab indicator & HUD bar.
pub const SPRING_ISLAND_TAB: SpringParams = SpringParams {
    stiffness: 480.0,
    damping: 32.0,
    mass: 1.0,
};

/// Smooth zero-overshoot content reveal spring for Dynamic Island inner elements.
pub const SPRING_ISLAND_CONTENT: SpringParams = SpringParams {
    stiffness: 340.0,
    damping: 34.0,
    mass: 1.0,
};

/// Fast zero-overshoot Reduced Motion spring for accessibility mode.
pub const SPRING_ISLAND_REDUCED: SpringParams = SpringParams {
    stiffness: 600.0,
    damping: 50.0,
    mass: 1.0,
};

/// Clamps a normalized `0.0..=1.0` parameter safely, converting `NaN` to `0.0`
/// and `+Inf` to `1.0`.
fn clamp_unit(value: f32) -> f32 {
    if value.is_nan() || value <= 0.0 {
        0.0
    } else if value >= 1.0 {
        1.0
    } else {
        value
    }
}

/// Relative luminance (WCAG) of an sRGB colour.
pub fn relative_luminance([r, g, b]: [f32; 3]) -> f32 {
    let linear = |c: f32| {
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// Helper converting a 24-bit `0xRRGGBB` hex literal + exact `0.0..=1.0` alpha into `Hsla`.
fn rgb_alpha(hex_rgb: u32, alpha: f32) -> Hsla {
    let c = rgb(hex_rgb);
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: clamp_unit(alpha),
    }
    .into()
}

/// Tri-Atmosphere color tokens (`Editorial Light` · `Obsidian Cinema` · `Dark Glass`).
///
/// UI chrome stays strictly warm achromatic (`canvas`..`cta_text`).
/// `spark_violet`, `spark_ember`, and `spark_rose` are strictly reserved for
/// audio-reactive GPU visuals and the optical monogram beam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZefluxPalette {
    pub canvas: Hsla,
    pub panel: Hsla,
    pub plate: Hsla,
    pub border_hairline: Hsla,
    pub border_strong: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_tertiary: Hsla,
    pub cta_fill: Hsla,
    pub cta_text: Hsla,
    pub waveform_unplayed: Hsla,
    pub waveform_played: Hsla,
    // Strictly visual / acoustic sparks — never standard UI chrome
    pub spark_violet: Hsla,     // #0447ff
    pub spark_ember: Hsla,      // #ff4704
    pub spark_rose: Hsla,       // #ff3d8b
    // Semantic micro-indicators
    pub semantic_sponsor: Hsla, // #12a574
    pub semantic_live: Hsla,    // #e53935
}

impl ZefluxPalette {
    /// Editorial Light (`atmosphere_t = 0.0`): archival eggshell paper & pure black ink.
    pub fn editorial_light() -> Self {
        *PALETTE_EDITORIAL_LIGHT.get_or_init(|| Self {
            canvas: rgb(0xfdfcfc).into(),
            panel: rgb(0xf5f3f1).into(),
            plate: rgb(0xebe8e4).into(),
            border_hairline: rgb(0xebe8e4).into(),
            border_strong: rgb(0xdcd8d2).into(),
            text_primary: rgb(0x000000).into(),
            text_secondary: rgb(0x44403b).into(),
            text_muted: rgb(0x777169).into(),
            text_tertiary: rgb(0xa59f97).into(),
            cta_fill: rgb(0x000000).into(),
            cta_text: rgb(0xfdfcfc).into(),
            waveform_unplayed: rgb(0xdcd8d2).into(),
            waveform_played: rgb(0x000000).into(),
            spark_violet: rgb(0x0447ff).into(),
            spark_ember: rgb(0xff4704).into(),
            spark_rose: rgb(0xff3d8b).into(),
            semantic_sponsor: rgb(0x12a574).into(),
            semantic_live: rgb(0xe53935).into(),
        })
    }

    /// Obsidian Cinema (`atmosphere_t = 1.0`): warm film-black stage & crisp chalk typography.
    pub fn obsidian_cinema() -> Self {
        *PALETTE_OBSIDIAN_CINEMA.get_or_init(|| Self {
            canvas: rgb(0x0b0a09).into(),
            panel: rgb(0x141311).into(),
            plate: rgb(0x1e1c19).into(),
            border_hairline: rgb(0x2a2723).into(),
            border_strong: rgb(0x3a3631).into(),
            text_primary: rgb(0xf7f5f2).into(),
            text_secondary: rgb(0xb8b2aa).into(),
            text_muted: rgb(0x7a746c).into(),
            text_tertiary: rgb(0x5a554e).into(),
            cta_fill: rgb(0xf7f5f2).into(),
            cta_text: rgb(0x0b0a09).into(),
            waveform_unplayed: rgb(0x2e2b27).into(),
            waveform_played: rgb(0xf7f5f2).into(),
            spark_violet: rgb(0x0447ff).into(),
            spark_ember: rgb(0xff4704).into(),
            spark_rose: rgb(0xff3d8b).into(),
            semantic_sponsor: rgb(0x12a574).into(),
            semantic_live: rgb(0xe53935).into(),
        })
    }

    /// True Hardware Obsidian palette dedicated to the system-wide Dynamic Island:
    /// fuses cleanly with the physical macOS notch bezel (`#000000`) while keeping Chalk
    /// typography, hairline specular rims, and chromatic sparks strictly on acoustic visuals.
    pub fn hardware_obsidian() -> Self {
        *PALETTE_HARDWARE_OBSIDIAN.get_or_init(|| Self {
            canvas: rgb(0x000000).into(),
            panel: rgb(0x0f0e0d).into(),
            plate: rgb(0x1b1917).into(),
            border_hairline: rgb_alpha(0xfffcf8, 0.10),
            border_strong: rgb_alpha(0xfffcf8, 0.18),
            text_primary: rgb(0xf7f5f2).into(),
            text_secondary: rgb(0xb8b2aa).into(),
            text_muted: rgb(0x7a746c).into(),
            text_tertiary: rgb(0x5a554e).into(),
            cta_fill: rgb(0xf7f5f2).into(),
            cta_text: rgb(0x000000).into(),
            waveform_unplayed: rgb(0x2d2a26).into(),
            waveform_played: rgb(0xf7f5f2).into(),
            spark_violet: rgb(0x0447ff).into(),
            spark_ember: rgb(0xff4704).into(),
            spark_rose: rgb(0xff3d8b).into(),
            semantic_sponsor: rgb(0x12a574).into(),
            semantic_live: rgb(0xe53935).into(),
        })
    }

    /// Dark Glass (`atmosphere_t = 1.0, glass_t = 1.0`): balanced smoked architectural glass
    /// calibrated over native macOS window vibrancy (`WindowBackgroundAppearance::Blurred`).
    ///
    /// `canvas` lies directly on what is behind the window. It is dark enough, and the text light
    /// enough, to read the text when that is a white page.
    pub fn dark_glass() -> Self {
        *PALETTE_DARK_GLASS.get_or_init(|| Self {
            canvas: rgb_alpha(0x0c0b0f, 0.72),
            panel: rgb_alpha(0x121116, 0.76),
            plate: rgb_alpha(0x222028, 0.68),
            border_hairline: rgb_alpha(0xffffff, 0.11),
            border_strong: rgb_alpha(0xffffff, 0.20),
            text_primary: rgb(0xf7f5f2).into(),
            text_secondary: rgb(0xd6d1ca).into(),
            text_muted: rgb(0xbab4ac).into(),
            text_tertiary: rgb(0x938d85).into(),
            cta_fill: rgb(0xf7f5f2).into(),
            cta_text: rgb(0x0b0a09).into(),
            waveform_unplayed: rgb_alpha(0xffffff, 0.22),
            waveform_played: rgb(0xf7f5f2).into(),
            spark_violet: rgb(0x0447ff).into(),
            spark_ember: rgb(0xff4704).into(),
            spark_rose: rgb(0xff3d8b).into(),
            semantic_sponsor: rgb(0x12a574).into(),
            semantic_live: rgb(0xe53935).into(),
        })
    }

    /// Exact palette for a discrete `Atmosphere` state.
    pub fn for_atmosphere(atmosphere: Atmosphere) -> Self {
        match atmosphere {
            Atmosphere::EditorialLight => Self::editorial_light(),
            Atmosphere::ObsidianCinema => Self::obsidian_cinema(),
            Atmosphere::DarkGlass => Self::dark_glass(),
        }
    }

    /// Lies behind selected text. The text keeps its colour.
    pub fn selection(&self) -> Hsla {
        self.text_primary.opacity(0.24)
    }

    /// Razor-fine top-edge specular catch-light for Smoked Dark Glass panels (`rgba(255,255,255, 0.16 * glass_t)`).
    pub fn glass_specular_top(glass_t: f32) -> Hsla {
        let g = clamp_unit(glass_t);
        rgb_alpha(0xffffff, 0.16 * g)
    }

    /// Translucent tint for the 52px custom frameless desktop App Bar.
    pub fn appbar_translucent(&self, atmosphere_t: f32) -> Hsla {
        let t = clamp_unit(atmosphere_t);
        if t <= 0.0 {
            return rgba(0xfdfcfce0).into();
        }
        if t >= 1.0 {
            return rgba(0x0b0a09c8).into();
        }
        lerp_hsla_via_rgba(rgba(0xfdfcfce0).into(), rgba(0x0b0a09c8).into(), t)
    }

    /// Tri-Atmosphere translucent tint for the 52px App Bar, blending smoothly into Smoked Dark Glass.
    pub fn appbar_glass_translucent(&self, atmosphere_t: f32, glass_t: f32) -> Hsla {
        let g = clamp_unit(glass_t);
        if g >= 1.0 {
            return rgb_alpha(0x121116, 0.72);
        }
        let base = self.appbar_translucent(atmosphere_t);
        if g <= 0.0 {
            return base;
        }
        lerp_hsla_via_rgba(base, rgb_alpha(0x121116, 0.72), g)
    }

    /// Translucent frosted pill background for the 68px Floating Playback Capsule.
    pub fn capsule_surface(&self, atmosphere_t: f32) -> Hsla {
        let t = clamp_unit(atmosphere_t);
        if t <= 0.0 {
            return rgba(0xfdfcfceb).into();
        }
        if t >= 1.0 {
            return rgba(0x1e1c19cc).into();
        }
        lerp_hsla_via_rgba(rgba(0xfdfcfceb).into(), rgba(0x1e1c19cc).into(), t)
    }

    /// Tri-Atmosphere capsule surface tint, blending smoothly into Smoked Dark Glass.
    pub fn capsule_glass_surface(&self, atmosphere_t: f32, glass_t: f32) -> Hsla {
        let g = clamp_unit(glass_t);
        if g >= 1.0 {
            return rgb_alpha(0x18161e, 0.80);
        }
        let base = self.capsule_surface(atmosphere_t);
        if g <= 0.0 {
            return base;
        }
        lerp_hsla_via_rgba(base, rgb_alpha(0x18161e, 0.80), g)
    }

    /// Subtle specular top edge highlight for dark cinema glass surfaces.
    pub fn specular_edge(&self, atmosphere_t: f32) -> Hsla {
        let t = clamp_unit(atmosphere_t);
        if t <= 0.0 {
            return rgba(0x0000000f).into();
        }
        if t >= 1.0 {
            return rgba(0xfffaf417).into();
        }
        lerp_hsla_via_rgba(rgba(0x0000000f).into(), rgba(0xfffaf417).into(), t)
    }
}

/// Smoothly interpolates two `Hsla` colors in RGBA space to prevent hue-wheel artifacts
/// when crossing achromatic tones (`#fdfcfc` <-> `#0b0a09`, `#000000` <-> `#f7f5f2`).
pub fn lerp_hsla_via_rgba(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = clamp_unit(t);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let ra = Rgba::from(a);
    let rb = Rgba::from(b);
    Rgba {
        r: ra.r + (rb.r - ra.r) * t,
        g: ra.g + (rb.g - ra.g) * t,
        b: ra.b + (rb.b - ra.b) * t,
        a: ra.a + (rb.a - ra.a) * t,
    }
    .into()
}

/// Continuous palette interpolation along `t` (`0.0 = Editorial Light`, `1.0 = Obsidian Cinema`).
pub fn lerp_palette(t: f32) -> ZefluxPalette {
    let t = clamp_unit(t);
    if t <= 0.0 {
        return ZefluxPalette::editorial_light();
    }
    if t >= 1.0 {
        return ZefluxPalette::obsidian_cinema();
    }
    let light = ZefluxPalette::editorial_light();
    let cinema = ZefluxPalette::obsidian_cinema();
    lerp_palette_between(&light, &cinema, t)
}

/// Continuous Tri-Atmosphere palette interpolation:
/// interpolates `EditorialLight <-> ObsidianCinema` via `atmosphere_t`, then smoothly blends
/// toward balanced smoked `DarkGlass` via `glass_t`.
pub fn resolve_palette(atmosphere_t: f32, glass_t: f32) -> ZefluxPalette {
    let g = clamp_unit(glass_t);
    if g >= 1.0 {
        return ZefluxPalette::dark_glass();
    }
    let base = lerp_palette(atmosphere_t);
    if g <= 0.0 {
        base
    } else {
        let glass = ZefluxPalette::dark_glass();
        lerp_palette_between(&base, &glass, g)
    }
}

/// Continuous palette interpolation between two arbitrary `ZefluxPalette` endpoints.
pub fn lerp_palette_between(light: &ZefluxPalette, cinema: &ZefluxPalette, t: f32) -> ZefluxPalette {
    let t = clamp_unit(t);
    if t <= 0.0 {
        return *light;
    }
    if t >= 1.0 {
        return *cinema;
    }
    ZefluxPalette {
        canvas: lerp_hsla_via_rgba(light.canvas, cinema.canvas, t),
        panel: lerp_hsla_via_rgba(light.panel, cinema.panel, t),
        plate: lerp_hsla_via_rgba(light.plate, cinema.plate, t),
        border_hairline: lerp_hsla_via_rgba(light.border_hairline, cinema.border_hairline, t),
        border_strong: lerp_hsla_via_rgba(light.border_strong, cinema.border_strong, t),
        text_primary: lerp_hsla_via_rgba(light.text_primary, cinema.text_primary, t),
        text_secondary: lerp_hsla_via_rgba(light.text_secondary, cinema.text_secondary, t),
        text_muted: lerp_hsla_via_rgba(light.text_muted, cinema.text_muted, t),
        text_tertiary: lerp_hsla_via_rgba(light.text_tertiary, cinema.text_tertiary, t),
        cta_fill: lerp_hsla_via_rgba(light.cta_fill, cinema.cta_fill, t),
        cta_text: lerp_hsla_via_rgba(light.cta_text, cinema.cta_text, t),
        waveform_unplayed: lerp_hsla_via_rgba(light.waveform_unplayed, cinema.waveform_unplayed, t),
        waveform_played: lerp_hsla_via_rgba(light.waveform_played, cinema.waveform_played, t),
        spark_violet: lerp_hsla_via_rgba(light.spark_violet, cinema.spark_violet, t),
        spark_ember: lerp_hsla_via_rgba(light.spark_ember, cinema.spark_ember, t),
        spark_rose: lerp_hsla_via_rgba(light.spark_rose, cinema.spark_rose, t),
        semantic_sponsor: lerp_hsla_via_rgba(light.semantic_sponsor, cinema.semantic_sponsor, t),
        semantic_live: lerp_hsla_via_rgba(light.semantic_live, cinema.semantic_live, t),
    }
}

/// Convert `gpui::Hsla` into normalized `[r, g, b, a]` floats (`0.0..=1.0`) for GPU uniforms.
pub fn hsla_to_rgba_f32(color: Hsla) -> [f32; 4] {
    let c = Rgba::from(color);
    [c.r, c.g, c.b, c.a]
}

/// Convert `gpui::Hsla` into normalized `[r, g, b]` floats (`0.0..=1.0`) for GPU uniforms.
pub fn hsla_to_rgb_f32(color: Hsla) -> [f32; 3] {
    let c = Rgba::from(color);
    [c.r, c.g, c.b]
}

/// Evaluates `cubic-bezier(0.22, 1.0, 0.36, 1.0)` for `optics_atmosphere` transitions (`520ms`).
pub fn cubic_bezier_optics(t: f32) -> f32 {
    let x = clamp_unit(t);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    // Control points P1=(0.22, 1.0), P2=(0.36, 1.0)
    let (x1, y1, x2, y2) = (0.22_f32, 1.0_f32, 0.36_f32, 1.0_f32);
    let sample_x = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u
    };
    let sample_dx = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * x1 + 6.0 * inv * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2)
    };
    let sample_y = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
    };

    let mut u = x;
    for _ in 0..6 {
        let err = sample_x(u) - x;
        let dx = sample_dx(u);
        if dx.abs() < 1e-6 {
            break;
        }
        u = (u - err / dx).clamp(0.0, 1.0);
    }
    sample_y(u).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_hex(color: Hsla, expected_rgb: u32) {
        let c = Rgba::from(color);
        let r = (c.r * 255.0).round() as u32;
        let g = (c.g * 255.0).round() as u32;
        let b = (c.b * 255.0).round() as u32;
        let actual = (r << 16) | (g << 8) | b;
        assert_eq!(
            actual, expected_rgb,
            "expected #{expected_rgb:06x}, got #{actual:06x}"
        );
    }

    #[test]
    fn palette_tokens_match_design_md() {
        let light = ZefluxPalette::editorial_light();
        assert_hex(light.canvas, 0xfdfcfc);
        assert_hex(light.panel, 0xf5f3f1);
        assert_hex(light.plate, 0xebe8e4);
        assert_hex(light.border_strong, 0xdcd8d2);
        assert_hex(light.text_primary, 0x000000);
        assert_hex(light.text_secondary, 0x44403b);
        assert_hex(light.text_muted, 0x777169);
        assert_hex(light.text_tertiary, 0xa59f97);
        assert_hex(light.spark_violet, 0x0447ff);
        assert_hex(light.spark_ember, 0xff4704);
        assert_hex(light.spark_rose, 0xff3d8b);
        assert_hex(light.semantic_sponsor, 0x12a574);
        assert_hex(light.semantic_live, 0xe53935);

        let cinema = ZefluxPalette::obsidian_cinema();
        assert_hex(cinema.canvas, 0x0b0a09);
        assert_hex(cinema.panel, 0x141311);
        assert_hex(cinema.plate, 0x1e1c19);
        assert_hex(cinema.border_hairline, 0x2a2723);
        assert_hex(cinema.text_primary, 0xf7f5f2);
        assert_hex(cinema.text_secondary, 0xb8b2aa);
        assert_hex(cinema.text_muted, 0x7a746c);
    }

    #[test]
    fn lerp_palette_endpoints_and_midpoint() {
        let p0 = lerp_palette(0.0);
        let p1 = lerp_palette(1.0);
        assert_hex(p0.canvas, 0xfdfcfc);
        assert_hex(p1.canvas, 0x0b0a09);

        let mid = lerp_palette(0.5);
        let mid_rgb = hsla_to_rgb_f32(mid.canvas);
        let light_rgb = hsla_to_rgb_f32(p0.canvas);
        let cinema_rgb = hsla_to_rgb_f32(p1.canvas);
        for i in 0..3 {
            let expected = (light_rgb[i] + cinema_rgb[i]) * 0.5;
            assert!((mid_rgb[i] - expected).abs() < 0.01);
        }
    }

    #[test]
    fn optics_curve_is_monotonic_and_eased_out() {
        assert_eq!(cubic_bezier_optics(0.0), 0.0);
        assert_eq!(cubic_bezier_optics(1.0), 1.0);
        let q = cubic_bezier_optics(0.25);
        let h = cubic_bezier_optics(0.5);
        assert!(q > 0.5 && q < h && h < 1.0);
    }

    #[test]
    fn dark_glass_palette_and_resolve_palette_interpolation() {
        let glass = ZefluxPalette::dark_glass();
        assert_eq!(ZefluxPalette::for_atmosphere(Atmosphere::DarkGlass), glass);
        assert_eq!(resolve_palette(0.0, 0.0), ZefluxPalette::editorial_light());
        assert_eq!(resolve_palette(1.0, 0.0), ZefluxPalette::obsidian_cinema());
        assert_eq!(resolve_palette(1.0, 1.0), glass);

        let mid_alpha = Rgba::from(resolve_palette(1.0, 0.5).canvas).a;
        let halfway = (1.0 + Rgba::from(glass.canvas).a) / 2.0;
        assert!((mid_alpha - halfway).abs() < 0.01);

        assert_eq!(Rgba::from(ZefluxPalette::glass_specular_top(0.0)).a, 0.0);
        assert!((Rgba::from(ZefluxPalette::glass_specular_top(1.0)).a - 0.16).abs() < 0.005);

        // NaN / Inf inputs never produce NaN colors or panics.
        assert_eq!(resolve_palette(f32::NAN, f32::NAN), ZefluxPalette::editorial_light());
        assert_eq!(resolve_palette(f32::INFINITY, 0.0), ZefluxPalette::obsidian_cinema());
        assert_eq!(resolve_palette(1.0, f32::INFINITY), glass);
        assert_eq!(cubic_bezier_optics(f32::NAN), 0.0);
        assert_eq!(cubic_bezier_optics(f32::INFINITY), 1.0);
    }

    #[test]
    fn dark_glass_text_stays_readable_over_a_white_window() {
        let glass = ZefluxPalette::dark_glass();
        let page = Rgba::from(glass.canvas);
        let page = [page.r, page.g, page.b].map(|c| c * page.a + (1.0 - page.a));
        for (text, least) in
            [(glass.text_primary, 7.0), (glass.text_secondary, 4.5), (glass.text_muted, 3.5)]
        {
            let text = Rgba::from(text);
            let ratio = (relative_luminance([text.r, text.g, text.b]) + 0.05)
                / (relative_luminance(page) + 0.05);
            assert!(ratio >= least, "{ratio} is below {least}");
        }
    }
}
