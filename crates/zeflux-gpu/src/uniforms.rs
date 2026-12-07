use bytemuck::{Pod, Zeroable};
use zeflux_core::{AudioMetrics, EcoRenderPolicy, VisualizerMode};

/// Default Zeflux chromatic visual spark constants (sRGB 0..1 matching `Bgra8Unorm`).
pub const SPARK_VIOLET_RGB: [f32; 3] = [0.01569, 0.27843, 1.00000]; // #0447ff
pub const SPARK_EMBER_RGB: [f32; 3] = [1.00000, 0.27843, 0.01569]; // #ff4704
pub const SPARK_ROSE_RGB: [f32; 3] = [1.00000, 0.23922, 0.54510]; // #ff3d8b
pub const EGGSHELL_RGB: [f32; 3] = [0.99215, 0.98823, 0.98823]; // #fdfcfc
pub const OBSIDIAN_RGB: [f32; 3] = [0.04314, 0.03922, 0.03529]; // #0b0a09

/// Strict 16-byte-aligned 512-byte uniform contract shared with all Zeflux WGSL shaders.
///
/// Every `vec4<f32>` sits at a 16-byte boundary, `resolution` (`vec2<f32>`) sits at offset 16
/// (8-byte aligned), and the 64 Bark perceptual bands are packed into `[[f32; 4]; 16]`
/// (`array<vec4<f32>, 16>` in WGSL) to satisfy WGSL uniform address space stride rules.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct AudioFrameUniforms {
    // --- Block 0 (Offset 0..16): Time & Dual-Atmosphere Morph ---
    pub time_sec: f32,     // 0
    pub delta_time: f32,   // 4
    pub atmosphere_t: f32, // 8   (0.0 = Editorial Light, 1.0 = Obsidian Cinema)
    pub morph_t: f32,      // 12  (0.0 = Cinema Video, 1.0 = Audio Studio)

    // --- Block 1 (Offset 16..32): Viewport & Playback State ---
    pub resolution: [f32; 2], // 16..24 (offscreen physical pixels)
    pub dpi_scale: f32,       // 24
    pub is_playing: f32,      // 28  (smoothed 0.0..1.0)

    // --- Block 2 (Offset 32..48): Macro Frequency Envelopes A ---
    pub sub_bass: f32, // 32  (20-80 Hz)
    pub bass: f32,     // 36  (80-250 Hz)
    pub low_mid: f32,  // 40  (250-500 Hz)
    pub mid: f32,      // 44  (500-1000 Hz)

    // --- Block 3 (Offset 48..64): Macro Frequency Envelopes B & Dynamics ---
    pub vocal: f32,      // 48  (1000-4000 Hz)
    pub treble: f32,     // 52  (4000-18000 Hz)
    pub rms: f32,        // 56
    pub beat_pulse: f32, // 60  (sharp 1.0 onset, exponential decay)

    // --- Block 4 (Offset 64..80): Spectral Shape & Scene Seed ---
    pub flux: f32,              // 64  (spectral flux)
    pub centroid: f32,          // 68  (normalized 0.0..1.0 brightness)
    pub playback_progress: f32, // 72  (0.0..1.0)
    pub scene_seed: f32,        // 76  (deterministic per-track visual phase offset)

    // --- Block 5 (Offset 80..96): Mode & Eco Quality Flags ---
    pub visualizer_mode: u32, // 80  (0=Orb, 1=Silk, 2=Aurora, 3=Lyrics)
    pub eco_quality: u32,     // 84  (0=Full120, 1=Balanced60, 2=Eco30)
    pub _pad0: u32,           // 88
    pub _pad1: u32,           // 92

    // --- Blocks 6..15 (Offset 96..256): Colors (10 x vec4<f32>, sRGB 0..1) ---
    pub spark_violet: [f32; 4],     // 96..112  (#0447ff)
    pub spark_ember: [f32; 4],      // 112..128 (#ff4704)
    pub spark_rose: [f32; 4],       // 128..144 (#ff3d8b)
    pub canvas_color: [f32; 4],     // 144..160 (lerped #fdfcfc <-> #0b0a09)
    pub track_accent_a: [f32; 4],   // 160..176 (track tint A)
    pub track_accent_b: [f32; 4],   // 176..192 (track tint B)
    pub track_accent_c: [f32; 4],   // 192..208 (track tint C)
    pub aura_edge_top: [f32; 4],    // 208..224 (EMA smoothed perimeter RGB)
    pub aura_edge_bottom: [f32; 4], // 224..240
    pub aura_edge_sides: [f32; 4],  // 240..256

    // --- Blocks 16..31 (Offset 256..512): 64 Perceptual Bark Bands ---
    pub bark_bands: [[f32; 4]; 16], // 256..512 (64 f32 packed as 16 vec4<f32>)
}

// Compile-time layout assertions matching `src/shaders/common.wgsl`.
const _: () = {
    assert!(std::mem::size_of::<AudioFrameUniforms>() == 512);
    assert!(std::mem::size_of::<AudioFrameUniforms>().is_multiple_of(16));
    assert!(std::mem::offset_of!(AudioFrameUniforms, resolution) == 16);
    assert!(std::mem::offset_of!(AudioFrameUniforms, sub_bass) == 32);
    assert!(std::mem::offset_of!(AudioFrameUniforms, vocal) == 48);
    assert!(std::mem::offset_of!(AudioFrameUniforms, flux) == 64);
    assert!(std::mem::offset_of!(AudioFrameUniforms, visualizer_mode) == 80);
    assert!(std::mem::offset_of!(AudioFrameUniforms, spark_violet) == 96);
    assert!(std::mem::offset_of!(AudioFrameUniforms, bark_bands) == 256);
};

