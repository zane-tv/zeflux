use crate::canvas::{
    aura_rgb_to_hsla, circle_bounds, clamp01, clamp_finite, lerp_hsla, rgb_hsla, valid_bounds,
    with_alpha,
};
use crate::vector_viz::VectorVizFrame;
use gpui::{
    fill, linear_color_stop, linear_gradient, point, px, quad, size, transparent_black, Background,
    BorderStyle, Bounds, BoxShadow, ColorSpace, ContentMask, Corners, Edges, Hsla, Path, Pixels,
    Point, Window,
};
use std::f32::consts::TAU;
use std::sync::LazyLock;
use zeflux_core::AudioMetrics;

const BANDS: usize = 64;
/// Bands shown at 12 and 6 o'clock. The ones outside carry rumble and codec cut-off, not music.
const FIRST_BAND: usize = 1;
const LAST_BAND: usize = 60;
/// Needles on one side of the dial, one every 2°. The other side mirrors them, so bass meets bass
/// at 12 o'clock and treble meets treble at 6: neither height nor colour can show a seam.
const HALF_NEEDLES: usize = 90;

/// Radius of the album disc the Stage draws on top.
const DISC_RADIUS: f32 = 88.0;
// Design radii at scale 1, from the disc outward.
const MICRO_RADIUS: f32 = 95.5;
const COLLAR_RADIUS: f32 = 102.0;
const CROWN_RADIUS: f32 = 107.0;
const REST_CORD_RADIUS: f32 = 156.0;
const INDEX_RADIUS: f32 = 193.0;
const RACE_RADIUS: f32 = 200.0;
const SCALE_RADIUS: f32 = 209.0;
const TRACK_RADIUS: f32 = 225.0;
const POST_RADIUS: f32 = 231.0;
const DIAL_RADIUS: f32 = 234.0;

const MAX_WAVES: usize = 5;
const WAVE_LIFE_SEC: f32 = 1.5;
const WAVE_SPEED: f32 = 430.0;
/// Both phase clocks wrap after one turn. Every angle derived from them is a whole multiple of the
/// clock, so the wrap is invisible.
const CLOCK_PERIOD_SEC: f32 = 120.0;

/// Paint group of each strand, nearest strand first: 0 is far, 1 middle, 2 near.
const STRAND_GROUPS: [usize; 7] = [2, 2, 1, 1, 0, 0, 0];
/// Shorter runs beside the dial stay empty.
const MIN_STRAND_RUN: f32 = 48.0;
const MAX_STRAND_POINTS: usize = 240;

/// A wavefront launched by one beat onset. `strength == 0.0` marks a free slot.
#[derive(Clone, Copy, Default)]
struct Shockwave {
    age_sec: f32,
    strength: f32,
}

impl Shockwave {
    #[inline]
    fn is_live(&self) -> bool {
        self.strength > 0.0
    }

    /// Distance travelled from the foot of the crown, in pixels.
    #[inline]
    fn travel(&self) -> f32 {
        WAVE_SPEED * self.age_sec
    }
}

/// Temporal memory of the `Pulse` instrument carried between frames. Every field stays finite and
/// every level stays in `0.0..=1.0`, whatever the metrics contain.
pub struct PulseMemory {
    level: [f32; BANDS],
    peak: [f32; BANDS],
    peak_hold: [f32; BANDS],
    peak_fall: [f32; BANDS],
    /// Newest first.
    waves: [Shockwave; MAX_WAVES],
    last_beat: f32,
    kick: f32,
    bass: f32,
    voice: f32,
    air: f32,
    /// Slow loudness that drives breathing.
    breath: f32,
    /// `0.0` at rest, `1.0` while playing.
    presence: f32,
    /// Constant-rate clock (bezel, satellites), in radians.
    drift: f32,
    /// Loudness-driven clock (cord, strands), in radians.
    flow: f32,
}

impl Default for PulseMemory {
    fn default() -> Self {
        Self {
            level: [0.0; BANDS],
            peak: [0.0; BANDS],
            peak_hold: [0.0; BANDS],
            peak_fall: [0.0; BANDS],
            waves: [Shockwave::default(); MAX_WAVES],
            last_beat: 0.0,
            kick: 0.0,
            bass: 0.0,
            voice: 0.0,
            air: 0.0,
            breath: 0.0,
            presence: 0.0,
            drift: 0.0,
            flow: 0.0,
        }
    }
}

impl PulseMemory {
    /// Advance by `dt_sec`; returns `true` while a paused picture is still easing to rest.
    pub(crate) fn step(&mut self, metrics: &AudioMetrics, dt_sec: f32, live: bool) -> bool {
        let dt = clamp_finite(dt_sec, 0.0, 0.1, 0.0);
        let gate = if live { 1.0 } else { 0.0 };
        let toward = |tau_sec: f32| 1.0 - (-dt / tau_sec).exp();

        self.step_bands(&metrics.bands, dt, gate);

        for wave in &mut self.waves {
            wave.age_sec += dt;
            if wave.age_sec >= WAVE_LIFE_SEC {
                *wave = Shockwave::default();
            }
        }
        let beat = clamp01(metrics.beat_pulse) * gate;
        if beat > self.last_beat + 0.22 {
            self.waves.rotate_right(1);
            self.waves[0] = Shockwave {
                age_sec: 0.0,
                strength: 0.45 + 0.55 * clamp01(metrics.sub_bass).max(clamp01(metrics.rms)),
            };
        }
        self.last_beat = beat;
        self.kick = beat.max(self.kick * (-dt / 0.20).exp());

        let ease = toward(0.09);
        for (level, raw) in [
            (&mut self.bass, metrics.sub_bass.max(metrics.bass)),
            (&mut self.voice, metrics.vocal.max(metrics.mid)),
            (&mut self.air, metrics.treble),
        ] {
            *level += (clamp01(raw) * gate - *level) * ease;
        }
        self.breath +=
            (clamp01(metrics.rms) * gate - self.breath) * toward(if live { 0.9 } else { 0.42 });
        self.presence += (gate - self.presence) * toward(0.42);

        let turn = dt * self.presence * TAU / CLOCK_PERIOD_SEC;
        self.drift = (self.drift + turn) % TAU;
        self.flow = (self.flow + turn * (0.7 + 0.9 * self.breath + 0.5 * self.kick)) % TAU;

        if live {
            return false;
        }
        let resting = self.presence < 0.004
            && self.breath < 0.004
            && !self.waves.iter().any(Shockwave::is_live)
            && self.peak.iter().all(|&peak| peak < 0.004);
        if resting {
            *self = Self {
                drift: self.drift,
                flow: self.flow,
                ..Self::default()
            };
        }
        !resting
    }

