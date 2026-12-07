use crate::uniforms::{
    AudioFrameUniforms, EGGSHELL_RGB, OBSIDIAN_RGB, SPARK_EMBER_RGB, SPARK_ROSE_RGB,
    SPARK_VIOLET_RGB,
};
use gpui::{RenderImage, Window};
use image::{Frame, RgbaImage};
use parking_lot::Mutex;
use smallvec::smallvec;
use std::sync::{Arc, OnceLock};
use tracing::{info, warn};
use zeflux_core::{AudioMetrics, EcoRenderPolicy, VisualizerMode};

pub const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
pub const ORB_WGSL: &str = include_str!("shaders/orb.wgsl");
pub const SILK_WGSL: &str = include_str!("shaders/silk.wgsl");
pub const AURORA_WGSL: &str = include_str!("shaders/aurora.wgsl");
pub const LYRICS_BG_WGSL: &str = include_str!("shaders/lyrics_bg.wgsl");

/// Crisp Retina-grade upper caps on offscreen visualizer texture size balancing razor-sharp
/// liquid-crystal optics with bounded VRAM/RAM usage.
const MAX_OFFSCREEN_WIDTH: u32 = 1600;
const MAX_OFFSCREEN_HEIGHT: u32 = 1066;
const MIN_OFFSCREEN_DIM: u32 = 64;

/// Measured GPU/fallback shader frame timing result for `--bench` release benchmarks.
#[derive(Clone, Debug)]
pub struct ShaderBenchResult {
    pub mode: VisualizerMode,
    pub width: u32,
    pub height: u32,
    pub backend: RenderBackend,
    pub avg_frame_ms: f64,
    pub fps: f64,
}

/// Active rendering backend selected by `ShaderEngine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderBackend {
    /// Hardware-accelerated `wgpu` Metal (macOS) / primary GPU backend.
    MetalGpu,
    /// Graceful deterministic CPU software fallback (used only when no GPU adapter exists).
    CpuFallback,
}

/// Complete per-frame render request submitted by the UI stage.
#[derive(Clone, Debug)]
pub struct ShaderRenderRequest {
    pub mode: VisualizerMode,
    pub logical_width: u32,
    pub logical_height: u32,
    pub dpi_scale: f32,
    pub eco_policy: EcoRenderPolicy,
    pub time_sec: f32,
    pub delta_time: f32,
    pub atmosphere_t: f32,
    pub morph_t: f32,
    pub is_playing: bool,
    pub playback_progress: f32,
    pub scene_seed: f32,
    pub track_palette: [[f32; 3]; 3],
    pub metrics: AudioMetrics,
}

impl Default for ShaderRenderRequest {
    fn default() -> Self {
        Self {
            mode: VisualizerMode::Orb,
            logical_width: 960,
            logical_height: 540,
            dpi_scale: 1.0,
            eco_policy: EcoRenderPolicy::Full120Fps,
            time_sec: 0.0,
            delta_time: 1.0 / 60.0,
            atmosphere_t: 1.0,
            morph_t: 1.0,
            is_playing: false,
            playback_progress: 0.0,
            scene_seed: 1.25,
            track_palette: [SPARK_VIOLET_RGB, SPARK_EMBER_RGB, SPARK_ROSE_RGB],
            metrics: AudioMetrics::default(),
        }
    }
}

/// Rendered offscreen BGRA visualizer frame ready for zero-swap GPUI `RenderImage` conversion.
#[derive(Clone, Debug)]
pub struct RenderedShaderFrame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed `width * height * 4` BGRA bytes (matches GPUI `RenderImage` native format).
    pub bgra: Vec<u8>,
    pub backend: RenderBackend,
}

impl RenderedShaderFrame {
    /// Convert directly into a GPUI `RenderImage` without any RGB/BGRA byte swap.
    pub fn into_render_image(self) -> Arc<RenderImage> {
        let buffer = RgbaImage::from_raw(self.width, self.height, self.bgra)
            .expect("RenderedShaderFrame dimensions match BGRA buffer length");
        Arc::new(RenderImage::new(smallvec![Frame::new(buffer)]))
    }

    /// Borrow-based conversion to a GPUI `RenderImage`.
    pub fn to_render_image(&self) -> Arc<RenderImage> {
        self.clone().into_render_image()
    }
}