impl Default for AudioFrameUniforms {
    fn default() -> Self {
        Self {
            time_sec: 0.0,
            delta_time: 1.0 / 60.0,
            atmosphere_t: 1.0,
            morph_t: 1.0,
            resolution: [960.0, 540.0],
            dpi_scale: 1.0,
            is_playing: 0.0,
            sub_bass: 0.0,
            bass: 0.0,
            low_mid: 0.0,
            mid: 0.0,
            vocal: 0.0,
            treble: 0.0,
            rms: 0.0,
            beat_pulse: 0.0,
            flux: 0.0,
            centroid: 0.35,
            playback_progress: 0.0,
            scene_seed: 1.25,
            visualizer_mode: 0,
            eco_quality: 0,
            _pad0: 0,
            _pad1: 0,
            spark_violet: rgb_to_vec4(SPARK_VIOLET_RGB),
            spark_ember: rgb_to_vec4(SPARK_EMBER_RGB),
            spark_rose: rgb_to_vec4(SPARK_ROSE_RGB),
            canvas_color: rgb_to_vec4(OBSIDIAN_RGB),
            track_accent_a: rgb_to_vec4(SPARK_VIOLET_RGB),
            track_accent_b: rgb_to_vec4(SPARK_EMBER_RGB),
            track_accent_c: rgb_to_vec4(SPARK_ROSE_RGB),
            aura_edge_top: rgb_to_vec4(SPARK_VIOLET_RGB),
            aura_edge_bottom: rgb_to_vec4(SPARK_EMBER_RGB),
            aura_edge_sides: rgb_to_vec4(SPARK_ROSE_RGB),
            bark_bands: [[0.0; 4]; 16],
        }
    }
}

impl AudioFrameUniforms {
    /// Populate acoustic envelopes and 64 Bark bands from `zeflux_core::AudioMetrics`.
    pub fn apply_metrics(&mut self, metrics: &AudioMetrics) {
        self.sub_bass = sanitize01(metrics.sub_bass);
        self.bass = sanitize01(metrics.bass);
        self.low_mid = sanitize01(metrics.low_mid);
        self.mid = sanitize01(metrics.mid);
        self.vocal = sanitize01(metrics.vocal);
        self.treble = sanitize01(metrics.treble);
        self.rms = sanitize01(metrics.rms);
        self.beat_pulse = sanitize01(metrics.beat_pulse);
        self.flux = sanitize01(metrics.flux);
        self.centroid = sanitize01(metrics.centroid);

        for (dst, chunk) in self.bark_bands.iter_mut().zip(metrics.bands.as_chunks::<4>().0) {
            *dst = [
                sanitize01(chunk[0]),
                sanitize01(chunk[1]),
                sanitize01(chunk[2]),
                sanitize01(chunk[3]),
            ];
        }
    }

    /// Update Dual-Atmosphere factor (`0.0 = Editorial Light`, `1.0 = Obsidian Cinema`)
    /// and sync `canvas_color`.
    pub fn set_atmosphere(&mut self, atmosphere_t: f32) {
        let t = sanitize01(atmosphere_t);
        self.atmosphere_t = t;
        self.canvas_color = [
            EGGSHELL_RGB[0] + (OBSIDIAN_RGB[0] - EGGSHELL_RGB[0]) * t,
            EGGSHELL_RGB[1] + (OBSIDIAN_RGB[1] - EGGSHELL_RGB[1]) * t,
            EGGSHELL_RGB[2] + (OBSIDIAN_RGB[2] - EGGSHELL_RGB[2]) * t,
            1.0,
        ];
    }

    /// Set track-derived accent palette (blended subtly with Zeflux's signature sparks inside shaders).
    pub fn set_track_palette(&mut self, palette: [[f32; 3]; 3]) {
        self.track_accent_a = rgb_to_vec4(palette[0]);
        self.track_accent_b = rgb_to_vec4(palette[1]);
        self.track_accent_c = rgb_to_vec4(palette[2]);
    }

    /// Encode active `VisualizerMode` into uniform flag (`0=Orb, 1=Silk, 2=Aurora, 3=Lyrics, 4=Pulse`).
    pub fn set_visualizer_mode(&mut self, mode: VisualizerMode) {
        self.visualizer_mode = match mode {
            VisualizerMode::Orb => 0,
            VisualizerMode::Silk => 1,
            VisualizerMode::Aurora => 2,
            VisualizerMode::Lyrics => 3,
            VisualizerMode::Pulse => 4,
        };
    }

    /// Encode active `EcoRenderPolicy` into shader quality tier.
    pub fn set_eco_policy(&mut self, policy: EcoRenderPolicy) {
        self.eco_quality = match policy {
            EcoRenderPolicy::Full120Fps => 0,
            EcoRenderPolicy::Balanced60Fps => 1,
            EcoRenderPolicy::Eco30Fps | EcoRenderPolicy::Suspended0Fps => 2,
        };
    }
}

/// Deterministic per-track visual phase seed in `0.0..10.0`.
pub fn scene_seed_from_id(id: &str) -> f32 {
    let mut hash: u64 = 5381;
    let bytes = if id.is_empty() { b"zeflux" } else { id.as_bytes() };
    for &b in bytes {
        hash = ((hash << 5).wrapping_add(hash)) ^ (b as u64);
    }
    ((hash % 1000) as f32) / 100.0
}

#[inline]
fn rgb_to_vec4(rgb: [f32; 3]) -> [f32; 4] {
    [
        sanitize01(rgb[0]),
        sanitize01(rgb[1]),
        sanitize01(rgb[2]),
        1.0,
    ]
}

#[inline]
fn sanitize01(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}