    /// Per-band attack and release, plus peak caps that hang for a moment and then fall freely.
    fn step_bands(&mut self, bands: &[f32; BANDS], dt: f32, gate: f32) {
        let toward = |tau_sec: f32| 1.0 - (-dt / tau_sec).exp();
        let attack = toward(0.024);
        let (release_low, release_high) = (toward(0.30), toward(0.16));
        for i in 0..BANDS {
            let raw = |j: usize| clamp01(bands[j.min(BANDS - 1)]);
            let blend = 0.25 * raw(i.saturating_sub(1)) + 0.5 * raw(i) + 0.25 * raw(i + 1);
            let pitch = i as f32 / (BANDS - 1) as f32;
            // Decibel bands crowd the middle of the range; the curve puts distance between quiet
            // and loud, and the tilt keeps treble visible next to bass.
            let v = ((blend * (1.0 + 0.24 * pitch) - 0.08) / 0.80).clamp(0.0, 1.0);
            let target = v * v * (1.6 - 0.6 * v) * gate;

            let release = release_low + (release_high - release_low) * pitch;
            let level = &mut self.level[i];
            *level += (target - *level) * if target > *level { attack } else { release };

            if *level >= self.peak[i] {
                self.peak[i] = *level;
                self.peak_hold[i] = 0.32;
                self.peak_fall[i] = 0.0;
            } else if self.peak_hold[i] > 0.0 {
                self.peak_hold[i] -= dt;
            } else {
                self.peak_fall[i] += 2.2 * dt;
                self.peak[i] = (self.peak[i] - self.peak_fall[i] * dt).max(*level);
            }
        }
    }
}

/// Unit vector: `(1, 0)` points to 3 o'clock, `(0, -1)` to 12.
type Unit = (f32, f32);

/// Unit vectors every half degree, clockwise from 12 o'clock.
static UNIT_CIRCLE: LazyLock<[Unit; 720]> =
    LazyLock::new(|| std::array::from_fn(|i| heading((i as f32 * 0.5).to_radians())));

/// Unit vector `angle` radians clockwise from 12 o'clock.
#[inline]
fn heading(angle: f32) -> Unit {
    let (sin, cos) = angle.sin_cos();
    (sin, -cos)
}

#[inline]
fn rotated(unit: Unit, (sin, cos): (f32, f32)) -> Unit {
    (unit.0 * cos - unit.1 * sin, unit.0 * sin + unit.1 * cos)
}

/// Dial geometry in window pixels. Radii grow outward from the fixed album disc and only that
/// annulus scales, so the crown never slides under the artwork on a small Stage.
#[derive(Clone, Copy)]
struct Dial {
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    scale: f32,
}

impl Dial {
    fn fit(ox: f32, oy: f32, w: f32, h: f32) -> Self {
        let (half_w, half_h) = (w * 0.5, h * 0.5);
        let room = half_h.min(half_w).min(half_h * 0.4 + 150.0) - 10.0;
        Self {
            cx: ox + half_w,
            cy: oy + half_h,
            half_w,
            half_h,
            scale: ((room - DISC_RADIUS) / (DIAL_RADIUS - DISC_RADIUS)).clamp(0.3, 1.6),
        }
    }

    #[inline]
    fn radius(&self, design: f32) -> f32 {
        DISC_RADIUS + (design - DISC_RADIUS) * self.scale
    }

    #[inline]
    fn at(&self, unit: Unit, radius: f32) -> Point<Pixels> {
        point(px(self.cx + unit.0 * radius), px(self.cy + unit.1 * radius))
    }
}

/// Extra half-width drawn beyond the ink so the path shader has room to fade the edge.
const SKIRT: f32 = 0.9;

/// One cross-section of a stroke: its two outer points, their distance from the centre line and
/// the squared half-width of the ink between them.
#[derive(Clone, Copy)]
struct Section {
    a: Point<Pixels>,
    b: Point<Pixels>,
    reach: f32,
    half_sq: f32,
}

impl Section {
    /// Cut along the radius of a polar curve; `slope` is `dr/dθ`.
    #[inline]
    fn radial(dial: &Dial, unit: Unit, radius: f32, slope: f32, half: f32) -> Self {
        let reach = half + SKIRT;
        let lean = slope / radius.max(1.0);
        let lift = reach * (1.0 + lean * lean).sqrt();
        Self {
            a: dial.at(unit, radius - lift),
            b: dial.at(unit, radius + lift),
            reach,
            half_sq: half * half,
        }
    }

    /// The same cut seen through the centre of the dial.
    #[inline]
    fn through(self, dial: &Dial) -> Self {
        let flip = |p: Point<Pixels>| point(px(2.0 * dial.cx) - p.x, px(2.0 * dial.cy) - p.y);
        Self {
            a: flip(self.a),
            b: flip(self.b),
            ..self
        }
    }

    /// Vertical cut of a curve `y(x)`; `slope` is `dy/dx`.
    #[inline]
    fn upright(x: f32, y: f32, slope: f32, half: f32) -> Self {
        let reach = half + SKIRT;
        let lift = reach * (1.0 + slope * slope).sqrt();
        Self {
            a: point(px(x), px(y - lift)),
            b: point(px(x), px(y + lift)),
            reach,
            half_sq: half * half,
        }
    }
}

/// Triangle list of one path, written straight into `gpui` without a tessellator.
///
/// `st` carries the signed distance from the centre line and the squared half-width of the ink, so
/// the `s² - t` curve test of the path shader anti-aliases both edges and lets strokes taper.
struct Strokes {
    path: Path<Pixels>,
    /// The path always spans this rect and is clipped to it, whatever its strokes reach: gradients
    /// are laid out across the rect, and paths that share a layer must not leave theirs.
    frame: Bounds<Pixels>,
}

impl Strokes {
    fn spanning(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        let (near, far) = (point(px(left), px(top)), point(px(right), px(bottom)));
        let mut path = Path::new(near);
        let st = point(0.0, 1.0);
        path.push_triangle((far, far, far), (st, st, st));
        Self {
            path,
            frame: Bounds::from_corners(near, far),
        }
    }

    fn around(dial: &Dial, radius: f32) -> Self {
        Self::spanning(
            dial.cx - radius,
            dial.cy - radius,
            dial.cx + radius,
            dial.cy + radius,
        )
    }

