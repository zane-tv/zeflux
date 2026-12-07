// Zeflux GPU Shader Engine — Shared Uniform Contract, Noise & Optics Prelude
// Exact 512-byte 16-byte-aligned layout matching Rust #[repr(C)] AudioFrameUniforms.

struct AudioFrameUniforms {
    // Block 0 (Offset 0..16): Time & Dual-Atmosphere Morph
    time_sec: f32,
    delta_time: f32,
    atmosphere_t: f32,
    morph_t: f32,

    // Block 1 (Offset 16..32): Viewport & Playback State
    resolution: vec2<f32>,
    dpi_scale: f32,
    is_playing: f32,

    // Block 2 (Offset 32..48): Macro Frequency Envelopes A
    sub_bass: f32,
    bass: f32,
    low_mid: f32,
    mid: f32,

    // Block 3 (Offset 48..64): Macro Frequency Envelopes B & Dynamics
    vocal: f32,
    treble: f32,
    rms: f32,
    beat_pulse: f32,

    // Block 4 (Offset 64..80): Spectral Shape & Scene Seed
    flux: f32,
    centroid: f32,
    playback_progress: f32,
    scene_seed: f32,

    // Block 5 (Offset 80..96): Mode & Eco Quality Flags
    visualizer_mode: u32,
    eco_quality: u32,
    _pad0: u32,
    _pad1: u32,

    // Blocks 6..15 (Offset 96..256): 10 x vec4<f32> sRGB 0..1 Colors
    spark_violet: vec4<f32>,
    spark_ember: vec4<f32>,
    spark_rose: vec4<f32>,
    canvas_color: vec4<f32>,
    track_accent_a: vec4<f32>,
    track_accent_b: vec4<f32>,
    track_accent_c: vec4<f32>,
    aura_edge_top: vec4<f32>,
    aura_edge_bottom: vec4<f32>,
    aura_edge_sides: vec4<f32>,

    // Blocks 16..31 (Offset 256..512): 64 Perceptual Bark Bands packed as 16 x vec4<f32>
    bark_bands: array<vec4<f32>, 16>,
};

@group(0) @binding(0)
var<uniform> u: AudioFrameUniforms;

// Zeflux Dual-Atmosphere Palette Constants (sRGB 0..1 matching Bgra8Unorm)
const EGGSHELL: vec3<f32>     = vec3<f32>(0.99215, 0.98823, 0.98823); // #fdfcfc
const WARM_TAUPE: vec3<f32>   = vec3<f32>(0.96078, 0.95294, 0.94510); // #f5f3f1
const OBSIDIAN: vec3<f32>     = vec3<f32>(0.04314, 0.03922, 0.03529); // #0b0a09
const CHALK: vec3<f32>        = vec3<f32>(0.96863, 0.96078, 0.94902); // #f7f5f2
const VIOLET_SPARK: vec3<f32> = vec3<f32>(0.01569, 0.27843, 1.00000); // #0447ff
const EMBER_ORANGE: vec3<f32> = vec3<f32>(1.00000, 0.27843, 0.01569); // #ff4704
const ROSE_HARM: vec3<f32>    = vec3<f32>(1.00000, 0.23922, 0.54510); // #ff3d8b

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let xy = pos[vid];
    return vec4<f32>(xy, 0.0, 1.0);
}

// Direction-agnostic smoothstep (safe on Metal even when e0 > e1)
fn sstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn sample_bark(idx: u32) -> f32 {
    let clamped = min(idx, 63u);
    let v = u.bark_bands[clamped >> 2u];
    let lane = clamped & 3u;
    if (lane == 0u) { return v.x; }
    if (lane == 1u) { return v.y; }
    if (lane == 2u) { return v.z; }
    return v.w;
}

fn sample_band16(idx: u32) -> f32 {
    let v = u.bark_bands[min(idx, 15u)];
    return (v.x + v.y + v.z + v.w) * 0.25;
}

// Interleaved gradient blue-noise-like 24fps film grain
fn ign(p: vec2<f32>) -> f32 {
    let magic = vec3<f32>(0.06711056, 0.00583715, 52.9829189);
    return fract(magic.z * fract(dot(p, magic.xy)));
}

fn film_grain(fc: vec2<f32>, t: f32) -> f32 {
    let f = floor(t * 24.0);
    let n = ign(fc + vec2<f32>(f * 37.0, f * 17.0));
    return n - 0.5;
}

