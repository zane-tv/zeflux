//! Lock-free Real-Time Audio DSP Graph.
//!
//! Includes:
//! - Click-free smoothed Pre-Amp (`-12.0 .. +12.0 dB`) before the EQ stage
//! - 10-Band Parametric Biquad EQ (`f64` Direct Form II Transposed peaking filters)
//! - 1-click click-free crossfaded EQ + Pre-Amp Bypass
//! - Stereo M/S Spatial Width processor (keeping low frequencies phase-coherent)
//! - Soft-knee LUFS normalizer & True Anti-Clipping Peak Limiter (`-0.5 dBFS` ceiling)
//! - Click-free 1-pole smoothed master volume
//! - Sample-accurate Sleep Timer `cos^2` fade-out curve
//! - 100% lock-free atomic parameter synchronization (`AtomicDspState`)

use std::f64::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use zeflux_core::{AmbientSettings, DspSettings, EqPreset, EQ_BAND_FREQUENCIES_HZ};

/// Default engine sample rate (macOS CoreAudio native rate).
pub const SAMPLE_RATE: u32 = 48_000;

/// Default Q factor for the 10-band octave-spaced peaking filters.
pub const DEFAULT_EQ_Q: f64 = 1.41;

/// Sleep timer fade-out duration in seconds (60s gentle cosine fade).
pub const SLEEP_FADE_DURATION_SEC: f64 = 60.0;

/// Threshold below which decaying IIR states are flushed to zero to prevent FPU denormal stalls.
const DENORMAL_THRESHOLD_F64: f64 = 1e-24;

/// Frames per stack-buffered DSP block. Delay lines are flushed once per block: the fastest-decaying
/// EQ pole loses ~49 decades over 128 samples, so a state above `1e-24` stays far from subnormal range.
pub(crate) const DSP_BLOCK_FRAMES: usize = 128;

