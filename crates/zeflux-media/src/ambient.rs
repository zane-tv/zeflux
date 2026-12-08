//! Real-time Lock-Free Procedural Ambient Soundscape Synthesizer.
//!
//! Generates three organic ambient textures directly inside the RT audio thread
//! with ZERO heap allocations, ZERO mutexes, and ZERO external audio assets:
//! - **Vinyl Crackle**: Poisson impulse dust pops + bandpass surface grain + 22 Hz turntable rumble
//! - **Warm Rain**: Stereo-decorrelated Voss-McCartney pink noise + dual-band LFO rain & mist + soft droplets
//! - **Brown Noise**: Leaky Brownian integrator + 180 Hz warm low-pass + 0.07 Hz breathing LFO

use std::f32::consts::TAU;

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

    /// Bipolar white noise in `[-1.0, 1.0)`.
    #[inline]
    fn next_bipolar(&mut self) -> f32 {
        self.next_unit() * 2.0 - 1.0
    }
}

/// 8-octave Voss-McCartney pink noise generator (zero-alloc, constant-time per sample).
#[derive(Clone, Debug)]
struct PinkNoise {
    rows: [f32; 8],
    running_sum: f32,
    counter: u32,
}

impl PinkNoise {
    const fn new() -> Self {
        Self {
            rows: [0.0; 8],
            running_sum: 0.0,
            counter: 0,
        }
    }

    #[inline]
    fn next_sample(&mut self, rng: &mut FastRng) -> f32 {
        self.counter = self.counter.wrapping_add(1);
        let tz = (self.counter.trailing_zeros() as usize).min(7);
        self.running_sum -= self.rows[tz];
        let v = rng.next_bipolar();
        self.rows[tz] = v;
        self.running_sum += v;
        let white = rng.next_bipolar();
        (self.running_sum + white) * (1.0 / 9.0)
    }
}

/// Simple 1-pole low-pass / high-pass helper for spectral shaping.
#[derive(Clone, Copy, Debug)]
struct OnePole {
    y: f32,
}

impl OnePole {
    const fn new() -> Self {
        Self { y: 0.0 }
    }

    #[inline]
    fn lowpass(&mut self, x: f32, alpha: f32) -> f32 {
        let next = self.y + alpha * (x - self.y);
        self.y = if !next.is_finite() || next.abs() < 1e-20 {
            0.0
        } else {
            next
        };
        self.y
    }

    #[inline]
    fn highpass(&mut self, x: f32, alpha: f32) -> f32 {
        x - self.lowpass(x, alpha)
    }
}

/// Real-time Procedural Ambient Soundscape Synthesizer.
#[derive(Clone, Debug)]
pub struct AmbientSynth {
    sample_rate: f32,
    rng_l: FastRng,
    rng_r: FastRng,

    // Smoothed layer levels (click-free 20ms smoothing)
    vinyl_level: f32,
    rain_level: f32,
    brown_level: f32,
    level_alpha: f32,

    // Vinyl state
    vinyl_pop_l: f32,
    vinyl_pop_r: f32,
    vinyl_pop_decay_l: f32,
    vinyl_pop_decay_r: f32,
    vinyl_hiss_hp_l: OnePole,
    vinyl_hiss_lp_l: OnePole,
    vinyl_hiss_hp_r: OnePole,
    vinyl_hiss_lp_r: OnePole,
    vinyl_rumble_phase: f32,

    // Warm Rain state
    rain_pink_l: PinkNoise,
    rain_pink_r: PinkNoise,
    rain_bed_lp_l: OnePole,
    rain_bed_hp_l: OnePole,
    rain_bed_lp_r: OnePole,
    rain_bed_hp_r: OnePole,
    rain_mist_hp_l: OnePole,
    rain_mist_lp_l: OnePole,
    rain_mist_hp_r: OnePole,
    rain_mist_lp_r: OnePole,
    rain_drop_l: f32,
    rain_drop_r: f32,
    rain_lfo_phase: f32,

    // Brown Noise state
    brown_int_l: f32,
    brown_int_r: f32,
    brown_lp_l: OnePole,
    brown_lp_r: OnePole,
    brown_lfo_phase: f32,

    // Precomputed filter alphas
    alpha_180hz: f32,
    alpha_420hz: f32,
    alpha_1200hz: f32,
    alpha_2800hz: f32,
    alpha_6000hz: f32,
}

#[inline]
fn lp_alpha(cutoff_hz: f32, sample_rate: f32) -> f32 {
    let dt = 1.0 / sample_rate.max(8000.0);
    let rc = 1.0 / (TAU * cutoff_hz.max(1.0));
    (dt / (rc + dt)).clamp(0.0001, 0.999)
}

impl AmbientSynth {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        Self {
            sample_rate: sr,
            rng_l: FastRng::new(0x5A45_464C_5558_0001),
            rng_r: FastRng::new(0x5A45_464C_5558_BEEF),
            vinyl_level: 0.0,
            rain_level: 0.0,
            brown_level: 0.0,
            level_alpha: 1.0 - (-1.0 / (0.020 * sr)).exp(),

