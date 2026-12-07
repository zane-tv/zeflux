// SHADER 2: Silk Harmonic Ribbon
// 6 core Bark-mapped translucent twisted silk harmonic strands + 1 faint harmonic overtone.
// Editorial Light: deep ink-silk calligraphy on Eggshell.
// Obsidian Cinema: luminous additive fiber-optic filaments with volumetric bloom.

fn get_strand_energy(i: i32) -> f32 {
    if (i == 0) { return max(u.sub_bass, sample_band16(1u)); }
    if (i == 1) { return max(u.bass,     sample_band16(3u)); }
    if (i == 2) { return max(u.low_mid,  sample_band16(5u)); }
    if (i == 3) { return max(u.mid,      sample_band16(8u)); }
    if (i == 4) { return max(u.vocal,    sample_band16(10u)); }
    if (i == 5) { return max(u.treble,   sample_band16(12u)); }
    return max(u.flux * 0.75 + u.rms * 0.45, sample_band16(14u));
}

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0, 1.0));
    let frag_xy = vec2<f32>(frag_coord.x, res.y - frag_coord.y);
    let uv = frag_xy / res;
    let x = uv.x * 2.0 - 1.0;
    let y = (uv.y * 2.0 - 1.0) * 0.92;

    let c_a = mix(u.spark_violet.rgb, u.track_accent_a.rgb, 0.45);
    let c_b = mix(u.spark_ember.rgb, u.track_accent_b.rgb, 0.45);
    let c_c = mix(u.spark_rose.rgb, u.track_accent_c.rgb, 0.48);

    // Horizontal gallery margin envelope
    let env_x = pow(max(sstep(1.06, 0.14, abs(x)), 0.0001), 1.2);
    let vocal_lift = 1.0 + u.vocal * 0.72 + u.beat_pulse * 0.26;
    let shimmer_vel = 1.0 + u.treble * 1.45 + u.flux * 0.90;

    // Base Dual-Atmosphere canvas
    let center_glow = exp(-(y * y * 4.5 + x * x * 1.2));
    let bg_light = mix(EGGSHELL, mix(EGGSHELL, c_a, 0.04), center_glow);
    let bg_dark = OBSIDIAN + mix(c_a, c_c, 0.45) * center_glow * (0.14 + u.rms * 0.14);

    var light_accum = bg_light;
    var dark_accum = bg_dark;

    // 6 core Bark-mapped strands + 1 faint harmonic overtone (disabled on Eco30 for GPU discipline)
    let strand_count: i32 = select(7, 6, u.eco_quality >= 2u);

    for (var i: i32 = 0; i < strand_count; i = i + 1) {
        let fi = f32(i);
        let norm_i = fi / 6.0;
        let is_overtone = select(1.0, 0.62, i == 6);
        let energy = (0.16 + get_strand_energy(i) * 0.95) * is_overtone;

        let freq1 = 1.45 + fi * 0.34;
        let freq2 = 2.85 + fi * 0.52;
        let phase = u.time_sec * (0.58 + fi * 0.11) * (0.85 + 0.15 * shimmer_vel) + fi * 1.18 + u.scene_seed;

        let base_offset = (norm_i - 0.5) * 0.34;
        let amp = (0.085 + energy * 0.24) * env_x * vocal_lift;

        // Primary spline curve + twisted ribbon trailing edge
        let w1 = sin(x * freq1 * 2.1 + phase) * 0.62
            + sin(x * freq2 * 1.9 - phase * 0.74 + fi) * 0.28
            + cos(x * 6.2 + u.time_sec * 2.1 * shimmer_vel + fi * 2.0) * (0.04 + u.treble * 0.09);
        let y1 = base_offset + w1 * amp;

        let twist_width = (0.032 + energy * 0.068 + u.vocal * 0.032) * env_x;
        let y2 = y1 + sin(x * (freq1 * 1.4 + 0.9) - phase * 0.62 + fi * 1.7) * twist_width;

        let y_min = min(y1, y2);
        let y_max = max(y1, y2);
        let span = max(y_max - y_min, 0.008);

        // Silk satin body fill between twisted edges
        let inside = sstep(y_min - 0.008, y_min + 0.004, y) * (1.0 - sstep(y_max - 0.004, y_max + 0.008, y));
        let edge_pos = clamp((y - y_min) / span, 0.0, 1.0);
        let silk_fold = pow(max(abs(edge_pos - 0.5) * 2.0, 0.0001), 1.35);
        let weave = 0.88 + 0.12 * sin(x * 46.0 + y * 24.0 - u.time_sec * 3.5 + fi * 3.0);
        let veil_alpha = inside * (0.12 + 0.26 * silk_fold) * weave * (0.60 + energy * 0.55) * env_x * is_overtone;

        // Razor-sharp optical core filaments along both silk hems
        let d1 = abs(y - y1);
        let d2 = abs(y - y2);
        let core1 = exp(-d1 * (165.0 - u.beat_pulse * 35.0)) * (0.85 + energy * 0.75) * is_overtone;
        let core2 = exp(-d2 * 210.0) * (0.42 + energy * 0.35) * is_overtone;
        let bloom = exp(-d1 * 22.0) * (0.14 + energy * 0.22 + u.beat_pulse * 0.14) * env_x * is_overtone;

        // Chromatic progression across strands & horizontal sweep
        let grad_t = clamp(norm_i * 0.68 + (x * 0.5 + 0.5) * 0.38, 0.0, 1.0);
        var strand_col: vec3<f32>;
        if (grad_t < 0.5) {
            strand_col = mix(c_a, c_c, grad_t * 2.0);
        } else {
            strand_col = mix(c_c, c_b, (grad_t - 0.5) * 2.0);
        }

        // Editorial Light: rich translucent calligraphy ink-silk on Eggshell paper
        let ink_col = mix(strand_col * 0.84, vec3<f32>(0.08, 0.09, 0.15), 0.16 * (1.0 - abs(norm_i - 0.5) * 2.0));
        let light_opacity = clamp(veil_alpha * 0.85 + core1 * 0.72 + core2 * 0.35 + bloom * 0.18, 0.0, 0.88);
        light_accum = mix(light_accum, ink_col, light_opacity);
        light_accum = mix(light_accum, strand_col, clamp(core1 * 0.45, 0.0, 0.50));

        // Obsidian Cinema: luminous additive fiber-optic silk ribbons
        dark_accum = dark_accum + strand_col * (veil_alpha * 0.78 + bloom * 0.92);
        dark_accum = dark_accum + mix(strand_col, CHALK, 0.58) * (core1 * 0.78 + core2 * 0.35);
    }

    dark_accum = filmic_tone(dark_accum);
    var col = mix(light_accum, dark_accum, u.atmosphere_t);

    // Subtle vignette & 24fps film grain
    let vig = sstep(1.32, 0.28, length((uv - 0.5) * vec2<f32>(1.0, 1.05)));
    col = col * mix(1.0, 0.78 + 0.22 * vig, u.atmosphere_t);
    col = col + film_grain(frag_xy, u.time_sec) * mix(0.007, 0.028, u.atmosphere_t);

    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
