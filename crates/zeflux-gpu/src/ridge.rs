//! `Ridge`: a scrolling spectral landscape. Every ridgeline is one recorded moment of the spectrum,
//! bass in the middle and treble on the wings; the live line stands in front and history recedes to
//! the horizon.
//!
//! Hidden lines are removed geometrically: lines are walked front to back against a floating
//! horizon, so each one stops just short of the ridge that covers it. Nothing opaque is painted,
//! which keeps the same drawing correct over paper, obsidian, glass and mid-crossfade.

use crate::canvas::{clamp01, lerp_rgba_raw, valid_bounds};
use crate::vector_viz::VectorVizFrame;
use gpui::{
    fill, linear_color_stop, linear_gradient, point, px, rgb, size, Background, Bounds, Path,
    Pixels, Rgba, Window,
};
use std::ops::Range;
use zeflux_core::AudioMetrics;

/// Recorded lines behind the live one.
const ROWS: usize = 21;
/// Seconds between two recordings.
const ROW_SEC: f32 = 1.0 / 15.0;
/// Heights across a full line; the middle one is the lowest frequency.
const SAMPLES: usize = 129;
const CENTER: usize = SAMPLES / 2;
/// Curve steps evaluated between two samples when a line is traced.
const FINE: usize = 4;
const STEPS: usize = (SAMPLES - 1) * FINE;
/// How far a segment may stray from the curve it stands for, in points on a middle-sized Stage: at
/// the front, and what every row of distance adds while lines get thinner.
const SAG: (f32, f32) = (0.12, 0.010);
/// How much smaller the last row appears than the live line, less one.
const RECESSION: f32 = 1.35;
/// Width of a line where it lies flat, as a share of its width on a tall crest's flank.
const SLIMMEST: f32 = 0.74;
/// Screen columns of the floating horizon.
const MAX_COLUMNS: usize = 280;
/// Empty layers claimed below the drawing; see [`paint_ridge_visualizer`].
const HEADROOM: usize = 24;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Unsigned position of a sample on its wing, bass at `0.0`, treble at `1.0`.
fn wing_position(i: usize) -> f32 {
    i.abs_diff(CENTER) as f32 / CENTER as f32
}

/// Flattens the last stretch of each wing so lines end as bare horizontals.
fn taper(a: f32) -> f32 {
    smooth((1.0 - a) / 0.22)
}

/// The calm landscape shown while nothing plays: a broad central rise between two low shoulders per
/// wing, each swelling slowly towards the horizon. Returns the height of every dune `depth` rows
/// back.
fn dunes_at(depth: f32) -> [f32; 3] {
    let swell = |rate: f32, from: f32| 0.5 + 0.5 * (depth * rate + from).cos();
    [
        0.24 + 0.05 * swell(0.55, 0.0),
        0.035 + 0.055 * swell(0.42, 1.9),
        0.015 + 0.035 * swell(0.31, 3.6),
    ]
}

/// What stays fixed about one sample: how it listens to the spectrum, and its place in the resting
/// landscape.
#[derive(Clone, Copy)]
struct Ear {
    /// First of the consecutive bands it blends.
    first: usize,
    blend: [f32; Ear::BANDS],
    /// Height of the wing here: bass stands taller.
    stature: f32,
    /// Share of the sub-bass swell in the middle.
    core: f32,
    /// Share of the treble shimmer, growing outwards.
    shine: f32,
    /// Share of each dune of [`dunes_at`].
    dunes: [f32; 3],
}

impl Ear {
    const BANDS: usize = 8;

    /// The two wings warp frequency slightly differently, so the landscape is balanced without
    /// being a mirror image.
    fn new(i: usize) -> Self {
        let a = wing_position(i);
        let pos = 2.0 + 61.0 * a.powf(if i < CENTER { 1.16 } else { 1.32 });
        let first = (pos as usize)
            .saturating_sub(Self::BANDS / 2 - 1)
            .min(64 - Self::BANDS);
        let mut blend = std::array::from_fn(|k| {
            let d = (first + k) as f32 - pos;
            (-(d * d) / 3.4).exp()
        });
        let total: f32 = blend.iter().sum();
        blend.iter_mut().for_each(|w| *w /= total);
        Self {
            first,
            blend,
            stature: (1.0 - 0.38 * a) * taper(a),
            core: (-(a / 0.13).powi(2)).exp(),
            shine: a * taper(a),
            dunes: [(0.0, 0.17), (0.36, 0.10), (0.66, 0.13)]
                .map(|(at, wide): (f32, f32)| (-((a - at) / wide).powi(2)).exp() * taper(a)),
        }
    }

    fn rest(&self, dunes: &[f32; 3]) -> f32 {
        self.dunes
            .iter()
            .zip(dunes)
            .map(|(share, height)| share * height)
            .sum()
    }

    fn hear(&self, bands: &[f32; 64]) -> f32 {
        let heard = &bands[self.first..self.first + Self::BANDS];
        self.blend.iter().zip(heard).map(|(w, b)| w * b).sum()
    }
}