    /// Upper and lower half of the dial.
    fn halves(dial: &Dial, radius: f32) -> [Self; 2] {
        let (left, right) = (dial.cx - radius, dial.cx + radius);
        [
            Self::spanning(left, dial.cy - radius, right, dial.cy),
            Self::spanning(left, dial.cy, right, dial.cy + radius),
        ]
    }

    #[inline]
    fn bridge(&mut self, from: Section, to: Section) {
        let st = |section: Section| {
            (
                point(-section.reach, section.half_sq),
                point(section.reach, section.half_sq),
            )
        };
        let ((from_a, from_b), (to_a, to_b)) = (st(from), st(to));
        self.path
            .push_triangle((from.a, from.b, to.a), (from_a, from_b, to_a));
        self.path
            .push_triangle((from.b, to.b, to.a), (from_b, to_b, to_a));
    }

    fn ribbon(&mut self, sections: impl IntoIterator<Item = Section>) {
        let mut sections = sections.into_iter();
        let Some(mut from) = sections.next() else {
            return;
        };
        for to in sections {
            self.bridge(from, to);
            from = to;
        }
    }

    /// Radial mark of constant width.
    #[inline]
    fn mark(&mut self, dial: &Dial, unit: Unit, r0: f32, r1: f32, half: f32) {
        let reach = half + SKIRT;
        let (nx, ny) = (px(-unit.1 * reach), px(unit.0 * reach));
        let cut = |radius: f32| {
            let c = dial.at(unit, radius);
            Section {
                a: point(c.x - nx, c.y - ny),
                b: point(c.x + nx, c.y + ny),
                reach,
                half_sq: half * half,
            }
        };
        self.bridge(cut(r0), cut(r1));
    }

    /// Radial needle tapering to a point at `r1`. A single triangle: its apex lies beyond the tip,
    /// and the curve test ends the ink where the half-width reaches zero.
    #[inline]
    fn needle(&mut self, dial: &Dial, unit: Unit, r0: f32, r1: f32, half: f32) {
        const APEX: f32 = 1.6;
        let reach = (half + SKIRT) * 1.25;
        let (nx, ny) = (px(-unit.1 * reach), px(unit.0 * reach));
        let foot = dial.at(unit, r0);
        let half_sq = half * half;
        self.path.push_triangle(
            (
                point(foot.x - nx, foot.y - ny),
                point(foot.x + nx, foot.y + ny),
                dial.at(unit, r0 + (r1 - r0) * APEX),
            ),
            (
                point(-reach, half_sq),
                point(reach, half_sq),
                point(0.0, half_sq * (1.0 - APEX)),
            ),
        );
    }

    /// Shallow dome of half-length `span` lying across the radius: one quadratic curve triangle.
    #[inline]
    fn dome(&mut self, dial: &Dial, unit: Unit, radius: f32, span: f32, height: f32) {
        let foot = dial.at(unit, radius);
        let (tx, ty) = (px(-unit.1 * span), px(unit.0 * span));
        self.path.push_triangle(
            (
                point(foot.x - tx, foot.y - ty),
                dial.at(unit, radius + 2.0 * height),
                point(foot.x + tx, foot.y + ty),
            ),
            (point(0.0, 0.0), point(0.5, 0.0), point(1.0, 1.0)),
        );
    }

    /// Arc between two angles (radians clockwise from 12 o'clock) with a tapering half-width.
    fn arc(&mut self, dial: &Dial, radius: f32, (from, to): (f32, f32), (h0, h1): (f32, f32)) {
        let steps = ((to - from).abs() / 0.07).ceil().max(1.0);
        self.ribbon((0..=steps as usize).map(|step| {
            let t = step as f32 / steps;
            let unit = heading(from + (to - from) * t);
            Section::radial(dial, unit, radius, 0.0, h0 + (h1 - h0) * t)
        }));
    }

    fn paint(self, window: &mut Window, ink: impl Into<Background>) {
        let mask = ContentMask { bounds: self.frame };
        window.with_content_mask(Some(mask), |window| window.paint_path(self.path, ink));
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

    /// Current sine, then advance by one step.
    #[inline]
    fn next_sin(&mut self) -> f32 {
        let sin = self.sin;
        self.sin = sin * self.d_cos + self.cos * self.d_sin;
        self.cos = self.cos * self.d_cos - sin * self.d_sin;
        sin
    }
}

/// Catmull-Rom sample of the shown bands at `t` in `0.0..=1.0` (12 to 6 o'clock). Reflecting at
/// both ends keeps the mirrored crown smooth through the poles.
#[inline]
fn band_at(bands: &[f32; BANDS], t: f32) -> f32 {
    let last = LAST_BAND - FIRST_BAND;
    let u = clamp01(t) * last as f32;
    let i = (u as usize).min(last - 1);
    let t = u - i as f32;
    let shown = |j: usize| bands[FIRST_BAND + if j > last { 2 * last - j } else { j }];
    let (p0, p1, p2, p3) = (shown(i.abs_diff(1)), shown(i), shown(i + 1), shown(i + 2));
    let curve = 2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0);
    (p1 + 0.5 * t * (p2 - p0 + t * curve)).clamp(0.0, 1.0)
}

/// Indices of the samples a polyline needs to stay within `miss` pixels of the curve `ys`: long
/// spans where it runs straight, every sample where it bends.
fn flattened(ys: &[f32], miss: f32) -> impl Iterator<Item = usize> + '_ {
    let last = ys.len().saturating_sub(1);
    let next = move |&from: &usize| {
        let mut bend = 0.0;
        let to = (from + 1..last)
            .take(7)
            .find(|&i| {
                bend += (ys[i + 1] - 2.0 * ys[i] + ys[i - 1]).abs();
                // A chord misses an arc by an eighth of its turn times its length.
                bend * (i + 1 - from) as f32 > 8.0 * miss
            })
            .unwrap_or((from + 8).min(last));
        (from < last).then_some(to)
    };
    std::iter::successors(Some(0), next)
}

/// Colour by pitch: bass, voice, air.
#[derive(Clone, Copy)]
struct Ramp {
    low: Hsla,
    mid: Hsla,
    high: Hsla,
}

impl Ramp {
    fn toward(self, other: Hsla, t: f32) -> Self {
        Self {
            low: lerp_hsla(self.low, other, t),
            mid: lerp_hsla(self.mid, other, t),
            high: lerp_hsla(self.high, other, t),
        }
    }

