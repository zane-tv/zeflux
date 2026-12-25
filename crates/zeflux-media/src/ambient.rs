//! Real-time Lock-Free Procedural Ambient Soundscape Synthesizer.
//!
//! Generates three organic ambient textures directly inside the RT audio thread
//! with ZERO heap allocations, ZERO mutexes, and ZERO external audio assets:
//! - **Vinyl Crackle**: Poisson impulse dust pops + bandpass surface grain + 22 Hz turntable rumble
//! - **Warm Rain**: Stereo-decorrelated Voss-McCartney pink noise + dual-band LFO rain & mist + soft droplets
//! - **Brown Noise**: Leaky Brownian integrator + 180 Hz warm low-pass + 0.07 Hz breathing LFO

use crate::dsp::{madd_f32 as madd, DSP_BLOCK_FRAMES};
use std::f32::consts::TAU;

/// Element-wise arithmetic on four lanes; fixed-size arrays let the compiler keep each group in one register.
#[inline(always)]
fn lanes(f: impl FnMut(usize) -> f32) -> [f32; 4] {
    std::array::from_fn(f)
}

/// Limit to `[-1.0, 1.0]`. `clamp` compiles to two compare/select pairs where this is two instructions.
#[inline(always)]
#[allow(clippy::manual_clamp)]
fn unit_clamp(x: f32) -> f32 {
    x.max(-1.0).min(1.0)
}

/// `tanh(x)` within `6e-5` for `|x| <= 0.98`, the largest sum the three layer gains allow.
#[inline(always)]
fn soft_saturate(x: f32) -> f32 {
    let u = x * x;
    let p = madd(u, -0.027_295_124, 0.119_720_97);
    let p = madd(u, p, -0.330_900_22);
    let p = madd(u, p, 0.999_928_9);
    x * p
}

/// Ultra-fast stack-allocated xorshift64* PRNG for RT audio synthesis.
#[derive(Clone, Copy, Debug)]
struct FastRng {
    state: u64,
}

impl FastRng {
    const fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform float in `[0.0, 1.0)`.
    #[inline]
    fn next_unit(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    /// Frames until the next event of a Poisson process averaging one event per `mean_frames`.
    fn next_wait(&mut self, mean_frames: f32) -> usize {
        1 + (-(1.0 - self.next_unit()).ln() * mean_frames) as usize
    }
}

/// One block of four-lane frames.
type LaneBlock = [[f32; 4]; DSP_BLOCK_FRAMES];

/// Sixteen decorrelated bipolar white-noise streams from parallel full-period 32-bit LCGs, dealt out as
/// four frames of four lanes per draw.
///
/// The float conversion keeps only the high bits, and a single multiply-add per draw keeps the
/// feedback path far shorter than an xorshift chain.
#[derive(Clone, Copy, Debug)]
struct WhiteNoise {
    state: [u32; 16],
}

impl WhiteNoise {
    fn new(rng: &mut FastRng) -> Self {
        Self {
            state: std::array::from_fn(|_| (rng.next_u64() >> 32) as u32),
        }
    }

    /// Fill at least the first `frames` of `block` with samples in `[-1.0, 1.0]`.
    #[inline]
    fn fill(&mut self, block: &mut LaneBlock, frames: usize) {
        let mut state = self.state;
        let draws = block.as_flattened_mut().as_chunks_mut::<16>().0;
        for draw in &mut draws[..frames.div_ceil(4)] {
            state = state.map(|s| s.wrapping_mul(0x93D7_65DD).wrapping_add(0x9E37_79B9));
            *draw = state.map(|s| s as i32 as f32 * (1.0 / 2_147_483_648.0));
        }
        self.state = state;
    }
}

/// Stereo 8-octave Voss-McCartney pink noise generator (zero-alloc, constant-time per sample).
#[derive(Clone, Copy, Debug)]
struct PinkNoise {
    rows: [[f32; 2]; 8],
    running_sum: [f32; 2],
    counter: u32,
}

impl PinkNoise {
    const fn new() -> Self {
        Self {
            rows: [[0.0; 2]; 8],
            running_sum: [0.0; 2],
            counter: 0,
        }
    }