#[derive(Clone)]
struct Line {
    height: [f32; SAMPLES],
    /// `height` as `(u, height)` points, left to right, no denser than its curvature needs. Chosen
    /// in line space, so facets travel with the line instead of crawling along it.
    points: Vec<(f32, f32)>,
    /// Beat strength when the line was recorded.
    heat: f32,
}

impl Line {
    fn resting(ears: &[Ear], row: usize) -> Self {
        let dunes = dunes_at(row as f32);
        let mut line = Self {
            height: std::array::from_fn(|i| ears[i].rest(&dunes)),
            points: Vec::with_capacity(SAMPLES * 2),
            heat: 0.0,
        };
        line.trace(row);
        line
    }

    /// Wear off a little fine detail. Ripples fade within a few rows while hills reach the horizon,
    /// so the front stays crisp and the distance calm.
    fn erode(&mut self) {
        let mut before = self.height[0];
        for i in 1..SAMPLES - 1 {
            let here = self.height[i];
            self.height[i] = here + 0.12 * (before - 2.0 * here + self.height[i + 1]);
            before = here;
        }
    }

    /// Rebuild `points` as a Catmull-Rom curve, dense enough that its chords stay within [`SAG`]
    /// when the line lies `row` rows back.
    fn trace(&mut self, row: usize) {
        /// On a middle-sized Stage: the width of a step at the front, and what turns a rise between
        /// two steps into a slope.
        const STEP: f32 = 730.0 / (CENTER * FINE) as f32;
        const TO_SLOPE: f32 = 300.0 / STEP;
        /// Share of a point every step earns even where the line is straight.
        const IDLE: f32 = 1.0 / (7 * FINE) as f32;

        let mut curve = [self.height[SAMPLES - 1]; STEPS + 1];
        for (i, steps) in curve.as_chunks_mut::<FINE>().0.iter_mut().enumerate() {
            let a = self.height[i.max(1) - 1];
            let b = self.height[i];
            let c = self.height[i + 1];
            let d = self.height[(i + 2).min(SAMPLES - 1)];
            let k1 = 0.5 * (c - a);
            let k2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
            let k3 = 0.5 * (d - a) + 1.5 * (b - c);
            for (k, v) in steps.iter_mut().enumerate() {
                let q = k as f32 / FINE as f32;
                *v = b + q * (k1 + q * (k2 + q * k3));
            }
        }
        // `bends[k + 2]` is turn times length at step `k`, in units of `STEP`. The padding feeds
        // the smoothing window below.
        let mut bends = [0.0_f32; STEPS + 5];
        for (bend, w) in bends[3..].iter_mut().zip(curve.windows(3)) {
            let (m, n) = ((w[1] - w[0]) * TO_SLOPE, (w[2] - w[1]) * TO_SLOPE);
            *bend = (n - m).abs() / (1.0 + m * m).sqrt();
        }
        // A chord strays from its arc by an eighth of its length times its turn.
        let sag = SAG.0 + SAG.1 * row as f32;
        let weigh = STEP / (1.0 + RECESSION * row as f32 / ROWS as f32) / (8.0 * sag) / 9.0;
        let mut shares = [0.0_f32; STEPS + 1];
        for (share, w) in shares.iter_mut().zip(bends.windows(5)) {
            let bend = w[0] + w[4] + 2.0 * (w[1] + w[3]) + 3.0 * w[2];
            *share = (IDLE * IDLE + weigh * bend).sqrt();
        }
        self.points.clear();
        self.points.push((-1.0, curve[0]));
        let mut due = 0.0;
        for k in 1..STEPS {
            due += shares[k];
            if due >= 1.0 {
                due = (due - 1.0).min(1.0);
                self.points
                    .push((k as f32 / (CENTER * FINE) as f32 - 1.0, curve[k]));
            }
        }
        self.points.push((1.0, curve[STEPS]));
    }
}

/// Temporal memory of the `Ridge` instrument carried between frames.
pub struct RidgeMemory {
    ears: Vec<Ear>,
    /// Slow average per sample; heights measure what rises above it.
    bed: [f32; SAMPLES],
    live: Line,
    /// Ring of recorded lines; `newest` is the one right behind the live line.
    rows: Vec<Line>,
    newest: usize,
    /// How far the ring has scrolled towards the next recording, `0.0..1.0`.
    phase: f32,
    speed: f32,
    clock: f32,
    /// Every line lies in the resting landscape.
    settled: bool,
}

impl Default for RidgeMemory {
    fn default() -> Self {
        let ears: Vec<Ear> = (0..SAMPLES).map(Ear::new).collect();
        Self {
            bed: [0.0; SAMPLES],
            live: Line::resting(&ears, 0),
            rows: (0..ROWS).map(|row| Line::resting(&ears, row)).collect(),
            ears,
            newest: 0,
            phase: 0.0,
            speed: 0.0,
            clock: 0.0,
            settled: true,
        }
    }
}

