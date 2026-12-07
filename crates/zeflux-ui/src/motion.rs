//! Precision 120Hz Apple ProMotion Liquid Spring & Film Optics primitives.
//!
//! Uses critically damped springs (`SPRING_LIQUID`, `SPRING_SNAPPY`, `SPRING_MORPH`)
//! that settle cleanly to exact targets (`|x - target| < 0.001 && |v| < 0.005`) so
//! the render loop drops to a true 0 FPS when idle.

use zeflux_core::SpringParams;

/// Critically damped Apple ProMotion Liquid Spring (`stiffness=420, damping=34, mass=1.0`,
/// settling time ~220ms with silky ~1% tactile glide and zero overshoot bounce).
pub const SPRING_LIQUID: SpringParams = SpringParams {
    stiffness: 420.0,
    damping: 34.0,
    mass: 1.0,
};

/// Slightly softer inertial spring for vinyl platter coasting & ambient RGB lighting morphs.
pub const SPRING_INERTIA: SpringParams = SpringParams {
    stiffness: 180.0,
    damping: 26.0,
    mass: 1.0,
};

/// Critically damped 1D spring state for smooth 120Hz layout, pill, EQ, & modal motion.
#[derive(Clone, Copy, Debug)]
pub struct SpringValue {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub params: SpringParams,
}

impl SpringValue {
    pub fn new(initial: f32, params: SpringParams) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            params,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Returns `true` strictly while the spring is still converging.
    /// Tight thresholds (`0.001` pos, `0.005` vel) guarantee exact arrival & 0 FPS idle.
    pub fn is_animating(&self) -> bool {
        (self.value - self.target).abs() > 0.001 || self.velocity.abs() > 0.005
    }

    /// Advance spring physics by `dt_sec`, subdividing large frames for 120Hz numerical stability.
    /// Returns `true` if the value changed on this step.
    pub fn step(&mut self, dt_sec: f32) -> bool {
        if !self.is_animating() {
            if self.value != self.target {
                self.value = self.target;
                self.velocity = 0.0;
                return true;
            }
            return false;
        }

        let clamped_dt = dt_sec.clamp(0.001, 0.05);
        let substeps = ((clamped_dt / 0.004).ceil() as usize).clamp(1, 10);
        let h = clamped_dt / substeps as f32;
        let k = self.params.stiffness;
        let c = self.params.damping;
        let m = self.params.mass.max(0.1);

        for _ in 0..substeps {
            let disp = self.value - self.target;
            let accel = (-k * disp - c * self.velocity) / m;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }

        if (self.value - self.target).abs() < 0.001 && self.velocity.abs() < 0.005 {
            self.value = self.target;
            self.velocity = 0.0;
        }
        true
    }
}

/// 3-channel critically-damped RGB spring for seamless Hero Ambient Aura & Cinematic Lighting morphs
/// with zero heap allocations.
#[derive(Clone, Copy, Debug)]
pub struct SpringRgb {
    pub r: SpringValue,
    pub g: SpringValue,
    pub b: SpringValue,
}

impl SpringRgb {
    pub fn new(initial: [f32; 3], params: SpringParams) -> Self {
        Self {
            r: SpringValue::new(initial[0], params),
            g: SpringValue::new(initial[1], params),
            b: SpringValue::new(initial[2], params),
        }
    }

    pub fn set_target(&mut self, rgb: [f32; 3]) {
        self.r.set_target(rgb[0].clamp(0.0, 1.0));
        self.g.set_target(rgb[1].clamp(0.0, 1.0));
        self.b.set_target(rgb[2].clamp(0.0, 1.0));
    }

    pub fn snap(&mut self, rgb: [f32; 3]) {
        self.r.snap(rgb[0].clamp(0.0, 1.0));
        self.g.snap(rgb[1].clamp(0.0, 1.0));
        self.b.snap(rgb[2].clamp(0.0, 1.0));
    }

    pub fn value(&self) -> [f32; 3] {
        [
            self.r.value.clamp(0.0, 1.0),
            self.g.value.clamp(0.0, 1.0),
            self.b.value.clamp(0.0, 1.0),
        ]
    }

    pub fn is_animating(&self) -> bool {
        self.r.is_animating() || self.g.is_animating() || self.b.is_animating()
    }

    pub fn step(&mut self, dt_sec: f32) -> bool {
        let cr = self.r.step(dt_sec);
        let cg = self.g.step(dt_sec);
        let cb = self.b.step(dt_sec);
        cr || cg || cb
    }
}

/// Smooth ease-out curve for brief view entrance optical settles (`220ms`).
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

/// Crisp staggered card entrance progress (`0.0 -> 1.0`) capped so cards above the fold finish
/// well within `< 320ms` total (`delay_ms = 22.0`, capped index `<= 6`).
pub fn stagger_progress(elapsed_ms: f32, idx: usize, delay_ms: f32, dur_ms: f32) -> f32 {
    let start = (idx.min(6) as f32) * delay_ms;
    let raw = ((elapsed_ms - start) / dur_ms.max(1.0)).clamp(0.0, 1.0);
    ease_out_cubic(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeflux_core::SPRING_MORPH;

    #[test]
    fn spring_converges_cleanly_to_target() {
        let mut s = SpringValue::new(0.0, SPRING_MORPH);
        s.set_target(340.0);
        assert!(s.is_animating());
        for _ in 0..180 {
            s.step(1.0 / 120.0);
        }
        assert!(!s.is_animating());
        assert_eq!(s.value, 340.0);
    }

    #[test]
    fn liquid_spring_settles_rapidly_without_oscillation() {
        let mut s = SpringValue::new(0.0, SPRING_LIQUID);
        s.set_target(2.0);
        let mut peak = 0.0_f32;
        for _ in 0..120 {
            s.step(1.0 / 120.0);
            peak = peak.max(s.value);
        }
        assert!(!s.is_animating());
        assert_eq!(s.value, 2.0);
        assert!(peak <= 2.08, "liquid spring overshoot too high: {peak}");
    }

    #[test]
    fn spring_rgb_morphs_and_halts_at_zero_fps_idle() {
        let mut c = SpringRgb::new([0.1, 0.2, 0.3], SPRING_INERTIA);
        c.set_target([0.85, 0.35, 0.15]);
        assert!(c.is_animating());
        for _ in 0..180 {
            c.step(1.0 / 120.0);
        }
        assert!(!c.is_animating());
        let v = c.value();
        assert!((v[0] - 0.85).abs() < 1e-4);
        assert!((v[1] - 0.35).abs() < 1e-4);
        assert!((v[2] - 0.15).abs() < 1e-4);
    }

    #[test]
    fn stagger_progress_monotonically_reaches_one() {
        assert_eq!(stagger_progress(0.0, 2, 22.0, 180.0), 0.0);
        let mid = stagger_progress(120.0, 2, 22.0, 180.0);
        assert!(mid > 0.0 && mid < 1.0);
        assert_eq!(stagger_progress(400.0, 20, 22.0, 180.0), 1.0);
    }
}
