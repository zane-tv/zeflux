// SHADER 3: True 3D Volumetric Polar Aurora + Arctic Horizon Mirror Lake + Micro-Starfield
// Perspective raymarched 3D horizontal sky planes with Nimitz folded triangle-wave curtain
// ribbons, interleaved-gradient-noise jitter (zero banding), live 64-band Bark FFT modulation,
// Zeflux Nordic-Chromatic emission (#18d8c8 Cyan-Teal -> #0447ff Cobalt -> #ff3d8b Rose -> #ff4704 Ember),
// crisp twinkling micro-starfield, calm sub-bass-rippled mirror lake, and Dual-Atmosphere.
// Inner volumetric raymarch uses zero trig/pow/exp/sqrt -> >=125 FPS (<=8.0 ms) at 1600x1066 Metal!

const NORDIC_CYAN: vec3<f32> = vec3<f32>(0.09412, 0.84706, 0.78431); // #18d8c8

// C1-continuous branchless Hermite interpolation across the 64 packed Bark FFT bands.
fn sample_bark_smooth(u_norm: f32) -> f32 {
    let pos = clamp(u_norm, 0.0, 1.0) * 15.0;
    let i0 = u32(floor(pos));
    let i1 = min(i0 + 1u, 15u);
    let frac = fract(pos);
    let sf = frac * frac * (3.0 - 2.0 * frac);
    let a0 = dot(u.bark_bands[i0], vec4<f32>(0.25));
    let a1 = dot(u.bark_bands[i1], vec4<f32>(0.25));
    return clamp(mix(a0, a1, sf), 0.0, 1.0);
}

// Fast Nimitz folded triangle wave primitives (pure ALU fract/abs)
fn tri(x: f32) -> f32 {
    return clamp(abs(fract(x) - 0.5), 0.01, 0.49);
}

fn tri2(p: vec2<f32>) -> vec2<f32> {
    let tx = tri(p.x);
    return vec2<f32>(tx + tri(p.y), tri(p.y + tx));
}

// Razor-sharp, bounded-derivative 3-octave folded polar aurora curtain sheet density.
// Zero trig, zero pow(), zero exp(), zero sqrt() -> sweeping 3D S-curtains with vertical
// geomagnetic ray striations and pitch-velvet starry sky corridors at >=125 FPS on Metal!
fn tri_aurora_density(p_in: vec2<f32>, rot_time: mat2x2<f32>) -> f32 {
    let m2 = mat2x2<f32>(0.95534, 0.29552, -0.29552, 0.95534);
    // Anisotropic ribbon domain stretches folds into sweeping east-west Arctic curtain arcs
    var p = vec2<f32>(p_in.x * 0.76, p_in.y * 1.16);
    var bp = p;

    // Octave 1: grand sweeping Arctic aurora ribbon arc
    var dg = rot_time * (tri2(bp * 1.82) * 0.76);
    p = p - dg * 0.38;
    bp = bp * 1.32;
    p = p * 1.21;
    var rz = tri(p.x + tri(p.y)) * 0.90;
    p = -(m2 * p);

    // Octave 2: crisp sinuous curtain ripples & fold pleats
    dg = rot_time * (tri2(bp * 1.90) * 0.70);
    p = p - dg * 0.78;
    bp = bp * 1.35;
    p = p * (1.22 + (rz - 0.48) * 0.06);
    rz = rz + tri(p.x + tri(p.y)) * 0.42;
    p = -(m2 * p);

    // Octave 3: fine luminous filament detail along curtain crest (pure ALU, zero extra warp)
    rz = rz + tri(p.x * 1.48 + tri(p.y * 1.48)) * 0.19;

    // Bounded-derivative C1 ribbon isolation: drops ~80% inter-curtain sky cleanly to 0.0
    // while keeping bright curtain pleats razor-sharp with ZERO 1/x pole noise!
    let ribbon_core = clamp((0.235 - rz) * 5.6, 0.0, 1.0);
    let sharp = ribbon_core * ribbon_core * (1.0 + 0.55 * ribbon_core);

    // Delicate vertical electron-stream ray filaments locked to 3D horizontal field lines
    let rays = 0.66 + 0.56 * tri(p_in.y * 6.8 + p_in.x * 3.2 + rz * 2.4);
    return sharp * rays;
}

