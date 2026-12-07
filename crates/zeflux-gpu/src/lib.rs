pub mod canvas;
pub mod shader_engine;
pub mod uniforms;

pub use canvas::{
    eq_curve_hit_test, paint_brand_mark, paint_cinematic_lighting, paint_eq_curve,
    paint_eq_curve_pro, paint_glass_panel_rim, paint_island_aura_and_rim, paint_mini_bars,
    paint_mini_orb, paint_mini_orb_with_phase, paint_pulse_visualizer, paint_shader_image,
    paint_vinyl_halo, paint_waveform_scrubber, paint_waveform_scrubber_with_duration,
};
pub use shader_engine::{
    combined_wgsl_source, replace_render_image_slot, resolve_target_extent, LazyShaderEngine,
    RenderBackend, RenderedShaderFrame, ShaderBenchResult, ShaderEngine, ShaderRenderRequest,
    AURORA_WGSL, COMMON_WGSL, LYRICS_BG_WGSL, ORB_WGSL, SILK_WGSL,
};
pub use uniforms::{
    scene_seed_from_id, AudioFrameUniforms, EGGSHELL_RGB, OBSIDIAN_RGB, SPARK_EMBER_RGB,
    SPARK_ROSE_RGB, SPARK_VIOLET_RGB,
};

#[cfg(test)]
mod tests {
    use super::*;
    use zeflux_core::{AudioMetrics, EcoRenderPolicy, VisualizerMode};