    fn at(&self, t: f32) -> Hsla {
        if t < 0.5 {
            lerp_hsla(self.low, self.mid, t * 2.0)
        } else {
            lerp_hsla(self.mid, self.high, t * 2.0 - 1.0)
        }
    }

    /// Gradients of the upper and lower half of the dial: bass at 12 o'clock, air at 6. `cap` is
    /// the share of each half that keeps its pure colour.
    fn poles(&self, alpha: f32, cap: f32) -> [Background; 2] {
        [
            blend(180.0, (self.low, alpha, cap), (self.mid, alpha, 1.0)),
            blend(180.0, (self.mid, alpha, 0.0), (self.high, alpha, 1.0 - cap)),
        ]
    }

    /// Gradients of the left and right strands, thinning out towards the edges of the Stage.
    fn wings(&self, alpha: f32) -> [Background; 2] {
        [
            blend(90.0, (self.low, alpha * 0.16, 0.0), (self.mid, alpha, 0.92)),
            blend(
                90.0,
                (self.mid, alpha, 0.08),
                (self.high, alpha * 0.16, 1.0),
            ),
        ]
    }
}

/// Linear gradient between two `(color, alpha, position)` stops.
fn blend(angle_deg: f32, from: (Hsla, f32, f32), to: (Hsla, f32, f32)) -> Background {
    linear_gradient(
        angle_deg,
        linear_color_stop(with_alpha(from.0, from.1), from.2),
        linear_color_stop(with_alpha(to.0, to.1), to.2),
    )
    .color_space(ColorSpace::Oklab)
}

/// Colours resolved once per frame for the current atmosphere and artwork.
struct Look {
    chrome: Hsla,
    core: Ramp,
    veil: Ramp,
    ember: Hsla,
    atm: f32,
    glass: f32,
    sheen_deg: f32,
}

impl Look {
    fn new(frame: &VectorVizFrame, kick: f32) -> Self {
        let atm = clamp01(frame.atmosphere_t);
        let glass = clamp01(frame.glass_t);
        let aura = aura_rgb_to_hsla(frame.aura_rgb);
        let ink = rgb_hsla(0x161514);
        let white = rgb_hsla(0xffffff);
        // Paper is a two-colour print, so black ink stands in for rose between cobalt and ember.
        let veil = Ramp {
            low: lerp_hsla(rgb_hsla(0x0447ff), aura, 0.24),
            mid: lerp_hsla(ink, lerp_hsla(rgb_hsla(0xff3d8b), aura, 0.20), atm),
            high: lerp_hsla(rgb_hsla(0xff4704), aura, 0.18),
        };
        Self {
            chrome: lerp_hsla(ink, rgb_hsla(0xf7f5f2), atm),
            core: veil.toward(white, atm * (0.24 + 0.10 * glass + 0.10 * kick)),
            veil: veil.toward(white, atm * (0.06 + 0.24 * glass)),
            ember: lerp_hsla(rgb_hsla(0xff4704), white, 0.10 * atm),
            atm,
            glass,
            sheen_deg: clamp_finite(frame.vinyl_angle_rad, -1.0e4, 1.0e4, 0.0)
                .to_degrees()
                .rem_euclid(360.0),
        }
    }

    /// `paper` on the light atmosphere, `dark` on cinema, plus `glass` on dark glass.
    #[inline]
    fn alpha(&self, paper: f32, dark: f32, glass: f32) -> f32 {
        paper + (dark - paper) * self.atm + glass * self.glass
    }

    #[inline]
    fn line(&self, paper: f32, dark: f32, glass: f32) -> Hsla {
        with_alpha(self.chrome, self.alpha(paper, dark, glass))
    }

    /// Chrome lit from one side; the light follows the glint on the spinning disc.
    fn metal(&self, lit: f32, shade: f32) -> Background {
        blend(
            self.sheen_deg,
            (self.chrome, shade, 0.12),
            (self.chrome, lit, 0.88),
        )
    }
}

fn ring(window: &mut Window, dial: &Dial, radius: f32, width: f32, color: Hsla) {
    let outer = radius + width * 0.5;
    window.paint_quad(quad(
        circle_bounds(dial.cx, dial.cy, outer),
        Corners::all(px(outer)),
        transparent_black(),
        Edges::all(px(width)),
        color,
        BorderStyle::Solid,
    ));
}

fn bead(window: &mut Window, center: Point<Pixels>, radius: f32, color: Hsla) {
    let bounds = circle_bounds(center.x.into(), center.y.into(), radius);
    window.paint_quad(fill(bounds, color).corner_radii(Corners::all(px(radius))));
}

fn glow(window: &mut Window, center: Point<Pixels>, radius: f32, blur: f32, color: Hsla) {
    window.paint_shadows(
        circle_bounds(center.x.into(), center.y.into(), radius),
        Corners::all(px(radius)),
        &[BoxShadow {
            color,
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(blur),
            spread_radius: px(0.0),
        }],
    );
}

/// A light running on the race: angle, signed trail length (radians), level and colour.
struct Satellite {
    angle: f32,
    trail: f32,
    level: f32,
    color: Hsla,
}

/// One frame of the instrument: geometry, colour and motion resolved from its inputs.
struct Instrument<'a> {
    memory: &'a PulseMemory,
    dial: Dial,
    look: Look,
    live: f32,
    kick: f32,
    /// Foot of the crown.
    crown_r: f32,
    /// Travel of a full-scale needle.
    reach: f32,
    /// Half-width of the finest moving stroke. Below one device pixel it would twinkle.
    hair: f32,
    /// Playback position as an angle.
    head: f32,
}

