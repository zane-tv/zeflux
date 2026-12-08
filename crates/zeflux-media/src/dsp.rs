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
    // Left state
    z1_l: f64,
    z2_l: f64,
    // Right state
    z1_r: f64,
    z2_r: f64,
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
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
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
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    /// Process one stereo frame in-place using Direct Form II Transposed.
    /// Sanitizes `NaN`/`Inf` inputs and flushes subnormal delay lines to zero.
    #[inline]
    pub fn process_stereo(&mut self, left: f64, right: f64) -> (f64, f64) {
        let l = sanitize_f64(left);
        let r = sanitize_f64(right);
        if self.bypass {
            return (l, r);
        }

        let y_l = sanitize_f64(self.b0 * l + self.z1_l);
        self.z1_l = sanitize_f64(self.b1 * l - self.a1 * y_l + self.z2_l);
        self.z2_l = sanitize_f64(self.b2 * l - self.a2 * y_l);

        let y_r = sanitize_f64(self.b0 * r + self.z1_r);
        self.z1_r = sanitize_f64(self.b1 * r - self.a1 * y_r + self.z2_r);
        self.z2_r = sanitize_f64(self.b2 * r - self.a2 * y_r);

        (y_l, y_r)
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
    pub fn process_stereo(&mut self, mut left: f64, mut right: f64) -> (f64, f64) {
        for band in &mut self.bands {
            (left, right) = band.process_stereo(left, right);
        }
        (left, right)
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
}

impl LufsLimiter {
    /// `-0.5 dBFS` true anti-clipping ceiling (`10^(-0.5 / 20)`).
    pub const CEILING_LINEAR: f64 = 0.944_060_876;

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
        let mut left = sanitize_f64(left);
        let mut right = sanitize_f64(right);
        let energy = 0.5 * (left * left + right * right);
        self.rms_sq_env = sanitize_f64(self.rms_sq_env + self.rms_alpha * (energy - self.rms_sq_env));

        if lufs_enabled {
            let rms = self.rms_sq_env.max(1e-10).sqrt();
            let current_db = 20.0 * rms.log10();
            let target = if target_lufs.is_finite() {
                target_lufs.clamp(-24.0, -6.0)
            } else {
                -14.0
            };
            // Only normalize audible signals above -52 dBFS to avoid boosting silence/noise floor
            let desired_gain = if current_db > -52.0 {
                let delta_db = (target - current_db).clamp(-9.0, 9.0);
                10.0_f64.powf(delta_db / 20.0)
            } else {
                1.0
            };
            self.lufs_gain += self.gain_slew_alpha * (desired_gain - self.lufs_gain);
            if !self.lufs_gain.is_finite() {
                self.lufs_gain = 1.0;
            }
            left *= self.lufs_gain;
            right *= self.lufs_gain;
        } else {
            self.lufs_gain += self.gain_slew_alpha * (1.0 - self.lufs_gain);
            if !self.lufs_gain.is_finite() {
                self.lufs_gain = 1.0;
            }
            left *= self.lufs_gain;
            right *= self.lufs_gain;
        }

        // Fast-attack, smooth-release soft-knee limiter at -0.5 dBFS ceiling
        let peak = left.abs().max(right.abs());
        let env_coeff = if peak > self.peak_env {
            self.lim_attack
        } else {
            self.lim_release
        };
        self.peak_env = sanitize_f64(self.peak_env + env_coeff * (peak - self.peak_env));

        let ceiling = Self::CEILING_LINEAR;
        let knee_start = ceiling * 0.84;
        if self.peak_env > knee_start {
            let over = self.peak_env - knee_start;
            let knee_span = ceiling - knee_start;
            let limited_peak = knee_start + knee_span * (over / knee_span).tanh();
            let lim_gain = (limited_peak / self.peak_env).min(1.0);
            left *= lim_gain;
            right *= lim_gain;
        }

        // Instantaneous soft-saturation transient guard: guarantees <= ceiling
        // with zero hard digital clipping even on sudden +24 dB impulses.
        let guard = |x: f64| -> f64 {
            let sx = sanitize_f64(x);
            let ax = sx.abs();
            if ax <= knee_start {
                sx
            } else {
                let sign = sx.signum();
                let knee_span = ceiling - knee_start;
                let excess = (ax - knee_start) / knee_span;
                (sign * (knee_start + knee_span * excess.tanh())).clamp(-1.0, 1.0)
            }
        };

        (guard(left), guard(right))
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }
}

/// Real-Time DSP Processor owned exclusively by the audio output thread.
/// Performs ZERO heap allocations and ZERO lock acquisitions during `process_track_frame`.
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
    /// 15ms 1-pole smoothing factor for volume, preamp, and bypass crossfades.
    ramp_alpha: f64,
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
        Self {
            eq: TenBandEq::new(sr),
            limiter: LufsLimiter::new(sr),
            last_eq_gen: 0,
            smoothed_preamp: 1.0,
            target_preamp: 1.0,
            eq_wet_mix: 1.0,
            smoothed_volume: 0.85,
            ramp_alpha: 1.0 - (-1.0 / (0.015 * sr)).exp(), // 15ms click-free ramp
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
        let dry_l = sanitize_f64(left as f64);
        let dry_r = sanitize_f64(right as f64);

        // Smooth pre-amp gain per sample (zero zipper noise)
        self.smoothed_preamp += self.ramp_alpha * (self.target_preamp - self.smoothed_preamp);

        // Smooth bypass crossfade per sample (1.0 = wet active, 0.0 = bypassed)
        let target_wet = if self.cached_bypass { 0.0 } else { 1.0 };
        self.eq_wet_mix += self.ramp_alpha * (target_wet - self.eq_wet_mix);

        // Always keep biquad state warm even when bypassing so un-bypassing has zero transient thump
        let pre_l = dry_l * self.smoothed_preamp;
        let pre_r = dry_r * self.smoothed_preamp;
        let (wet_l, wet_r) = self.eq.process_stereo(pre_l, pre_r);

        let mix = self.eq_wet_mix;
        let mut l = dry_l + (wet_l - dry_l) * mix;
        let mut r = dry_r + (wet_r - dry_r) * mix;

        // Stereo M/S spatial width with bass-mono coherence below 120 Hz
        let width = self.cached_spatial_width;
        if (width - 1.0).abs() > 0.005 {
            let mid = 0.5 * (l + r);
            let side = 0.5 * (l - r);
            self.side_lp_state =
                sanitize_f64(self.side_lp_state + self.side_lp_alpha * (side - self.side_lp_state));
            let side_hi = side - self.side_lp_state;
            let side_out = self.side_lp_state + side_hi * width;
            l = mid + side_out;
            r = mid - side_out;
        }

        let (out_l, out_r) = self.limiter.process_stereo(
            l,
            r,
            self.cached_lufs_normalize,
            self.cached_target_lufs,
        );
        ((out_l as f32).clamp(-1.0, 1.0), (out_r as f32).clamp(-1.0, 1.0))
    }

    /// Smoothly ramp master volume one sample forward to prevent zipper noise.
    #[inline]
    pub fn next_smoothed_volume(&mut self, target_volume: f32) -> f32 {
        self.smoothed_volume += self.ramp_alpha * (target_volume as f64 - self.smoothed_volume);
        self.smoothed_volume as f32
    }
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