/// `a * b + c`, fused only where the target has a hardware FMA (the software fallback is far slower).
#[inline(always)]
fn madd(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(any(target_arch = "aarch64", target_feature = "fma")) {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

/// [`madd`] in single precision.
#[inline(always)]
pub(crate) fn madd_f32(a: f32, b: f32, c: f32) -> f32 {
    if cfg!(any(target_arch = "aarch64", target_feature = "fma")) {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

/// One step of `y += alpha * (scale * x - y)`, arranged so only a single multiply-add sits in the
/// feedback path; that latency is what bounds the serial envelope loops.
#[inline(always)]
fn one_pole(y: f64, x: f64, alpha: f64, scale: f64) -> f64 {
    madd(1.0 - alpha, y, (alpha * scale) * x)
}

/// `2^v` for `0 <= v <= 60` within `2e-7` relative, branch-free so block loops vectorize.
///
/// Adding `ROUND` leaves `round(v)` in the low mantissa bits, which become the result's exponent; a
/// minimax polynomial covers the remaining `[-0.5, 0.5]` fraction.
#[inline(always)]
fn exp2_bounded(v: f32) -> f32 {
    const ROUND: f32 = 12_582_912.0; // 1.5 * 2^23
    let shifted = v + ROUND;
    let f = v - (shifted - ROUND);
    let p = madd_f32(f, 1.326_476_7e-3, 9.671_511e-3);
    let p = madd_f32(f, p, 5.550_733_6e-2);
    let p = madd_f32(f, p, 2.402_224_2e-1);
    #[allow(
        clippy::approx_constant,
        reason = "fitted with the others; ln 2 itself would exceed the stated error"
    )]
    let p = madd_f32(f, p, 6.931_47e-1);
    let p = madd_f32(f, p, 1.0);
    f32::from_bits(p.to_bits().wrapping_add(shifted.to_bits() << 23))
}

#[inline]
fn sanitize_f64(x: f64) -> f64 {
    if !x.is_finite() || x.abs() < DENORMAL_THRESHOLD_F64 {
        0.0
    } else {
        x
    }
}

#[inline]
fn finite_clamp_f32(v: f32, min: f32, max: f32, default: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

#[inline]
fn f32_to_bits(v: f32) -> u32 {
    v.to_bits()
}

#[inline]
fn bits_to_f32(b: u32) -> f32 {
    f32::from_bits(b)
}

/// Shared lock-free atomic parameter block written by UI/control threads
/// and read directly from the real-time `cpal` audio callback with zero locks.
pub struct AtomicDspState {
    eq_gains_bits: [AtomicU32; 10],
    preamp_db_bits: AtomicU32,
    bypass: AtomicBool,
    lufs_normalize: AtomicBool,
    target_lufs_bits: AtomicU32,
    spatial_width_bits: AtomicU32,
    volume_bits: AtomicU32,
    vinyl_bits: AtomicU32,
    rain_bits: AtomicU32,
    brown_bits: AtomicU32,
    /// Remaining samples until sleep timer finishes (0 = disabled, 1 = expired).
    sleep_remaining_samples: AtomicU64,
    /// Number of samples over which to run the `cos^2` fade-out.
    sleep_fade_samples: AtomicU64,
    /// Set by RT callback once sleep timer reaches zero so controller can pause.
    sleep_expired: AtomicBool,
    /// Incremented whenever EQ coefficients need recomputation.
    eq_generation: AtomicU64,
}

impl Default for AtomicDspState {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomicDspState {
    pub fn new() -> Self {
        Self {
            eq_gains_bits: std::array::from_fn(|_| AtomicU32::new(f32_to_bits(0.0))),
            preamp_db_bits: AtomicU32::new(f32_to_bits(0.0)),
            bypass: AtomicBool::new(false),
            lufs_normalize: AtomicBool::new(true),
            target_lufs_bits: AtomicU32::new(f32_to_bits(-14.0)),
            spatial_width_bits: AtomicU32::new(f32_to_bits(1.0)),
            volume_bits: AtomicU32::new(f32_to_bits(0.85)),
            vinyl_bits: AtomicU32::new(f32_to_bits(0.0)),
            rain_bits: AtomicU32::new(f32_to_bits(0.0)),
            brown_bits: AtomicU32::new(f32_to_bits(0.0)),
            sleep_remaining_samples: AtomicU64::new(0),
            sleep_fade_samples: AtomicU64::new((SLEEP_FADE_DURATION_SEC * SAMPLE_RATE as f64) as u64),
            sleep_expired: AtomicBool::new(false),
            eq_generation: AtomicU64::new(1),
        }
    }

    pub fn apply_dsp_settings(&self, settings: &DspSettings) {
        for (slot, &gain) in self.eq_gains_bits.iter().zip(settings.gains_db.iter()) {
            slot.store(
                f32_to_bits(finite_clamp_f32(gain, -12.0, 12.0, 0.0)),
                Ordering::Relaxed,
            );
        }
        self.preamp_db_bits.store(
            f32_to_bits(finite_clamp_f32(settings.preamp_db, -12.0, 12.0, 0.0)),
            Ordering::Relaxed,
        );
        self.bypass.store(settings.bypass, Ordering::Relaxed);
        self.lufs_normalize
            .store(settings.lufs_normalize, Ordering::Relaxed);
        self.target_lufs_bits.store(
            f32_to_bits(finite_clamp_f32(settings.target_lufs, -24.0, -6.0, -14.0)),
            Ordering::Relaxed,
        );
        self.spatial_width_bits.store(
            f32_to_bits(finite_clamp_f32(settings.spatial_width, 0.0, 1.6, 1.0)),
            Ordering::Relaxed,
        );
        self.eq_generation.fetch_add(1, Ordering::Release);
    }

    pub fn apply_ambient_settings(&self, settings: &AmbientSettings) {
        self.vinyl_bits.store(
            f32_to_bits(finite_clamp_f32(settings.vinyl_level, 0.0, 1.0, 0.0)),
            Ordering::Relaxed,
        );
        self.rain_bits.store(
            f32_to_bits(finite_clamp_f32(settings.rain_level, 0.0, 1.0, 0.0)),
            Ordering::Relaxed,
        );
        self.brown_bits.store(
            f32_to_bits(finite_clamp_f32(settings.brown_noise_level, 0.0, 1.0, 0.0)),
            Ordering::Relaxed,
        );
    }

    pub fn set_volume(&self, volume: f32) {
        self.volume_bits.store(
            f32_to_bits(finite_clamp_f32(volume, 0.0, 1.5, 0.85)),
            Ordering::Relaxed,
        );
    }

    pub fn volume(&self) -> f32 {
        bits_to_f32(self.volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_sleep_timer_mins(&self, mins: Option<u32>, sample_rate: u32) {
        self.sleep_expired.store(false, Ordering::Relaxed);
        match mins.filter(|&m| m > 0) {
            Some(m) => {
                let total_sec = (m as f64) * 60.0;
                let total_samples = ((total_sec * sample_rate as f64) as u64).max(2);
                let fade_sec = total_sec.min(SLEEP_FADE_DURATION_SEC);
                let fade_samples = ((fade_sec * sample_rate as f64) as u64).max(1);
                self.sleep_fade_samples.store(fade_samples, Ordering::Relaxed);
                self.sleep_remaining_samples
                    .store(total_samples, Ordering::Release);
            }
            None => {
                self.sleep_remaining_samples.store(0, Ordering::Release);
            }
        }
    }

    /// Remaining sleep timer seconds, if currently active.
    pub fn sleep_remaining_sec(&self, sample_rate: u32) -> Option<f64> {
        let rem = self.sleep_remaining_samples.load(Ordering::Relaxed);
        if rem <= 1 || sample_rate == 0 {
            None
        } else {
            Some((rem - 1) as f64 / sample_rate as f64)
        }
    }

    pub fn take_sleep_expired(&self) -> bool {
        self.sleep_expired.swap(false, Ordering::AcqRel)
    }

    #[inline]
    pub fn eq_generation(&self) -> u64 {
        self.eq_generation.load(Ordering::Acquire)
    }

    #[inline]
    pub fn eq_gains_db(&self) -> [f32; 10] {
        std::array::from_fn(|i| bits_to_f32(self.eq_gains_bits[i].load(Ordering::Relaxed)))
    }

    #[inline]
    pub fn preamp_db(&self) -> f32 {
        bits_to_f32(self.preamp_db_bits.load(Ordering::Relaxed))
    }

    #[inline]
    pub fn bypass(&self) -> bool {
        self.bypass.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn lufs_normalize(&self) -> bool {
        self.lufs_normalize.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn target_lufs(&self) -> f32 {
        bits_to_f32(self.target_lufs_bits.load(Ordering::Relaxed))
    }

    #[inline]
    pub fn spatial_width(&self) -> f32 {
        bits_to_f32(self.spatial_width_bits.load(Ordering::Relaxed))
    }

    #[inline]
    pub fn ambient_levels(&self) -> (f32, f32, f32) {
        (
            bits_to_f32(self.vinyl_bits.load(Ordering::Relaxed)),
            bits_to_f32(self.rain_bits.load(Ordering::Relaxed)),
            bits_to_f32(self.brown_bits.load(Ordering::Relaxed)),
        )
    }

    /// Advance the sleep timer by `frames` stereo frames inside the RT audio callback.
    /// Returns the instantaneous sleep fade gain in `[0.0, 1.0]`.
    #[inline]
    pub fn advance_sleep_timer(&self, frames: u64) -> f32 {
        let rem = self.sleep_remaining_samples.load(Ordering::Relaxed);
        if rem == 0 {
            return 1.0;
        }
        if rem == 1 {
            return 0.0;
        }
        let next = rem.saturating_sub(frames).max(1);
        self.sleep_remaining_samples.store(next, Ordering::Relaxed);
        if next == 1 {
            self.sleep_expired.store(true, Ordering::Release);
            return 0.0;
        }
        let fade_len = self.sleep_fade_samples.load(Ordering::Relaxed).max(1);
        let remaining_after = next - 1;
        if remaining_after >= fade_len {
            1.0
        } else {
            let u = 1.0 - (remaining_after as f64 / fade_len as f64);
            sleep_fade_curve(u)
        }
    }
}

/// Cosine-squared sleep timer fade-out curve: `cos^2(u * pi / 2)` for `u in [0, 1]`.
/// Smooth zero-derivative entry and exit for completely imperceptible fade-out.
#[inline]
pub fn sleep_fade_curve(u: f64) -> f32 {
    let clamped = u.clamp(0.0, 1.0);
    let c = (clamped * PI * 0.5).cos();
    (c * c) as f32
}

/// High-precision `f64` Direct Form II Transposed Biquad Filter (stereo pair).
#[derive(Clone, Copy, Debug)]
pub struct StereoBiquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    /// Delay lines as `[left, right]`.
    z1: [f64; 2],
    z2: [f64; 2],
    bypass: bool,
}

impl Default for StereoBiquad {
    fn default() -> Self {
        Self::identity()
    }
}

impl StereoBiquad {
    pub const fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: [0.0; 2],
            z2: [0.0; 2],
            bypass: true,
        }
    }

    /// Configure as an Audio EQ Cookbook peaking EQ filter.
    pub fn set_peaking(&mut self, freq_hz: f64, sample_rate: f64, q: f64, gain_db: f64) {
        let clamped_gain = gain_db.clamp(-12.0, 12.0);
        if clamped_gain.abs() < 0.01 || freq_hz <= 0.0 || freq_hz >= sample_rate * 0.495 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            self.bypass = true;
            return;
        }

        let a = 10.0_f64.powf(clamped_gain / 40.0);
        let w0 = 2.0 * PI * freq_hz / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q.max(0.1));

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        let inv_a0 = 1.0 / a0;
        self.b0 = b0 * inv_a0;
        self.b1 = b1 * inv_a0;
        self.b2 = b2 * inv_a0;
        self.a1 = a1 * inv_a0;
        self.a2 = a2 * inv_a0;
        self.bypass = false;
    }

    pub fn reset_state(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }

    /// Process one stereo frame in-place using Direct Form II Transposed.
    /// Sanitizes `NaN`/`Inf` inputs and flushes subnormal delay lines to zero.
    #[inline]
    pub fn process_stereo(&mut self, left: f64, right: f64) -> (f64, f64) {
        let mut frame = [[sanitize_f64(left), sanitize_f64(right)]];
        if !self.bypass {
            run_cascade(std::array::from_mut(self), &mut frame);
        }
        (frame[0][0], frame[0][1])
    }

    /// Exact analytical magnitude response in dB at `freq_hz`.
    pub fn magnitude_db_at(&self, freq_hz: f64, sample_rate: f64) -> f64 {
        if self.bypass {
            return 0.0;
        }
        let w = 2.0 * PI * freq_hz / sample_rate;
        let cos1 = w.cos();
        let sin1 = w.sin();
        let cos2 = (2.0 * w).cos();
        let sin2 = (2.0 * w).sin();

        let num_re = self.b0 + self.b1 * cos1 + self.b2 * cos2;
        let num_im = -(self.b1 * sin1 + self.b2 * sin2);
        let den_re = 1.0 + self.a1 * cos1 + self.a2 * cos2;
        let den_im = -(self.a1 * sin1 + self.a2 * sin2);

        let num_mag2 = num_re * num_re + num_im * num_im;
        let den_mag2 = (den_re * den_re + den_im * den_im).max(1e-18);
        10.0 * (num_mag2 / den_mag2).max(1e-18).log10()
    }
}

/// Run finite `frames` through `K` cascaded peaking sections and flush their delay lines.
///
/// Peaking sections satisfy `b1 == a1` and `b0 + b2 == 1 + a2`, so both Direct Form II Transposed
/// delay updates depend on the frame only through `x - y`.
fn run_cascade<const K: usize>(sections: &mut [StereoBiquad; K], frames: &mut [[f64; 2]]) {
    #[cfg(target_arch = "aarch64")]
    // SAFETY: NEON, the callee's only requirement, is part of the aarch64 baseline.
    unsafe {
        filter_cascade_neon(sections, frames);
    }
    #[cfg(not(target_arch = "aarch64"))]
    filter_cascade(sections, frames);

    for section in sections {
        section.z1 = section.z1.map(sanitize_f64);
        section.z2 = section.z2.map(sanitize_f64);
    }
}

#[cfg(not(target_arch = "aarch64"))]
fn filter_cascade<const K: usize>(sections: &mut [StereoBiquad; K], frames: &mut [[f64; 2]]) {
    let coeffs = sections.map(|s| (s.b0, s.b1, 1.0 + s.a2));
    let mut state = sections.map(|s| (s.z1, s.z2));
    for frame in frames {
        for ((z1, z2), &(b0, b1, k2)) in state.iter_mut().zip(&coeffs) {
            for c in 0..2 {
                let y = madd(b0, frame[c], z1[c]);
                let d = frame[c] - y;
                let next = madd(b1, d, z2[c]);
                z2[c] = madd(k2, d, z1[c]);
                z1[c] = next;
                frame[c] = y;
            }
        }
    }
    for (section, (z1, z2)) in sections.iter_mut().zip(state) {
        (section.z1, section.z2) = (z1, z2);
    }
}

/// Holds each stereo frame in one NEON register. The autovectorizer gives up on this recurrence at
/// ten sections, which costs 2.5x.
#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
fn filter_cascade_neon<const K: usize>(sections: &mut [StereoBiquad; K], frames: &mut [[f64; 2]]) {
    use core::arch::aarch64::*;
    let load = |[l, r]: [f64; 2]| vsetq_lane_f64::<1>(r, vdupq_n_f64(l));
    let store = |v| [vgetq_lane_f64::<0>(v), vgetq_lane_f64::<1>(v)];

    let coeffs = sections.map(|s| (s.b0, s.b1, 1.0 + s.a2));
    let mut state = sections.map(|s| (load(s.z1), load(s.z2)));
    for frame in frames {
        let mut x = load(*frame);
        for ((z1, z2), &(b0, b1, k2)) in state.iter_mut().zip(&coeffs) {
            let y = vfmaq_n_f64(*z1, x, b0);
            let d = vsubq_f64(x, y);
            let next = vfmaq_n_f64(*z2, d, b1);
            *z2 = vfmaq_n_f64(*z1, d, k2);
            *z1 = next;
            x = y;
        }
        *frame = store(x);
    }
    for (section, (z1, z2)) in sections.iter_mut().zip(state) {
        (section.z1, section.z2) = (store(z1), store(z2));
    }
}

/// 10-Band Parametric Biquad EQ processor (`32 Hz .. 16 kHz`).
#[derive(Clone, Debug)]
pub struct TenBandEq {
    sample_rate: f64,
    bands: [StereoBiquad; 10],
    gains_db: [f32; 10],
}

impl TenBandEq {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate,
            bands: [StereoBiquad::identity(); 10],
            gains_db: [0.0; 10],
        }
    }

    pub fn set_gains(&mut self, gains_db: [f32; 10]) {
        self.gains_db = gains_db;
        for (i, band) in self.bands.iter_mut().enumerate() {
            band.set_peaking(
                EQ_BAND_FREQUENCIES_HZ[i] as f64,
                self.sample_rate,
                DEFAULT_EQ_Q,
                gains_db[i] as f64,
            );
        }
    }

    pub fn set_preset(&mut self, preset: EqPreset) {
        self.set_gains(preset.gains_db());
    }

    pub fn reset_state(&mut self) {
        for band in &mut self.bands {
            band.reset_state();
        }
    }

    #[inline]
    pub fn process_stereo(&mut self, left: f64, right: f64) -> (f64, f64) {
        let mut frame = [[sanitize_f64(left), sanitize_f64(right)]];
        self.process_block(&mut frame);
        (frame[0][0], frame[0][1])
    }

    /// Filter finite `frames` through every active band in one pass, so the core overlaps the
    /// per-band recurrences. Flat bands cost nothing and keep their delay lines.
    fn process_block(&mut self, frames: &mut [[f64; 2]]) {
        type Cascade = fn(&mut [StereoBiquad], &mut [[f64; 2]]);
        fn run<const K: usize>(active: &mut [StereoBiquad], frames: &mut [[f64; 2]]) {
            if let Some(sections) = active.first_chunk_mut::<K>() {
                run_cascade(sections, frames);
            }
        }
        const BY_ACTIVE_COUNT: [Cascade; 11] = [
            |_, _| {},
            run::<1>,
            run::<2>,
            run::<3>,
            run::<4>,
            run::<5>,
            run::<6>,
            run::<7>,
            run::<8>,
            run::<9>,
            run::<10>,
        ];

        let mut active = [StereoBiquad::identity(); 10];
        let mut count = 0;
        for band in self.bands.iter().filter(|band| !band.bypass) {
            active[count] = *band;
            count += 1;
        }
        BY_ACTIVE_COUNT[count](&mut active, frames);
        let filtered = self.bands.iter_mut().filter(|band| !band.bypass);
        for (band, state) in filtered.zip(active) {
            *band = state;
        }
    }

    /// Combined analytical frequency response (in dB) of all 10 cascaded bands.
    pub fn magnitude_db_at(&self, freq_hz: f64) -> f64 {
        self.bands
            .iter()
            .map(|b| b.magnitude_db_at(freq_hz, self.sample_rate))
            .sum()
    }
}

/// Soft-knee LUFS normalizer and true anti-clipping peak limiter (`-0.5 dBFS` ceiling).
#[derive(Clone, Debug)]
pub struct LufsLimiter {
    sample_rate: f64,
    rms_sq_env: f64,
    lufs_gain: f64,
    peak_env: f64,
    rms_alpha: f64,
    gain_slew_alpha: f64,
    lim_attack: f64,
    lim_release: f64,
    /// Loudness target and its cached linear RMS equivalent.
    target_db: f64,
    target_rms: f64,
}

impl LufsLimiter {
    /// `-0.5 dBFS` true anti-clipping ceiling (`10^(-0.5 / 20)`).
    pub const CEILING_LINEAR: f64 = 0.944_060_876;

    const KNEE_START: f64 = Self::CEILING_LINEAR * 0.84;
    const KNEE_SPAN: f64 = Self::CEILING_LINEAR - Self::KNEE_START;

    /// Mean square of the `-52 dBFS` gate (`10^(-52 / 10)`).
    const GATE_MEAN_SQUARE: f64 = 6.309_573_444_801_93e-6;
    /// Linear `-9 dB` / `+9 dB` bounds of the loudness gain.
    const MIN_LOUDNESS_GAIN: f64 = 0.354_813_389_233_575_5;
    const MAX_LOUDNESS_GAIN: f64 = 2.818_382_931_264_454;

    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate.max(8000.0);
        Self {
            sample_rate: sr,
            rms_sq_env: 1e-4,
            lufs_gain: 1.0,
            peak_env: 0.0,
            rms_alpha: 1.0 - (-1.0 / (0.400 * sr)).exp(),
            gain_slew_alpha: 1.0 - (-1.0 / (1.200 * sr)).exp(),
            lim_attack: 1.0 - (-1.0 / (0.0003 * sr)).exp(), // 0.3ms fast attack
            lim_release: 1.0 - (-1.0 / (0.060 * sr)).exp(), // 60ms smooth release
            target_db: -14.0,
            target_rms: 10.0_f64.powf(-14.0 / 20.0),
        }
    }

    pub fn reset(&mut self) {
        self.rms_sq_env = 1e-4;
        self.lufs_gain = 1.0;
        self.peak_env = 0.0;
    }

    /// Process a stereo frame through optional LUFS loudness normalization and
    /// always-on soft-knee anti-clipping peak limiter (`-0.5 dBFS` ceiling).
    #[inline]
    pub fn process_stereo(
        &mut self,
        left: f64,
        right: f64,
        lufs_enabled: bool,
        target_lufs: f64,
    ) -> (f64, f64) {
        let mut frame = [[sanitize_f64(left), sanitize_f64(right)]];
        let mut out = [[0.0f32; 2]];
        self.process_block(&mut frame, &mut out, lufs_enabled, target_lufs);
        (out[0][0] as f64, out[0][1] as f64)
    }

    /// [`Self::process_stereo`] over at most [`DSP_BLOCK_FRAMES`] finite `frames`, which are consumed
    /// as scratch space while the limited signal lands in `out`.
    // `clamp` compiles to two compare/select pairs where `max().min()` is two instructions
    #[allow(clippy::manual_clamp)]
    fn process_block(
        &mut self,
        frames: &mut [[f64; 2]],
        out: &mut [[f32; 2]],
        lufs_enabled: bool,
        target_lufs: f64,
    ) {
        let target_db = if target_lufs.is_finite() {
            target_lufs.clamp(-24.0, -6.0)
        } else {
            -14.0
        };
        if target_db != self.target_db {
            self.target_db = target_db;
            self.target_rms = 10.0_f64.powf(target_db / 20.0);
        }

        let mut mean_square = self.rms_sq_env;
        let mut gain = self.lufs_gain;
        let mut peak_env = self.peak_env;
        let mut loudest = peak_env;
        let mut envelope = [0.0f64; DSP_BLOCK_FRAMES];
        for (frame, env) in frames.iter_mut().zip(&mut envelope) {
            let [l, r] = *frame;
            mean_square = one_pole(mean_square, madd(l, l, r * r), self.rms_alpha, 0.5);

            // Only normalize audible signals above -52 dBFS to avoid boosting silence/noise floor
            let desired_gain = if lufs_enabled && mean_square > Self::GATE_MEAN_SQUARE {
                (self.target_rms / mean_square.sqrt())
                    .max(Self::MIN_LOUDNESS_GAIN)
                    .min(Self::MAX_LOUDNESS_GAIN)
            } else {
                1.0
            };
            gain = one_pole(gain, desired_gain, self.gain_slew_alpha, 1.0);
            let [l, r] = [l * gain, r * gain];
            *frame = [l, r];

            // Attack exceeds release, so the larger of the two updates is always the applicable one
            let peak = l.abs().max(r.abs());
            let attacked = one_pole(peak_env, peak, self.lim_attack, 1.0);
            let released = one_pole(peak_env, peak, self.lim_release, 1.0);
            peak_env = attacked.max(released);
            *env = peak_env;
            loudest = loudest.max(peak);
        }
        self.rms_sq_env = sanitize_f64(mean_square);
        self.lufs_gain = gain;
        self.peak_env = sanitize_f64(peak_env);

        if loudest <= Self::KNEE_START {
            for (out, x) in out.as_flattened_mut().iter_mut().zip(frames.as_flattened()) {
                *out = *x as f32;
            }
            return;
        }

        // Fast-attack, smooth-release soft-knee limiter at -0.5 dBFS ceiling
        for ((out, frame), env) in out.iter_mut().zip(&*frames).zip(envelope) {
            let limit = if env > Self::KNEE_START {
                Self::soft_knee(env as f32) as f64 / env
            } else {
                1.0
            };
            *out = [(frame[0] * limit) as f32, (frame[1] * limit) as f32];
        }

        // Instantaneous soft-saturation transient guard: guarantees <= ceiling
        // with zero hard digital clipping even on sudden +24 dB impulses.
        for x in out.as_flattened_mut() {
            let level = x.abs();
            *x = if level > Self::KNEE_START as f32 {
                Self::soft_knee(level).copysign(*x)
            } else {
                *x
            };
        }
    }

    /// Bend a level above the knee into `[KNEE_START, CEILING_LINEAR]`.
    ///
    /// Equals `KNEE_START + KNEE_SPAN * tanh((level - KNEE_START) / KNEE_SPAN)`, written so the
    /// subtracted term is never negative and no level can round past the ceiling.
    #[inline(always)]
    fn soft_knee(level: f32) -> f32 {
        const STEEPNESS: f32 = (2.0 * std::f64::consts::LOG2_E / LufsLimiter::KNEE_SPAN) as f32;
        let bend = exp2_bounded(((level - Self::KNEE_START as f32) * STEEPNESS).min(60.0));
        Self::CEILING_LINEAR as f32 - 2.0 * Self::KNEE_SPAN as f32 / (bend + 1.0)
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }
}