/// Returns the complete combined WGSL source (shared uniforms + vertex + fragment shader) for `mode`.
/// Note: `VisualizerMode::Pulse` is pure GPUI vector canvas (zero `wgpu` shader) and maps to
/// the lightweight backdrop source only if queried directly.
pub fn combined_wgsl_source(mode: VisualizerMode) -> String {
    let frag = match mode {
        VisualizerMode::Orb => ORB_WGSL,
        VisualizerMode::Silk => SILK_WGSL,
        VisualizerMode::Aurora => AURORA_WGSL,
        VisualizerMode::Lyrics | VisualizerMode::Pulse => LYRICS_BG_WGSL,
    };
    format!("{COMMON_WGSL}\n{frag}")
}

/// Compute bounded dynamic-resolution offscreen dimensions according to `EcoRenderPolicy`.
/// Uses crisp Retina scaling (`0.90x` Full up to `1600x1066`, `0.75x` Balanced, `0.60x` Eco).
/// Returns `None` when `EcoRenderPolicy::Suspended0Fps` (0% GPU budget).
pub fn resolve_target_extent(
    logical_width: u32,
    logical_height: u32,
    dpi_scale: f32,
    eco_policy: EcoRenderPolicy,
) -> Option<(u32, u32)> {
    let scale = match eco_policy {
        EcoRenderPolicy::Full120Fps => 0.90,
        EcoRenderPolicy::Balanced60Fps => 0.75,
        EcoRenderPolicy::Eco30Fps => 0.60,
        EcoRenderPolicy::Suspended0Fps => return None,
    };
    if logical_width == 0 || logical_height == 0 {
        return None;
    }
    let dpi = if dpi_scale.is_finite() {
        dpi_scale.clamp(1.0, 2.5)
    } else {
        1.0
    };
    let raw_w = (logical_width as f32 * dpi * scale).round() as u32;
    let raw_h = (logical_height as f32 * dpi * scale).round() as u32;
    // Clamp and round to even pixels for clean bilinear upscaling in Metal.
    let w = (raw_w.clamp(MIN_OFFSCREEN_DIM, MAX_OFFSCREEN_WIDTH) & !1).max(MIN_OFFSCREEN_DIM);
    let h = (raw_h.clamp(MIN_OFFSCREEN_DIM, MAX_OFFSCREEN_HEIGHT) & !1).max(MIN_OFFSCREEN_DIM);
    Some((w, h))
}

/// Replace an active GPUI `RenderImage` slot while releasing the previous image's Metal sprite
/// atlas entry cleanly so 60-120fps shader playback never leaks GPU memory.
pub fn replace_render_image_slot(
    window: &mut Window,
    slot: &mut Option<Arc<RenderImage>>,
    next: Option<Arc<RenderImage>>,
) {
    if let Some(prev) = std::mem::replace(slot, next) {
        let _ = window.drop_image(prev);
    }
}

struct OffscreenTarget {
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    staging_buffer: wgpu::Buffer,
}

impl OffscreenTarget {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let unpadded_bytes_per_row = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("zeflux-visualizer-bgra-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let staging_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zeflux-visualizer-staging-readback"),
            size: (padded_bytes_per_row as u64) * (height as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Self {
            width,
            height,
            padded_bytes_per_row,
            texture,
            view,
            staging_buffer,
        }
    }
}

struct GpuState {
    device: wgpu::Device,
    queue: wgpu::Queue,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    orb_pipeline: wgpu::RenderPipeline,
    silk_pipeline: wgpu::RenderPipeline,
    aurora_pipeline: wgpu::RenderPipeline,
    lyrics_pipeline: wgpu::RenderPipeline,
    target: Option<OffscreenTarget>,
}