            vinyl_pop_l: 0.0,
            vinyl_pop_r: 0.0,
            vinyl_pop_decay_l: 0.96,
            vinyl_pop_decay_r: 0.96,
            vinyl_hiss_hp_l: OnePole::new(),
            vinyl_hiss_lp_l: OnePole::new(),
            vinyl_hiss_hp_r: OnePole::new(),
            vinyl_hiss_lp_r: OnePole::new(),
            vinyl_rumble_phase: 0.0,

            rain_pink_l: PinkNoise::new(),
            rain_pink_r: PinkNoise::new(),
            rain_bed_lp_l: OnePole::new(),
            rain_bed_hp_l: OnePole::new(),
            rain_bed_lp_r: OnePole::new(),
            rain_bed_hp_r: OnePole::new(),
            rain_mist_hp_l: OnePole::new(),
            rain_mist_lp_l: OnePole::new(),
            rain_mist_hp_r: OnePole::new(),
            rain_mist_lp_r: OnePole::new(),
            rain_drop_l: 0.0,
            rain_drop_r: 0.0,
            rain_lfo_phase: 0.0,

            brown_int_l: 0.0,
            brown_int_r: 0.0,
            brown_lp_l: OnePole::new(),
            brown_lp_r: OnePole::new(),
            brown_lfo_phase: 0.0,