impl RidgeMemory {
    /// Advance by `dt_sec`; returns `true` while the picture is still changing on its own.
    pub(crate) fn step(&mut self, metrics: &AudioMetrics, dt_sec: f32, live: bool) -> bool {
        let dt = if dt_sec.is_finite() {
            dt_sec.clamp(0.0, 0.25)
        } else {
            0.0
        };
        if live {
            self.speed = mix(1.0, self.speed, (-dt / 0.12).exp());
            self.listen(metrics, dt);
            self.scroll(dt);
            self.settled = false;
        } else if !self.settled {
            self.speed *= (-dt / 0.45).exp();
            self.scroll(dt);
            self.settle(dt);
        }
        !self.settled
    }

    fn listen(&mut self, metrics: &AudioMetrics, dt: f32) {
        self.clock = (self.clock + dt) % 3600.0;
        let attack = 1.0 - (-dt / 0.018).exp();
        let release = 1.0 - (-dt / 0.120).exp();
        let drift = 1.0 - (-dt / 2.8).exp();
        let bands = metrics.bands.map(clamp01);
        let beat = clamp01(metrics.beat_pulse);
        let sub = clamp01(metrics.sub_bass) * (0.08 + 0.20 * beat);
        let treble = 0.11 * clamp01(metrics.treble);
        let lift = 0.94 + 0.12 * beat;
        let (fast, slow) = (self.clock * 5.1, self.clock * 3.3);
        for (i, ((height, bed), ear)) in self
            .live
            .height
            .iter_mut()
            .zip(&mut self.bed)
            .zip(&self.ears)
            .enumerate()
        {
            let band = ear.hear(&bands);
            *bed += (band - *bed) * drift;
            let sill = 0.06 + 0.50 * *bed;
            let risen = ((band - sill) / (0.86 - sill)).max(0.0);
            let ripple =
                0.5 + 0.5 * (i as f32 * 0.88 + fast).sin() * (i as f32 * 0.37 - slow).sin();
            let target = risen * risen.sqrt() * ear.stature * lift
                + sub * ear.core
                + ripple * ear.shine * (0.025 * band + treble);
            *height += (target - *height) * if target > *height { attack } else { release };
        }
        let heat = &mut self.live.heat;
        *heat = beat.max(*heat + (beat - *heat) * release);
        self.live.trace(0);
    }

    fn scroll(&mut self, dt: f32) {
        self.phase += dt / ROW_SEC * self.speed;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.newest = (self.newest + ROWS - 1) % ROWS;
            // A line changes parity with every recording, so each one is worn every other time.
            for k in (2..ROWS).step_by(2) {
                let row = &mut self.rows[(self.newest + k) % ROWS];
                row.erode();
                row.trace(k);
            }
            let row = &mut self.rows[self.newest];
            row.height = self.live.height;
            row.heat = self.live.heat;
            row.points.clone_from(&self.live.points);
        }
    }

    /// Ease every line to its place in the resting landscape.
    fn settle(&mut self, dt: f32) {
        let k = 1.0 - (-dt / 0.38).exp();
        let mut off = self.speed;
        let (newest, phase) = (self.newest, self.phase);
        let rows = self.rows.iter_mut().enumerate().map(|(i, line)| {
            let row = (i + ROWS - newest) % ROWS;
            (line, row, row as f32 + phase)
        });
        for (line, row, depth) in std::iter::once((&mut self.live, 0, 0.0)).chain(rows) {
            off = off.max(line.heat);
            line.heat -= line.heat * k;
            let dunes = dunes_at(depth);
            for (height, ear) in line.height.iter_mut().zip(&self.ears) {
                let gap = ear.rest(&dunes) - *height;
                *height += gap * k;
                off = off.max(gap.abs());
            }
            line.trace(row);
        }
        self.settled = off < 0.002;
    }

    /// The `r`-th line from the front and how many rows deep it currently lies.
    fn line(&self, r: usize) -> (&Line, f32) {
        match r.checked_sub(1) {
            None => (&self.live, 0.0),
            Some(k) => (&self.rows[(self.newest + k) % ROWS], k as f32 + self.phase),
        }
    }
}

struct Hues {
    low: Rgba,
    mid: Rgba,
    high: Rgba,
    hot: Rgba,
    /// Share of the hot colour a full beat adds to a line.
    ignite: f32,
}

impl Hues {
    fn new(atm: f32, glass: f32) -> Self {
        let (white, ink) = (rgb(0xffffff), rgb(0x161514));
        let tint = |hex: u32, lift: f32| {
            let hue = rgb(hex);
            let print = lerp_rgba_raw(hue, ink, 0.08);
            let glow = lerp_rgba_raw(hue, white, lift + 0.14 * glass);
            lerp_rgba_raw(print, glow, atm)
        };
        Self {
            low: tint(0x0447ff, 0.17),
            mid: tint(0xff3d8b, 0.04),
            high: tint(0xff4704, 0.08),
            hot: lerp_rgba_raw(ink, white, atm),
            ignite: 0.24 * atm,
        }
    }

    /// Colour at a signed line position, bass at `0.0` and treble at both ends.
    fn at(&self, u: f32, heat: f32, alpha: f32) -> Rgba {
        let a = u.abs().min(1.0) * 2.0;
        let hue = if a < 1.0 {
            lerp_rgba_raw(self.low, self.mid, a)
        } else {
            lerp_rgba_raw(self.mid, self.high, a - 1.0)
        };
        let mut hue = lerp_rgba_raw(hue, self.hot, heat * self.ignite);
        hue.a = clamp01(alpha);
        hue
    }
}