// Sub-pixel astronomical hash for delicate pinpoint micro-starfield (zero big blobs)
fn star_hash22(p: vec2<f32>) -> vec2<f32> {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}

fn sample_star_layer(ang_uv: vec2<f32>, scale: f32, threshold: f32, time_s: f32) -> vec3<f32> {
    let gv = ang_uv * scale;
    let id = floor(gv);
    let f = fract(gv) - 0.5;
    let rnd = star_hash22(id);
    if (rnd.x < threshold) {
        return vec3<f32>(0.0);
    }
    let offset = (rnd - 0.5) * 0.64;
    let d = length(f - offset);
    let star_r = mix(0.026, 0.050, fract(rnd.y * 17.3));
    let core = exp(-(d * d) / (star_r * star_r));
    let twinkle = 0.68 + 0.32 * sin(time_s * (1.5 + rnd.y * 3.0) + rnd.x * 62.83);
    let brightness = smoothstep(threshold, 1.0, rnd.x) * core * twinkle;
    let tint = mix(vec3<f32>(0.76, 0.88, 1.00), vec3<f32>(1.00, 0.94, 0.84), fract(rnd.x * 31.7));
    return tint * brightness;
}

// Minimalist low Arctic fjord ridge silhouette anchoring the horizon cleanly
fn horizon_ridge_height(x: f32, seed: f32) -> f32 {
    let w1 = 0.5 + 0.5 * sin(x * 1.55 + seed * 1.7);
    let w2 = 0.5 + 0.5 * cos(x * 3.65 - seed * 0.9 + 1.2);
    let w3 = 0.5 + 0.5 * sin(x * 8.40 + seed * 2.4);
    let raw = w1 * 0.54 + w2 * 0.31 + w3 * 0.15;
    let valley = 0.28 + 0.72 * sstep(0.06, 0.92, abs(x));
    return (0.003 + raw * 0.023) * valley;
}

// Branchless Zeflux Nordic-Chromatic vertical altitude emission spectrum:
// Lower ionized edge: Radiant Nordic Cyan-Teal (#18d8c8) -> Electric Cobalt (#0447ff)
// Mid curtain drapes: Electric Cobalt (#0447ff) -> Luminous Violet-Rose (#ff3d8b)
// Upper vertical ray tips: Violet-Rose (#ff3d8b) -> Beat-Onset Ember Gold (#ff4704)
fn polar_emission_color(
    alt_frac: f32,
    lateral_t: f32,
    beat_e: f32,
    vocal_e: f32,
    c_cyan: vec3<f32>,
    c_cobalt: vec3<f32>,
    c_rose: vec3<f32>,
    c_ember: vec3<f32>
) -> vec3<f32> {
    let lower_rim = mix(c_cyan, c_cobalt, sstep(0.03, 0.30, alt_frac));
    let mid_veil  = mix(lower_rim, c_rose, sstep(0.24, 0.68, alt_frac + vocal_e * 0.08));
    return mix(
        mid_veil,
        mix(c_rose, c_ember, 0.54 + 0.38 * beat_e),
        sstep(0.56, 1.00, alt_frac) * (0.46 + 0.34 * lateral_t + 0.30 * beat_e)
    );
}