    #[test]
    fn audio_frame_uniforms_size_and_16_byte_alignment() {
        let size = std::mem::size_of::<AudioFrameUniforms>();
        let align = std::mem::align_of::<AudioFrameUniforms>();
        assert_eq!(size, 512, "AudioFrameUniforms must be exactly 512 bytes");
        assert_eq!(size % 16, 0, "Uniform struct size must be 16-byte multiple");
        assert!(align >= 4);

        // Verify key WGSL uniform block offsets
        assert_eq!(std::mem::offset_of!(AudioFrameUniforms, time_sec), 0);
        assert_eq!(std::mem::offset_of!(AudioFrameUniforms, resolution), 16);
        assert_eq!(std::mem::offset_of!(AudioFrameUniforms, sub_bass), 32);
        assert_eq!(std::mem::offset_of!(AudioFrameUniforms, vocal), 48);
        assert_eq!(std::mem::offset_of!(AudioFrameUniforms, flux), 64);
        assert_eq!(std::mem::offset_of!(AudioFrameUniforms, visualizer_mode), 80);
        assert_eq!(std::mem::offset_of!(AudioFrameUniforms, spark_violet), 96);
        assert_eq!(std::mem::offset_of!(AudioFrameUniforms, bark_bands), 256);

        // Verify bytemuck Pod roundtrip + 64 Bark band packing
        let mut metrics = AudioMetrics {
            sub_bass: 0.85,
            bass: 0.72,
            low_mid: 0.55,
            mid: 0.48,
            vocal: 0.64,
            treble: 0.39,
            rms: 0.61,
            beat_pulse: 0.92,
            flux: 0.41,
            centroid: 0.52,
            bands: [0.0; 64],
        };
        for i in 0..64 {
            metrics.bands[i] = (i as f32) / 63.0;
        }

        let mut u = AudioFrameUniforms::default();
        u.apply_metrics(&metrics);
        u.set_atmosphere(0.5);

        let bytes: &[u8] = bytemuck::bytes_of(&u);
        assert_eq!(bytes.len(), 512);
        let decoded: &AudioFrameUniforms = bytemuck::from_bytes(bytes);
        assert_eq!(decoded.sub_bass, 0.85);
        assert_eq!(decoded.low_mid, 0.55);
        assert_eq!(decoded.bark_bands[0][0], 0.0);
        assert!((decoded.bark_bands[15][3] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn eco_render_policy_scales_and_suspends_cleanly() {
        assert_eq!(
            resolve_target_extent(1000, 600, 2.0, EcoRenderPolicy::Suspended0Fps),
            None
        );
        let full = resolve_target_extent(1000, 600, 2.0, EcoRenderPolicy::Full120Fps).unwrap();
        let bal = resolve_target_extent(1000, 600, 2.0, EcoRenderPolicy::Balanced60Fps).unwrap();
        let eco = resolve_target_extent(1000, 600, 2.0, EcoRenderPolicy::Eco30Fps).unwrap();

        // Full (0.75x clamped to 1440x960) >= Balanced (0.65x) > Eco (0.50x)
        assert!(full.0 >= bal.0 && bal.0 > eco.0);
        assert!(full.1 >= bal.1 && bal.1 > eco.1);
        assert_eq!(full.0 % 2, 0);
        assert_eq!(full.1 % 2, 0);
    }

    #[test]
    fn all_four_wgsl_shaders_compile_and_render_via_wgpu() {
        let engine = ShaderEngine::new();
        // On Apple Silicon macOS hardware, verify Metal GPU backend is selected!
        #[cfg(target_os = "macos")]
        assert_eq!(
            engine.backend(),
            RenderBackend::MetalGpu,
            "Expected hardware Metal GPU adapter on macOS, got {:?}",
            engine.backend()
        );

        let mut metrics = AudioMetrics {
            sub_bass: 0.72,
            bass: 0.58,
            low_mid: 0.44,
            mid: 0.52,
            vocal: 0.66,
            treble: 0.35,
            rms: 0.56,
            beat_pulse: 0.80,
            flux: 0.42,
            centroid: 0.48,
            bands: [0.35; 64],
        };
        metrics.bands[0] = 0.85;
        metrics.bands[40] = 0.68;

        for mode in VisualizerMode::ALL {
            if !mode.uses_wgpu_shader() {
                // Zero-shader pure-vector modes (e.g. Pulse) must return None cleanly
                let pulse_req = ShaderRenderRequest {
                    mode,
                    logical_width: 240,
                    logical_height: 160,
                    ..Default::default()
                };
                assert!(engine.render_frame(&pulse_req).is_none());
                assert!(engine.render_image(&pulse_req).is_none());
                continue;
            }
            for atmosphere_t in [0.0_f32, 1.0_f32] {
                let req = ShaderRenderRequest {
                    mode,
                    logical_width: 240,
                    logical_height: 160,
                    dpi_scale: 1.0,
                    eco_policy: EcoRenderPolicy::Full120Fps,
                    time_sec: 2.5,
                    delta_time: 1.0 / 60.0,
                    atmosphere_t,
                    morph_t: 1.0,
                    is_playing: true,
                    playback_progress: 0.35,
                    scene_seed: scene_seed_from_id("zeflux-test"),
                    track_palette: [SPARK_VIOLET_RGB, SPARK_EMBER_RGB, SPARK_ROSE_RGB],
                    metrics,
                };

                let frame = engine
                    .render_frame(&req)
                    .expect("active EcoRenderPolicy must produce frame");
                assert_eq!(frame.bgra.len(), (frame.width * frame.height * 4) as usize);
                assert!(frame.width >= 64 && frame.height >= 64);

                // Verify alpha is opaque (255) and frame is non-zero / properly colored
                assert_eq!(frame.bgra[3], 255);
                let luma_sum: u64 = frame
                    .bgra
                    .chunks_exact(4)
                    .map(|px| px[0] as u64 + px[1] as u64 + px[2] as u64)
                    .sum();
                assert!(luma_sum > 0, "rendered frame for {mode:?} must not be blank");

                // Light atmosphere background must be noticeably brighter overall than Obsidian
                let avg_channel = (luma_sum as f64) / ((frame.width * frame.height * 3) as f64);
                if atmosphere_t == 0.0 {
                    assert!(
                        avg_channel > 140.0,
                        "Editorial Light frame for {mode:?} should have bright Eggshell canvas, got avg={avg_channel:.1}"
                    );
                } else {
                    assert!(
                        avg_channel < 140.0,
                        "Obsidian Cinema frame for {mode:?} should have deep dark canvas, got avg={avg_channel:.1}"
                    );
                }

                // Verify zero-swap RenderImage conversion
                let render_img = frame.into_render_image();
                assert_eq!(render_img.frame_count(), 1);
            }
        }

        // Suspended0Fps must return None (0% GPU)
        let suspended = ShaderRenderRequest {
            eco_policy: EcoRenderPolicy::Suspended0Fps,
            ..Default::default()
        };
        assert!(engine.render_frame(&suspended).is_none());

        // Releasing targets must succeed cleanly and allow subsequent renders
        engine.release_targets();
        let after_release = engine.render_image(&ShaderRenderRequest {
            mode: VisualizerMode::Orb,
            logical_width: 192,
            logical_height: 128,
            ..Default::default()
        });
        assert!(after_release.is_some());
    }

    #[test]
    fn eq_catmull_rom_spline_preserves_band_endpoints() {
        let mut pts = [(0.0f32, 0.0f32); 10];
        for (i, pt) in pts.iter_mut().enumerate() {
            *pt = (i as f32 * 30.0, 50.0 + (i as f32 % 3.0) * 10.0);
        }
        let sampled = canvas::sample_catmull_rom_eq(&pts, 8);
        assert_eq!(sampled.len(), 9 * 8 + 1);
        assert_eq!(sampled[0], pts[0]);
        assert_eq!(*sampled.last().unwrap(), pts[9]);
    }

    #[test]
    fn eq_curve_hit_test_maps_bands_and_gains() {
        let bounds = gpui::Bounds::new(
            gpui::point(gpui::px(0.0), gpui::px(0.0)),
            gpui::size(gpui::px(300.0), gpui::px(120.0)),
        );
        // Top-left band 0 should be +12 dB
        let (b0, g0) = eq_curve_hit_test(bounds, gpui::point(gpui::px(12.0), gpui::px(10.0))).unwrap();
        assert_eq!(b0, 0);
        assert!((g0 - 12.0).abs() <= 0.5);

        // Center should be near 0 dB
        let (_, g_mid) = eq_curve_hit_test(bounds, gpui::point(gpui::px(150.0), gpui::px(60.0))).unwrap();
        assert!(g_mid.abs() <= 0.5);

        // Bottom-right band 9 should be -12 dB
        let (b9, g9) = eq_curve_hit_test(bounds, gpui::point(gpui::px(288.0), gpui::px(110.0))).unwrap();
        assert_eq!(b9, 9);
        assert!((g9 + 12.0).abs() <= 0.5);
    }

    #[test]
    fn playbar_aura_color_and_clamp_helpers_handle_edge_cases() {
        assert_eq!(canvas::clamp01(f32::NAN), 0.0);
        assert_eq!(canvas::clamp01(-1.5), 0.0);
        assert_eq!(canvas::clamp01(2.5), 1.0);
        assert_eq!(canvas::clamp01(0.42), 0.42);

        // Near-black input falls back cleanly to Zeflux Violet Spark (#0447ff)
        let fallback = gpui::Rgba::from(canvas::aura_rgb_to_hsla([0.0, 0.0, 0.0]));
        assert!(fallback.b > 0.95 && fallback.r < 0.05);

        // Chromatic artwork tint is preserved faithfully
        let ember = gpui::Rgba::from(canvas::aura_rgb_to_hsla([1.0, 0.28, 0.02]));
        assert!(ember.r > 0.95 && ember.b < 0.05);

        // Pointer flashlight glow bounds check handles finite, offscreen, and NaN coordinates
        let b = gpui::Bounds::new(
            gpui::point(gpui::px(100.0), gpui::px(50.0)),
            gpui::size(gpui::px(800.0), gpui::px(600.0)),
        );
        assert!(canvas::pointer_within_glow_margin(b, 500.0, 300.0, 148.0));
        assert!(canvas::pointer_within_glow_margin(b, -40.0, 50.0, 148.0));
        assert!(!canvas::pointer_within_glow_margin(b, -200.0, 300.0, 148.0));
        assert!(!canvas::pointer_within_glow_margin(b, f32::NAN, 300.0, 148.0));

        // Zero-shader Pulse radial crown color wraps seamlessly around 0.0 == 1.0
        let c0: gpui::Hsla = gpui::rgb(0x0447ff).into();
        let c1: gpui::Hsla = gpui::rgb(0xff3d8b).into();
        let c2: gpui::Hsla = gpui::rgb(0xff4704).into();
        let start = gpui::Rgba::from(canvas::pulse_crown_color(0.0, c0, c1, c2));
        let wrap = gpui::Rgba::from(canvas::pulse_crown_color(1.0, c0, c1, c2));
        let nan_col = gpui::Rgba::from(canvas::pulse_crown_color(f32::NAN, c0, c1, c2));
        assert!((start.r - wrap.r).abs() < 1e-5 && (start.b - wrap.b).abs() < 1e-5);
        assert!((start.r - nan_col.r).abs() < 1e-5 && (start.b - nan_col.b).abs() < 1e-5);
    }

    #[test]
    fn shader_benchmark_returns_all_four_modes() {
        let engine = ShaderEngine::new();
        let results = engine.benchmark_shaders(320, 180, 1.0, EcoRenderPolicy::Eco30Fps, 3);
        assert_eq!(results.len(), 4);
        for res in &results {
            assert!(res.avg_frame_ms > 0.0 && res.avg_frame_ms.is_finite());
            assert!(res.fps > 0.0 && res.fps.is_finite());
        }
    }

    #[test]
    fn lazy_shader_engine_defers_gpu_init_until_first_active_render() {
        let lazy = LazyShaderEngine::new();
        assert!(!lazy.is_initialized());
        assert_eq!(lazy.backend(), None);
        assert_eq!(lazy.adapter_name(), "Standby");

        // Releasing targets or requesting Suspended0Fps must NOT initialize Metal
        lazy.release_targets();
        assert!(!lazy.is_initialized());

        let suspended = ShaderRenderRequest {
            eco_policy: EcoRenderPolicy::Suspended0Fps,
            ..Default::default()
        };
        assert!(lazy.render_frame(&suspended).is_none());
        assert!(lazy.render_image(&suspended).is_none());
        assert!(!lazy.is_initialized());

        // Zero-shader pure-vector VisualizerMode::Pulse must NEVER initialize Metal/wgpu!
        let pulse = ShaderRenderRequest {
            mode: VisualizerMode::Pulse,
            logical_width: 1280,
            logical_height: 720,
            dpi_scale: 2.0,
            eco_policy: EcoRenderPolicy::Full120Fps,
            ..Default::default()
        };
        assert!(lazy.render_frame(&pulse).is_none());
        assert!(lazy.render_image(&pulse).is_none());
        assert!(!lazy.is_initialized());

        // First active render initializes the real Metal GPU shader engine cleanly
        let active = ShaderRenderRequest {
            mode: VisualizerMode::Orb,
            logical_width: 192,
            logical_height: 128,
            dpi_scale: 1.0,
            eco_policy: EcoRenderPolicy::Eco30Fps,
            ..Default::default()
        };
        let frame = lazy
            .render_frame(&active)
            .expect("active lazy render must produce frame");
        assert!(lazy.is_initialized());
        #[cfg(target_os = "macos")]
        assert_eq!(lazy.backend(), Some(RenderBackend::MetalGpu));
        assert_eq!(frame.bgra.len(), (frame.width * frame.height * 4) as usize);

        // release_targets frees offscreen buffers cleanly and subsequent renders still work
        lazy.release_targets();
        assert!(lazy.is_initialized());
        let img = lazy
            .render_image(&active)
            .expect("render after release_targets must succeed");
        assert_eq!(img.frame_count(), 1);
    }

    #[test]
    fn aurora_shader_optional_preview_and_perf_smoke() {
        let engine = ShaderEngine::new();
        let mut metrics = AudioMetrics {
            sub_bass: 0.74,
            bass: 0.62,
            low_mid: 0.50,
            mid: 0.58,
            vocal: 0.72,
            treble: 0.48,
            rms: 0.64,
            beat_pulse: 0.82,
            flux: 0.45,
            centroid: 0.54,
            bands: [0.0; 64],
        };
        for (i, band) in metrics.bands.iter_mut().enumerate() {
            let f = (i as f32) / 63.0;
            *band = (0.30 + 0.52 * (f * 8.5 + 0.6).sin().abs() * (1.0 - f * 0.35)).clamp(0.0, 1.0);
        }

        if let Ok(dir) = std::env::var("ZEFLUX_AURORA_PREVIEW_DIR") {
            let previews = [
                ("orb-sharp-obsidian.png", VisualizerMode::Orb, 1.0_f32),
                ("orb-sharp-light.png", VisualizerMode::Orb, 0.0_f32),
                ("aurora-3d-obsidian.png", VisualizerMode::Aurora, 1.0_f32),
                ("aurora-3d-light.png", VisualizerMode::Aurora, 0.0_f32),
            ];
            for (name, mode, atm) in previews {
                let req = ShaderRenderRequest {
                    mode,
                    logical_width: 1920,
                    logical_height: 1280,
                    dpi_scale: 1.0,
                    eco_policy: EcoRenderPolicy::Full120Fps,
                    time_sec: 4.2,
                    delta_time: 1.0 / 120.0,
                    atmosphere_t: atm,
                    morph_t: 1.0,
                    is_playing: true,
                    playback_progress: 0.42,
                    scene_seed: 2.35,
                    track_palette: [SPARK_VIOLET_RGB, SPARK_EMBER_RGB, SPARK_ROSE_RGB],
                    metrics,
                };
                let frame = engine.render_frame(&req).expect("preview frame");
                let mut rgba = frame.bgra.clone();
                for px in rgba.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                let img = image::RgbaImage::from_raw(frame.width, frame.height, rgba)
                    .expect("valid preview image");
                let out_path = std::path::Path::new(&dir).join(name);
                img.save(&out_path).expect("save shader preview png");
                eprintln!(
                    "Saved {} ({}x{}, {:?})",
                    out_path.display(),
                    frame.width,
                    frame.height,
                    frame.backend
                );
            }

            // Benchmark all 4 modes at crisp Full120Fps Retina cap (1600x1066)
            let bench = engine.benchmark_shaders(1920, 1280, 1.0, EcoRenderPolicy::Full120Fps, 24);
            for b in bench {
                eprintln!(
                    "BENCH {:?} {}x{} ({:?}): {:.2} ms ({:.1} FPS)",
                    b.mode, b.width, b.height, b.backend, b.avg_frame_ms, b.fps
                );
            }
        }
    }
}