            alpha_180hz: lp_alpha(180.0, sr),
            alpha_420hz: lp_alpha(420.0, sr),
            alpha_1200hz: lp_alpha(1200.0, sr),
            alpha_2800hz: lp_alpha(2800.0, sr),
            alpha_6000hz: lp_alpha(6000.0, sr),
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
        let vt = if vinyl_target.is_finite() {
            vinyl_target.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let rt = if rain_target.is_finite() {
            rain_target.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let bt = if brown_target.is_finite() {
            brown_target.clamp(0.0, 1.0)
        } else {
            0.0
        };

        self.vinyl_level += self.level_alpha * (vt - self.vinyl_level);
        self.rain_level += self.level_alpha * (rt - self.rain_level);
        self.brown_level += self.level_alpha * (bt - self.brown_level);

        // Fast silence shortcut when all layers are effectively off
        if self.vinyl_level < 1e-5 && self.rain_level < 1e-5 && self.brown_level < 1e-5 {
            return (0.0, 0.0);
        }

        let mut out_l = 0.0f32;
        let mut out_r = 0.0f32;

        if self.vinyl_level >= 1e-5 {
            let (vl, vr) = self.gen_vinyl();
            let g = self.vinyl_level * 0.28;
            out_l += vl * g;
            out_r += vr * g;
        }

        if self.rain_level >= 1e-5 {
            let (rl, rr) = self.gen_warm_rain();
            let g = self.rain_level * 0.34;
            out_l += rl * g;
            out_r += rr * g;
        }

        if self.brown_level >= 1e-5 {
            let (bl, br) = self.gen_brown_noise();
            let g = self.brown_level * 0.36;
            out_l += bl * g;
            out_r += br * g;
        }

        (out_l.tanh(), out_r.tanh())
    }

    #[inline]
    fn gen_vinyl(&mut self) -> (f32, f32) {
        // 1. Low-rate Poisson dust crackles (~14 pops/sec per channel at 48kHz)
        let pop_prob = 14.0 / self.sample_rate;
        if self.rng_l.next_unit() < pop_prob {
            let amp = 0.25 + 0.75 * self.rng_l.next_unit().powi(2);
            let sign = if self.rng_l.next_unit() < 0.5 { 1.0 } else { -1.0 };
            self.vinyl_pop_l += sign * amp;
            // Decay constant corresponding to 0.8 - 2.8 ms
            let decay_ms = 0.0008 + 0.0020 * self.rng_l.next_unit();
            self.vinyl_pop_decay_l = (-1.0 / (decay_ms * self.sample_rate)).exp();
        }
        if self.rng_r.next_unit() < pop_prob {
            let amp = 0.25 + 0.75 * self.rng_r.next_unit().powi(2);
            let sign = if self.rng_r.next_unit() < 0.5 { 1.0 } else { -1.0 };
            self.vinyl_pop_r += sign * amp;
            let decay_ms = 0.0008 + 0.0020 * self.rng_r.next_unit();
            self.vinyl_pop_decay_r = (-1.0 / (decay_ms * self.sample_rate)).exp();
        }

        self.vinyl_pop_l *= self.vinyl_pop_decay_l;
        self.vinyl_pop_r *= self.vinyl_pop_decay_r;
        if self.vinyl_pop_l.abs() < 1e-20 {
            self.vinyl_pop_l = 0.0;
        }
        if self.vinyl_pop_r.abs() < 1e-20 {
            self.vinyl_pop_r = 0.0;
        }

        // 2. Band-limited surface grain (1.2 - 6 kHz)
        let wl = self.rng_l.next_bipolar();
        let wr = self.rng_r.next_bipolar();
        let hiss_l = self
            .vinyl_hiss_lp_l
            .lowpass(self.vinyl_hiss_hp_l.highpass(wl, self.alpha_1200hz), self.alpha_6000hz);
        let hiss_r = self
            .vinyl_hiss_lp_r
            .lowpass(self.vinyl_hiss_hp_r.highpass(wr, self.alpha_1200hz), self.alpha_6000hz);

        // 3. Subtle 22 Hz turntable motor warmth
        self.vinyl_rumble_phase += TAU * 22.0 / self.sample_rate;
        if self.vinyl_rumble_phase >= TAU {
            self.vinyl_rumble_phase -= TAU;
        }
        let rumble = self.vinyl_rumble_phase.sin() * 0.025;

        let l = (self.vinyl_pop_l * 0.55 + hiss_l * 0.14 + rumble).clamp(-1.0, 1.0);
        let r = (self.vinyl_pop_r * 0.55 + hiss_r * 0.14 + rumble).clamp(-1.0, 1.0);
        (l, r)
    }

    #[inline]
    fn gen_warm_rain(&mut self) -> (f32, f32) {
        let pink_l = self.rain_pink_l.next_sample(&mut self.rng_l);
        let pink_r = self.rain_pink_r.next_sample(&mut self.rng_r);

        // Slow LFO modulation (0.11 Hz) for gentle rain swell
        self.rain_lfo_phase += TAU * 0.11 / self.sample_rate;
        if self.rain_lfo_phase >= TAU {
            self.rain_lfo_phase -= TAU;
        }
        let swell_l = 0.85 + 0.15 * self.rain_lfo_phase.sin();
        let swell_r = 0.85 + 0.15 * (self.rain_lfo_phase + 1.1).sin();

        // Warm rain bed (~180 - 420 Hz)
        let bed_l = self
            .rain_bed_lp_l
            .lowpass(self.rain_bed_hp_l.highpass(pink_l, self.alpha_180hz), self.alpha_420hz);
        let bed_r = self
            .rain_bed_lp_r
            .lowpass(self.rain_bed_hp_r.highpass(pink_r, self.alpha_180hz), self.alpha_420hz);

        // Fine mist (~1.2 - 2.8 kHz)
        let mist_l = self
            .rain_mist_lp_l
            .lowpass(self.rain_mist_hp_l.highpass(pink_l, self.alpha_1200hz), self.alpha_2800hz);
        let mist_r = self
            .rain_mist_lp_r
            .lowpass(self.rain_mist_hp_r.highpass(pink_r, self.alpha_1200hz), self.alpha_2800hz);

        // Soft stochastic raindrop envelopes (~26 drops/sec)
        let drop_prob = 26.0 / self.sample_rate;
        if self.rng_l.next_unit() < drop_prob {
            self.rain_drop_l = (self.rain_drop_l + 0.35 * self.rng_l.next_unit()).min(0.8);
        }
        if self.rng_r.next_unit() < drop_prob {
            self.rain_drop_r = (self.rain_drop_r + 0.35 * self.rng_r.next_unit()).min(0.8);
        }
        self.rain_drop_l *= 0.992;
        self.rain_drop_r *= 0.992;

        let l = ((bed_l * 1.35 + mist_l * 0.72) * swell_l + self.rain_drop_l * mist_l * 0.6)
            .clamp(-1.0, 1.0);
        let r = ((bed_r * 1.35 + mist_r * 0.72) * swell_r + self.rain_drop_r * mist_r * 0.6)
            .clamp(-1.0, 1.0);
        (l, r)
    }

    #[inline]
    fn gen_brown_noise(&mut self) -> (f32, f32) {
        let wl = self.rng_l.next_bipolar();
        let wr = self.rng_r.next_bipolar();

        // Leaky Brownian integrator
        self.brown_int_l = (0.996 * self.brown_int_l + 0.04 * wl).clamp(-1.0, 1.0);
        self.brown_int_r = (0.996 * self.brown_int_r + 0.04 * wr).clamp(-1.0, 1.0);

        // Warm 180 Hz low-pass filter
        let lp_l = self.brown_lp_l.lowpass(self.brown_int_l, self.alpha_180hz);
        let lp_r = self.brown_lp_r.lowpass(self.brown_int_r, self.alpha_180hz);

        // Gentle 0.07 Hz deep-focus breathing LFO
        self.brown_lfo_phase += TAU * 0.07 / self.sample_rate;
        if self.brown_lfo_phase >= TAU {
            self.brown_lfo_phase -= TAU;
        }
        let breath = 0.88 + 0.12 * self.brown_lfo_phase.sin();

        // Gentle cross-feed for natural stereo warmth
        let l = (lp_l * 0.82 + lp_r * 0.18) * breath * 2.2;
        let r = (lp_r * 0.82 + lp_l * 0.18) * breath * 2.2;
        (l.clamp(-1.0, 1.0), r.clamp(-1.0, 1.0))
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
}