impl GpuState {
    fn try_init() -> anyhow::Result<(Self, String)> {
        #[cfg(target_os = "macos")]
        let backends = wgpu::Backends::METAL;
        #[cfg(not(target_os = "macos"))]
        let backends = wgpu::Backends::PRIMARY;

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .or_else(|| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
            }))
        })
        .ok_or_else(|| anyhow::anyhow!("no compatible wgpu GPU adapter available"))?;

        let adapter_info = adapter.get_info();
        let adapter_name = format!("{} ({:?})", adapter_info.name, adapter_info.backend);

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("zeflux-gpu-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
            },
            None,
        ))?;

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zeflux-audio-frame-uniforms"),
            size: std::mem::size_of::<AudioFrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("zeflux-visualizer-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<AudioFrameUniforms>() as u64,
                    ),
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zeflux-visualizer-bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("zeflux-visualizer-pipeline-layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let orb_pipeline =
            Self::compile_pipeline(&device, &pipeline_layout, VisualizerMode::Orb, "orb")?;
        let silk_pipeline =
            Self::compile_pipeline(&device, &pipeline_layout, VisualizerMode::Silk, "silk")?;
        let aurora_pipeline =
            Self::compile_pipeline(&device, &pipeline_layout, VisualizerMode::Aurora, "aurora")?;
        let lyrics_pipeline = Self::compile_pipeline(
            &device,
            &pipeline_layout,
            VisualizerMode::Lyrics,
            "lyrics_bg",
        )?;

        Ok((
            Self {
                device,
                queue,
                uniform_buffer,
                bind_group,
                orb_pipeline,
                silk_pipeline,
                aurora_pipeline,
                lyrics_pipeline,
                target: None,
            },
            adapter_name,
        ))
    }

    fn compile_pipeline(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        mode: VisualizerMode,
        label: &str,
    ) -> anyhow::Result<wgpu::RenderPipeline> {
        let source = combined_wgsl_source(mode);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview: None,
            cache: None,
        });
        Ok(pipeline)
    }

    fn pipeline_for(&self, mode: VisualizerMode) -> &wgpu::RenderPipeline {
        match mode {
            VisualizerMode::Orb => &self.orb_pipeline,
            VisualizerMode::Silk => &self.silk_pipeline,
            VisualizerMode::Aurora => &self.aurora_pipeline,
            VisualizerMode::Lyrics | VisualizerMode::Pulse => &self.lyrics_pipeline,
        }
    }

    fn render_bgra(
        &mut self,
        mode: VisualizerMode,
        uniforms: &AudioFrameUniforms,
        width: u32,
        height: u32,
    ) -> anyhow::Result<Vec<u8>> {
        let needs_realloc = match &self.target {
            Some(t) => t.width != width || t.height != height,
            None => true,
        };
        if needs_realloc {
            self.target = Some(OffscreenTarget::new(&self.device, width, height));
        }

        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(uniforms));

        let pipeline = self.pipeline_for(mode);
        let target = self.target.as_ref().expect("offscreen target allocated");

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("zeflux-visualizer-encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("zeflux-visualizer-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &target.staging_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(Some(encoder.finish()));

        let slice = target.staging_buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| anyhow::anyhow!("staging buffer map channel error: {e}"))?
            .map_err(|e| anyhow::anyhow!("staging buffer map error: {e:?}"))?;

        let mapped = slice.get_mapped_range();
        let unpadded_row = (width as usize) * 4;
        let padded_row = target.padded_bytes_per_row as usize;
        let mut bgra = Vec::with_capacity(unpadded_row * (height as usize));
        if padded_row == unpadded_row {
            bgra.extend_from_slice(&mapped[..unpadded_row * (height as usize)]);
        } else {
            for row in 0..(height as usize) {
                let start = row * padded_row;
                bgra.extend_from_slice(&mapped[start..start + unpadded_row]);
            }
        }
        drop(mapped);
        target.staging_buffer.unmap();

        Ok(bgra)
    }
}

enum EngineInner {
    Gpu(Box<GpuState>),
    CpuFallback,
}

/// Zeflux's `wgpu`/Metal offscreen WGSL Shader Visualizer Engine.
///
/// Prefers macOS hardware Metal GPU (`WGSL -> Naga -> MSL` at runtime, zero Xcode dependency)
/// and degrades gracefully to a fast CPU rasterizer only if no GPU adapter is present.
pub struct ShaderEngine {
    inner: Mutex<EngineInner>,
    backend: RenderBackend,
    adapter_name: String,
}