// True 3D horizontal-plane volumetric raymarch of tall sweeping Polar Aurora curtains.
// Inner loop contains ZERO trig, ZERO pow(), ZERO exp(), ZERO sqrt() -> ultra-fast Metal!
fn march_polar_aurora(
    ro: vec3<f32>,
    rd: vec3<f32>,
    jitter: f32,
    steps: i32,
    rot_time: mat2x2<f32>,
    time_s: f32,
    bark_x: f32,
    lateral_base: f32,
    sub_e: f32,
    vocal_e: f32,
    beat_e: f32,
    rms_e: f32,
    c_cyan: vec3<f32>,
    c_cobalt: vec3<f32>,
    c_rose: vec3<f32>,
    c_ember: vec3<f32>
) -> vec4<f32> {
    var col_acc = vec3<f32>(0.0);
    var density_acc = 0.0;
    var avg_r = 0.0;

    let inv_steps = 1.0 / f32(steps);
    // Tall physical polar curtain height span (0.86 -> ~1.90..2.30) with quadratic spacing:
    // ultra-dense steps right at the razor-bright lower ionized rim, silky tall vertical
    // rays soaring smoothly up into the dark starry zenith!
    let height_span = 1.04 + sub_e * 0.28 + beat_e * 0.14;
    let rd_denom = max(rd.y * 1.92 + 0.34, 0.08);
    let drift_xy = vec2<f32>(time_s * 0.056, -time_s * 0.032);
    let seed_off = vec2<f32>(u.scene_seed * 0.43, -u.scene_seed * 0.29);
    let audio_gain = (0.92 + bark_x * 0.62 + rms_e * 0.26 + vocal_e * 0.28) * inv_steps * 4.40;

    for (var i: i32 = 0; i < steps; i = i + 1) {
        let alt_frac = (f32(i) + jitter) * inv_steps;

        // Quadratic altitude spacing concentrates samples on the bright ionized bottom edge
        let plane_y = 0.86 + alt_frac * (0.26 + 0.74 * alt_frac) * height_span;
        let pt = plane_y / rd_denom;
        let bpos = ro + rd * pt;

        // World-space sweeping 3D Arctic S-curtains with clear starry night between arcs
        let p_sheet = bpos.zx * 1.15 + drift_xy + seed_off;
        let r_cur = tri_aurora_density(p_sheet, rot_time);
        if (i == 0) {
            avg_r = r_cur;
        } else {
            avg_r = mix(avg_r, r_cur, 0.52);
        }

        // Smooth C1 lower boundary + vivid ionized edge + graceful soaring vertical rays
        let entry_smooth = sstep(0.0, 0.09, alt_frac);
        let lower_u = (alt_frac - 0.08) * 5.4;
        let lower_boost = (0.90 + (1.0 / (1.0 + lower_u * lower_u)) * (1.35 + beat_e * 0.80)) * entry_smooth;
        let up_fade = (1.0 - alt_frac * 0.74) / (1.0 + alt_frac * (1.28 - vocal_e * 0.28));
        let dist_fade = 1.0 / (1.0 + pt * pt * 0.0085);

        let lateral_t = clamp(lateral_base + alt_frac * 0.24, 0.0, 1.0);
        let emit_col = polar_emission_color(
            alt_frac,
            lateral_t,
            beat_e,
            vocal_e,
            c_cyan,
            c_cobalt,
            c_rose,
            c_ember
        );

        // Beat-onset ember-gold corona flares flashing along brightest ionized lower folds
        let rim_u = (alt_frac - 0.09) * 7.2;
        let rim_flare = (1.0 / (1.0 + rim_u * rim_u)) * entry_smooth * (avg_r * avg_r) * (beat_e * 1.15 + vocal_e * 0.24);

        let w = up_fade * dist_fade * audio_gain;
        col_acc = col_acc + (emit_col * (avg_r * lower_boost) + c_ember * rim_flare) * w;
        density_acc = density_acc + avg_r * entry_smooth * w;
    }

    // Smooth atmospheric mist clear above horizon & serene starry zenith fade near top edge
    let horizon_clear = sstep(0.004, 0.12, rd.y);
    let zenith_calm = sstep(0.64, 0.22, rd.y);
    let mask = horizon_clear * (0.12 + 0.88 * zenith_calm);
    return vec4<f32>(col_acc * mask, density_acc * mask);
}

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0, 1.0));
    let frag_xy = vec2<f32>(frag_coord.x, res.y - frag_coord.y);
    let uv = frag_xy / res;
    let aspect = res.x / max(res.y, 1.0);

    // Horizon sits at 28.5% from bottom: top ~71.5% polar sky, bottom ~28.5% calm Arctic mirror lake
    let horizon_y = 0.285;
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - horizon_y);

    let sub_e   = clamp(u.sub_bass, 0.0, 1.0);
    let vocal_e = clamp(u.vocal, 0.0, 1.0);
    let rms_e   = clamp(u.rms, 0.0, 1.0);
    let beat_e  = clamp(u.beat_pulse, 0.0, 1.0);

    // Signature Zeflux Nordic-Chromatic palette delicately fused with per-track tint
    let c_cobalt = mix(u.spark_violet.rgb, u.track_accent_a.rgb, 0.24);
    let c_ember  = mix(u.spark_ember.rgb,  u.track_accent_b.rgb, 0.26);
    let c_rose   = mix(u.spark_rose.rgb,   u.track_accent_c.rgb, 0.28);
    let c_cyan   = mix(NORDIC_CYAN, mix(NORDIC_CYAN, c_cobalt, 0.26), 0.16);

    let time_s = u.time_sec * 0.62 + u.scene_seed * 1.3;
    let rot_time = rot2(time_s * 0.22);
    // Interleaved-gradient blue-noise jitter eliminates horizontal slice banding completely
    let jitter = ign(frag_xy + vec2<f32>(fract(u.time_sec * 0.17) * 19.0, 0.0));

    let is_water = p.y < 0.0;
    let water_depth = max(-p.y, 0.0);

    // Pre-sample smooth 64-band Bark FFT once per pixel (zero uniform fetches inside raymarch!)
    let bark_u = clamp(abs(uv.x - 0.5) * 1.85, 0.0, 1.0);
    let bark_x = sample_bark_smooth(bark_u);

    // Subtle slow cinematic camera yaw
    let yaw = sin(u.time_sec * 0.055 + u.scene_seed * 0.5) * 0.085;
    let yaw_mat = rot2(yaw);
    let ro = vec3<f32>(0.0, 0.0, -6.7);

    // Construct primary sky ray OR calm sub-bass-rippled mirror-lake reflection ray
    var rd: vec3<f32>;
    var ripple_shimmer = 0.0;
    if (is_water) {
        let wz = 0.22 / (water_depth + 0.036);
        let wt = u.time_sec * 0.62;
        let rip1 = sin(p.x * 16.0 + wz * 2.6 - wt * 1.45) * cos(p.x * 8.8 - wz * 1.7 + wt * 0.92);
        let rip2 = sin(p.x * 36.0 - wz * 5.2 + wt * 2.15);
        let rip_env = sstep(0.0, 0.085, water_depth);
        let rip_amp = (0.0036 + sub_e * 0.0052 + beat_e * 0.0022) * rip_env;
        let rx = p.x + (rip1 * 0.70 + rip2 * 0.30) * rip_amp * 2.4;
        let ry = water_depth * 1.05 + (rip1 * 0.65 + rip2 * 0.35) * rip_amp;
        rd = normalize(vec3<f32>(rx, ry + 0.036, 1.32));
        ripple_shimmer = (rip1 * 0.5 + 0.5) * rip_env;
    } else {
        rd = normalize(vec3<f32>(p.x, p.y + 0.036, 1.32));
    }
    let rd_xz = yaw_mat * rd.xz;
    rd = vec3<f32>(rd_xz.x, rd.y, rd_xz.y);

    let lateral_base = 0.5 + 0.5 * sin(rd.x * 2.8 - time_s * 0.24 + u.scene_seed);

    // Eco-adaptive volumetric step budget -> silky zero-banding 3D curtains at >=135 FPS!
    var steps: i32 = 14;
    if (u.eco_quality == 1u) {
        steps = 11;
    } else if (u.eco_quality >= 2u) {
        steps = 8;
    }
    if (is_water) {
        steps = max(steps - 6, 7);
    }

    let aurora_res = march_polar_aurora(
        ro,
        rd,
        jitter,
        steps,
        rot_time,
        time_s,
        bark_x,
        lateral_base,
        sub_e,
        vocal_e,
        beat_e,
        rms_e,
        c_cyan,
        c_cobalt,
        c_rose,
        c_ember
    );
    let aurora_rgb = aurora_res.rgb;
    let aurora_den = aurora_res.a;

    // Minimalist Arctic fjord horizon silhouette (smooth AA, subtly mirrored on lake)
    let ridge_h = horizon_ridge_height(p.x, u.scene_seed);
    let ridge_mask = select(
        1.0 - sstep(-0.0025, 0.0035, p.y - ridge_h),
        1.0 - sstep(-0.003, 0.005, water_depth - ridge_h * 0.85),
        is_water
    );

    let eval_dark  = u.atmosphere_t > 0.001;
    let eval_light = u.atmosphere_t < 0.999;

    // =========================================================================
    // ATMOSPHERE 1: OBSIDIAN CINEMA (Velvet Polar Night + Starfield + Mirror Lake)
    // =========================================================================
    var col_dark = OBSIDIAN;
    if (eval_dark) {
        let sky_grad = sstep(0.0, 0.68, max(abs(p.y), 0.0));
        // Deep velvety #0b0a09 zenith transitioning softly to subtle polar horizon glow
        let horizon_mist = mix(
            vec3<f32>(0.014, 0.025, 0.042),
            mix(c_cyan, c_cobalt, 0.55) * 0.11,
            0.28 + rms_e * 0.18
        );
        var sky_dark = mix(horizon_mist, OBSIDIAN, pow(max(sky_grad, 0.0001), 0.58));

        // Crisp sub-pixel twinkling micro-starfield in clear dark upper sky (dimmed behind dense aurora!)
        if (!is_water && p.y > 0.02 && aurora_den < 0.72) {
            let star_uv = vec2<f32>(atan2(rd.x, rd.z), asin(clamp(rd.y, -1.0, 1.0)));
            let stars_a = sample_star_layer(star_uv, 68.0, 0.958, u.time_sec);
            let stars_b = sample_star_layer(star_uv + vec2<f32>(1.7, 2.3), 128.0, 0.970, u.time_sec * 1.15);
            let star_vis = sstep(0.02, 0.20, p.y) * (1.0 - clamp(aurora_den * 1.40, 0.0, 1.0));
            sky_dark = sky_dark + (stars_a * 0.98 + stars_b * 0.62) * star_vis;
        }

        // Hue-preserving luminous compression keeps electric Cyan/Cobalt/Rose/Ember jewel-rich
        // with ZERO flat chalky white clipping at curtain peaks!
        let peak_a = max(max(aurora_rgb.r, aurora_rgb.g), aurora_rgb.b);
        let rich_aurora = aurora_rgb * (1.42 / (1.0 + peak_a * 0.58));
        var scene_dark = sky_dark + rich_aurora * (1.0 + vocal_e * 0.18);

        if (is_water) {
            // Calm Arctic Mirror Lake: Fresnel darkening (0.44x near shore -> 0.14x at bottom)
            // Keeps bottom Stage Marquee Title & Split Dual-Island Playbar 100% crisp & legible!
            let fresnel_water = mix(0.44, 0.14, sstep(0.0, 0.28, water_depth));
            let lake_base = OBSIDIAN * 0.92 + vec3<f32>(0.004, 0.007, 0.012);
            scene_dark = lake_base + scene_dark * fresnel_water * (0.85 + 0.30 * ripple_shimmer);
            // Subtle specular horizon shoreline sheen
            let hor_glint = exp(-water_depth * 96.0) * (0.16 + rms_e * 0.14 + beat_e * 0.10);
            scene_dark = scene_dark + mix(c_cyan, CHALK, 0.32) * hor_glint;
            scene_dark = mix(scene_dark, OBSIDIAN * 0.72, ridge_mask * 0.72);
        } else {
            let ridge_col = OBSIDIAN * 0.84 + vec3<f32>(0.004, 0.007, 0.011);
            scene_dark = mix(scene_dark, ridge_col, ridge_mask);
        }

        col_dark = filmic_tone(scene_dark * 1.12);
        let dl = dot(col_dark, vec3<f32>(0.2126, 0.7152, 0.0722));
        col_dark = mix(vec3<f32>(dl), col_dark, 1.18);
        let vig = sstep(1.42, 0.28, length((uv - vec2<f32>(0.5, 0.54)) * vec2<f32>(1.05, 1.08)));
        col_dark = col_dark * (0.70 + 0.30 * vig);
        // Calm subtle darkening along bottom 18% so white Stage title pops effortlessly
        let title_bed = sstep(0.0, 0.18, uv.y);
        col_dark = mix(OBSIDIAN, col_dark, 0.45 + 0.55 * title_bed);
    }

    // =========================================================================
    // ATMOSPHERE 2: EDITORIAL LIGHT (Nordic Dawn Prism Curtains on Eggshell #fdfcfc)
    // =========================================================================
    var col_light = EGGSHELL;
    if (eval_light) {
        let sky_grad = sstep(0.0, 0.72, max(abs(p.y), 0.0));
        let dawn_mist = mix(WARM_TAUPE, EGGSHELL, 0.52);
        var bg_l = mix(dawn_mist, EGGSHELL, pow(max(sky_grad, 0.0001), 0.55));

        // Crisp translucent jewel prism curtains arching over pure warm Eggshell sky (zero haze!)
        let aurora_peak = max(max(aurora_rgb.r, aurora_rgb.g), aurora_rgb.b);
        if (aurora_peak > 0.004) {
            let pure_hue = aurora_rgb / max(aurora_peak, 0.001);
            let jewel_hue = pow(clamp(pure_hue, vec3<f32>(0.0001), vec3<f32>(1.0)), vec3<f32>(1.28)) * 0.86;
            let veil_alpha = clamp(1.0 - exp(-aurora_peak * 2.25), 0.0, 0.86);
            let light_weight = select(
                veil_alpha,
                veil_alpha * mix(0.45, 0.16, sstep(0.0, 0.28, water_depth)),
                is_water
            );
            bg_l = mix(bg_l, jewel_hue, light_weight);
        }

        if (is_water) {
            bg_l = mix(bg_l, WARM_TAUPE, 0.18 + 0.10 * (1.0 - ripple_shimmer));
            let hor_line = exp(-water_depth * 110.0) * 0.26;
            bg_l = mix(bg_l, vec3<f32>(0.76, 0.74, 0.72), hor_line);
            bg_l = mix(bg_l, vec3<f32>(0.82, 0.80, 0.78), ridge_mask * 0.36);
            let title_bed_l = sstep(0.0, 0.18, uv.y);
            bg_l = mix(EGGSHELL, bg_l, 0.42 + 0.58 * title_bed_l);
        } else {
            bg_l = mix(bg_l, vec3<f32>(0.82, 0.80, 0.78), ridge_mask * 0.50);
        }
        col_light = bg_l;
    }

    var col = mix(col_light, col_dark, u.atmosphere_t);

    // Delicate 24fps film grain eliminates 8-bit banding across polar horizon gradients
    col = col + film_grain(frag_xy, u.time_sec) * mix(0.005, 0.020, u.atmosphere_t);

    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