    /// Next `[left, right]` frame from two white draws per channel, `[white_l, white_r, row_l, row_r]`.
    #[inline(always)]
    fn next_frame(&mut self, [white_l, white_r, row_l, row_r]: [f32; 4]) -> [f32; 2] {
        self.counter = self.counter.wrapping_add(1);
        let row = &mut self.rows[(self.counter.trailing_zeros() as usize).min(7)];
        let [sum_l, sum_r] = self.running_sum;
        self.running_sum = [sum_l + (row_l - row[0]), sum_r + (row_r - row[1])];
        *row = [row_l, row_r];
        [
            (self.running_sum[0] + white_l) * (1.0 / 9.0),
            (self.running_sum[1] + white_r) * (1.0 / 9.0),
        ]
    }
}

/// Four parallel 1-pole low-passes (`y = keep * y + gain * x`) for spectral shaping. Their inputs are
/// bounded noise that never settles to zero, so states stay finite and clear of subnormals.
#[derive(Clone, Copy, Debug)]
struct OnePoles {
    y: [f32; 4],
    keep: [f32; 4],
    gain: [f32; 4],
}

impl OnePoles {
    fn new(alpha: [f32; 4]) -> Self {
        Self {
            y: [0.0; 4],
            keep: alpha.map(|a| 1.0 - a),
            gain: alpha,
        }
    }

    #[inline(always)]
    fn next_frame(&mut self, x: [f32; 4]) -> [f32; 4] {
        self.y = lanes(|i| madd(self.keep[i], self.y[i], self.gain[i] * x[i]));
        self.y
    }

    /// Two consecutive frames from the same prior state, so the feedback path holds one multiply-add
    /// per pair instead of one per frame.
    #[inline(always)]
    fn next_pair(&mut self, x: [[f32; 4]; 2]) -> [[f32; 4]; 2] {
        let input = x.map(|x| lanes(|i| self.gain[i] * x[i]));
        let first = lanes(|i| madd(self.keep[i], self.y[i], input[0][i]));
        let ahead = lanes(|i| madd(self.keep[i], input[0][i], input[1][i]));
        self.y = lanes(|i| madd(self.keep[i] * self.keep[i], self.y[i], ahead[i]));
        [first, self.y]
    }
}

/// Two cascaded [`OnePoles`] stages turning white noise into band-limited layer material.
#[derive(Clone, Copy, Debug)]
struct BandShaper {
    first: OnePoles,
    second: OnePoles,
    /// The second stage is fed `direct * x + through * first(x)`: `1, -1` passes the high-passed
    /// residual and `0, 1` the low-passed signal.
    direct: [f32; 4],
    through: [f32; 4],
}

impl BandShaper {
    /// Shape `frames` in place after `source` colours each raw frame.
    #[inline(always)]
    fn shape(&mut self, frames: &mut [[f32; 4]], mut source: impl FnMut([f32; 4]) -> [f32; 4]) {
        let Self {
            mut first,
            mut second,
            direct,
            through,
        } = *self;
        let feed =
            |x: [f32; 4], low: [f32; 4]| lanes(|i| madd(direct[i], x[i], through[i] * low[i]));
        let (pairs, rest) = frames.as_chunks_mut::<2>();
        for pair in pairs {
            let x = [source(pair[0]), source(pair[1])];
            let low = first.next_pair(x);
            *pair = second.next_pair([feed(x[0], low[0]), feed(x[1], low[1])]);
        }
        for frame in rest {
            let x = source(*frame);
            *frame = second.next_frame(feed(x, first.next_frame(x)));
        }
        self.first = first;
        self.second = second;
    }
}

/// Smoothed layer level, gliding linearly across a block toward its 20ms one-pole trajectory.
#[derive(Clone, Copy, Debug)]
struct Glide {
    from: f32,
    step: f32,
    audible: bool,
}

impl Glide {
    /// Move `level` to where a one-pole smoother would be after `frames`, given `keep = decay^frames`.
    fn start(level: &mut f32, target: f32, keep: f32, frames: usize) -> Self {
        let from = *level;
        *level = madd(from - target, keep, target);
        Self {
            from,
            step: (*level - from) / frames as f32,
            audible: from.max(*level) >= 1e-5,
        }
    }

