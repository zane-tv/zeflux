// SHADER 1: Resonant Chromatic Orb — Razor-Sharp Blown Liquid-Crystal Glass Optics
// Notch-free raymarched convex liquid SDF sphere with analytical sub-pixel silhouette AA,
// multi-octave domain-warped ridged curl silk caustics, dual-depth internal refraction,
// curved architectural studio softbox reflections, pinpoint specular glints, crisp high-exponent
// Fresnel crystal shell, beat-onset RGB prismatic dispersion, and Dual-Atmosphere morph.

fn orb_disp(p: vec3<f32>) -> f32 {
    let t = u.time_sec * 0.42;
    // Strictly low-order convex liquid-tension undulation (zero self-occlusion notches at peak bass)
    var q = normalize(p + vec3<f32>(1e-5));
    let qxz = rot2(t * 0.32 + u.scene_seed) * q.xz;
    q = vec3<f32>(qxz.x, q.y, qxz.y);
    let qxy = rot2(t * 0.18) * q.xy;
    q = vec3<f32>(qxy.x, qxy.y, q.z);

    let h1 = sin(q.x * 2.1 + t * 0.85) * cos(q.y * 1.9 - t * 0.62);
    let h2 = sin(q.z * 2.3 - t * 0.70) * cos(q.x * 1.7 + q.y * 1.6 + t * 0.48);
    let h3 = snoise3(q * 0.72 + vec3<f32>(t * 0.28, -t * 0.22, t * 0.24));
    let amp = 0.013
        + clamp(u.sub_bass, 0.0, 1.0) * 0.022
        + clamp(u.mid, 0.0, 1.0) * 0.011
        + clamp(u.beat_pulse, 0.0, 1.0) * 0.009;
    return (h1 * 0.42 + h2 * 0.32 + h3 * 0.26) * amp;
}

fn orb_base_radius() -> f32 {
    return 0.605
        + clamp(u.sub_bass, 0.0, 1.0) * 0.040
        + clamp(u.beat_pulse, 0.0, 1.0) * 0.022
        + 0.007 * sin(u.time_sec * 1.05);
}

fn map_orb(p: vec3<f32>) -> f32 {
    return length(p) - orb_base_radius() - orb_disp(p);
}

fn calc_normal(p: vec3<f32>) -> vec3<f32> {
    let e = 0.0018;
    let k = vec2<f32>(1.0, -1.0);
    return normalize(
        k.xyy * map_orb(p + k.xyy * e)
        + k.yyx * map_orb(p + k.yyx * e)
        + k.yxy * map_orb(p + k.yxy * e)
        + k.xxx * map_orb(p + k.xxx * e)
    );
}

