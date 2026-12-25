//! `Grille`: a perforated loudspeaker panel with sound travelling through it. Every hole hears the
//! centre a little later the farther out it sits, so distance is time since the sound; direction is
//! pitch, bass running along the panel and treble across it.

use crate::canvas::{circle_bounds, clamp01, lerp_rgba_raw, valid_bounds};
use crate::vector_viz::VectorVizFrame;
use gpui::{fill, px, rgb, Bounds, Corners, Hsla, Pixels, Rgba, Window};
use std::cell::RefCell;
use std::f32::consts::TAU;
use zeflux_core::AudioMetrics;

/// Pitch groups across a quarter turn, low to high.
const TONES: usize = 16;
/// Seconds a wavefront needs to reach the far end of the panel.
const TRAVEL_SEC: f32 = 1.25;
/// Recorded moments; together they outlast `TRAVEL_SEC`.
const SLOTS: usize = 128;
const SLOT_SEC: f32 = 1.0 / 96.0;
/// Radial resolution of the wave field the holes read from.
const RADII: usize = 96;
/// Time constant with which the source falls silent once playback stops.
const HUSH_SEC: f32 = 0.10;

/// What the centre of the panel sounds like at one instant.
#[derive(Clone, Copy)]
struct Moment {
    tone: [f32; TONES],
    beat: f32,
}

const SILENCE: Moment = Moment {
    tone: [0.0; TONES],
    beat: 0.0,
};

impl Moment {
    fn towards(&self, other: &Self, t: f32) -> Self {
        Self {
            tone: std::array::from_fn(|k| self.tone[k] + (other.tone[k] - self.tone[k]) * t),
            beat: self.beat + (other.beat - self.beat) * t,
        }
    }
}

/// One perforation, relative to the centre of the panel.
#[derive(Clone, Copy)]
struct Hole {
    x: f32,
    y: f32,
    /// Direction a passing wave pushes it.
    dx: f32,
    dy: f32,
    /// Position in the wave field, `0.0..RADII - 1`.
    radius: f32,
    /// Position among the tones, `0.0..TONES - 1`.
    tone: f32,
    /// Share of the full hole size left near the rim.
    size: f32,
    /// Engraved ripple shown at rest, `-1.0..=1.0`.
    relief: f32,
}

/// Hole layout for one panel size.
#[derive(Default)]
struct Panel {
    width: f32,
    height: f32,
    pitch: f32,
    holes: Vec<Hole>,
}

/// Temporal memory of the `Grille` instrument carried between frames.
pub struct GrilleMemory {
    now: Moment,
    /// Ring of moments one slot apart, `newest` first when read backwards.
    past: [Moment; SLOTS],
    newest: usize,
    /// Slots elapsed since `newest` was recorded, `0.0..1.0`.
    phase: f32,
    /// Slow average per tone; waves measure what rises above it.
    bed: [f32; TONES],
    /// Seconds since the source fell silent; infinite once its last wave has left the panel.
    silent_for: f32,
    /// `1.0` once the panel shows its resting relief.
    calm: f32,
    panel: RefCell<Panel>,
}