impl ShaderEngine {
    /// Initialize the GPU shader engine and compile all 4 WGSL pipelines.
    pub fn new() -> Self {
        match GpuState::try_init() {
            Ok((gpu, adapter_name)) => {
                info!(adapter = %adapter_name, "zeflux-gpu initialized Metal/wgpu shader engine");
                Self {
                    inner: Mutex::new(EngineInner::Gpu(Box::new(gpu))),
                    backend: RenderBackend::MetalGpu,
                    adapter_name,
                }
            }
            Err(err) => {
                warn!(error = %err, "wgpu GPU adapter unavailable; activating CPU fallback rasterizer");
                Self {
                    inner: Mutex::new(EngineInner::CpuFallback),
                    backend: RenderBackend::CpuFallback,
                    adapter_name: "CPU Fallback".to_string(),
                }
            }
        }
    }

    /// Active rendering backend (`MetalGpu` on macOS hardware, `CpuFallback` in headless CI).
    pub fn backend(&self) -> RenderBackend {
        self.backend
    }

    /// Human-readable GPU adapter name (or `"CPU Fallback"`).
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Release offscreen GPU texture and staging buffer immediately (e.g. when entering
    /// `EcoRenderPolicy::Suspended0Fps` or leaving Audio Studio).
    pub fn release_targets(&self) {
        let mut guard = self.inner.lock();
        if let EngineInner::Gpu(gpu) = &mut *guard {
            if gpu.target.take().is_some() {
                gpu.device.poll(wgpu::Maintain::Poll);
            }
        }
    }

    /// Render a single frame into a tightly packed BGRA `RenderedShaderFrame`.
    /// Returns `None` when `req.eco_policy == EcoRenderPolicy::Suspended0Fps` (0% GPU work)
    /// or when `req.mode` does not use a `wgpu` shader (e.g. pure-vector `VisualizerMode::Pulse`).
    pub fn render_frame(&self, req: &ShaderRenderRequest) -> Option<RenderedShaderFrame> {
        if !req.mode.uses_wgpu_shader() {
            return None;
        }
        let (width, height) = resolve_target_extent(
            req.logical_width,
            req.logical_height,
            req.dpi_scale,
            req.eco_policy,
        )?;

        let mut uniforms = AudioFrameUniforms {
            time_sec: if req.time_sec.is_finite() {
                req.time_sec
            } else {
                0.0
            },
            delta_time: if req.delta_time.is_finite() {
                req.delta_time.clamp(0.001, 0.1)
            } else {
                1.0 / 60.0
            },
            morph_t: req.morph_t.clamp(0.0, 1.0),
            resolution: [width as f32, height as f32],
            dpi_scale: req.dpi_scale.clamp(1.0, 3.0),
            is_playing: if req.is_playing { 1.0 } else { 0.0 },
            playback_progress: req.playback_progress.clamp(0.0, 1.0),
            scene_seed: req.scene_seed,
            ..Default::default()
        };
        uniforms.set_atmosphere(req.atmosphere_t);
        uniforms.set_visualizer_mode(req.mode);
        uniforms.set_eco_policy(req.eco_policy);
        uniforms.set_track_palette(req.track_palette);
        uniforms.apply_metrics(&req.metrics);

        let mut guard = self.inner.lock();
        match &mut *guard {
            EngineInner::Gpu(gpu) => match gpu.render_bgra(req.mode, &uniforms, width, height) {
                Ok(bgra) => Some(RenderedShaderFrame {
                    width,
                    height,
                    bgra,
                    backend: RenderBackend::MetalGpu,
                }),
                Err(err) => {
                    warn!(error = %err, "wgpu offscreen draw failed; rendering single CPU fallback frame");
                    Some(RenderedShaderFrame {
                        width,
                        height,
                        bgra: render_cpu_fallback_bgra(req.mode, &uniforms, width, height),
                        backend: RenderBackend::CpuFallback,
                    })
                }
            },
            EngineInner::CpuFallback => Some(RenderedShaderFrame {
                width,
                height,
                bgra: render_cpu_fallback_bgra(req.mode, &uniforms, width, height),
                backend: RenderBackend::CpuFallback,
            }),
        }
    }

    /// Convenience wrapper producing an `Arc<gpui::RenderImage>` directly ready for `paint_image`.
    /// Remember to call `replace_render_image_slot` (or `window.drop_image`) on the old frame!
    pub fn render_image(&self, req: &ShaderRenderRequest) -> Option<Arc<RenderImage>> {
        self.render_frame(req)
            .map(RenderedShaderFrame::into_render_image)
    }

    /// Run a deterministic warm-up + timed render benchmark across all 4 WGSL shader modes
    /// (`orb`, `silk`, `aurora`, `lyrics_bg`) for `zeflux --bench`.
    pub fn benchmark_shaders(
        &self,
        logical_width: u32,
        logical_height: u32,
        dpi_scale: f32,
        eco_policy: EcoRenderPolicy,
        frames_per_mode: usize,
    ) -> Vec<ShaderBenchResult> {
        let iters = frames_per_mode.max(1);
        let active_policy = if eco_policy == EcoRenderPolicy::Suspended0Fps {
            EcoRenderPolicy::Full120Fps
        } else {
            eco_policy
        };

        let metrics = AudioMetrics {
            sub_bass: 0.72,
            bass: 0.58,
            low_mid: 0.44,
            mid: 0.52,
            vocal: 0.66,
            treble: 0.38,
            rms: 0.56,
            beat_pulse: 0.78,
            flux: 0.40,
            centroid: 0.50,
            bands: [0.35; 64],
        };

        let mut results = Vec::with_capacity(4);
        for mode in VisualizerMode::ALL {
            if !mode.uses_wgpu_shader() {
                continue;
            }
            let mut req = ShaderRenderRequest {
                mode,
                logical_width,
                logical_height,
                dpi_scale,
                eco_policy: active_policy,
                time_sec: 1.0,
                delta_time: 1.0 / 60.0,
                atmosphere_t: 1.0,
                morph_t: 1.0,
                is_playing: true,
                playback_progress: 0.4,
                scene_seed: 2.5,
                track_palette: [SPARK_VIOLET_RGB, SPARK_EMBER_RGB, SPARK_ROSE_RGB],
                metrics,
            };

            // Warm-up frame so pipeline/texture allocation is excluded from steady-state timing
            let warmup = self.render_frame(&req);
            let (width, height, backend) = match warmup {
                Some(f) => (f.width, f.height, f.backend),
                None => continue,
            };

            let start = std::time::Instant::now();
            for i in 0..iters {
                req.time_sec = 1.0 + (i as f32) * (1.0 / 60.0);
                let _ = self.render_frame(&req);
            }
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            let avg_frame_ms = elapsed_ms / (iters as f64);
            let fps = if avg_frame_ms > 0.0 {
                1000.0 / avg_frame_ms
            } else {
                0.0
            };

            results.push(ShaderBenchResult {
                mode,
                width,
                height,
                backend,
                avg_frame_ms,
                fps,
            });
        }
        results
    }
}

impl Default for ShaderEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Zero-VRAM-startup lazy wrapper around [`ShaderEngine`].
///
/// `LazyShaderEngine::new()` allocates **zero** `wgpu`/Metal devices, adapters, shader
/// pipelines, textures, or staging buffers at application startup. The underlying
/// [`ShaderEngine`] is initialized strictly on the first active [`render_frame`],
/// [`render_image`], or [`benchmark_shaders`] call (e.g. when entering Audio Studio or
/// running `--bench`).
pub struct LazyShaderEngine {
    inner: OnceLock<ShaderEngine>,
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<LazyShaderEngine>();
};

impl LazyShaderEngine {
    /// Construct a standby shader engine without touching Metal or allocating any VRAM.
    pub const fn new() -> Self {
        Self {
            inner: OnceLock::new(),
        }
    }