    /// Level at frame `n` of the block, scaled by the layer's mix `gain`.
    #[inline(always)]
    fn at(self, n: usize, gain: f32) -> f32 {
        madd((n as u32 + 1) as f32, self.step * gain, self.from * gain)
    }
}

/// Decaying `[pop_l, pop_r, drop_l, drop_r]` impulse envelopes with Poisson-distributed onsets.
#[derive(Clone, Debug)]
struct Bursts {
    /// Draws burst timing and amplitude only.
    rng: FastRng,
    sample_rate: f32,
    level: [f32; 4],
    /// Per lane, the fraction of `level` left after `n + 1` frames.
    decay: [[f32; DSP_BLOCK_FRAMES]; 4],
    /// Frames until each lane's next onset.
    wait: [usize; 4],
    /// Per lane, the envelope over the block being rendered.
    envelope: [[f32; DSP_BLOCK_FRAMES]; 4],
}

impl Bursts {
    /// Vinyl pops and rain drops per second and channel.
    const RATES: [f32; 4] = [14.0, 14.0, 26.0, 26.0];

    fn new(mut rng: FastRng, sample_rate: f32) -> Self {
        Self {
            level: [0.0; 4],
            decay: [0.96, 0.96, 0.992, 0.992].map(Self::decay_curve),
            wait: Self::RATES.map(|rate| rng.next_wait(sample_rate / rate)),
            envelope: [[0.0; DSP_BLOCK_FRAMES]; 4],
            rng,
            sample_rate,
        }
    }

    fn decay_curve(decay: f32) -> [f32; DSP_BLOCK_FRAMES] {
        let mut remaining = 1.0;
        std::array::from_fn(|_| {
            remaining *= decay;
            remaining
        })
    }

    /// Render the envelopes of `lanes` for the next `frames`, firing onsets on their exact frame.
    fn render(&mut self, lanes: std::ops::Range<usize>, frames: usize) {
        for lane in lanes {
            let mut start = 0;
            while start < frames {
                if self.wait[lane] == 0 {
                    self.trigger(lane);
                }
                let run = self.wait[lane].min(frames - start);
                let level = self.level[lane];
                let envelope = &mut self.envelope[lane][start..start + run];
                for (out, remaining) in envelope.iter_mut().zip(&self.decay[lane]) {
                    *out = level * remaining;
                }
                let level = level * self.decay[lane][run - 1];
                self.level[lane] = if level.abs() < 1e-20 { 0.0 } else { level };
                self.wait[lane] -= run;
                start += run;
            }
        }
    }

    fn trigger(&mut self, lane: usize) {
        if lane < 2 {
            // Dust crackles decaying over 0.8 - 2.8 ms
            let amp = 0.25 + 0.75 * self.rng.next_unit().powi(2);
            let sign = if self.rng.next_unit() < 0.5 { 1.0 } else { -1.0 };
            self.level[lane] += sign * amp;
            let decay_sec = 0.0008 + 0.0020 * self.rng.next_unit();
            self.decay[lane] = Self::decay_curve((-1.0 / (decay_sec * self.sample_rate)).exp());
        } else {
            // Soft stochastic raindrops
            self.level[lane] = (self.level[lane] + 0.35 * self.rng.next_unit()).min(0.8);
        }
        self.wait[lane] = self.rng.next_wait(self.sample_rate / Self::RATES[lane]);
    }
}

/// Real-time Procedural Ambient Soundscape Synthesizer.
#[derive(Clone, Debug)]
pub struct AmbientSynth {
    sample_rate: f32,
    white: WhiteNoise,
    bursts: Bursts,
    /// Reused layer material for the block being rendered.
    body_block: LaneBlock,
    rain_block: LaneBlock,

    // Smoothed layer levels (click-free 20ms smoothing)
    vinyl_level: f32,
    rain_level: f32,
    brown_level: f32,