impl Instrument<'_> {
    fn satellites(&self) -> [Satellite; 3] {
        let memory = self.memory;
        [
            (6.0_f32, 0.9, memory.bass, self.look.core.low),
            (-9.0, 3.1, memory.voice, self.look.core.mid),
            (13.0, 5.0, memory.air, self.look.core.high),
        ]
        .map(|(rate, phase, level, color)| Satellite {
            angle: memory.drift * rate + phase,
            trail: rate.signum() * (0.10 + 0.05 * rate.abs() * self.live),
            level,
            color,
        })
    }

    /// Length of the strands from the bezel to the margin of the Stage.
    fn strand_run(&self) -> f32 {
        let half_w = self.dial.half_w;
        half_w - (half_w * 0.06).clamp(12.0, 40.0) - self.dial.radius(POST_RADIUS)
    }

    /// Bloom, rest line, machined rings and the wavefronts, all below the strokes.
    fn paint_ground(&self, window: &mut Window) {
        let (dial, look, k) = (&self.dial, &self.look, self.dial.scale);

        let bloom = (0.35 + 0.65 * self.live) * (0.55 + 0.5 * self.memory.breath + 0.8 * self.kick);
        for (offset, radius, color, alpha) in [
            (-34.0, 116.0, look.veil.low, look.alpha(0.055, 0.21, 0.02)),
            (38.0, 108.0, look.veil.high, look.alpha(0.045, 0.15, 0.02)),
        ] {
            let center = point(px(dial.cx + offset * k), px(dial.cy + offset * 0.9 * k));
            let color = with_alpha(color, alpha * bloom);
            glow(
                window,
                center,
                dial.radius(radius),
                54.0 * k + 10.0 * self.kick,
                color,
            );
        }

        let (post, run) = (dial.radius(POST_RADIUS), self.strand_run());
        if run >= MIN_STRAND_RUN {
            let (rest, gone) = (look.line(0.20, 0.20, 0.05), with_alpha(look.chrome, 0.0));
            for (x, from, to) in [
                (dial.cx + post, rest, gone),
                (dial.cx - post - run, gone, rest),
            ] {
                let line = Bounds::new(point(px(x), px(dial.cy - 0.5)), size(px(run), px(1.0)));
                let ink = linear_gradient(
                    90.0,
                    linear_color_stop(from, 0.0),
                    linear_color_stop(to, 1.0),
                );
                window.paint_quad(fill(line, ink));
            }
        }

        let (scale_r, track_r) = (dial.radius(SCALE_RADIUS), dial.radius(TRACK_RADIUS));
        let plate = track_r - scale_r;
        ring(
            window,
            dial,
            scale_r + plate * 0.5,
            plate,
            with_alpha(look.chrome, 0.03),
        );
        for (radius, color) in [
            (dial.radius(COLLAR_RADIUS), look.line(0.16, 0.14, 0.04)),
            (dial.radius(RACE_RADIUS), look.line(0.14, 0.12, 0.03)),
            (scale_r, look.line(0.30, 0.26, 0.06)),
            (track_r, look.line(0.18, 0.17, 0.05)),
        ] {
            ring(window, dial, radius, 1.0, color);
        }

        // A ring dies at the edge of the canvas; past the bezel the strands carry the front on.
        let foot = dial.radius(CROWN_RADIUS);
        let fade_run = dial.half_h.max(track_r + 12.0) - foot;
        for wave in self.memory.waves.iter().filter(|wave| wave.is_live()) {
            let t = wave.travel() / fade_run;
            let fade = (1.0 - t).max(0.0);
            let alpha = wave.strength * fade * fade.sqrt() * look.alpha(0.46, 0.90, 0.06);
            if alpha < 0.02 {
                continue;
            }
            let (radius, color) = (foot + wave.travel(), look.core.at(t));
            let halo = alpha * look.atm;
            if halo > 0.02 {
                ring(
                    window,
                    dial,
                    radius,
                    11.0 * k,
                    with_alpha(color, halo * 0.12),
                );
                ring(
                    window,
                    dial,
                    radius,
                    4.5 * k,
                    with_alpha(color, halo * 0.18),
                );
            }
            ring(window, dial, radius, 1.1, with_alpha(color, alpha));
        }
    }

    /// Mirrored band needles, each a luminous core in a saturated sheath, under a cap that hangs
    /// and then falls. Returns the first circular harmonics of the caps, the crown's silhouette.
    fn draw_crown(&self, crown: &mut [Strokes; 2], veil: &mut [Strokes; 2]) -> [f32; 3] {
        let (dial, units, k) = (&self.dial, &*UNIT_CIRCLE, self.dial.scale);
        // On paper there is no glow, only ink.
        let sheathed = self.look.atm > 0.01;
        let mut silhouette = [0.0_f32; 3];
        for i in 0..HALF_NEEDLES {
            let deg = 2 * i + 1;
            let t = deg as f32 / 180.0;
            let level = band_at(&self.memory.level, t);
            let peak = band_at(&self.memory.peak, t).max(level);
            for (order, sum) in silhouette.iter_mut().enumerate() {
                *sum += peak * -units[2 * deg * order % 720].1;
            }

            let tip = self.crown_r + 5.0 * k + level * self.reach;
            let cap = tip + (peak - level) * self.reach + 4.2 * k;
            let half = 0.92 + 0.34 * level;
            // A cap widens as it lets go of its needle.
            let hang = ((peak - level) * self.reach / (6.0 * k)).min(1.0);
            for deg in [deg, 360 - deg] {
                let unit = units[deg * 2];
                let side = usize::from((90..270).contains(&deg));
                crown[side].needle(dial, unit, self.crown_r, tip + 2.5 * k, half);
                if sheathed && level > 0.06 {
                    veil[side].needle(dial, unit, self.crown_r, tip + 5.0 * k, half + 0.9);
                }
                if hang > 0.12 {
                    let span = 0.72 * hang * cap * TAU / 360.0;
                    crown[side].dome(dial, unit, cap, span, 1.5);
                }
            }
        }
        let [round, lean, oval] = silhouette.map(|sum| sum / HALF_NEEDLES as f32);
        [round, 2.0 * lean, 2.0 * oval]
    }

    /// Two closed waveforms twisted into one cord around the crown: it leans with the silhouette,
    /// sways and ripples with the voice and untwists with treble. At rest it lies as an engraved
    /// ring halfway to the bezel.
    fn draw_cord(&self, veil: &mut [Strokes; 2], [round, lean, oval]: [f32; 3]) {
        const KNOTS: usize = 180;
        let (dial, memory, live, k) = (&self.dial, self.memory, self.live, self.dial.scale);
        let units = &*UNIT_CIRCLE;
        let step = TAU / KNOTS as f32;
        let rest_r = dial.radius(REST_CORD_RADIUS);
        let ceiling = dial.radius(RACE_RADIUS) - 10.0 * k;
        let ride = self.crown_r + 22.0 * k;
        let sway = live * (2.0 + 6.0 * memory.voice) * k;
        let ripple = live * (0.4 + 2.5 * memory.voice) * k;
        let twist = (5.0 * (1.0 - live) + live * (1.6 + 6.0 * memory.air)) * k;

        let mut slow = Phasor::new(memory.flow * 24.0, 3.0 * step);
        let mut quick = Phasor::new(-memory.flow * 46.0 + 1.7, 8.0 * step);
        let mut turns = Phasor::new(memory.flow * 96.0, 20.0 * step);
        // Centre line of the cord and the distance of both waveforms from it, knot by knot.
        let knots: [(f32, f32); KNOTS] = std::array::from_fn(|knot| {
            let cos = |order: usize| -units[4 * knot * order % 720].1;
            let crest = ride + (round + lean * cos(1) + oval * cos(2)) * self.reach * 0.88;
            let center = rest_r
                + (crest.min(ceiling) - rest_r) * live
                + slow.next_sin() * sway
                + quick.next_sin() * ripple;
            (center, turns.next_sin() * twist)
        });
        for (half, side) in [(self.hair * 1.25, 1.0_f32), (self.hair, -1.0)] {
            let radius = |knot: usize| {
                let (center, offset) = knots[knot % KNOTS];
                center + side * offset
            };
            let cut = |knot: usize| {
                let slope = (radius(knot + 1) - radius(knot + KNOTS - 1)) / (2.0 * step);
                Section::radial(dial, units[knot % KNOTS * 4], radius(knot), slope, half)
            };
            // Each half starts and ends exactly on the horizontal axis.
            for (strokes, start) in veil.iter_mut().zip([KNOTS * 3 / 4, KNOTS / 4]) {
                strokes.ribbon((start..=start + KNOTS / 2).map(cut));
            }
        }
    }

    /// Treble micro-ticks hugging the disc, the graduated bezel turning against them past a fixed
    /// vernier, and the trails of the satellites.
    fn draw_metal(&self, dim: &mut Strokes, lit: &mut Strokes) {
        let (dial, memory, k) = (&self.dial, self.memory, self.dial.scale);
        let units = &*UNIT_CIRCLE;

        let turn = (memory.drift * 2.0).sin_cos();
        let foot = dial.radius(MICRO_RADIUS);
        for i in 0..120 {
            // Bands 34..=63 run up and down twice around the ring, so it closes without a seam.
            let fold = i % 60;
            let band = 34 + if fold < 30 { fold } else { 59 - fold };
            let len = (2.2 + 8.0 * memory.level[band]) * k.max(0.7);
            dim.needle(dial, rotated(units[i * 6], turn), foot, foot + len, 0.62);
        }

        let scale_r = dial.radius(SCALE_RADIUS);
        let foot = dial.radius(CROWN_RADIUS);
        // The marks rise as a wavefront passes underneath them.
        let lift = memory
            .waves
            .iter()
            .map(|wave| {
                let near = (foot + wave.travel() - scale_r) / 26.0;
                wave.strength / (1.0 + near * near)
            })
            .sum::<f32>()
            .min(1.0)
            * 3.0
            * k;
        let turn = (-memory.drift).sin_cos();
        for i in 0..180 {
            let unit = rotated(units[i * 4], turn);
            if i % 15 == 0 {
                lit.mark(dial, unit, scale_r - 1.0, scale_r + 10.5 * k + lift, 0.75);
            } else {
                let len = if i % 5 == 0 { 7.0 } else { 4.0 };
                dim.mark(dial, unit, scale_r, scale_r + len * k + lift, 0.5);
            }
        }
        // Ten vernier divisions span nine of the 2° marks; the index hand is its zero.
        for i in (-5..=5).filter(|&i| i != 0) {
            let unit = heading((i as f32 * 1.8).to_radians());
            dim.mark(dial, unit, scale_r - 6.0 * k, scale_r - 1.0, 0.5);
        }

        for body in self.satellites() {
            let span = (body.angle, body.angle - body.trail);
            dim.arc(dial, dial.radius(RACE_RADIUS), span, (0.9, 0.0));
        }
    }

    /// Chrome up to the playback position, warming into ember behind the head, and the index hand
    /// that marks the start of the track.
    fn draw_playback(&self, lit: &mut Strokes, ember: &mut Strokes) {
        let (dial, track_r) = (&self.dial, self.dial.radius(TRACK_RADIUS));
        if self.head > 0.001 {
            lit.arc(dial, track_r, (0.0, self.head), (0.9, 0.9));
            ember.arc(
                dial,
                track_r,
                ((self.head - 0.6).max(0.0), self.head),
                (0.0, 1.25),
            );
        }
        ember.mark(
            dial,
            (0.0, -1.0),
            dial.radius(INDEX_RADIUS),
            track_r - 5.0 * dial.scale,
            0.95,
        );
    }

    /// One bundle of strands per side, tied to the bezel: far, middle and near groups. Loudness
    /// sways them and every wavefront that leaves the dial runs on along them. The sides are
    /// point-symmetric, as if one string passed behind the dial.
    fn horizon(&self) -> Option<[[Strokes; 2]; 3]> {
        let dial = &self.dial;
        let run = self.strand_run();
        if run < MIN_STRAND_RUN {
            return None;
        }
        let post = dial.radius(POST_RADIUS);
        let points = ((run / 3.0) as usize).clamp(16, MAX_STRAND_POINTS);
        let last = points - 1;
        let dx = run / last as f32;

        let (top, bottom) = (dial.cy - dial.half_h, dial.cy + dial.half_h);
        let mut groups = [(); 3].map(|_| {
            [
                Strokes::spanning(dial.cx - post - run, top, dial.cx - post, bottom),
                Strokes::spanning(dial.cx + post, top, dial.cx + post + run, bottom),
            ]
        });
        // Tied at the post, widest close to it, still at the margin.
        let envelope: [f32; MAX_STRAND_POINTS] = std::array::from_fn(|i| {
            let u = (i as f32 / last as f32).min(1.0);
            let rise = (u / 0.24).min(1.0);
            rise * rise * (3.0 - 2.0 * rise) * (1.0 - u) * (1.0 - 0.35 * u)
        });
        for (strand, group) in STRAND_GROUPS.into_iter().enumerate() {
            let depth = strand as f32 / (STRAND_GROUPS.len() - 1) as f32;
            let mut ys = [0.0_f32; MAX_STRAND_POINTS];
            let ys = &mut ys[..points];
            self.sway_strand(ys, dx, strand as f32);
            for (y, share) in ys.iter_mut().zip(&envelope) {
                *y *= share * (1.0 - 0.42 * depth);
            }

            let cut = |i: usize| {
                let slope = (ys[(i + 1).min(last)] - ys[i.saturating_sub(1)]) / (2.0 * dx);
                let taper = 1.0 - i as f32 / last as f32;
                let half = self.hair * (1.0 + 0.5 * (1.0 - depth) * taper);
                Section::upright(dial.cx + post + i as f32 * dx, dial.cy + ys[i], slope, half)
            };
            // Dimmer strands hide a coarser curve.
            let miss = self.hair * (0.32 + 0.30 * depth);
            let [left, right] = &mut groups[group];
            let mut from = cut(0);
            for i in flattened(ys, miss).skip(1) {
                let to = cut(i);
                right.bridge(from, to);
                left.bridge(from.through(dial), to.through(dial));
                from = to;
            }
        }
        Some(groups)
    }

    /// Displacement of one strand, sampled every `dx` pixels from its post. `lag` counts strands
    /// from the nearest; each trails the one before, which turns the bundle into a ribbon.
    fn sway_strand(&self, ys: &mut [f32], dx: f32, lag: f32) {
        const PACKET: f32 = 58.0;
        let (memory, live) = (self.memory, self.live);
        let run = self.strand_run();
        let tall = (self.dial.half_h * 0.36).min(run * 0.28).min(104.0);
        let sway = tall * (0.10 + live * (0.10 + 0.70 * memory.bass));
        let voice = tall * (0.05 + live * 0.50 * memory.voice);
        let air = tall * live * 0.20 * memory.air;
        let mut long = Phasor::new(-memory.flow * 26.0 + lag * 0.26, TAU * dx / 310.0);
        let mut short = Phasor::new(-memory.flow * 47.0 + lag * 0.42 + 1.1, TAU * dx / 146.0);
        let mut fine = Phasor::new(-memory.flow * 95.0 + lag * 0.7, TAU * dx / 58.0);
        for y in ys.iter_mut() {
            *y = long.next_sin() * sway + short.next_sin() * voice + fine.next_sin() * air;
        }

        let foot = self.dial.radius(CROWN_RADIUS) - self.dial.radius(POST_RADIUS);
        for wave in memory.waves.iter().filter(|wave| wave.is_live()) {
            let front = foot + wave.travel() + lag * 5.0;
            let height = wave.strength * (1.0 - wave.age_sec / WAVE_LIFE_SEC) * tall * 0.72;
            let first = ((front - PACKET) / dx).max(0.0) as usize;
            let until = ((front + PACKET) / dx).max(0.0) as usize;
            for (i, y) in ys.iter_mut().enumerate().take(until).skip(first) {
                let q = (i as f32 * dx - front) / PACKET;
                let bump = (1.0 - q * q).max(0.0);
                *y += (q * 4.4).cos() * bump * bump * height;
            }
        }
    }

    /// Solid beads on top of the strokes: satellites, strand posts, index and playback head.
    fn paint_jewels(&self, window: &mut Window) {
        let (dial, look) = (&self.dial, &self.look);
        let race_r = dial.radius(RACE_RADIUS);
        for body in self.satellites() {
            let center = dial.at(heading(body.angle), race_r);
            let shine = look.alpha(0.16, 0.55, 0.05) * (0.3 + body.level) * self.live;
            glow(window, center, 2.6, 5.0, with_alpha(body.color, shine));
            bead(window, center, 1.9 + 0.9 * body.level, body.color);
        }
        if self.strand_run() >= MIN_STRAND_RUN {
            for dir in [-1.0, 1.0] {
                let post = dial.at((dir, 0.0), dial.radius(POST_RADIUS));
                bead(window, post, 2.2, with_alpha(look.chrome, 0.9));
            }
        }
        bead(
            window,
            dial.at((0.0, -1.0), dial.radius(INDEX_RADIUS)),
            2.3,
            look.ember,
        );

        let head = dial.at(heading(self.head), dial.radius(TRACK_RADIUS));
        let heat = look.alpha(0.30, 0.70, 0.0) * (0.72 + 0.28 * self.kick);
        glow(window, head, 5.0, 8.0, with_alpha(look.ember, heat));
        bead(window, head, 4.0 + 0.8 * self.kick, look.ember);
        bead(window, head, 1.5, rgb_hsla(0xfff6ee));
    }
}