fn fade_down(from: Rgba) -> Background {
    let mut to = from;
    to.a = 0.0;
    linear_gradient(
        180.0,
        linear_color_stop(from, 0.0),
        linear_color_stop(to, 1.0),
    )
}

/// Unit direction, slope and length of a segment drawn left to right.
#[derive(Clone, Copy)]
struct Course {
    tx: f32,
    ty: f32,
    slope: f32,
    length: f32,
}

impl Course {
    fn between(a: (f32, f32), b: (f32, f32)) -> Self {
        let dx = (b.0 - a.0).max(0.001);
        let slope = (b.1 - a.1) / dx;
        let stretch = (1.0 + slope * slope).sqrt();
        let tx = 1.0 / stretch;
        Self {
            tx,
            ty: slope * tx,
            slope,
            length: dx * stretch,
        }
    }

    /// Direction through the corner between two segments.
    fn through(&self, next: &Self) -> Self {
        Self {
            tx: 0.5 * (self.tx + next.tx),
            ty: 0.5 * (self.ty + next.ty),
            slope: self.slope,
            length: self.length.max(next.length),
        }
    }
}

/// Thinnest line the path shader can feather, device pixels.
const HAIRLINE: f32 = 0.5;

/// A point of a line on screen, with the stroke's coverage encoded for the path shader.
#[derive(Clone, Copy)]
struct Vertex {
    x: f32,
    y: f32,
    tx: f32,
    ty: f32,
    /// `st.y`; see [`Vertex::new`].
    ink: f32,
    /// Distance from the centreline to the edge of the strip, device pixels.
    reach: f32,
    /// Vertical distance to the ridge in front; negative while hidden.
    clear: f32,
}

impl Vertex {
    /// With `st.x` running across the stroke in device pixels and `st.y = ink`, the path shader's
    /// curve coverage becomes a feathered line `width` device pixels wide. That needs at least
    /// [`HAIRLINE`]; anything thinner keeps it and narrows the strip around it to a point.
    ///
    /// The strip is wider than its line by a share of the segment length, so bends never pinch it.
    fn new((x, y): (f32, f32), course: Course, clear: f32, width: f32, scale: f32) -> Self {
        let body = width.max(HAIRLINE);
        let ink = (body * body - 0.24) * 0.25;
        let reach = (0.68 + 0.5 * body).max(1.0) + (0.3 + 0.12 * course.length) * scale;
        let reach = reach * (width / HAIRLINE).clamp(0.0, 1.0);
        Self {
            x,
            y,
            tx: course.tx,
            ty: course.ty,
            ink,
            reach,
            clear,
        }
    }
}

/// A corner of a stroke's triangle strip.
#[derive(Clone, Copy, Default)]
struct Corner {
    x: f32,
    y: f32,
    /// Signed distance from the centreline, device pixels.
    across: f32,
    ink: f32,
}

/// Where one line lies on screen, measured from the middle of the box.
#[derive(Clone, Copy)]
struct Reach {
    cx: f32,
    /// Distance to the highest frequency.
    half: f32,
    /// Distance at which the line has faded out.
    end: f32,
}

impl Reach {
    /// Distance at which the line starts to fade.
    fn full(&self) -> f32 {
        0.84 * self.end
    }

    /// Colour spans between which the gradient changes direction: both ends, and each side of the
    /// middle frequency.
    fn span(&self, x: f32) -> usize {
        let d = x - self.cx;
        let (full, mid) = (self.full(), 0.5 * self.half);
        [-full, -mid, 0.0, mid, full]
            .iter()
            .filter(|edge| d > **edge)
            .count()
    }
}

/// Draws one line as triangle strips, one path per colour span. Consecutive points sit on alternate
/// edges of the stroke, so a segment costs a single triangle.
struct Pen<'a> {
    window: &'a mut Window,
    view: &'a View,
    line: &'a Placed<'a>,
    at: Option<Vertex>,
    /// Edge of the stroke the next point goes to.
    side: f32,
    /// Last two corners of the strip, of which `held` are set.
    tail: [Corner; 2],
    held: usize,
    /// Triangles of the colour span being drawn, and how far they extend.
    path: Option<Path<Pixels>>,
    span: usize,
    from: f32,
    to: f32,
}

impl<'a> Pen<'a> {
    fn new(window: &'a mut Window, view: &'a View, line: &'a Placed<'a>) -> Self {
        Self {
            window,
            view,
            line,
            at: None,
            side: 1.0,
            tail: [Corner::default(); 2],
            held: 0,
            path: None,
            span: usize::MAX,
            from: 0.0,
            to: 0.0,
        }
    }