// High-definition ridged curl liquid-crystal caustic filament field (crisp luminous veins,
// deep optical glass contrast between veins, zero blurry cotton-candy blobs).
fn sample_crystal_caustics(
    pos: vec3<f32>,
    ref_dir: vec3<f32>,
    disp: f32,
    c_a: vec3<f32>,
    c_b: vec3<f32>,
    c_c: vec3<f32>
) -> vec3<f32> {
    let t = u.time_sec * 0.40 + u.scene_seed * 0.7;
    let vocal_e = clamp(u.vocal, 0.0, 1.0);
    let beat_e  = clamp(u.beat_pulse, 0.0, 1.0);
    let mid_e   = clamp(u.mid, 0.0, 1.0);

    // Dual-depth refracted interior coordinates (grand sweeping liquid silk + deep back-wall refraction)
    var w_front = pos * 1.12 + ref_dir * 0.44;
    let wf_xz = rot2(t * 0.26) * w_front.xz;
    w_front = vec3<f32>(wf_xz.x, w_front.y, wf_xz.y);

    var w_deep = pos * 1.48 + ref_dir * 0.96;
    let wd_xy = rot2(-t * 0.20) * w_deep.xy;
    w_deep = vec3<f32>(wd_xy.x, wd_xy.y, w_deep.z);

    // Smooth domain-warping liquid curl vector
    let curl1 = snoise3(w_front * 1.05 + vec3<f32>(t * 0.22, -t * 0.17, t * 0.19));
    let curl2 = snoise3(w_front * 1.15 + vec3<f32>(3.7 - t * 0.18, t * 0.23, -2.1));
    let warp  = vec3<f32>(curl1, curl2, -curl1 * 0.6 + curl2 * 0.6) * (0.44 + mid_e * 0.20);

    // Grand, sweeping, razor-sharp ridged liquid-crystal caustics (strictly Cobalt/Rose/Ember — zero lime green!)
    let p_vein = w_front * 1.28 + warp;
    let disp_v = vec3<f32>(disp * 0.28, -disp * 0.14, disp * 0.16);
    let n_r = snoise3(p_vein + disp_v + vec3<f32>(t * 0.20, -t * 0.16, 0.0));
    let n_g = snoise3(p_vein          + vec3<f32>(t * 0.20, -t * 0.16, 0.0));
    let n_b = snoise3(p_vein - disp_v + vec3<f32>(t * 0.20, -t * 0.16, 0.0));

    let ridge_warm = pow(max(1.0 - abs(n_r), 0.0001), 6.2);
    let ridge_core = pow(max(1.0 - abs(n_g), 0.0001), 6.6);
    let ridge_cool = pow(max(1.0 - abs(n_b), 0.0001), 6.2);

    // Secondary crisp fine internal crystal refraction veil along deep back-wall
    let n_micro = snoise3(w_deep * 1.65 - warp * 1.15 + vec3<f32>(-t * 0.24, t * 0.20, t * 0.16));
    let micro_vein = pow(max(1.0 - abs(n_micro), 0.0001), 7.8);

    // Graceful flowing optical interference silk folds inside the crystal volume
    let fold_phase = w_front.y * 3.8 - w_front.x * 2.2 + n_g * 2.8 - t * 0.58;
    let silk_wave = pow(max(0.5 + 0.5 * sin(fold_phase), 0.0001), 4.2);

    // Strictly curated Zeflux jewel spectrum (Electric Cobalt #0447ff -> Rose #ff3d8b -> Ember #ff4704)
    let spec_idx = clamp(
        0.44
        + 0.44 * sin(curl1 * 1.7 + pos.x * 1.55 - pos.y * 1.0 - t * 0.26)
        + (vocal_e * 0.16 + beat_e * 0.12) * (0.5 + 0.5 * n_micro),
        0.0,
        1.0
    );
    let stream_col   = spectral_ramp(spec_idx, c_a, c_b, c_c);
    let hot_vein_col = spectral_ramp(clamp(spec_idx + 0.26, 0.0, 1.0), c_a, c_b, c_c);
    let cool_accent  = mix(c_a, vec3<f32>(0.12, 0.56, 1.0), 0.36);

    // Spectral dispersion splits veins into Ember / Rose-Chalk / Cobalt (never raw RGB green!)
    let veins_lit = (
        c_b * ridge_warm * 0.72
        + mix(stream_col, CHALK, 0.42) * ridge_core * 1.25
        + cool_accent * ridge_cool * 0.76
    ) * (0.95 + vocal_e * 0.45 + beat_e * 0.38);

    // Deep glossy smoked crystal shadow volume + crisp luminous caustics
    let ambient_vol = stream_col * (0.14 + 0.42 * smoothstep(-0.25, 0.78, curl1));
    let micro_lit   = mix(hot_vein_col, vec3<f32>(1.0, 0.96, 0.92), 0.42) * micro_vein * (1.05 + beat_e * 0.48);
    let silk_lit    = mix(cool_accent, hot_vein_col, 0.5 + 0.5 * curl2) * silk_wave * 0.52;

    return ambient_vol + veins_lit + micro_lit + silk_lit;
}

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    // Flip Y to match gallery upward-Y convention (0 at bottom, resolution.y at top)
    let res = max(u.resolution, vec2<f32>(1.0, 1.0));
    let frag_xy = vec2<f32>(frag_coord.x, res.y - frag_coord.y);
    let uv = frag_xy / res;
    let min_dim = min(res.x, res.y);
    let p = (frag_xy - 0.5 * res) / min_dim;
    // Nudge center gracefully upward (+0.055 Y) for clean gallery clearance above Stage track title
    let p_orb = p - vec2<f32>(0.0, 0.055);

    let c_a = mix(u.spark_violet.rgb, u.track_accent_a.rgb, 0.40);
    let c_b = mix(u.spark_ember.rgb,  u.track_accent_b.rgb, 0.40);
    let c_c = mix(u.spark_rose.rgb,   u.track_accent_c.rgb, 0.44);

    let dist_2d = length(p_orb);
    let breath = 1.0 + u.sub_bass * 0.14 + u.beat_pulse * 0.08;

    // Dual-Atmosphere Background & Optical Halo
    let halo_angle = atan2(p_orb.y, p_orb.x + 1e-6) + u.time_sec * 0.22;
    var halo_tint = mix(c_a, c_b, 0.5 + 0.5 * sin(halo_angle));
    halo_tint = mix(halo_tint, c_c, 0.34 * (0.5 + 0.5 * cos(halo_angle * 1.6 - u.time_sec * 0.28)));

    // Editorial Light: pure archival Eggshell with delicate studio shadow & whisper halo
    let light_halo = exp(-dist_2d * dist_2d * (9.5 / breath)) * (0.12 + u.rms * 0.07 + u.beat_pulse * 0.05);
    let light_shadow = exp(-length((p_orb - vec2<f32>(0.0, -0.30)) * vec2<f32>(1.65, 5.4)) * 5.8) * 0.068;
    var bg_light = EGGSHELL;
    bg_light = mix(bg_light, mix(EGGSHELL, halo_tint, 0.48), light_halo);
    bg_light = bg_light - vec3<f32>(0.05, 0.06, 0.08) * light_shadow;

    // Obsidian Cinema: deep velvety #0b0a09 illuminated by restrained nebula aura
    let dark_glow = exp(-dist_2d * dist_2d * (7.2 / breath)) * (0.30 + u.rms * 0.26 + u.beat_pulse * 0.18);
    let dark_wide = exp(-dist_2d * dist_2d * 1.95) * (0.085 + u.sub_bass * 0.09);
    let bg_dark = OBSIDIAN + halo_tint * dark_glow + mix(c_a, c_c, 0.42) * dark_wide;

    let bg = mix(bg_light, bg_dark, u.atmosphere_t);

    // Gallery architectural camera framing (~58% stage height)
    let ro = vec3<f32>(0.0, 0.0, 4.75);
    let rd = normalize(vec3<f32>(p_orb, -2.35));

    // Exact world-space pixel footprint at the sphere surface for sub-pixel silhouette AA
    let base_r = orb_base_radius();
    let px_world = (4.75 - base_r) / (2.35 * min_dim);

    // Analytic bounding sphere early-out
    let bound_r = 0.88;
    let b_dot = dot(ro, rd);
    let c_dot = dot(ro, ro) - bound_r * bound_r;
    let disc = b_dot * b_dot - c_dot;

    var col = bg;

    if (disc > 0.0) {
        let t_near = max(0.0, -b_dot - sqrt(disc));
        let t_far = -b_dot + sqrt(disc);
        var t = t_near;
        var min_d = 999.0;
        var hit = false;

        // Eco-adaptive Lipschitz-safe step (0.48) -> 100% notch-free rim at peak bass
        var max_steps: i32 = 72;
        if (u.eco_quality == 1u) {
            max_steps = 56;
        } else if (u.eco_quality >= 2u) {
            max_steps = 44;
        }

        for (var i: i32 = 0; i < max_steps; i = i + 1) {
            let pos = ro + rd * t;
            let d = map_orb(pos);
            min_d = min(min_d, d);
            if (d < 0.0010) {
                hit = true;
                break;
            }
            t = t + d * 0.48;
            if (t > t_far) {
                break;
            }
        }

        // Seamless outer diffraction corona (used both outside silhouette and as AA backdrop)
        let corona = exp(-max(min_d, 0.0) * 32.0) * (0.26 + u.beat_pulse * 0.44 + u.rms * 0.20);
        let corona_col = spectral_ramp(0.5 + 0.5 * sin(halo_angle + 0.7), c_a, c_b, c_c);
        var bg_with_corona = mix(bg, mix(bg, corona_col, 0.40), corona * (1.0 - u.atmosphere_t) * 0.45);
        bg_with_corona = bg_with_corona + corona_col * corona * u.atmosphere_t * 0.78;

        if (hit) {
            let pos = ro + rd * t;
            let N = calc_normal(pos);
            let V = -rd;
            let R = reflect(rd, N);
            let ndotv = clamp(dot(N, V), 0.0, 1.0);

            // Crisp high-exponent crystal glass Fresnel shell (keeps interior 80% crystal-clear!)
            let fres_shell = pow(max(1.0 - ndotv, 0.0001), 4.5);
            let rim_bevel  = pow(max(1.0 - ndotv, 0.0001), 10.5);

            // Beat-driven RGB chromatic dispersion along internal refraction & razor-thin glass rim
            let disp = 0.055 + u.beat_pulse * 0.24 + u.flux * 0.065;
            let ref_g = refract(rd, N, 0.72);
            let internal_caustic = sample_crystal_caustics(pos, ref_g, disp, c_a, c_b, c_c);

            // Razor-sharp curved architectural studio softbox reflection (NO blurry white Phong puff!)
            let sb_dir = normalize(vec3<f32>(-0.46, 0.68, 0.57));
            let sb_right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), sb_dir));
            let sb_up = normalize(cross(sb_dir, sb_right));
            let sb_u = dot(R, sb_right);
            let sb_v = dot(R, sb_up);
            let sb_z = dot(R, sb_dir);
            // Sculpted curved Leica skylight crescent with crisp studio optical falloff
            let sb_arc = length(vec2<f32>(sb_u * 1.65, (sb_v + sb_u * sb_u * 0.48) * 6.4));
            let studio_softbox = sstep(0.34, 0.20, sb_arc) * sstep(0.45, 0.80, sb_z);

            // Secondary crisp narrow architectural rim reflection on opposite side
            let sb2_dir = normalize(vec3<f32>(0.68, -0.44, 0.58));
            let sb2_d = max(dot(R, sb2_dir), 0.0);
            let spec_bounce = pow(max(sb2_d, 0.0001), 76.0);

            // Ultra-sharp diamond glint inside the key studio light
            let L1 = normalize(vec3<f32>(-0.50, 0.72, 0.66));
            let spec_diamond = pow(max(dot(R, L1), 0.0001), 210.0);
            let diff1 = max(dot(N, L1), 0.0);

            // Razor-thin chromatic RGB prism rim separating Violet / Rose / Ember at the glass bevel
            let pr_r = pow(max(1.0 - max(dot(N, normalize(V + vec3<f32>(disp * 0.22, 0.0, 0.0))), 0.0), 0.0001), 4.4);
            let pr_g = fres_shell;
            let pr_b = pow(max(1.0 - max(dot(N, normalize(V - vec3<f32>(disp * 0.22, 0.0, 0.0))), 0.0), 0.0001), 4.4);
            let prism_rim = vec3<f32>(pr_r, pr_g, pr_b);
            let rim_col = spectral_ramp(0.5 + 0.5 * N.x + u.beat_pulse * 0.18, c_a, c_b, c_c);

            // --- Editorial Light: Crystal-Clear Refractive Dichroic Glass Sphere on Eggshell ---
            let light_caustic = internal_caustic / (vec3<f32>(1.0) + internal_caustic * 0.62);
            let light_glass_core = mix(vec3<f32>(0.92, 0.95, 0.995), light_caustic * 1.28, 0.72 + u.rms * 0.14);
            var orb_light = light_glass_core * (0.90 + 0.12 * diff1);
            // Crisp chromatic glass bevel & subtle dark refractive edge depth for optical clarity
            orb_light = mix(orb_light, spectral_ramp(0.5 + 0.5 * N.y, c_a, c_b, c_c), fres_shell * 0.64);
            orb_light = mix(orb_light, mix(vec3<f32>(0.06, 0.10, 0.28), rim_col, 0.68), rim_bevel * 0.58);
            orb_light = orb_light + vec3<f32>(1.0, 0.996, 0.990) * (studio_softbox * 0.78 + spec_diamond * 1.05);
            orb_light = orb_light + mix(c_b, c_c, 0.45) * spec_bounce * 0.42;
            orb_light = orb_light + prism_rim * (0.14 + u.beat_pulse * 0.28);
            // Soft optical highlight shoulder prevents vein intersections from blowing out to flat white
            let light_over = max(orb_light - vec3<f32>(0.86), vec3<f32>(0.0));
            orb_light = orb_light - light_over * 0.45;

            // --- Obsidian Cinema: Deep Smoked Liquid-Crystal Jewel Orb ---
            let obsidian_glass = vec3<f32>(0.010, 0.012, 0.032);
            // Keep deep glossy smoked-obsidian shadows so sharp refractive veins pop like crystal!
            let depth_mix = 0.20 + 0.80 * pow(max(1.0 - ndotv * 0.54, 0.0001), 1.50);
            var orb_dark = mix(obsidian_glass, internal_caustic * (1.02 + u.rms * 0.44), depth_mix);
            orb_dark = orb_dark + rim_col * fres_shell * (1.48 + u.vocal * 0.50 + u.beat_pulse * 0.58);
            orb_dark = orb_dark + prism_rim * (0.32 + u.beat_pulse * 0.78);
            orb_dark = orb_dark + CHALK * (studio_softbox * 0.88 + spec_diamond * 1.35);
            orb_dark = orb_dark + mix(c_b, c_c, 0.38) * spec_bounce * 0.68;
            orb_dark = orb_dark + mix(rim_col, CHALK, 0.52) * rim_bevel * 0.92;
            orb_dark = filmic_tone(orb_dark);
            let dl = dot(orb_dark, vec3<f32>(0.2126, 0.7152, 0.0722));
            orb_dark = mix(vec3<f32>(dl), orb_dark, 1.10);

            let orb_col = mix(orb_light, orb_dark, u.atmosphere_t);

            // Exact sub-pixel anti-aliased sphere silhouette (0 stair-stepping, razor-crisp crystal rim!)
            let rim_world_dist = 0.5 * base_r * ndotv * ndotv;
            let edge_aa = sstep(0.0, px_world * 1.35, rim_world_dist);
            col = mix(bg_with_corona, orb_col, edge_aa);
        } else {
            col = bg_with_corona;
        }
    }

    let vig = sstep(1.38, 0.30, length((uv - 0.5) * vec2<f32>(1.12, 1.0)));
    col = col * mix(1.0, 0.74 + 0.26 * vig, u.atmosphere_t);
    col = col + film_grain(frag_xy, u.time_sec) * mix(0.005, 0.022, u.atmosphere_t);

    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
