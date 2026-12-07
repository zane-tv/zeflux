// SHADER 4: Kinetic Lyrics Optical Backdrop
// Restrained peripheral vocal-breathing bokeh aura + film grain keeping centered lyrics
// ultra-legible in both Editorial Light (#fdfcfc) and Obsidian Cinema (#0b0a09).

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0, 1.0));
    let frag_xy = vec2<f32>(frag_coord.x, res.y - frag_coord.y);
    let uv = frag_xy / res;
    let aspect = res.x / max(res.y, 1.0);
    let p = (uv - 0.5) * vec2<f32>(aspect, 1.0);

    let c_a = mix(u.spark_violet.rgb, u.track_accent_a.rgb, 0.48);
    let c_b = mix(u.spark_ember.rgb, u.track_accent_b.rgb, 0.48);
    let c_c = mix(u.spark_rose.rgb, u.track_accent_c.rgb, 0.48);

    let t = u.time_sec * 0.24 + u.scene_seed;
    let vocal_breath = 1.0 + u.vocal * 0.24 + u.rms * 0.14;

    // Peripheral deeply defocused cinema bokeh globes leaving calm high-contrast center
    let orb1 = vec2<f32>(-0.68 + sin(t * 0.45) * 0.10,  0.22 + cos(t * 0.38) * 0.10);
    let orb2 = vec2<f32>( 0.70 + cos(t * 0.41) * 0.10, -0.20 + sin(t * 0.35) * 0.10);
    let orb3 = vec2<f32>( sin(t * 0.28) * 0.20,        -0.44 + cos(t * 0.31) * 0.06);

    let d1 = p - orb1;
    let d2 = p - orb2;
    let d3 = p - orb3;
    let g1 = exp(-dot(d1, d1) * (3.6 / vocal_breath));
    let g2 = exp(-dot(d2, d2) * (3.8 / vocal_breath));
    let g3 = exp(-dot(d3, d3) * (4.4 / vocal_breath));

    // Whisper-subtle horizontal vocal light thread behind active center line
    let center_line = exp(-p.y * p.y * 18.0) * exp(-p.x * p.x * 1.4);
    let mist = 0.5 + 0.5 * snoise2(p * 1.3 + vec2<f32>(t * 0.16, -t * 0.12));

    var aura_field = c_a * g1 * 0.75 + c_b * g2 * 0.70 + c_c * g3 * 0.50;
    aura_field = aura_field + mix(c_a, c_c, mist) * center_line * (0.14 + u.vocal * 0.26 + u.beat_pulse * 0.12);

    // Editorial Light: crisp archival Eggshell paper with peripheral glass wash
    var col_light = mix(
        EGGSHELL,
        mix(EGGSHELL, aura_field, 0.18 + u.vocal * 0.06),
        clamp(g1 + g2 + g3 + center_line * 0.4, 0.0, 0.52)
    );
    col_light = mix(col_light, EGGSHELL, sstep(0.50, 0.0, length(p * vec2<f32>(0.75, 1.3))) * 0.65);

    // Obsidian Cinema: deep velvety #0b0a09 with restrained perimeter aura for sharp Chalk lyrics
    var col_dark = OBSIDIAN + aura_field * (0.20 + u.vocal * 0.14 + u.rms * 0.10);
    col_dark = mix(col_dark, OBSIDIAN * 1.05, sstep(0.45, 0.0, length(p * vec2<f32>(0.85, 1.35))) * 0.34);
    col_dark = filmic_tone(col_dark);
    let vig = sstep(1.38, 0.26, length((uv - 0.5) * vec2<f32>(1.05, 1.05)));
    col_dark = col_dark * (0.68 + 0.32 * vig);

    var col = mix(col_light, col_dark, u.atmosphere_t);
    col = col + film_grain(frag_xy, u.time_sec) * mix(0.006, 0.026, u.atmosphere_t);

    return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