impl Default for GrilleMemory {
    fn default() -> Self {
        Self {
            now: SILENCE,
            past: [SILENCE; SLOTS],
            newest: 0,
            phase: 0.0,
            bed: [0.0; TONES],
            silent_for: f32::INFINITY,
            calm: 1.0,
            panel: RefCell::default(),
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl GrilleMemory {
    /// Advance by `dt_sec`; returns `true` while the picture is still changing on its own.
    pub(crate) fn step(&mut self, metrics: &AudioMetrics, dt_sec: f32, live: bool) -> bool {
        let dt = if dt_sec.is_finite() {
            dt_sec.clamp(0.0, 0.25)
        } else {
            0.0
        };
        if live {
            self.silent_for = 0.0;
            self.calm *= (-dt / 0.35).exp();
            let now = self.listen(metrics, dt);
            self.record(now, dt);
        } else if self.silent_for.is_finite() {
            self.silent_for += dt;
            self.calm = 1.0 - (1.0 - self.calm) * (-dt / 0.35).exp();
            let faded = self.now.towards(&SILENCE, 1.0 - (-dt / HUSH_SEC).exp());
            self.record(faded, dt);
            // The source fades out, then its last wave still has to leave the panel.
            if self.silent_for > TRAVEL_SEC + 7.0 * HUSH_SEC {
                self.now = SILENCE;
                self.past = [SILENCE; SLOTS];
                self.calm = 1.0;
                self.silent_for = f32::INFINITY;
            }
        }
        self.silent_for.is_finite()
    }

    fn listen(&mut self, metrics: &AudioMetrics, dt: f32) -> Moment {
        let drift = 1.0 - (-dt / 2.5).exp();
        let mut now = SILENCE;
        for ((slot, bed), group) in now
            .tone
            .iter_mut()
            .zip(&mut self.bed)
            .zip(metrics.bands.as_chunks::<{ 64 / TONES }>().0)
        {
            let level = group.iter().map(|b| clamp01(*b)).sum::<f32>() / group.len() as f32;
            *bed += (level - *bed) * drift;
            let sill = 0.05 + 0.55 * *bed;
            let lifted = ((level - sill) / (0.80 - sill)).clamp(0.0, 1.0);
            *slot = lifted * lifted.sqrt();
        }
        let beat = clamp01(metrics.beat_pulse);
        now.beat = beat * beat;
        now
    }

    /// Store every slot boundary passed on the way from the previous moment to `now`.
    fn record(&mut self, now: Moment, dt: f32) {
        let slots = dt / SLOT_SEC;
        let end = self.phase + slots;
        for boundary in 1..=end as usize {
            self.newest = (self.newest + 1) % SLOTS;
            self.past[self.newest] = self
                .now
                .towards(&now, (boundary as f32 - self.phase) / slots);
        }
        self.phase = end.fract();
        self.now = now;
    }

    /// The moment heard `age` slots ago.
    fn heard(&self, age: f32) -> Moment {
        let at = |back: usize| &self.past[(self.newest + SLOTS - back.min(SLOTS - 1)) % SLOTS];
        if age < self.phase {
            return self.now.towards(at(0), age / self.phase);
        }
        let back = age - self.phase;
        at(back as usize).towards(at(back as usize + 1), back.fract())
    }
}

impl Panel {
    /// Concentric rings with four-fold symmetry, alternate rings staggered by half a step, cropped
    /// to a wide rounded panel whose rim holes shrink away.
    fn lay_out(&mut self, w: f32, h: f32) {
        if self.width == w && self.height == h {
            return;
        }
        let half_w = w * 0.5 - (w * 0.03).max(8.0);
        let half_h = (h * 0.5 - (h * 0.05).max(8.0)).min(half_w);
        let pitch = (w * h / 4300.0).sqrt().clamp(8.0, 19.0);
        (self.width, self.height, self.pitch) = (w, h, pitch);
        self.holes.clear();
        self.holes.push(Hole {
            x: 0.0,
            y: 0.0,
            dx: 0.0,
            dy: 0.0,
            radius: 0.0,
            tone: 0.0,
            size: 1.0,
            relief: 1.0,
        });
        for ring in 1..=(half_w / pitch) as usize {
            let r = ring as f32 * pitch;
            let count = 4 * (1.5 * ring as f32).round() as usize;
            let snug = (TAU * r / (count as f32 * pitch)).min(1.0);
            let relief = (r / half_h * TAU * 1.5).cos() * (1.0 - r / half_w);
            for i in 0..count {
                let turn = (i as f32 + 0.5 * (ring % 2) as f32) / count as f32;
                let (dy, dx) = (turn * TAU).sin_cos();
                let (x, y) = (dx * r, dy * r);
                let beyond = (x.abs() - (half_w - half_h)).max(0.0);
                let inside = half_h - (beyond * beyond + y * y).sqrt();
                if inside > pitch * 0.5 {
                    self.holes.push(Hole {
                        x,
                        y,
                        dx,
                        dy,
                        radius: (r / half_w * (RADII - 1) as f32).min(RADII as f32 - 1.001),
                        tone: (dy * dy * (TONES - 1) as f32).min(TONES as f32 - 1.001),
                        size: snug * (0.34 + 0.66 * smooth(inside / (pitch * 5.0))),
                        relief,
                    });
                }
            }
        }
    }
}

/// Steps from a hole at rest to a fully lit one.
const LEVELS: usize = 32;

/// Colour of a hole by tone and energy: neutral until sound arrives.
fn ramp(atm: f32, glass: f32) -> [[Hsla; LEVELS]; TONES] {
    let white = rgb(0xffffff);
    let quiet = lerp_rgba_raw(rgb(0x161514), rgb(0xf7f5f2), atm);
    let quiet_alpha = 0.24 - 0.06 * atm + 0.10 * glass;
    let tint = |hex: u32, lift: f32| {
        let hue = rgb(hex);
        lerp_rgba_raw(hue, lerp_rgba_raw(hue, white, lift + 0.12 * glass), atm)
    };
    let (low, mid, high) = (
        tint(0x0447ff, 0.14),
        tint(0xff3d8b, 0.04),
        tint(0xff4704, 0.06),
    );
    std::array::from_fn(|k| {
        let q = k as f32 / (TONES - 1) as f32 * 2.0;
        let hue = if q < 1.0 {
            lerp_rgba_raw(low, mid, q)
        } else {
            lerp_rgba_raw(mid, high, q - 1.0)
        };
        std::array::from_fn(|i| {
            let energy = i as f32 / (LEVELS - 1) as f32;
            let mut color = lerp_rgba_raw(quiet, hue, smooth(energy / 0.35));
            color.a = quiet_alpha + (0.96 - quiet_alpha) * smooth(energy / 0.62);
            color.into()
        })
    })
}

pub fn paint_grille_visualizer(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    memory: &GrilleMemory,
    frame: &VectorVizFrame,
) {
    let Some((ox, oy, w, h)) = valid_bounds(bounds, 64.0, 64.0) else {
        return;
    };
    let atm = clamp01(frame.atmosphere_t);
    let glass = clamp01(frame.glass_t);
    let ramp = ramp(atm, glass);
    let crest = lerp_rgba_raw(rgb(0x161514), rgb(0xffffff), atm);
    let bloom = 0.13 * atm * (1.0 - 0.4 * glass);

    // Waves lose strength on their way out; the beat carries farther than the tones.
    let mut field = [SILENCE; RADII];
    for (i, moment) in field.iter_mut().enumerate() {
        let way = i as f32 / (RADII - 1) as f32;
        *moment = memory.heard(way * TRAVEL_SEC / SLOT_SEC);
        moment.beat *= 1.0 - 0.40 * way;
        for tone in &mut moment.tone {
            *tone *= 1.0 - 0.55 * way;
        }
    }

    let mut panel = memory.panel.borrow_mut();
    panel.lay_out(w, h);
    let (cx, cy) = (ox + w * 0.5, oy + h * 0.5);
    let pitch = panel.pitch;
    let calm = clamp01(memory.calm);
    window.paint_layer(bounds, |window| {
        let mut dot = |x: f32, y: f32, r: f32, color: Hsla| {
            window
                .paint_quad(fill(circle_bounds(x, y, r), color).corner_radii(Corners::all(px(r))));
        };
        for hole in &panel.holes {
            let (i, k) = (hole.radius as usize, hole.tone as usize);
            let (out, up) = (hole.radius - i as f32, hole.tone - k as f32);
            let (near, far) = (&field[i], &field[i + 1]);
            let inner = near.tone[k] + (near.tone[k + 1] - near.tone[k]) * up;
            let outer = far.tone[k] + (far.tone[k + 1] - far.tone[k]) * up;
            let tone = inner + (outer - inner) * out;
            let beat = near.beat + (far.beat - near.beat) * out;
            let energy = (tone * 0.80 + beat * 0.75).min(1.0);

            let r = pitch * hole.size * (0.15 + 0.05 * calm * hole.relief + 0.31 * energy);
            let push = pitch * (0.42 * beat + 0.12 * tone);
            let (x, y) = (cx + hole.x + hole.dx * push, cy + hole.y + hole.dy * push);
            let mut color =
                ramp[(hole.tone + 0.5) as usize][(energy * (LEVELS - 1) as f32 + 0.5) as usize];
            if beat > 0.30 {
                let lit = Rgba::from(color);
                let mut hot = lerp_rgba_raw(lit, crest, (beat - 0.30) * 0.75);
                hot.a = lit.a;
                color = hot.into();
            }
            if bloom > 0.0 && energy > 0.45 {
                let mut halo = color;
                halo.a = bloom * (energy - 0.45) * 1.8;
                dot(x, y, r * 2.1, halo);
            }
            dot(x, y, r, color);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn music(beat: f32) -> AudioMetrics {
        AudioMetrics {
            beat_pulse: beat,
            bands: [0.7 * beat; 64],
            ..Default::default()
        }
    }

    /// One second of beats at 0.0, 0.4 and 0.8 s, played at `fps`.
    fn played(fps: usize) -> GrilleMemory {
        let mut memory = GrilleMemory::default();
        for frame in 1..=fps {
            let since = (frame % (fps * 2 / 5)) as f32 / fps as f32;
            memory.step(&music((-since / 0.18).exp()), 1.0 / fps as f32, true);
        }
        memory
    }

    fn slots(seconds: f32) -> f32 {
        seconds / SLOT_SEC
    }

    #[test]
    fn waves_look_the_same_at_any_frame_rate() {
        let (slow, fast) = (played(30), played(120));
        // The slower clock cannot place an onset within its own frame, so skip each wavefront.
        let fronts = [0.2, 0.6, 1.0].map(slots);
        for age in 0..120 {
            let age = age as f32;
            if fronts.iter().any(|front| (age - front).abs() < slots(0.05)) {
                continue;
            }
            let (a, b) = (slow.heard(age).beat, fast.heard(age).beat);
            assert!((a - b).abs() < 0.15, "age {age}: {a} vs {b}");
        }
    }

    #[test]
    fn a_beat_travels_outwards_at_constant_speed() {
        let mut memory = GrilleMemory::default();
        let dt = 1.0 / 60.0;
        memory.step(&music(1.0), dt, true);
        for elapsed in 1..=60 {
            memory.step(&music(0.0), dt, true);
            let crest = (0..SLOTS - 1)
                .max_by(|a, b| {
                    memory
                        .heard(*a as f32)
                        .beat
                        .total_cmp(&memory.heard(*b as f32).beat)
                })
                .unwrap() as f32;
            assert!(
                (crest - slots(elapsed as f32 * dt)).abs() <= 2.0,
                "frame {elapsed}: crest at {crest}"
            );
        }
    }

    #[test]
    fn the_last_wave_leaves_the_panel_before_it_rests() {
        let mut memory = played(60);
        let mut frames = 0;
        while memory.step(&music(1.0), 1.0 / 60.0, false) {
            frames += 1;
            assert!(frames < 240, "never came to rest");
        }
        assert!(
            frames as f32 / 60.0 > TRAVEL_SEC,
            "cut off after {frames} frames"
        );
        assert!((0..SLOTS).all(|age| memory.heard(age as f32).beat == 0.0));
        assert!(
            !memory.step(&music(1.0), 1.0 / 60.0, false),
            "a resting panel asks for no more frames"
        );
    }

    #[test]
    fn poisoned_input_never_reaches_the_waves() {
        let nan = AudioMetrics {
            beat_pulse: f32::NAN,
            bands: std::array::from_fn(|i| [f32::NAN, f32::INFINITY, -7.0, 0.6][i % 4]),
            ..Default::default()
        };
        let mut memory = GrilleMemory::default();
        for dt in [0.016, f32::NAN, -1.0, 9.0, 0.0, 0.016] {
            memory.step(&nan, dt, true);
        }
        for age in 0..SLOTS {
            let moment = memory.heard(age as f32);
            assert!((0.0..=1.0).contains(&moment.beat));
            assert!(moment.tone.iter().all(|tone| (0.0..=1.0).contains(tone)));
        }
    }

    #[test]
    fn swollen_holes_stay_inside_the_box() {
        for (w, h) in [
            (64.0, 64.0),
            (640.0, 360.0),
            (300.0, 900.0),
            (1600.0, 860.0),
        ] {
            let mut panel = Panel::default();
            panel.lay_out(w, h);
            assert!(!panel.holes.is_empty());
            for hole in &panel.holes {
                let swell = panel.pitch * (0.51 * hole.size + 0.54);
                assert!(
                    hole.x.abs() + swell <= w * 0.5 && hole.y.abs() + swell <= h * 0.5,
                    "{w}x{h}"
                );
            }
        }
    }
}