    /// Follow the line to `b`. Where it slips behind a nearer ridge, or comes out again, the stroke
    /// ends exactly at the crossing, inked down to nothing.
    fn follow(&mut self, b: Vertex) {
        let Some(a) = self.at.replace(b) else {
            if b.clear > 0.0 {
                self.begin(&b);
            }
            return;
        };
        let crossing = || {
            let q = a.clear / (a.clear - b.clear);
            let mut course = Course::between((a.x, a.y), (b.x, b.y));
            course.length = 0.0;
            Vertex::new(
                (mix(a.x, b.x, q), mix(a.y, b.y, q)),
                course,
                0.0,
                0.0,
                self.view.scale,
            )
        };
        match (a.clear > 0.0, b.clear > 0.0) {
            (true, true) => self.draw(&b),
            (true, false) => {
                let end = crossing();
                self.square(&end);
                self.held = 0;
            }
            (false, true) => {
                self.begin(&crossing());
                self.draw(&b);
            }
            (false, false) => {}
        }
    }

    fn begin(&mut self, v: &Vertex) {
        let span = self.line.reach.span(v.x);
        if span != self.span {
            self.lift();
            self.span = span;
        }
        self.held = 0;
        self.square(v);
    }

    /// Continue the strip to `v`. Colour spans meet on a shared vertical edge.
    fn draw(&mut self, v: &Vertex) {
        if self.line.reach.span(v.x) == self.span {
            let k = v.reach * self.side / self.view.scale;
            self.place(v, v.x - v.ty * k, v.y + v.tx * k);
        } else {
            self.square(v);
            self.begin(v);
        }
    }

    /// Put `v` on both edges of the strip, one above the other.
    fn square(&mut self, v: &Vertex) {
        for _ in 0..2 {
            self.place(v, v.x, v.y + v.reach * self.side / (self.view.scale * v.tx));
        }
    }

    fn place(&mut self, v: &Vertex, x: f32, y: f32) {
        let c = Corner {
            x,
            y,
            across: v.reach * self.side,
            ink: v.ink,
        };
        self.side = -self.side;
        if self.held < 2 {
            self.tail[self.held] = c;
            self.held += 1;
            return;
        }
        let [a, b] = self.tail;
        self.tail = [b, c];
        // Bends make the strip swell and pinch. Scaling the ink by the square of how much this
        // triangle did so keeps the line at its width, while the shared `across` keeps it unbroken.
        let (dx, dy) = (c.x - a.x, c.y - a.y);
        let height = (dx * (b.y - a.y) - dy * (b.x - a.x)) * self.view.scale;
        let height = height * height;
        let base = dx * dx + dy * dy;
        if height < 0.01 * base {
            return;
        }
        let across = 0.5 * (a.across + c.across) - b.across;
        let ink = across * across * base / height;
        if self.path.is_none() {
            (self.from, self.to) = (a.x, a.x);
        }
        self.from = self.from.min(b.x).min(c.x);
        self.to = self.to.max(b.x).max(c.x);
        let at = |k: &Corner| point(px(k.x), px(k.y));
        let st = |k: &Corner| point(k.across, k.ink * ink);
        self.path
            .get_or_insert_with(|| Path::new(at(&a)))
            .push_triangle((at(&a), at(&b), at(&c)), (st(&a), st(&b), st(&c)));
    }

    /// Paint what has been collected.
    fn lift(&mut self) {
        if let Some(path) = self.path.take() {
            let Placed {
                reach, heat, alpha, ..
            } = *self.line;
            let fading = 1.0 / (reach.end - reach.full());
            let stop = |x: f32| {
                let d = x - reach.cx;
                let left = ((reach.end - d.abs()) * fading).clamp(0.0, 1.0);
                self.view.hues.at(d / reach.half, heat, alpha * left)
            };
            let color = linear_gradient(
                90.0,
                linear_color_stop(stop(self.from), 0.0),
                linear_color_stop(stop(self.to), 1.0),
            );
            self.window.paint_path(path, color);
        }
    }
}

/// Screen geometry and colours shared by every line.
struct View {
    hues: Hues,
    /// Bounds given to every layer; see [`paint_ridge_visualizer`].
    spot: Bounds<Pixels>,
    ox: f32,
    w: f32,
    cx: f32,
    half: f32,
    front_y: f32,
    vanish_y: f32,
    relief: f32,
    columns: usize,
    step: f32,
    per_step: f32,
    per_edge: f32,
    scale: f32,
}

impl View {
    fn column(&self, j: usize) -> f32 {
        self.ox + j as f32 * self.step
    }

    /// Columns from `a` up to and including `b`.
    fn between(&self, a: f32, b: f32) -> Range<usize> {
        let end = self.columns + 1;
        let from = (((a - self.ox) * self.per_step).ceil().max(0.0) as usize).min(end);
        let to = ((b - self.ox) * self.per_step + 1.0).max(0.0) as usize;
        from..to.clamp(from, end)
    }

    /// Fades the section out before it reaches the sides of the box.
    fn veil(&self, x: f32) -> f32 {
        smooth((x - self.ox).min(self.ox + self.w - x) * self.per_edge)
    }
}

