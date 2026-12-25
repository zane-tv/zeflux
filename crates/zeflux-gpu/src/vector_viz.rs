//! Shared contract of the zero-shader vector instruments (`Pulse`, `Ridge`, `Grille`):
//! one immutable input per frame, plus the memory each instrument keeps between frames
//! (peak hold, spectral history, travelling wavefronts). `0 MB` `wgpu` VRAM in every mode.

use crate::grille::{paint_grille_visualizer, GrilleMemory};
use crate::pulse::{paint_pulse_visualizer, PulseMemory};
use crate::ridge::{paint_ridge_visualizer, RidgeMemory};
use gpui::{Bounds, Pixels, Window};
use zeflux_core::{AudioMetrics, VisualizerMode};

/// Everything a vector instrument needs to draw one frame.
#[derive(Clone, Copy, Debug)]
pub struct VectorVizFrame {
    pub metrics: AudioMetrics,
    pub aura_rgb: [f32; 3],
    pub time_sec: f32,
    pub vinyl_angle_rad: f32,
    /// Track position in `0.0..=1.0` (`0.0` while the duration is unknown).
    pub playback_progress: f32,
    pub atmosphere_t: f32,
    pub glass_t: f32,
    pub is_playing: bool,
}

/// Per-instrument temporal memory, stepped on the UI tick and read while painting.
#[derive(Default)]
pub struct VectorVizState {
    pulse: PulseMemory,
    ridge: RidgeMemory,
    grille: GrilleMemory,
}

impl VectorVizState {
    /// Advance the memory of `mode` by `dt_sec`. With `live == false` the instrument eases to rest.
    /// Returns `true` while the picture still changes on its own, so a paused Stage can finish
    /// settling and then stop repainting.
    pub fn step(
        &mut self,
        mode: VisualizerMode,
        metrics: &AudioMetrics,
        dt_sec: f32,
        live: bool,
    ) -> bool {
        match mode {
            VisualizerMode::Pulse => self.pulse.step(metrics, dt_sec, live),
            VisualizerMode::Ridge => self.ridge.step(metrics, dt_sec, live),
            VisualizerMode::Grille => self.grille.step(metrics, dt_sec, live),
            VisualizerMode::Orb | VisualizerMode::Aurora | VisualizerMode::Lyrics => false,
        }
    }
}

/// Paint the vector instrument selected by `mode` over a transparent backdrop.
/// No-op for modes that are not vector instruments.
pub fn paint_vector_visualizer(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    mode: VisualizerMode,
    state: &VectorVizState,
    frame: &VectorVizFrame,
) {
    match mode {
        VisualizerMode::Pulse => paint_pulse_visualizer(window, bounds, &state.pulse, frame),
        VisualizerMode::Ridge => paint_ridge_visualizer(window, bounds, &state.ridge, frame),
        VisualizerMode::Grille => paint_grille_visualizer(window, bounds, &state.grille, frame),
        VisualizerMode::Orb | VisualizerMode::Aurora | VisualizerMode::Lyrics => {}
    }
}