/// Real-Time DSP Processor owned exclusively by the audio output thread.
/// Performs ZERO heap allocations and ZERO lock acquisitions while processing.
pub struct RtDspGraph {
    eq: TenBandEq,
    limiter: LufsLimiter,
    last_eq_gen: u64,
    /// Smoothed linear pre-amp gain (zero zipper noise).
    smoothed_preamp: f64,
    /// Target linear pre-amp gain updated when `eq_generation` bumps.
    target_preamp: f64,
    /// Click-free crossfade mix for EQ+Pre-Amp bypass (`1.0` = active, `0.0` = bypassed).
    eq_wet_mix: f64,
    /// Smoothed master output volume.
    smoothed_volume: f64,
    /// 15ms 1-pole ramp shared by volume, preamp, and bypass crossfades: the fraction of the
    /// distance to the target still remaining after `n + 1` frames.
    ramp_remaining: [f64; DSP_BLOCK_FRAMES],
    /// Low-pass state for keeping sub-bass < 120 Hz mono during M/S spatial widening.
    side_lp_state: f64,
    side_lp_alpha: f64,
    /// Cached per-block control parameters refreshed in `sync_from_atomics()` (avoids 192k/sec per-sample atomic loads).
    cached_bypass: bool,
    cached_lufs_normalize: bool,
    cached_target_lufs: f64,
    cached_spatial_width: f64,
}