/// The cut face under the live line: light by elevation, engraved with one stem every few columns.
fn paint_section(window: &mut Window, view: &View, line: &Placed, horizon: &mut Horizon) {
    const FACET: usize = 3;
    const STRIP: usize = 4 * FACET;
    for (a, b) in line.points().zip(line.points().skip(1)) {
        horizon.take(view, a, Course::between(a, b).slope, view.between(a.0, b.0));
    }
    let line = &horizon.line[..=view.columns];
    let base = view.front_y;
    let top = line.iter().copied().fold(base, f32::min);
    if base - top < 2.0 {
        return;
    }
    let last = line.len() - 1;
    let strength = 0.13 + 0.70 * view.hues.ignite;
    let u = |j: usize| (view.column(j) - view.cx) / view.half;
    window.paint_layer(view.spot, |window| {
        for from in (0..last).step_by(STRIP) {
            let to = (from + STRIP).min(last);
            let mut path = Path::new(point(px(view.column(from)), px(base)));
            let mut crest = base;
            for j in (from..to).step_by(FACET) {
                let k = (j + FACET).min(to);
                let corner = |j: usize, y: f32| point(px(view.column(j)), px(y));
                let (a, b) = ((line[j] + 1.0).min(base), (line[k] + 1.0).min(base));
                crest = crest.min(a).min(b);
                let solid = point(0.0, 1.0);
                path.push_triangle(
                    (corner(j, a), corner(j, base), corner(k, base)),
                    (solid, solid, solid),
                );
                path.push_triangle(
                    (corner(j, a), corner(k, base), corner(k, b)),
                    (solid, solid, solid),
                );
            }
            let mid = (from + to) / 2;
            let light =
                strength * ((base - crest) / view.relief).min(1.4) * view.veil(view.column(mid));
            window.paint_path(path, fade_down(view.hues.at(u(mid), 0.0, light)));
        }
        let every = (9.0 / view.step).round().max(1.0) as usize;
        for j in ((last / 2) % every..=last).step_by(every) {
            let y = line[j] + 4.0;
            let tall = base - y;
            if tall > 2.0 {
                let x = view.column(j);
                let light = (0.08 + 0.42 * (tall / view.relief).min(1.0)) * view.veil(x);
                let stem = Bounds::new(point(px(x - 0.5), px(y)), size(px(1.0), px(tall)));
                window.paint_quad(fill(stem, fade_down(view.hues.at(u(j), 0.0, light))));
            }
        }
    });
}

/// One line laid out on screen, narrowed to the part inside the box.
struct Placed<'a> {
    /// Points between `start` and `end`, still in line space.
    inner: &'a [(f32, f32)],
    start: (f32, f32),
    end: (f32, f32),
    base_y: f32,
    relief: f32,
    reach: Reach,
    /// Stroke width on a tall crest's flank, device pixels.
    body: f32,
    alpha: f32,
    heat: f32,
    /// Distance the line keeps from the ridge in front of it.
    halo: f32,
    /// Distance over which it thins out while closing in on that ridge.
    soft: f32,
}

impl<'a> Placed<'a> {
    /// Lay out a line `depth` rows back; `None` once it is lost in the distance.
    fn new(view: &View, line: &'a Line, depth: f32) -> Option<Self> {
        let far = depth / ROWS as f32;
        let near = (1.0 - far).max(0.0);
        let s = 1.0 / (1.0 + RECESSION * far);
        let fade = 1.0 - smooth((far - 0.70) / 0.30);
        let bold = 1.0 + 0.75 * near * near + 0.7 * line.heat * near;
        let width = bold * (0.55 + 0.45 * fade) * view.scale;
        // Lines too thin to draw keep the hairline and lose strength instead.
        let body = width.max(HAIRLINE / SLIMMEST);
        let alpha = (0.30 + 0.66 * near * near + 0.2 * line.heat) * fade * width / body;
        if alpha < 0.03 {
            return None;
        }

        let half = view.half * s;
        let reach = Reach {
            cx: view.cx,
            half,
            end: half.min(view.w * 0.49),
        };
        let (left, right) = (view.cx - reach.end, view.cx + reach.end);
        let mut placed = Self {
            inner: &[],
            start: (left, 0.0),
            end: (right, 0.0),
            base_y: mix(view.vanish_y, view.front_y, s),
            relief: view.relief * s,
            reach,
            body,
            alpha,
            heat: line.heat,
            halo: 1.2 + 2.8 * s,
            soft: 9.0 * s,
        };
        let first = line
            .points
            .partition_point(|p| placed.at(p).0 < left)
            .max(1)
            - 1;
        let last = line.points.partition_point(|p| placed.at(p).0 <= right) + 1;
        let [start, inner @ .., end] = &line.points[first..last.min(line.points.len())] else {
            return None;
        };
        let clip = |p: &(f32, f32), inwards: &(f32, f32)| {
            let (p, q) = (placed.at(p), placed.at(inwards));
            let x = p.0.clamp(left, right);
            (x, mix(p.1, q.1, ((x - p.0) / (q.0 - p.0)).clamp(0.0, 1.0)))
        };
        let from = clip(start, inner.first().unwrap_or(end));
        let to = clip(end, inner.last().unwrap_or(start));
        (placed.inner, placed.start, placed.end) = (inner, from, to);
        Some(placed)
    }

    fn at(&self, p: &(f32, f32)) -> (f32, f32) {
        (
            self.reach.cx + p.0 * self.reach.half,
            self.base_y - p.1 * self.relief,
        )
    }

