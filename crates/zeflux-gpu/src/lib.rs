pub mod canvas;
pub mod shader_engine;
pub mod uniforms;

pub use canvas::{
    build_dynamic_island_fill_path, eq_curve_hit_test, paint_brand_mark, paint_cinematic_lighting,
    paint_download_ring, paint_dynamic_island_shell, paint_dynamic_island_spectrum, paint_eq_curve,
    paint_eq_curve_pro, paint_glass_panel_rim, paint_island_aura_and_rim, paint_island_hud_bar,
    paint_mini_bars, paint_mini_orb, paint_mini_orb_with_phase, paint_pulse_visualizer,
    paint_shader_image, paint_vinyl_halo, paint_waveform_scrubber,
    paint_waveform_scrubber_with_duration, DynamicIslandShellStyle,
};
pub use shader_engine::{
    combined_wgsl_source, preferred_wgpu_backends, replace_render_image_slot,
    resolve_target_extent, resolve_target_extent_for_mode, LazyShaderEngine, RenderBackend,
    RenderedShaderFrame, ShaderBenchResult, ShaderEngine, ShaderRenderRequest, AURORA_WGSL,
    COMMON_WGSL, LYRICS_BG_WGSL, ORB_WGSL, SILK_WGSL,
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
        assert!(size.is_multiple_of(16), "Uniform struct size must be 16-byte multiple");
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
        for (i, slot) in metrics.bands.iter_mut().enumerate() {
            *slot = (i as f32) / 63.0;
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
        assert!(full.0.is_multiple_of(2));
        assert!(full.1.is_multiple_of(2));
    }

    #[test]
    fn all_four_wgsl_shaders_compile_and_render_via_wgpu() {
        let engine = ShaderEngine::new();
        // On local Apple Silicon/Intel macOS desktops (non-CI), verify hardware Metal GPU is selected;
        // on virtualized CI runners (macos-15/ubuntu/windows) without GPU passthrough, CpuFallback is valid.
        #[cfg(target_os = "macos")]
        if std::env::var_os("CI").is_none() {
            assert_eq!(
                engine.backend(),
                RenderBackend::MetalGpu,
                "Expected hardware Metal GPU adapter on local macOS, got {:?}",
                engine.backend()
            );
        }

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
                    .as_chunks::<4>()
                    .0
                    .iter()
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
        let sampled = canvas::sample_catmull_rom_eq(&pts, 10);
        let stack = canvas::sample_catmull_rom_eq_stack(&pts);
        assert_eq!(sampled.len(), canvas::EQ_SPLINE_POINTS);
        assert_eq!(stack[0], pts[0]);
        assert_eq!(stack[canvas::EQ_SPLINE_POINTS - 1], pts[9]);
        for (a, b) in sampled.iter().zip(stack.iter()) {
            assert!((a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4);
        }

        // Verify precomputed Pulse wave envelope & unit-circle LUTs match analytical math
        let env = canvas::pulse_wave_envelope_lut();
        assert!(env[0].abs() < 1e-6 && env[64].abs() < 1e-5);
        assert!((env[32] - 1.0).abs() < 1e-5);
        let unit64 = canvas::pulse_crown_unit_lut();
        for &(c, s) in unit64 {
            assert!(((c * c + s * s) - 1.0).abs() < 1e-5);
        }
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
        if std::env::var_os("CI").is_none() {
            assert_eq!(lazy.backend(), Some(RenderBackend::MetalGpu));
        }
        assert!(lazy.backend().is_some());
        assert_eq!(frame.bgra.len(), (frame.width * frame.height * 4) as usize);

        // release_targets frees offscreen buffers cleanly and subsequent renders still work
        lazy.release_targets();
        assert!(lazy.is_initialized());
        let img = lazy
            .render_image(&active)
            .expect("render after release_targets must succeed");
        assert_eq!(img.frame_count(), 1);

        // release_device tears down the entire wgpu device & shader pipelines back to 0 MB standby
        // and transparently re-initializes if a WGSL visualizer renders again later
        lazy.release_device();
        assert!(!lazy.is_initialized());
        assert_eq!(lazy.backend(), None);
        assert_eq!(lazy.adapter_name(), "Standby");
        let revived = lazy
            .render_image(&active)
            .expect("render after release_device must re-init cleanly");
        assert!(lazy.is_initialized());
        assert_eq!(revived.frame_count(), 1);
    }

    #[test]
    fn shader_pipelines_compile_lazily_and_lyrics_uses_compact_resolution() {
        let engine = ShaderEngine::new();
        // Zero WGSL shaders should be compiled until first draw!
        assert_eq!(engine.compiled_pipeline_count(), 0);

        let mut buf = Vec::new();
        let orb_req = ShaderRenderRequest {
            mode: VisualizerMode::Orb,
            logical_width: 1280,
            logical_height: 800,
            dpi_scale: 2.0,
            eco_policy: EcoRenderPolicy::Full120Fps,
            ..Default::default()
        };
        let (ow, oh, backend) = engine
            .render_into(&orb_req, &mut buf)
            .expect("orb render_into");
        assert!(ow <= 1280 && oh <= 800, "Orb must avoid 4x Retina oversampling ({ow}x{oh})");
        if backend.is_gpu() {
            assert_eq!(
                engine.compiled_pipeline_count(),
                1,
                "Only Orb pipeline should be compiled on first draw"
            );
        }

        // Lyrics soft-gradient optical backdrop renders at ultra-compact <=640x420 (< 1.1 MiB)
        let lyrics_req = ShaderRenderRequest {
            mode: VisualizerMode::Lyrics,
            ..orb_req
        };
        let (lw, lh, _) = engine
            .render_into(&lyrics_req, &mut buf)
            .expect("lyrics render_into");
        assert!(
            lw <= 640 && lh <= 420,
            "Lyrics backdrop should use compact soft-gradient cap, got {lw}x{lh}"
        );
        assert!(
            (lw * lh * 4) <= 1_100_000,
            "Lyrics frame should stay under 1.1 MB"
        );
        if backend.is_gpu() {
            assert_eq!(engine.compiled_pipeline_count(), 2);
        }

        // Pulse returns None from mode-aware extent helper too
        assert_eq!(
            resolve_target_extent_for_mode(
                VisualizerMode::Pulse,
                1280,
                800,
                2.0,
                EcoRenderPolicy::Full120Fps
            ),
            None
        );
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
                for px in rgba.as_chunks_mut::<4>().0 {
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

    #[test]
    fn resolve_target_extent_preserves_aspect_ratio_and_handles_edge_cases() {
        // Zero dimensions return None cleanly
        assert_eq!(resolve_target_extent(0, 600, 2.0, EcoRenderPolicy::Full120Fps), None);
        assert_eq!(resolve_target_extent(1000, 0, 2.0, EcoRenderPolicy::Full120Fps), None);

        // Non-finite or negative DPI falls back safely to 1.0x
        let nan_dpi = resolve_target_extent(1280, 720, f32::NAN, EcoRenderPolicy::Full120Fps)
            .expect("nan dpi fallback");
        let neg_dpi = resolve_target_extent(1280, 720, -4.0, EcoRenderPolicy::Full120Fps)
            .expect("neg dpi fallback");
        assert_eq!(nan_dpi, neg_dpi);
        assert!(nan_dpi.0 <= 1600 && nan_dpi.1 <= 1066);

        // 6K Pro Display XDR (3008x1692 @ 2x) stays bounded under 1600x1066 AND preserves 16:9 aspect
        let xdr = resolve_target_extent(3008, 1692, 2.0, EcoRenderPolicy::Full120Fps)
            .expect("6K bounded extent");
        assert!(xdr.0 <= 1600 && xdr.1 <= 1066);
        assert!(xdr.0.is_multiple_of(2));
        assert!(xdr.1.is_multiple_of(2));
        let xdr_aspect = (xdr.0 as f32) / (xdr.1 as f32);
        assert!(
            (xdr_aspect - (16.0 / 9.0)).abs() < 0.03,
            "6K aspect ratio must be preserved, got {}x{} ({xdr_aspect:.3})",
            xdr.0,
            xdr.1
        );

        // 21:9 ultra-wide (3440x1440 @ 1x) preserves 2.39:1 aspect cleanly
        let uw = resolve_target_extent(3440, 1440, 1.0, EcoRenderPolicy::Full120Fps)
            .expect("ultrawide bounded extent");
        assert!(uw.0 <= 1600 && uw.1 <= 1066);
        let uw_aspect = (uw.0 as f32) / (uw.1 as f32);
        assert!(
            (uw_aspect - (3440.0 / 1440.0)).abs() < 0.05,
            "21:9 aspect ratio must be preserved, got {}x{} ({uw_aspect:.3})",
            uw.0,
            uw.1
        );

        // Extreme u32::MAX inputs never overflow or panic
        let huge = resolve_target_extent(u32::MAX, u32::MAX, f32::INFINITY, EcoRenderPolicy::Full120Fps)
            .expect("huge dimensions clamped");
        assert!(huge.0 <= 1600 && huge.1 <= 1066 && huge.0 >= 64 && huge.1 >= 64);
    }

    #[test]
    fn render_into_reuses_readback_buffer_with_zero_reallocation() {
        let lazy = LazyShaderEngine::new();
        let mut buf = Vec::new();

        // Pulse & Suspended must NEVER initialize wgpu/Metal via render_into
        let pulse_req = ShaderRenderRequest {
            mode: VisualizerMode::Pulse,
            logical_width: 320,
            logical_height: 180,
            ..Default::default()
        };
        assert!(lazy.render_into(&pulse_req, &mut buf).is_none());
        assert!(!lazy.is_initialized());

        let req = ShaderRenderRequest {
            mode: VisualizerMode::Silk,
            logical_width: 320,
            logical_height: 180,
            dpi_scale: 1.0,
            eco_policy: EcoRenderPolicy::Full120Fps,
            ..Default::default()
        };
        let (w, h, _) = lazy
            .render_into(&req, &mut buf)
            .expect("first render_into must succeed");
        assert_eq!(buf.len(), (w * h * 4) as usize);
        let stable_ptr = buf.as_ptr();
        let stable_cap = buf.capacity();

        // Subsequent steady-state frames must reuse the exact same heap allocation!
        for i in 1..6 {
            let mut next_req = req.clone();
            next_req.time_sec = i as f32 * 0.25;
            let (nw, nh, _) = lazy
                .render_into(&next_req, &mut buf)
                .expect("steady render_into must succeed");
            assert_eq!((nw, nh), (w, h));
            assert_eq!(buf.as_ptr(), stable_ptr, "readback buffer must not reallocate");
            assert_eq!(buf.capacity(), stable_cap, "readback capacity must stay fixed");
        }
    }

    #[test]
    fn nan_and_extreme_uniforms_render_cleanly_without_panic() {
        let engine = ShaderEngine::new();
        let bad_metrics = AudioMetrics {
            sub_bass: f32::NAN,
            bass: f32::INFINITY,
            low_mid: f32::NEG_INFINITY,
            mid: 42.0,
            vocal: -9.0,
            treble: f32::NAN,
            rms: f32::INFINITY,
            beat_pulse: f32::NAN,
            flux: f32::NEG_INFINITY,
            centroid: f32::NAN,
            bands: [f32::NAN; 64],
        };
        let req = ShaderRenderRequest {
            mode: VisualizerMode::Aurora,
            logical_width: 192,
            logical_height: 128,
            dpi_scale: f32::NAN,
            eco_policy: EcoRenderPolicy::Eco30Fps,
            time_sec: f32::INFINITY,
            delta_time: f32::NAN,
            atmosphere_t: f32::NAN,
            morph_t: f32::NEG_INFINITY,
            is_playing: true,
            playback_progress: f32::NAN,
            scene_seed: f32::NAN,
            track_palette: [[f32::NAN, 2.0, -1.0]; 3],
            metrics: bad_metrics,
        };
        let frame = engine
            .render_frame(&req)
            .expect("sanitized NaN/Inf uniforms must still render cleanly");
        assert_eq!(frame.bgra.len(), (frame.width * frame.height * 4) as usize);
        assert_eq!(frame.bgra[3], 255);
    }

    #[test]
    fn rendered_shader_frame_mismatched_dimensions_never_panics() {
        let bad = RenderedShaderFrame {
            width: 128,
            height: 128,
            bgra: Vec::new(),
            backend: RenderBackend::CpuFallback,
        };
        let img = bad.into_render_image();
        assert_eq!(img.frame_count(), 1);
    }

    #[test]
    fn canvas_edge_cases_never_panic_on_tiny_negative_or_nan_bounds() {
        let neg_bounds = gpui::Bounds::new(
            gpui::point(gpui::px(0.0), gpui::px(0.0)),
            gpui::size(gpui::px(-10.0), gpui::px(50.0)),
        );
        let nan_bounds = gpui::Bounds::new(
            gpui::point(gpui::px(f32::NAN), gpui::px(0.0)),
            gpui::size(gpui::px(300.0), gpui::px(120.0)),
        );
        let tiny_bounds = gpui::Bounds::new(
            gpui::point(gpui::px(0.0), gpui::px(0.0)),
            gpui::size(gpui::px(4.0), gpui::px(4.0)),
        );
        let ok_bounds = gpui::Bounds::new(
            gpui::point(gpui::px(0.0), gpui::px(0.0)),
            gpui::size(gpui::px(300.0), gpui::px(120.0)),
        );

        assert!(canvas::valid_bounds(neg_bounds, 1.0, 1.0).is_none());
        assert!(canvas::valid_bounds(nan_bounds, 1.0, 1.0).is_none());
        assert!(canvas::valid_bounds(tiny_bounds, 64.0, 64.0).is_none());
        assert!(canvas::valid_bounds(ok_bounds, 24.0, 20.0).is_some());

        assert_eq!(canvas::clamp_finite(f32::NAN, 0.0, 10.0, 2.0), 2.0);
        assert_eq!(canvas::clamp_finite(f32::INFINITY, 0.0, 10.0, 2.0), 2.0);
        assert_eq!(canvas::clamp_finite(-5.0, 0.0, 10.0, 2.0), 0.0);

        assert!(eq_curve_hit_test(neg_bounds, gpui::point(gpui::px(10.0), gpui::px(10.0))).is_none());
        assert!(eq_curve_hit_test(nan_bounds, gpui::point(gpui::px(10.0), gpui::px(10.0))).is_none());
        assert!(eq_curve_hit_test(ok_bounds, gpui::point(gpui::px(f32::NAN), gpui::px(10.0))).is_none());
        assert!(!canvas::pointer_within_glow_margin(nan_bounds, 10.0, 10.0, 148.0));
        assert!(!canvas::pointer_within_glow_margin(ok_bounds, 10.0, 10.0, f32::NAN));
    }

    #[test]
    fn wgpu_preferred_backends_supports_macos_linux_and_windows() {
        let backends = preferred_wgpu_backends();
        assert!(backends.contains(wgpu::Backends::METAL));
        assert!(backends.contains(wgpu::Backends::VULKAN));
        assert!(backends.contains(wgpu::Backends::DX12));
        assert!(RenderBackend::MetalGpu.is_gpu());
        assert!(!RenderBackend::CpuFallback.is_gpu());

        for mode in VisualizerMode::ALL {
            if mode.uses_wgpu_shader() {
                let src = combined_wgsl_source(mode);
                assert!(src.contains("fn vs_main"), "{mode:?} WGSL missing vs_main");
                assert!(src.contains("fn fs_main"), "{mode:?} WGSL missing fs_main");
                assert!(
                    src.contains("struct AudioFrameUniforms"),
                    "{mode:?} WGSL missing AudioFrameUniforms"
                );
            }
        }
    }
}