// ACES-inspired filmic soft tone curve
fn filmic_tone(x: vec3<f32>) -> vec3<f32> {
    let a = x * (2.51 * x + 0.03);
    let b = x * (2.43 * x + 0.59) + 0.14;
    return clamp(a / b, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn rot2(a: f32) -> mat2x2<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat2x2<f32>(c, -s, s, c);
}

// Spectral 3-stop gradient (Violet -> Rose -> Ember) avoiding muddy blue+orange complement gray
fn spectral_ramp(x: f32, c_a: vec3<f32>, c_b: vec3<f32>, c_c: vec3<f32>) -> vec3<f32> {
    let t = clamp(x, 0.0, 1.0);
    if (t < 0.52) {
        return mix(c_a, c_c, sstep(0.0, 0.52, t));
    }
    return mix(c_c, c_b, sstep(0.52, 1.0, t));
}

// 2D & 3D Ashima Simplex Noise
fn mod289_2(x: vec2<f32>) -> vec2<f32> { return x - floor(x * (1.0 / 289.0)) * 289.0; }
fn mod289_3(x: vec3<f32>) -> vec3<f32> { return x - floor(x * (1.0 / 289.0)) * 289.0; }
fn mod289_4(x: vec4<f32>) -> vec4<f32> { return x - floor(x * (1.0 / 289.0)) * 289.0; }
fn permute3(x: vec3<f32>) -> vec3<f32> { return mod289_3(((x * 34.0) + 1.0) * x); }
fn permute4(x: vec4<f32>) -> vec4<f32> { return mod289_4(((x * 34.0) + 1.0) * x); }
fn taylor_inv_sqrt(r: vec4<f32>) -> vec4<f32> { return 1.79284291400159 - 0.85373472095314 * r; }

fn snoise2(v: vec2<f32>) -> f32 {
    let C = vec4<f32>(0.211324865405187, 0.366025403784439, -0.577350269189626, 0.024390243902439);
    var i = floor(v + dot(v, C.yy));
    let x0 = v - i + dot(i, C.xx);
    let i1 = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), x0.x > x0.y);
    let x12_raw = x0.xyxy + C.xxzz;
    let x12 = vec4<f32>(x12_raw.xy - i1, x12_raw.zw);
    i = mod289_2(i);
    let p = permute3(permute3(i.y + vec3<f32>(0.0, i1.y, 1.0)) + i.x + vec3<f32>(0.0, i1.x, 1.0));
    var m = max(
        vec3<f32>(0.5) - vec3<f32>(dot(x0, x0), dot(x12.xy, x12.xy), dot(x12.zw, x12.zw)),
        vec3<f32>(0.0)
    );
    m = m * m;
    m = m * m;
    let x = 2.0 * fract(p * C.www) - 1.0;
    let h = abs(x) - 0.5;
    let ox = floor(x + 0.5);
    let a0 = x - ox;
    m = m * (1.79284291400159 - 0.85373472095314 * (a0 * a0 + h * h));
    let gx = a0.x * x0.x + h.x * x0.y;
    let gyz = a0.yz * x12.xz + h.yz * x12.yw;
    let g = vec3<f32>(gx, gyz.x, gyz.y);
    return 130.0 * dot(m, g);
}

fn snoise3(v: vec3<f32>) -> f32 {
    let C = vec2<f32>(1.0 / 6.0, 1.0 / 3.0);
    let D = vec4<f32>(0.0, 0.5, 1.0, 2.0);
    var i = floor(v + dot(v, C.yyy));
    let x0 = v - i + dot(i, C.xxx);
    let g = step(x0.yzx, x0.xyz);
    let l = vec3<f32>(1.0) - g;
    let i1 = min(g.xyz, l.zxy);
    let i2 = max(g.xyz, l.zxy);
    let x1 = x0 - i1 + C.xxx;
    let x2 = x0 - i2 + C.yyy;
    let x3 = x0 - D.yyy;
    i = mod289_3(i);
    let p = permute4(
        permute4(
            permute4(i.z + vec4<f32>(0.0, i1.z, i2.z, 1.0))
            + i.y + vec4<f32>(0.0, i1.y, i2.y, 1.0)
        )
        + i.x + vec4<f32>(0.0, i1.x, i2.x, 1.0)
    );
    let n_ = 0.142857142857;
    let ns = n_ * D.wyz - D.xzx;
    let j = p - 49.0 * floor(p * ns.z * ns.z);
    let x_ = floor(j * ns.z);
    let y_ = floor(j - 7.0 * x_);
    let x = x_ * ns.x + ns.yyyy;
    let y = y_ * ns.x + ns.yyyy;
    let h = vec4<f32>(1.0) - abs(x) - abs(y);
    let b0 = vec4<f32>(x.xy, y.xy);
    let b1 = vec4<f32>(x.zw, y.zw);
    let s0 = floor(b0) * 2.0 + 1.0;
    let s1 = floor(b1) * 2.0 + 1.0;
    let sh = -step(h, vec4<f32>(0.0));
    let a0 = b0.xzyw + s0.xzyw * sh.xxyy;
    let a1 = b1.xzyw + s1.xzyw * sh.zzww;
    let p0 = vec3<f32>(a0.xy, h.x);
    let p1 = vec3<f32>(a0.zw, h.y);
    let p2 = vec3<f32>(a1.xy, h.z);
    let p3 = vec3<f32>(a1.zw, h.w);
    let norm = taylor_inv_sqrt(vec4<f32>(dot(p0, p0), dot(p1, p1), dot(p2, p2), dot(p3, p3)));
    let p0n = p0 * norm.x;
    let p1n = p1 * norm.y;
    let p2n = p2 * norm.z;
    let p3n = p3 * norm.w;
    var m = max(
        vec4<f32>(0.6) - vec4<f32>(dot(x0, x0), dot(x1, x1), dot(x2, x2), dot(x3, x3)),
        vec4<f32>(0.0)
    );
    m = m * m;
    return 42.0 * dot(
        m * m,
        vec4<f32>(dot(p0n, x0), dot(p1n, x1), dot(p2n, x2), dot(p3n, x3))
    );
}