/// Paints the `Pulse` acoustic instrument: a Braun-style precision dial around the 176 px album
/// disc, over a transparent backdrop (ink print on paper, luminous optics on obsidian and glass).
///
/// The dial is one resonator. Mirrored band needles stand around the disc, two waveforms twist
/// into a cord around them, a graduated bezel carries the playback arc, and each beat sends a
/// wavefront out through the crown and the bezel into the strands of the horizon.
pub fn paint_pulse_visualizer(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    memory: &PulseMemory,
    frame: &VectorVizFrame,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 64.0, 64.0) else {
        return;
    };
    let dial = Dial::fit(ox, oy, w, h);
    let kick = memory.kick * memory.presence;
    let pulse = Instrument {
        memory,
        look: Look::new(frame, kick),
        live: memory.presence,
        kick,
        crown_r: dial.radius(CROWN_RADIUS + 3.4 * kick + 1.6 * memory.breath),
        reach: 72.0 * dial.scale * (0.94 + 0.10 * kick),
        hair: (0.72 / window.scale_factor()).clamp(0.30, 0.50),
        head: clamp01(frame.playback_progress) * TAU,
        dial,
    };

    let track_r = dial.radius(TRACK_RADIUS);
    let mut dim_metal = Strokes::around(&dial, track_r);
    let mut lit_metal = Strokes::around(&dial, track_r + 3.0);
    let mut ember = Strokes::around(&dial, track_r + 3.0);
    let mut veil = Strokes::halves(&dial, dial.radius(SCALE_RADIUS));
    let mut crown = Strokes::halves(&dial, dial.radius(SCALE_RADIUS));
    let silhouette = pulse.draw_crown(&mut crown, &mut veil);
    pulse.draw_cord(&mut veil, silhouette);
    pulse.draw_metal(&mut dim_metal, &mut lit_metal);
    pulse.draw_playback(&mut lit_metal, &mut ember);
    let [far, middle, near] = pulse.horizon().map_or([None, None, None], |g| g.map(Some));

    // Strokes that share a layer have disjoint frames: `gpui` copies same-order paths to the screen
    // rect by rect, so an overlap would be composited twice.
    let look = &pulse.look;
    let awake = 0.6 + 0.4 * pulse.live;
    // Print keeps its spot colours flat along a needle; light runs from hue to hue.
    let cap = look.alpha(0.50, 0.32, 0.0);
    let paint_all = |window: &mut Window, strokes: [Strokes; 2], inks: [Background; 2]| {
        for (strokes, ink) in strokes.into_iter().zip(inks) {
            strokes.paint(window, ink);
        }
    };
    window.paint_layer(bounds, |window| pulse.paint_ground(window));
    window.paint_layer(bounds, |window| {
        let (lit, shade) = (look.alpha(0.52, 0.50, 0.10), look.alpha(0.24, 0.18, 0.06));
        dim_metal.paint(window, look.metal(lit, shade));
        if let Some(far) = far {
            let alpha = look.alpha(0.30, 0.34, 0.06) * awake;
            paint_all(window, far, look.core.wings(alpha));
        }
    });
    window.paint_layer(bounds, |window| {
        // At rest the cord carries the dial alone, so it glows a little brighter.
        let alpha = look.alpha(0.62, 0.70 - 0.24 * pulse.live, 0.10);
        paint_all(window, veil, look.veil.poles(alpha, cap));
        if let Some(middle) = middle {
            let alpha = look.alpha(0.55, 0.62, 0.06) * awake;
            paint_all(window, middle, look.core.wings(alpha));
        }
    });
    window.paint_layer(bounds, |window| {
        let alpha = look.alpha(0.94, 0.94, 0.02) * (0.72 + 0.28 * pulse.live);
        paint_all(window, crown, look.core.poles(alpha, cap));
        if let Some(near) = near {
            let alpha = look.alpha(0.92, 0.96, 0.0) * awake;
            paint_all(window, near, look.core.wings(alpha));
        }
    });
    window.paint_layer(bounds, |window| {
        let (lit, shade) = (look.alpha(0.90, 0.92, 0.06), look.alpha(0.58, 0.50, 0.08));
        lit_metal.paint(window, look.metal(lit, shade));
    });
    window.paint_layer(bounds, |window| ember.paint(window, look.ember));
    window.paint_layer(bounds, |window| pulse.paint_jewels(window));
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn loud(beat_pulse: f32) -> AudioMetrics {
        AudioMetrics {
            sub_bass: 0.8,
            bass: 0.8,
            mid: 0.6,
            vocal: 0.6,
            treble: 0.5,
            rms: 0.4,
            beat_pulse,
            bands: std::array::from_fn(|i| 0.9 - i as f32 * 0.008),
            ..Default::default()
        }
    }

    #[test]
    fn paused_dial_eases_to_rest_and_then_stops_asking_for_frames() {
        let mut memory = PulseMemory::default();
        for i in 0..120 {
            memory.step(&loud(if i % 30 == 0 { 1.0 } else { 0.2 }), DT, true);
        }
        assert!(memory.level[10] > 0.5 && memory.presence > 0.9);

        // The analyzer keeps breathing while paused; the dial must settle regardless.
        let idle = AudioMetrics {
            rms: 0.09,
            sub_bass: 0.1,
            bands: [0.07; BANDS],
            ..Default::default()
        };
        assert!(memory.step(&idle, DT, false));
        let frames = (0..600)
            .take_while(|_| memory.step(&idle, DT, false))
            .count();
        assert!((30..360).contains(&frames), "settled after {frames} frames");
        assert_eq!(memory.presence, 0.0);
        assert!(memory.level.iter().chain(&memory.peak).all(|&v| v == 0.0));
        assert!(!memory.step(&idle, DT, false));
    }

    #[test]
    fn poisoned_metrics_never_reach_the_memory() {
        let mut memory = PulseMemory::default();
        let poisoned = AudioMetrics {
            sub_bass: f32::NAN,
            bass: f32::INFINITY,
            low_mid: f32::NEG_INFINITY,
            mid: 42.0,
            vocal: f32::NAN,
            treble: f32::NAN,
            rms: f32::NAN,
            beat_pulse: f32::INFINITY,
            flux: f32::NAN,
            centroid: f32::NAN,
            bands: std::array::from_fn(|i| [f32::NAN, f32::INFINITY, -3.0, 9.0][i % 4]),
        };
        for (i, dt) in [DT, f32::NAN, -1.0, f32::INFINITY, 4.0]
            .into_iter()
            .cycle()
            .take(200)
            .enumerate()
        {
            memory.step(&poisoned, dt, i % 50 < 40);
            let scalars = [
                memory.kick,
                memory.bass,
                memory.voice,
                memory.air,
                memory.breath,
                memory.presence,
            ];
            let bands = memory.level.iter().chain(&memory.peak);
            assert!(bands.chain(&scalars).all(|v| (0.0..=1.0).contains(v)));
            assert!((0.0..TAU).contains(&memory.drift) && (0.0..TAU).contains(&memory.flow));
        }
    }

    #[test]
    fn caps_hang_above_a_falling_needle_before_they_drop() {
        let mut memory = PulseMemory::default();
        for _ in 0..60 {
            memory.step(&loud(0.0), DT, true);
        }
        let top = memory.peak[8];
        let silence = AudioMetrics::default();
        for _ in 0..12 {
            memory.step(&silence, DT, true);
        }
        assert_eq!(memory.peak[8], top);
        assert!(memory.level[8] < top * 0.7);
        for _ in 0..120 {
            memory.step(&silence, DT, true);
            assert!(memory.peak[8] >= memory.level[8]);
        }
        assert!(memory.peak[8] < 0.05);
    }

    #[test]
    fn each_onset_launches_its_own_wavefront() {
        let mut memory = PulseMemory::default();
        let mut beat = 0.0_f32;
        for i in 0..48 {
            beat = if i % 24 == 4 {
                1.0
            } else {
                beat * (-DT / 0.18).exp()
            };
            memory.step(&loud(beat), DT, true);
        }
        let ages: Vec<f32> = memory
            .waves
            .iter()
            .filter(|w| w.is_live())
            .map(|w| w.age_sec)
            .collect();
        assert_eq!(ages.len(), 2);
        assert!((ages[1] - ages[0] - 24.0 * DT).abs() < 1e-3);
    }

    #[test]
    fn mirrored_crown_is_level_through_both_poles() {
        let bands: [f32; BANDS] = std::array::from_fn(|i| 0.5 + 0.4 * (i as f32 * 1.9).sin());
        // A cusp would move by a share of the band step here; a level crest moves by its square.
        for pole in [0.0_f32, 1.0] {
            let nudged = band_at(&bands, (pole - 1.0e-4).abs());
            assert!((band_at(&bands, pole) - nudged).abs() < 2.0e-4);
        }
        assert_eq!(band_at(&bands, 0.0), bands[FIRST_BAND]);
        assert_eq!(band_at(&bands, 1.0), bands[LAST_BAND]);
    }
}