    /// Vinyl surface grain and Brown Noise body as `[hiss_l, hiss_r, brown_l, brown_r]`.
    body: BandShaper,
    vinyl_rumble_phase: f32,
    /// Cosine and sine of the rumble phase advance after `n + 1` frames.
    rumble_cos: [f32; DSP_BLOCK_FRAMES],
    rumble_sin: [f32; DSP_BLOCK_FRAMES],
    brown_lfo_phase: f32,

    /// Warm Rain material as `[bed_l, bed_r, mist_l, mist_r]`.
    rain: BandShaper,
    rain_pink: PinkNoise,
    rain_lfo_phase: f32,
}

#[inline]
fn lp_alpha(cutoff_hz: f32, sample_rate: f32) -> f32 {
    let dt = 1.0 / sample_rate.max(8000.0);
    let rc = 1.0 / (TAU * cutoff_hz.max(1.0));
    (dt / (rc + dt)).clamp(0.0001, 0.999)
}

/// Advance an LFO by at most one block (always less than a full cycle) and return its new phase.
#[inline]
fn advance_phase(phase: &mut f32, hz: f32, sample_rate: f32, frames: usize) -> f32 {
    *phase += TAU * hz / sample_rate * frames as f32;
    if *phase >= TAU {
        *phase -= TAU;
    }
    *phase
}

impl AmbientSynth {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let mut rng = FastRng::new(0x5A45_464C_5558_0001);
        let [a180, a420, a1200, a2800, a6000] =
            [180.0, 420.0, 1200.0, 2800.0, 6000.0].map(|hz| lp_alpha(hz, sr));
        let rumble = |n: usize| TAU * 22.0 / sr * (n + 1) as f32;
        Self {
            sample_rate: sr,
            white: WhiteNoise::new(&mut rng),
            bursts: Bursts::new(rng, sr),
            body_block: [[0.0; 4]; DSP_BLOCK_FRAMES],
            rain_block: [[0.0; 4]; DSP_BLOCK_FRAMES],

            vinyl_level: 0.0,
            rain_level: 0.0,
            brown_level: 0.0,

            body: BandShaper {
                // Lanes 2 and 3 are the leaky Brownian integrator, which stays within +-10
                first: OnePoles {
                    y: [0.0; 4],
                    keep: [1.0 - a1200, 1.0 - a1200, 0.996, 0.996],
                    gain: [a1200, a1200, 0.04, 0.04],
                },
                second: OnePoles::new([a6000, a6000, a180, a180]),
                direct: [1.0, 1.0, 0.0, 0.0],
                through: [-1.0, -1.0, 1.0, 1.0],
            },
            vinyl_rumble_phase: 0.0,
            rumble_cos: std::array::from_fn(|n| rumble(n).cos()),
            rumble_sin: std::array::from_fn(|n| rumble(n).sin()),
            brown_lfo_phase: 0.0,

            rain: BandShaper {
                first: OnePoles::new([a180, a180, a1200, a1200]),
                second: OnePoles::new([a420, a420, a2800, a2800]),
                direct: [1.0; 4],
                through: [-1.0; 4],
            },
            rain_pink: PinkNoise::new(),
            rain_lfo_phase: 0.0,
        }
    }

    /// Returns `true` when all smoothed ambient layer levels have fully decayed to silence.
    #[inline]
    pub fn is_silent(&self) -> bool {
        self.vinyl_level < 1e-5 && self.rain_level < 1e-5 && self.brown_level < 1e-5
    }

    /// Synthesize one stereo ambient frame given target layer levels in `[0.0, 1.0]`.
    /// Strictly bounded inside `[-1.0, 1.0]` with zero heap allocations.
    #[inline]
    pub fn next_stereo(&mut self, vinyl_target: f32, rain_target: f32, brown_target: f32) -> (f32, f32) {
        let mut frame = [[0.0; 2]];
        self.mix_into(&mut frame, (vinyl_target, rain_target, brown_target));
        (frame[0][0], frame[0][1])
    }