    /// Returns `true` once the underlying [`ShaderEngine`] has been initialized.
    pub fn is_initialized(&self) -> bool {
        self.inner.get().is_some()
    }

    /// Active rendering backend if already initialized; returns `None` while in lazy standby
    /// (never triggers GPU initialization).
    pub fn backend(&self) -> Option<RenderBackend> {
        self.inner.get().map(ShaderEngine::backend)
    }

    /// Human-readable adapter name if initialized, or `"Standby"` before first render
    /// (never triggers GPU initialization).
    pub fn adapter_name(&self) -> &str {
        self.inner
            .get()
            .map_or("Standby", ShaderEngine::adapter_name)
    }

    /// Release offscreen `Bgra8Unorm` texture and staging buffer if initialized.
    /// Pure no-op while in lazy standby (never triggers GPU initialization).
    pub fn release_targets(&self) {
        if let Some(engine) = self.inner.get() {
            engine.release_targets();
        }
    }

    /// Render a single frame into a tightly packed BGRA [`RenderedShaderFrame`].
    ///
    /// Returns `None` without initializing the GPU when `req.mode` is pure-vector
    /// (`!req.mode.uses_wgpu_shader()`, e.g. `VisualizerMode::Pulse`), `req.eco_policy` is
    /// `EcoRenderPolicy::Suspended0Fps`, or viewport dimensions are zero.
    pub fn render_frame(&self, req: &ShaderRenderRequest) -> Option<RenderedShaderFrame> {
        if !req.mode.uses_wgpu_shader() {
            return None;
        }
        resolve_target_extent(
            req.logical_width,
            req.logical_height,
            req.dpi_scale,
            req.eco_policy,
        )?;
        self.get_or_init().render_frame(req)
    }