impl RtDspGraph {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate.max(8000.0);
        let ramp_decay = (-1.0 / (0.015 * sr)).exp(); // 15ms click-free ramp
        Self {
            eq: TenBandEq::new(sr),
            limiter: LufsLimiter::new(sr),
            last_eq_gen: 0,
            smoothed_preamp: 1.0,
            target_preamp: 1.0,
            eq_wet_mix: 1.0,
            smoothed_volume: 0.85,
            ramp_remaining: std::array::from_fn(|n| ramp_decay.powi(n as i32 + 1)),
            side_lp_state: 0.0,
            side_lp_alpha: 1.0 - (-2.0 * PI * 120.0 / sr).exp(),
            cached_bypass: false,
            cached_lufs_normalize: true,
            cached_target_lufs: -14.0,
            cached_spatial_width: 1.0,
        }
    }

    /// Synchronize EQ coefficients, preamp target & DSP control flags from lock-free atomics when changed.
    #[inline]
    pub fn sync_from_atomics(&mut self, state: &AtomicDspState) {
        let gen = state.eq_generation();
        if gen != self.last_eq_gen {
            self.eq.set_gains(state.eq_gains_db());
            let preamp_db = state.preamp_db().clamp(-12.0, 12.0) as f64;
            self.target_preamp = 10.0_f64.powf(preamp_db / 20.0);
            self.cached_bypass = state.bypass();
            self.cached_lufs_normalize = state.lufs_normalize();
            self.cached_target_lufs = state.target_lufs() as f64;
            self.cached_spatial_width = state.spatial_width() as f64;
            self.last_eq_gen = gen;
        }
    }

    pub fn reset_filter_state(&mut self) {
        self.eq.reset_state();
        self.limiter.reset();
        self.side_lp_state = 0.0;
    }

    /// Process a decoded track stereo frame through:
    /// `Pre-Amp (ramped) -> 10-Band Biquad EQ -> Click-free Bypass Crossfade -> M/S Width -> LUFS + -0.5 dBFS Anti-Clipping Limiter`.
    /// The returned `(l, r)` is the exact post-EQ, pre-volume, pre-ambient signal
    /// sent to the lock-free FFT PCM tap.
    #[inline]
    pub fn process_track_frame(
        &mut self,
        left: f32,
        right: f32,
        _state: &AtomicDspState,
    ) -> (f32, f32) {
        let mut frame = [[left, right]];
        self.process_track_block(&mut frame);
        (frame[0][0], frame[0][1])
    }

    /// [`Self::process_track_frame`] over a block of `[left, right]` frames in place. The result does
    /// not depend on how a stream is split into blocks.
    pub(crate) fn process_track_block(&mut self, frames: &mut [[f32; 2]]) {
        #[inline(always)]
        fn finite(x: f32) -> f64 {
            if x.is_finite() {
                x as f64
            } else {
                0.0
            }
        }

        for dry in frames.chunks_mut(DSP_BLOCK_FRAMES) {
            let mut block = [[0.0f64; 2]; DSP_BLOCK_FRAMES];
            let wet = &mut block[..dry.len()];

            // Smooth pre-amp gain per sample (zero zipper noise)
            let target = self.target_preamp;
            let offset = self.smoothed_preamp - target;
            for ((wet, dry), remaining) in wet.iter_mut().zip(&*dry).zip(&self.ramp_remaining) {
                let preamp = madd(offset, *remaining, target);
                *wet = dry.map(|x| finite(x) * preamp);
            }
            self.smoothed_preamp = ramp_end(offset, target, &self.ramp_remaining[..dry.len()]);

            // Always keep biquad state warm even when bypassing so un-bypassing has zero transient thump
            self.eq.process_block(wet);

            // Smooth bypass crossfade per sample (1.0 = wet active, 0.0 = bypassed)
            let target = if self.cached_bypass { 0.0 } else { 1.0 };
            let offset = self.eq_wet_mix - target;
            if self.cached_bypass || offset != 0.0 {
                for ((wet, dry), remaining) in wet.iter_mut().zip(&*dry).zip(&self.ramp_remaining) {
                    let mix = madd(offset, *remaining, target);
                    for (wet, dry) in wet.iter_mut().zip(dry) {
                        let dry = finite(*dry);
                        *wet = madd(*wet - dry, mix, dry);
                    }
                }
                self.eq_wet_mix = ramp_end(offset, target, &self.ramp_remaining[..dry.len()]);
            }

            // Stereo M/S spatial width with bass-mono coherence below 120 Hz
            let width = self.cached_spatial_width;
            if (width - 1.0).abs() > 0.005 {
                let mut side_lp = self.side_lp_state;
                for frame in wet.iter_mut() {
                    let [l, r] = *frame;
                    let mid = 0.5 * (l + r);
                    let side = 0.5 * (l - r);
                    side_lp = one_pole(side_lp, side, self.side_lp_alpha, 1.0);
                    let side_out = madd(side - side_lp, width, side_lp);
                    *frame = [mid + side_out, mid - side_out];
                }
                self.side_lp_state = sanitize_f64(side_lp);
            }

            self.limiter.process_block(
                wet,
                dry,
                self.cached_lufs_normalize,
                self.cached_target_lufs,
            );
        }
    }

    /// Smoothly ramp master volume one sample forward to prevent zipper noise.
    #[inline]
    pub fn next_smoothed_volume(&mut self, target_volume: f32) -> f32 {
        let mut volume = [0.0];
        self.fill_smoothed_volume(target_volume, &mut volume);
        volume[0]
    }

    /// [`Self::next_smoothed_volume`] for at most [`DSP_BLOCK_FRAMES`] consecutive frames.
    pub(crate) fn fill_smoothed_volume(&mut self, target_volume: f32, volumes: &mut [f32]) {
        let target = target_volume as f64;
        let offset = self.smoothed_volume - target;
        let remaining = &self.ramp_remaining[..volumes.len()];
        for (volume, remaining) in volumes.iter_mut().zip(remaining) {
            *volume = madd(offset, *remaining, target) as f32;
        }
        self.smoothed_volume = ramp_end(offset, target, remaining);
    }
}