    /// Screen points from left to right.
    fn points(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        let inner = self.inner.iter().map(|p| self.at(p));
        std::iter::once(self.start)
            .chain(inner)
            .chain(std::iter::once(self.end))
    }

    /// The stroke at `(x, y)`, `clear` below the edge of the ridge in front.
    fn vertex(&self, (x, y): (f32, f32), clear: f32, course: Course, scale: f32) -> Vertex {
        let lift = (0.5 * (self.base_y - y) / self.relief).min(0.5);
        let width = self.body * (SLIMMEST + lift) * smooth(clear / self.soft);
        Vertex::new((x, y), course, clear, width, scale)
    }
}

/// Floating horizon by screen column: the highest point drawn so far, and the line being drawn.
struct Horizon {
    floor: [f32; MAX_COLUMNS + 1],
    line: [f32; MAX_COLUMNS + 1],
}

impl Horizon {
    /// Take up a segment of the line that leaves `a` with `slope`. Returns the least and the most
    /// room it has below the ridge in front.
    fn take(&mut self, view: &View, a: (f32, f32), slope: f32, under: Range<usize>) -> (f32, f32) {
        let mut y = a.1 + slope * (view.column(under.start) - a.0);
        let (mut least, mut most) = (f32::INFINITY, f32::NEG_INFINITY);
        for (line, floor) in self.line[under.clone()].iter_mut().zip(&self.floor[under]) {
            *line = y;
            least = least.min(floor - y);
            most = most.max(floor - y);
            y += slope * view.step;
        }
        (least, most)
    }

    /// Height of the ridge in front at `x`.
    fn floor_at(&self, view: &View, x: f32) -> f32 {
        let f = ((x - view.ox) * view.per_step).clamp(0.0, view.columns as f32 - 0.001);
        let j = f as usize;
        mix(self.floor[j], self.floor[j + 1], f - j as f32)
    }

    /// The line has been drawn and now hides what lies behind it.
    fn rise(&mut self, columns: Range<usize>) {
        for (floor, line) in self.floor[columns.clone()]
            .iter_mut()
            .zip(&self.line[columns])
        {
            *floor = floor.min(*line);
        }
    }
}

/// Draw the parts of a line that show above the ridges in front of it.
fn paint_line(window: &mut Window, view: &View, line: &Placed, horizon: &mut Horizon) {
    let mut ahead = line.points();
    let (Some(mut a), Some(mut b)) = (ahead.next(), ahead.next()) else {
        return;
    };
    let clear = |horizon: &Horizon, (x, y): (f32, f32)| horizon.floor_at(view, x) - line.halo - y;
    window.paint_layer(view.spot, |window| {
        let mut pen = Pen::new(window, view, line);
        let mut course = Course::between(a, b);
        let mut a_clear = clear(horizon, a);
        pen.follow(line.vertex(a, a_clear, course, view.scale));
        loop {
            let c = ahead.next();
            let next = c.map_or(course, |c| Course::between(b, c));
            let b_clear = clear(horizon, b);
            let ends = a_clear.min(b_clear);
            let under = view.between(a.0, b.0);
            let (least, most) = horizon.take(view, a, course.slope, under.clone());
            // The ends speak for the whole segment unless the ridge in front crosses it.
            let covered = least - line.halo < line.soft && least - line.halo < ends - 1.0;
            let opened = most > line.halo && ends <= 0.0;
            if covered || opened {
                for j in under {
                    let y = horizon.line[j];
                    let clear = horizon.floor[j] - line.halo - y;
                    pen.follow(line.vertex((view.column(j), y), clear, course, view.scale));
                }
            }
            pen.follow(line.vertex(b, b_clear, course.through(&next), view.scale));
            let Some(c) = c else {
                break;
            };
            (a, b, a_clear, course) = (b, c, b_clear, next);
        }
        pen.lift();
    });
}