    /// Add ambience to `[left, right]` frames given target `(vinyl, rain, brown)` levels in `[0.0, 1.0]`.
    /// The added signal is strictly bounded inside `[-1.0, 1.0]`.
    pub(crate) fn mix_into(&mut self, frames: &mut [[f32; 2]], targets: (f32, f32, f32)) {
        let sanitize = |level: f32| {
            if level.is_finite() {
                level.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        for block in frames.chunks_mut(DSP_BLOCK_FRAMES) {
            let keep = (-(block.len() as f32) / (0.020 * self.sample_rate)).exp();
            let glide =
                |level: &mut f32, target| Glide::start(level, sanitize(target), keep, block.len());
            let vinyl = glide(&mut self.vinyl_level, targets.0);
            let rain = glide(&mut self.rain_level, targets.1);
            let brown = glide(&mut self.brown_level, targets.2);
            let levels = [vinyl, rain, brown];
            // Only audible layers are synthesized; each combination gets its own specialized mix loop
            match levels.map(|glide| glide.audible) {
                [false, false, false] => {}
                [true, false, false] => self.render::<true, false, false>(block, levels),
                [false, true, false] => self.render::<false, true, false>(block, levels),
                [false, false, true] => self.render::<false, false, true>(block, levels),
                [true, true, false] => self.render::<true, true, false>(block, levels),
                [true, false, true] => self.render::<true, false, true>(block, levels),
                [false, true, true] => self.render::<false, true, true>(block, levels),
                [true, true, true] => self.render::<true, true, true>(block, levels),
            }
        }
    }

    /// Generate vinyl surface grain (1.2 - 6 kHz) and the 180 Hz Brownian body.
    ///
    /// This and [`Self::render_rain`] stay out of line: inlined into a mix that reads only some lanes,
    /// the compiler splits the filter loop into two-lane halves at twice the cost.
    #[inline(never)]
    fn render_body(&mut self, frames: usize) {
        self.white.fill(&mut self.body_block, frames);
        self.body
            .shape(&mut self.body_block[..frames], |white| white);
    }

    /// Generate the warm rain bed (~180 - 420 Hz) and fine mist (~1.2 - 2.8 kHz) from one pink source.
    #[inline(never)]
    fn render_rain(&mut self, frames: usize) {
        self.white.fill(&mut self.rain_block, frames);
        let mut pink = self.rain_pink;
        self.rain.shape(&mut self.rain_block[..frames], |white| {
            let [l, r] = pink.next_frame(white);
            [l, r, l, r]
        });
        self.rain_pink = pink;
    }

    /// Synthesize the selected layers and add them to at most [`DSP_BLOCK_FRAMES`] frames.
    #[inline(never)]
    fn render<const VINYL: bool, const RAIN: bool, const BROWN: bool>(
        &mut self,
        block: &mut [[f32; 2]],
        [vinyl, rain, brown]: [Glide; 3],
    ) {
        let frames = block.len();
        let sr = self.sample_rate;
        if VINYL || BROWN {
            self.render_body(frames);
        }
        if RAIN {
            self.render_rain(frames);
        }
        self.bursts
            .render(if VINYL { 0 } else { 2 }..if RAIN { 4 } else { 2 }, frames);

        // Subtle 22 Hz turntable motor warmth, rotated from the phase at the start of the block
        let (rumble_sin, rumble_cos) = self.vinyl_rumble_phase.sin_cos();
        advance_phase(&mut self.vinyl_rumble_phase, 22.0, sr, frames);
        // The other LFOs move under 0.03% per block, so they hold still inside one
        let swell = advance_phase(&mut self.rain_lfo_phase, 0.11, sr, frames);
        let swell = [swell, swell + 1.1].map(|phase| 0.85 + 0.15 * phase.sin());
        let breath = advance_phase(&mut self.brown_lfo_phase, 0.07, sr, frames);
        let breath = (0.88 + 0.12 * breath.sin()) * 2.2;

        let (body, tone) = (&self.body_block[..frames], &self.rain_block[..frames]);
        let (cos, sin) = (&self.rumble_cos[..frames], &self.rumble_sin[..frames]);
        let [pop_l, pop_r, drop_l, drop_r] =
            self.bursts.envelope.each_ref().map(|lane| &lane[..frames]);
        for (n, out) in block.iter_mut().enumerate() {
            let mut mix = [0.0f32; 2];
            if VINYL {
                let rumble = 0.025 * madd(rumble_sin, cos[n], rumble_cos * sin[n]);
                let pop = [pop_l[n], pop_r[n]];
                let level = vinyl.at(n, 0.28);
                for c in 0..2 {
                    let grain = madd(body[n][c], 0.14, rumble);
                    mix[c] += unit_clamp(madd(pop[c], 0.55, grain)) * level;
                }
            }
            if RAIN {
                let drop = [drop_l[n], drop_r[n]];
                let level = rain.at(n, 0.34);
                for c in 0..2 {
                    let mist = tone[n][2 + c] * madd(drop[c], 0.6, 0.72 * swell[c]);
                    mix[c] += unit_clamp(madd(tone[n][c], 1.35 * swell[c], mist)) * level;
                }
            }
            if BROWN {
                // Gentle cross-feed for natural stereo warmth
                let level = brown.at(n, 0.36);
                let [_, _, l, r] = body[n];
                for (mix, [near, far]) in mix.iter_mut().zip([[l, r], [r, l]]) {
                    *mix += unit_clamp(madd(near, 0.82 * breath, far * (0.18 * breath))) * level;
                }
            }
            for c in 0..2 {
                out[c] += soft_saturate(mix[c]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambient_generators_stay_bounded_and_nonzero_when_enabled() {
        let mut synth = AmbientSynth::new(48_000.0);

        // Silent when all levels are 0
        for _ in 0..256 {
            let (l, r) = synth.next_stereo(0.0, 0.0, 0.0);
            assert_eq!(l, 0.0);
            assert_eq!(r, 0.0);
        }

        // Test each individual layer & combined full-scale output
        let configs = [
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, 0.0, 1.0),
            (1.0, 1.0, 1.0),
        ];

        for (v, rain, brown) in configs {
            let mut s = AmbientSynth::new(48_000.0);
            let mut energy = 0.0f64;
            let mut max_abs = 0.0f32;
            for _ in 0..24_000 {
                let (l, r) = s.next_stereo(v, rain, brown);
                assert!(l.is_finite() && r.is_finite());
                assert!(l.abs() <= 1.0 && r.abs() <= 1.0);
                max_abs = max_abs.max(l.abs()).max(r.abs());
                energy += (l as f64) * (l as f64) + (r as f64) * (r as f64);
            }
            assert!(
                energy > 0.01,
                "ambient layer ({v},{rain},{brown}) produced unexpectedly low energy: {energy}"
            );
            assert!(
                max_abs <= 1.0,
                "ambient layer ({v},{rain},{brown}) exceeded bounds: {max_abs}"
            );
        }
    }

    #[test]
    fn ambient_layers_sound_the_same_in_any_block_size() {
        // Loudness of the signal and of its frame-to-frame change (a proxy for spectral balance)
        let measure = |levels: (f32, f32, f32), block_frames: usize| {
            let mut synth = AmbientSynth::new(48_000.0);
            let mut frames = vec![[0.0f32; 2]; 96_000];
            for block in frames.chunks_mut(block_frames) {
                synth.mix_into(block, levels);
            }
            let left = |n: usize| frames[n][0] as f64;
            let settled = 4_800..frames.len();
            let level: f64 = settled.clone().map(|n| left(n).powi(2)).sum();
            let change: f64 = settled.map(|n| (left(n) - left(n - 1)).powi(2)).sum();
            [10.0 * level.log10(), 10.0 * change.log10()]
        };
        for levels in [(0.0, 1.0, 0.0), (0.0, 0.0, 1.0), (1.0, 0.0, 0.0)] {
            let whole = measure(levels, 512);
            for block_frames in [1, 131] {
                let split = measure(levels, block_frames);
                assert!(
                    (whole[0] - split[0]).abs() < 1.5 && (whole[1] - split[1]).abs() < 1.5,
                    "layer {levels:?} in blocks of {block_frames}: {split:?} dB vs {whole:?} dB"
                );
            }
        }
    }
}