/// Value of a one-pole ramp after the frames covered by `remaining`, landing exactly on a zero target.
#[inline]
fn ramp_end(offset: f64, target: f64, remaining: &[f64]) -> f64 {
    remaining.last().map_or(target + offset, |last| {
        sanitize_f64(madd(offset, *last, target))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn biquad_peaking_eq_boost_and_cut_match_center_frequency() {
        let sr = 48_000.0;
        let mut eq = TenBandEq::new(sr);

        // Flat response must be 0 dB across the spectrum
        for &f in &EQ_BAND_FREQUENCIES_HZ {
            assert!(eq.magnitude_db_at(f as f64).abs() < 1e-6);
        }

        // +6 dB boost at 1 kHz (band index 5)
        let mut gains = [0.0f32; 10];
        gains[5] = 6.0;
        eq.set_gains(gains);

        let resp_1k = eq.magnitude_db_at(1000.0);
        let resp_64 = eq.magnitude_db_at(64.0);
        let resp_16k = eq.magnitude_db_at(16_000.0);
        assert!(
            (resp_1k - 6.0).abs() < 0.15,
            "expected ~+6 dB at 1kHz, got {resp_1k:.3} dB"
        );
        assert!(
            resp_64.abs() < 0.25,
            "expected near 0 dB at 64Hz, got {resp_64:.3} dB"
        );
        assert!(
            resp_16k.abs() < 0.25,
            "expected near 0 dB at 16kHz, got {resp_16k:.3} dB"
        );

        // Verify time-domain sine wave gain at 1 kHz matches analytical +6 dB (~2.0x amplitude)
        let mut sum_in_sq = 0.0f64;
        let mut sum_out_sq = 0.0f64;
        for n in 0..8192 {
            let x = (2.0 * PI * 1000.0 * n as f64 / sr).sin() * 0.25;
            let (y, _) = eq.process_stereo(x, x);
            if n >= 2048 {
                sum_in_sq += x * x;
                sum_out_sq += y * y;
            }
        }
        let measured_db = 10.0 * (sum_out_sq / sum_in_sq).log10();
        assert!(
            (measured_db - 6.0).abs() < 0.2,
            "time-domain 1kHz gain expected ~+6 dB, got {measured_db:.3} dB"
        );

        // -9 dB cut at 125 Hz (band index 2)
        let mut cut = [0.0f32; 10];
        cut[2] = -9.0;
        eq.set_gains(cut);
        eq.reset_state();
        let resp_125 = eq.magnitude_db_at(125.0);
        assert!(
            (resp_125 - (-9.0)).abs() < 0.15,
            "expected ~-9 dB at 125Hz, got {resp_125:.3} dB"
        );
    }

    #[test]
    fn eq_presets_produce_distinct_expected_contours() {
        let mut eq = TenBandEq::new(48_000.0);
        eq.set_preset(EqPreset::Bass);
        assert!(eq.magnitude_db_at(64.0) > 4.0);

        eq.set_preset(EqPreset::Vocal);
        assert!(eq.magnitude_db_at(1000.0) > 2.5);
        assert!(eq.magnitude_db_at(64.0) < 0.0);
    }

    #[test]
    fn preamp_and_bypass_crossfade_work_cleanly() {
        let sr = 48_000.0;
        let state = AtomicDspState::new();
        let mut graph = RtDspGraph::new(sr);

        // Set +6 dB preamp and +6 dB at 1 kHz, LUFS off
        let mut settings = DspSettings {
            lufs_normalize: false,
            preamp_db: 6.0,
            bypass: false,
            ..Default::default()
        };
        settings.gains_db[5] = 6.0;
        state.apply_dsp_settings(&settings);
        graph.sync_from_atomics(&state);

        // Run a quiet 1 kHz sine so limiter doesn't engage
        let mut wet_energy = 0.0f64;
        let mut in_energy = 0.0f64;
        for n in 0..8192 {
            let x = (2.0 * PI * 1000.0 * n as f64 / sr).sin() as f32 * 0.05;
            let (y, _) = graph.process_track_frame(x, x, &state);
            if n >= 4096 {
                in_energy += (x as f64).powi(2);
                wet_energy += (y as f64).powi(2);
            }
        }
        let wet_db = 10.0 * (wet_energy / in_energy).log10();
        assert!(
            (wet_db - 12.0).abs() < 0.35,
            "expected +6dB preamp + +6dB EQ = ~+12 dB, got {wet_db:.2} dB"
        );

        // Now enable bypass: output should return cleanly to ~0 dB unity
        settings.bypass = true;
        state.apply_dsp_settings(&settings);
        graph.sync_from_atomics(&state);

        let mut bypass_energy = 0.0f64;
        let mut bypass_in_energy = 0.0f64;
        for n in 0..8192 {
            let x = (2.0 * PI * 1000.0 * n as f64 / sr).sin() as f32 * 0.05;
            let (y, _) = graph.process_track_frame(x, x, &state);
            if n >= 4096 {
                bypass_in_energy += (x as f64).powi(2);
                bypass_energy += (y as f64).powi(2);
            }
        }
        let bypass_db = 10.0 * (bypass_energy / bypass_in_energy).log10();
        assert!(
            bypass_db.abs() < 0.15,
            "expected ~0 dB in bypass mode, got {bypass_db:.2} dB"
        );
    }

    #[test]
    fn limiter_enforces_minus_0_5_dbfs_ceiling_even_on_extreme_boost() {
        let mut lim = LufsLimiter::new(48_000.0);
        for i in 0..4096 {
            let x = (2.0 * PI * 440.0 * i as f64 / 48_000.0).sin() * 8.0;
            let (l, r) = lim.process_stereo(x, -x, false, -14.0);
            assert!(l.is_finite() && r.is_finite());
            assert!(
                l.abs() <= LufsLimiter::CEILING_LINEAR + 1e-6,
                "left sample exceeded -0.5 dBFS ceiling: {l}"
            );
            assert!(
                r.abs() <= LufsLimiter::CEILING_LINEAR + 1e-6,
                "right sample exceeded -0.5 dBFS ceiling: {r}"
            );
        }
    }

    #[test]
    fn sleep_timer_cosine_fade_smoothly_reaches_zero_and_signals_expiry() {
        assert!((sleep_fade_curve(0.0) - 1.0).abs() < 1e-6);
        assert!((sleep_fade_curve(0.5) - 0.5).abs() < 1e-5);
        assert!(sleep_fade_curve(1.0).abs() < 1e-6);

        let state = AtomicDspState::new();
        state.set_sleep_timer_mins(Some(1), 100); // 60s @ 100 Hz = 6000 samples
        let g_start = state.advance_sleep_timer(1);
        assert!(g_start > 0.99);
        let g_mid = state.advance_sleep_timer(3000);
        assert!(g_mid > 0.45 && g_mid < 0.55, "mid gain: {g_mid}");
        let g_end = state.advance_sleep_timer(4000);
        assert_eq!(g_end, 0.0);
        assert!(state.take_sleep_expired());
        assert!(!state.take_sleep_expired());
    }

    #[test]
    fn track_blocks_match_single_frames_for_any_block_size_across_parameter_changes() {
        let state = AtomicDspState::new();
        let mut settings = DspSettings::default();
        settings.apply_preset(EqPreset::Cinema);
        settings.preamp_db = 9.0;
        settings.spatial_width = 1.4;
        settings.lufs_normalize = false;

        let input: Vec<[f32; 2]> = (0..6_000)
            .map(|n| {
                let t = 2.0 * PI * n as f64 / 48_000.0;
                [(90.0 * t).sin() as f32, (1_300.0 * t).sin() as f32 * 0.7]
            })
            .collect();
        // Every segment starts new ramps: bypass and pre-amp change while the previous ones still move
        let render = |block_frames: usize| {
            let mut graph = RtDspGraph::new(48_000.0);
            let mut settings = settings.clone();
            let mut output = input.clone();
            for (segment, frames) in output.chunks_mut(1_000).enumerate() {
                settings.bypass = segment % 2 == 1;
                settings.preamp_db = 9.0 - 3.0 * segment as f32;
                state.apply_dsp_settings(&settings);
                graph.sync_from_atomics(&state);
                for block in frames.chunks_mut(block_frames) {
                    graph.process_track_block(block);
                }
            }
            output
        };

        let single = render(1);
        for block_frames in [7, DSP_BLOCK_FRAMES, DSP_BLOCK_FRAMES + 1, 1_000] {
            for (n, (a, b)) in single.iter().zip(render(block_frames)).enumerate() {
                assert!(
                    (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
                    "block size {block_frames} diverged at frame {n}: {a:?} vs {b:?}"
                );
            }
        }
    }

    #[test]
    fn dsp_sanitizes_nan_inf_and_denormals_without_poisoning_iir_state() {
        let state = AtomicDspState::new();
        let mut bad_settings = DspSettings::default();
        bad_settings.gains_db[2] = f32::NAN;
        bad_settings.gains_db[5] = 6.0;
        bad_settings.preamp_db = f32::INFINITY;
        bad_settings.spatial_width = f32::NEG_INFINITY;
        state.apply_dsp_settings(&bad_settings);

        let mut graph = RtDspGraph::new(48_000.0);
        graph.sync_from_atomics(&state);

        // Feed NaN, +Inf, -Inf, and tiny subnormal samples into active Biquad EQ + Limiter
        for &(l, r) in &[
            (f32::NAN, f32::INFINITY),
            (f32::NEG_INFINITY, 1e-40_f32),
            (0.25, -0.25),
            (0.25, -0.25),
        ] {
            let (ol, or) = graph.process_track_frame(l, r, &state);
            assert!(
                ol.is_finite() && or.is_finite(),
                "DSP output poisoned by non-finite input: ({ol}, {or})"
            );
            assert!(ol.abs() <= 1.0 && or.abs() <= 1.0);
        }
    }
}