/// GPUI gives every uninterrupted run of paths its own full-window pass, and a run ends wherever
/// the draw order of any other element falls in between. Overlapping lines need ascending orders,
/// so the drawing first claims [`HEADROOM`] of them: that lifts all lines above the orders found
/// elsewhere in the window, and the whole landscape takes a single pass. Layer bounds only decide
/// order, and small ones are cheap to insert, hence [`View::spot`].
pub fn paint_ridge_visualizer(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    memory: &RidgeMemory,
    frame: &VectorVizFrame,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 64.0, 64.0) else {
        return;
    };
    let columns = ((w / 5.0) as usize).clamp(24, MAX_COLUMNS);
    let step = w / columns as f32;
    let cx = ox + w * 0.5;
    let view = View {
        hues: Hues::new(clamp01(frame.atmosphere_t), clamp01(frame.glass_t)),
        spot: Bounds::new(point(px(cx), px(oy + h * 0.5)), size(px(1.0), px(1.0))),
        ox,
        w,
        cx,
        half: w * 0.60,
        front_y: oy + h * 0.885,
        vanish_y: oy - h * 0.10,
        relief: h * 0.50,
        columns,
        step,
        per_step: 1.0 / step,
        per_edge: 10.0 / w,
        scale: window.scale_factor().max(0.5),
    };
    let mut horizon = Horizon {
        floor: [oy + h * 8.0; MAX_COLUMNS + 1],
        line: [view.front_y; MAX_COLUMNS + 1],
    };

    window.paint_layer(bounds, |_| {});
    for _ in 0..HEADROOM {
        window.paint_layer(view.spot, |_| {});
    }
    for r in 0..=ROWS {
        let (line, depth) = memory.line(r);
        let Some(line) = Placed::new(&view, line, depth) else {
            break;
        };
        if r == 0 {
            paint_section(window, &view, &line, &mut horizon);
        }
        paint_line(window, &view, &line, &mut horizon);
        horizon.rise(view.between(line.start.0, line.end.0));
    }
    // Whatever is painted over the instrument later has to land above its lines.
    window.paint_layer(bounds, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 120.0;

    fn music(beat: f32) -> AudioMetrics {
        AudioMetrics {
            sub_bass: 0.8,
            treble: 0.5,
            beat_pulse: beat,
            bands: std::array::from_fn(|i| 0.8 - 0.006 * i as f32),
            ..Default::default()
        }
    }

    fn play(memory: &mut RidgeMemory, seconds: f32, beat: f32) {
        for _ in 0..(seconds / FRAME) as usize {
            memory.step(&music(beat), FRAME, true);
        }
    }

    #[test]
    fn lines_glide_back_without_stepping() {
        let mut memory = RidgeMemory::default();
        play(&mut memory, 2.0, 0.0);
        let depth_of = |memory: &RidgeMemory, i: usize| {
            ((i + ROWS - memory.newest) % ROWS) as f32 + memory.phase
        };
        for _ in 0..240 {
            let before: Vec<f32> = (0..ROWS).map(|i| depth_of(&memory, i)).collect();
            memory.step(&music(0.0), FRAME, true);
            for (i, before) in before.into_iter().enumerate() {
                let after = depth_of(&memory, i);
                let moved = after - before;
                let recycled = before > ROWS as f32 - 1.0 && after < 1.0;
                assert!(
                    recycled || (0.0..0.2).contains(&moved),
                    "line {i} jumped {moved} rows"
                );
            }
        }
    }

    #[test]
    fn a_beat_rolls_back_through_the_lines() {
        let mut memory = RidgeMemory::default();
        play(&mut memory, 1.0, 0.0);
        play(&mut memory, 0.05, 1.0);
        let mut last = 0.0;
        for _ in 0..3 {
            play(&mut memory, 0.4, 0.0);
            let (line, depth) = (1..=ROWS)
                .map(|r| memory.line(r))
                .max_by(|a, b| a.0.heat.total_cmp(&b.0.heat))
                .unwrap();
            assert!(line.heat > 0.8, "the beat was not recorded: {}", line.heat);
            assert!(
                (depth - last - 0.4 / ROW_SEC).abs() < 1.5,
                "{last} -> {depth}"
            );
            last = depth;
        }
    }

    #[test]
    fn a_pause_settles_into_the_same_landscape_every_time() {
        let mut memory = RidgeMemory::default();
        assert!(
            !memory.step(&music(1.0), FRAME, false),
            "nothing moves before the first note"
        );
        play(&mut memory, 1.37, 1.0);
        let frames = (0..1200)
            .take_while(|_| memory.step(&music(1.0), FRAME, false))
            .count();
        assert!((60..720).contains(&frames), "settled after {frames} frames");
        for r in 0..=ROWS {
            let (line, depth) = memory.line(r);
            let dunes = dunes_at(depth);
            for (height, ear) in line.height.iter().zip(&memory.ears) {
                assert!((height - ear.rest(&dunes)).abs() < 0.004);
            }
        }
        assert!(
            !memory.step(&music(1.0), FRAME, false),
            "a settled picture asks for no more frames"
        );
    }

    #[test]
    fn poisoned_input_never_reaches_the_lines() {
        let nan = AudioMetrics {
            sub_bass: f32::NAN,
            treble: f32::INFINITY,
            beat_pulse: f32::NAN,
            bands: std::array::from_fn(|i| [f32::NAN, f32::INFINITY, -7.0, 0.6][i % 4]),
            ..Default::default()
        };
        let mut memory = RidgeMemory::default();
        for dt in [FRAME, f32::NAN, -1.0, 9.0, 0.0, FRAME] {
            memory.step(&nan, dt, true);
        }
        for r in 0..=ROWS {
            let (line, depth) = memory.line(r);
            assert!(depth.is_finite() && line.heat.is_finite());
            assert!(line
                .points
                .iter()
                .all(|p| p.0.is_finite() && (0.0..4.0).contains(&p.1)));
        }
    }

    #[test]
    fn points_cover_the_whole_line_from_left_to_right() {
        let mut memory = RidgeMemory::default();
        play(&mut memory, 2.0, 1.0);
        for r in 0..=ROWS {
            let points = &memory.line(r).0.points;
            assert_eq!((points[0].0, points[points.len() - 1].0), (-1.0, 1.0));
            assert!(
                points.windows(2).all(|p| p[0].0 < p[1].0),
                "line {r} folds back"
            );
        }
    }
}