    /// Render directly into a GPUI [`RenderImage`].
    ///
    /// Returns `None` without initializing the GPU when suspended or zero-sized.
    /// Remember to call [`replace_render_image_slot`] (or `window.drop_image`) on old frames.
    pub fn render_image(&self, req: &ShaderRenderRequest) -> Option<Arc<RenderImage>> {
        self.render_frame(req)
            .map(RenderedShaderFrame::into_render_image)
    }

    /// Initialize (if needed) and benchmark all 4 WGSL shaders (`orb`, `silk`, `aurora`, `lyrics_bg`).
    pub fn benchmark_shaders(
        &self,
        logical_width: u32,
        logical_height: u32,
        dpi_scale: f32,
        eco_policy: EcoRenderPolicy,
        frames_per_mode: usize,
    ) -> Vec<ShaderBenchResult> {
        self.get_or_init().benchmark_shaders(
            logical_width,
            logical_height,
            dpi_scale,
            eco_policy,
            frames_per_mode,
        )
    }

    fn get_or_init(&self) -> &ShaderEngine {
        self.inner.get_or_init(ShaderEngine::new)
    }
}

impl Default for LazyShaderEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Clean deterministic CPU fallback rasterizer producing BGRA8 bytes matching the Dual-Atmosphere
/// palette when no hardware GPU adapter exists.
fn render_cpu_fallback_bgra(
    mode: VisualizerMode,
    u: &AudioFrameUniforms,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut out = vec![0u8; w * h * 4];
    let atm = u.atmosphere_t.clamp(0.0, 1.0);
    let bg = lerp_rgb(EGGSHELL_RGB, OBSIDIAN_RGB, atm);
    let c_a = lerp_rgb(
        SPARK_VIOLET_RGB,
        [
            u.track_accent_a[0],
            u.track_accent_a[1],
            u.track_accent_a[2],
        ],
        0.45,
    );
    let c_b = lerp_rgb(
        SPARK_EMBER_RGB,
        [
            u.track_accent_b[0],
            u.track_accent_b[1],
            u.track_accent_b[2],
        ],
        0.45,
    );
    let c_c = lerp_rgb(
        SPARK_ROSE_RGB,
        [
            u.track_accent_c[0],
            u.track_accent_c[1],
            u.track_accent_c[2],
        ],
        0.48,
    );
    let min_dim = (width.min(height) as f32).max(1.0);
    let t = u.time_sec;

    for py in 0..h {
        // Flip Y to upward gallery coordinates
        let y_up = (h - 1 - py) as f32 + 0.5;
        let ny = (y_up / height as f32) * 2.0 - 1.0;
        let py_norm = (y_up - 0.5 * height as f32) / min_dim;

        for px in 0..w {
            let x_f = px as f32 + 0.5;
            let nx = (x_f / width as f32) * 2.0 - 1.0;
            let px_norm = (x_f - 0.5 * width as f32) / min_dim;

            let col = match mode {
                VisualizerMode::Orb => {
                    let ox = px_norm;
                    let oy = py_norm - 0.055;
                    let d = (ox * ox + oy * oy).sqrt();
                    let r = 0.28 + u.sub_bass * 0.03 + u.beat_pulse * 0.015;
                    let glow = (-d * d * 7.0).exp() * (0.35 + u.rms * 0.35);
                    if d < r {
                        let nz = (1.0 - (d / r).powi(2)).max(0.0).sqrt();
                        let fres = (1.0 - nz).powf(2.6);
                        let sw = 0.5 + 0.5 * (ox * 4.5 + oy * 3.5 + t * 0.9).sin();
                        let tint = if sw < 0.5 {
                            lerp_rgb(c_a, c_c, sw * 2.0)
                        } else {
                            lerp_rgb(c_c, c_b, (sw - 0.5) * 2.0)
                        };
                        let light_body = lerp_rgb([0.96, 0.97, 1.0], tint, 0.45 + 0.50 * fres);
                        let dark_body = [
                            tint[0] * (0.45 + 0.85 * fres),
                            tint[1] * (0.45 + 0.85 * fres),
                            tint[2] * (0.45 + 0.85 * fres),
                        ];
                        lerp_rgb(light_body, dark_body, atm)
                    } else {
                        lerp_rgb(
                            bg,
                            lerp_rgb(c_a, c_b, 0.5 + 0.5 * oy.atan2(ox).sin()),
                            glow * (0.35 + 0.45 * atm),
                        )
                    }
                }
                VisualizerMode::Silk => {
                    let mut acc = bg;
                    let env = (1.0 - nx * nx).max(0.0);
                    for s in 0..6 {
                        let fs = s as f32;
                        let frac = fs / 5.0;
                        let y_curve = (frac - 0.5) * 0.34
                            + (nx * (2.8 + fs * 0.55) + t * (0.7 + fs * 0.12) + fs).sin()
                                * (0.10 + u.rms * 0.22)
                                * env;
                        let dist = (ny - y_curve).abs();
                        let line = (-dist * 65.0).exp() * env;
                        let sc = if frac < 0.5 {
                            lerp_rgb(c_a, c_c, frac * 2.0)
                        } else {
                            lerp_rgb(c_c, c_b, (frac - 0.5) * 2.0)
                        };
                        acc = lerp_rgb(acc, sc, (line * 0.72).clamp(0.0, 0.85));
                    }
                    acc
                }
                VisualizerMode::Aurora => {
                    let mut acc = bg;
                    for k in 0..3 {
                        let fk = k as f32;
                        let ridge = -0.15
                            + fk * 0.08
                            + (nx * (1.8 + fk * 0.4) + t * 0.4 + fk).sin()
                                * (0.12 + u.sub_bass * 0.08);
                        let dy = ny - ridge;
                        let veil = (dy.min(0.0) * 14.0).exp() * (-dy.max(0.0) / 0.38).exp();
                        let ray = 0.65 + 0.35 * (nx * 9.0 + fk * 2.1 - t).sin();
                        let frac = ((dy.max(0.0) * 1.4) + fk * 0.22).clamp(0.0, 1.0);
                        let tint = if frac < 0.5 {
                            lerp_rgb(c_a, c_c, frac * 2.0)
                        } else {
                            lerp_rgb(c_c, c_b, (frac - 0.5) * 2.0)
                        };
                        acc = lerp_rgb(acc, tint, (veil * ray * (0.55 + u.rms * 0.3)).clamp(0.0, 0.8));
                    }
                    acc
                }
                VisualizerMode::Lyrics | VisualizerMode::Pulse => {
                    let g1 = (-((px_norm + 0.65).powi(2) + (py_norm - 0.2).powi(2)) * 3.5).exp();
                    let g2 = (-((px_norm - 0.65).powi(2) + (py_norm + 0.2).powi(2)) * 3.5).exp();
                    let aura = [
                        c_a[0] * g1 * 0.5 + c_b[0] * g2 * 0.5,
                        c_a[1] * g1 * 0.5 + c_b[1] * g2 * 0.5,
                        c_a[2] * g1 * 0.5 + c_b[2] * g2 * 0.5,
                    ];
                    let w = (0.16 + u.vocal * 0.14).clamp(0.0, 0.40);
                    lerp_rgb(bg, aura, (g1 + g2).clamp(0.0, 1.0) * w)
                }
            };

            let idx = (py * w + px) * 4;
            out[idx] = (col[2].clamp(0.0, 1.0) * 255.0).round() as u8; // B
            out[idx + 1] = (col[1].clamp(0.0, 1.0) * 255.0).round() as u8; // G
            out[idx + 2] = (col[0].clamp(0.0, 1.0) * 255.0).round() as u8; // R
            out[idx + 3] = 255; // A
        }
    }
    out
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
