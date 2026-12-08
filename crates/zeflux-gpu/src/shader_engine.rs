use crate::uniforms::{
    AudioFrameUniforms, EGGSHELL_RGB, OBSIDIAN_RGB, SPARK_EMBER_RGB, SPARK_ROSE_RGB,
    SPARK_VIOLET_RGB,
};
use gpui::{RenderImage, Window};
use image::{Frame, RgbaImage};
use parking_lot::Mutex;
use smallvec::smallvec;
use std::sync::{
    atomic::{AtomicBool, AtomicI8, AtomicU8, Ordering},
    Arc, OnceLock,
};
use tracing::{error, info, warn};
use zeflux_core::{AudioMetrics, EcoRenderPolicy, VisualizerMode};

pub const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
pub const ORB_WGSL: &str = include_str!("shaders/orb.wgsl");
pub const SILK_WGSL: &str = include_str!("shaders/silk.wgsl");
pub const AURORA_WGSL: &str = include_str!("shaders/aurora.wgsl");
pub const LYRICS_BG_WGSL: &str = include_str!("shaders/lyrics_bg.wgsl");

const MAP_PENDING: i8 = 0;
const MAP_OK: i8 = 1;
const MAP_ERR: i8 = -1;

const BACKEND_METAL_GPU: u8 = 0;
const BACKEND_CPU_FALLBACK: u8 = 1;

/// Balanced Retina upper caps on offscreen visualizer texture size preventing 4x Retina
/// oversampling while preserving crisp liquid-crystal optics (<= 1.02M px, <= 4.09 MiB per
/// target texture/staging buffer vs 6.82 MiB at 1600x1066 -> ~40% less Metal VRAM & churn).
const MAX_OFFSCREEN_WIDTH: u32 = 1280;
const MAX_OFFSCREEN_HEIGHT: u32 = 800;
/// Soft peripheral optical backdrop (`Lyrics`) needs only low-frequency gradients that Metal
/// bilinear-upscales invisibly (<= 0.27M px, <= 1.07 MiB -> ~84% less VRAM & readback bandwidth).
const MAX_LYRICS_WIDTH: u32 = 640;
const MAX_LYRICS_HEIGHT: u32 = 420;
const MIN_OFFSCREEN_DIM: u32 = 64;
const MAX_LOGICAL_DIM_INPUT: u32 = 16_384;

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
    /// Hardware-accelerated `wgpu` GPU backend (Metal on macOS, DX12/Vulkan on Windows, Vulkan on Linux).
    MetalGpu,
    /// Graceful deterministic CPU software fallback (used only when no hardware GPU adapter exists).
    CpuFallback,
}

impl RenderBackend {
    /// Returns `true` when rendering via hardware-accelerated `wgpu` GPU (Metal/DX12/Vulkan).
    #[inline]
    pub const fn is_gpu(self) -> bool {
        matches!(self, Self::MetalGpu)
    }
}

/// Cross-platform primary `wgpu` backend mask (Metal on macOS, DX12/Vulkan on Windows,
/// Vulkan on Linux) with zero hardcoded single-OS backend restrictions.
#[inline]
pub const fn preferred_wgpu_backends() -> wgpu::Backends {
    wgpu::Backends::PRIMARY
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
    /// Never panics even if dimensions and buffer length ever mismatch (falls back to 1x1).
    pub fn into_render_image(self) -> Arc<RenderImage> {
        let buffer = RgbaImage::from_raw(self.width, self.height, self.bgra).unwrap_or_else(|| {
            warn!(
                width = self.width,
                height = self.height,
                "RenderedShaderFrame dimension mismatch; substituting 1x1 fallback frame"
            );
            RgbaImage::new(1, 1)
        });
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

/// Compute bounded, aspect-ratio-preserving offscreen dimensions according to `EcoRenderPolicy`.
/// Uses `sqrt(dpi)` scaling (`1.0x` on 1x displays, `1.414x` on 2x Retina — avoiding 4x pixel
/// oversampling!) with `0.85x` Full / `0.70x` Balanced / `0.55x` Eco uniformly fitted within
/// `1280x800` so 5K/6K/ultra-wide displays stay crisp without bloating Metal VRAM.
/// Returns `None` when `EcoRenderPolicy::Suspended0Fps` (0% GPU budget) or dimensions are zero.
pub fn resolve_target_extent(
    logical_width: u32,
    logical_height: u32,
    dpi_scale: f32,
    eco_policy: EcoRenderPolicy,
) -> Option<(u32, u32)> {
    resolve_bounded_extent(
        logical_width,
        logical_height,
        dpi_scale,
        eco_policy,
        1.0,
        MAX_OFFSCREEN_WIDTH,
        MAX_OFFSCREEN_HEIGHT,
    )
}

/// Mode-aware offscreen target resolution: uses full crisp Retina bounds (`<= 1280x800`) for
/// sharp geometric/volumetric shaders (`Orb`, `Silk`, `Aurora`) and an ultra-light soft-gradient
/// cap (`<= 640x420`, ~84% less VRAM/readback) for `Lyrics` optical backdrop.
pub fn resolve_target_extent_for_mode(
    mode: VisualizerMode,
    logical_width: u32,
    logical_height: u32,
    dpi_scale: f32,
    eco_policy: EcoRenderPolicy,
) -> Option<(u32, u32)> {
    if !mode.uses_wgpu_shader() {
        return None;
    }
    match mode {
        VisualizerMode::Lyrics => resolve_bounded_extent(
            logical_width,
            logical_height,
            dpi_scale,
            eco_policy,
            0.55,
            MAX_LYRICS_WIDTH,
            MAX_LYRICS_HEIGHT,
        ),
        _ => resolve_target_extent(logical_width, logical_height, dpi_scale, eco_policy),
    }
}

fn resolve_bounded_extent(
    logical_width: u32,
    logical_height: u32,
    dpi_scale: f32,
    eco_policy: EcoRenderPolicy,
    mode_scale: f32,
    max_w: u32,
    max_h: u32,
) -> Option<(u32, u32)> {
    let scale = match eco_policy {
        EcoRenderPolicy::Full120Fps => 0.85,
        EcoRenderPolicy::Balanced60Fps => 0.70,
        EcoRenderPolicy::Eco30Fps => 0.55,
        EcoRenderPolicy::Suspended0Fps => return None,
    };
    if logical_width == 0 || logical_height == 0 {
        return None;
    }
    // Avoid 4x pixel oversampling on 2x Retina: sqrt(2.0) ~= 1.414x linear (2x pixels vs 4x)
    let effective_dpi = if dpi_scale.is_finite() {
        dpi_scale.clamp(1.0, 2.0).sqrt()
    } else {
        1.0
    };
    let clamped_lw = logical_width.min(MAX_LOGICAL_DIM_INPUT) as f32;
    let clamped_lh = logical_height.min(MAX_LOGICAL_DIM_INPUT) as f32;
    let total_scale = effective_dpi * scale * mode_scale;
    let raw_w = (clamped_lw * total_scale).max(1.0);
    let raw_h = (clamped_lh * total_scale).max(1.0);
    // Uniform aspect-preserving fit inside max_w x max_h
    let fit = (max_w as f32 / raw_w)
        .min(max_h as f32 / raw_h)
        .min(1.0);
    let fitted_w = (raw_w * fit).round() as u32;
    let fitted_h = (raw_h * fit).round() as u32;
    // Clamp and round to even pixels for clean bilinear upscaling in Metal/Vulkan/DX12.
    let w = (fitted_w.clamp(MIN_OFFSCREEN_DIM, max_w) & !1).max(MIN_OFFSCREEN_DIM);
    let h = (fitted_h.clamp(MIN_OFFSCREEN_DIM, max_h) & !1).max(MIN_OFFSCREEN_DIM);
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

impl Drop for OffscreenTarget {
    fn drop(&mut self) {
        // Explicitly destroy Metal/Vulkan/DX12 backing allocations immediately instead of waiting
        // on deferred driver garbage collection.
        self.texture.destroy();
        self.staging_buffer.destroy();
    }
}

struct GpuState {
    device: wgpu::Device,
    queue: wgpu::Queue,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    pipeline_layout: wgpu::PipelineLayout,
    /// Lazily compiled per-shader pipelines (`[Orb, Silk, Aurora, Lyrics]`): avoids compiling
    /// 3 unused Metal/Naga shader libraries into RAM when only one visualizer is active.
    pipelines: [Option<wgpu::RenderPipeline>; 4],
    target: Option<OffscreenTarget>,
    /// Reusable atomic completion flag avoiding per-frame `mpsc::channel()` heap allocations.
    map_status: Arc<AtomicI8>,
    /// Flipped to `false` by `on_uncaptured_error` / `set_device_lost_callback` so Metal
    /// resets or sleep/wake GPU loss recover cleanly without ever panicking.
    gpu_healthy: Arc<AtomicBool>,
}

impl GpuState {
    fn try_init() -> anyhow::Result<(Self, String)> {
        let backends = preferred_wgpu_backends();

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

        let gpu_healthy = Arc::new(AtomicBool::new(true));
        {
            let healthy = Arc::clone(&gpu_healthy);
            device.on_uncaptured_error(Box::new(move |err| {
                error!(error = %err, "wgpu uncaptured GPU error; marking GPU device for recovery");
                healthy.store(false, Ordering::Release);
            }));
        }
        {
            let healthy = Arc::clone(&gpu_healthy);
            device.set_device_lost_callback(move |reason, message| {
                warn!(
                    ?reason,
                    message = %message,
                    "wgpu GPU device lost; marking engine for recovery"
                );
                healthy.store(false, Ordering::Release);
            });
        }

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

        Ok((
            Self {
                device,
                queue,
                uniform_buffer,
                bind_group,
                pipeline_layout,
                pipelines: [None, None, None, None],
                target: None,
                map_status: Arc::new(AtomicI8::new(MAP_PENDING)),
                gpu_healthy,
            },
            adapter_name,
        ))
    }

    #[inline]
    fn pipeline_slot(mode: VisualizerMode) -> (usize, VisualizerMode, &'static str) {
        match mode {
            VisualizerMode::Orb => (0, VisualizerMode::Orb, "orb"),
            VisualizerMode::Silk => (1, VisualizerMode::Silk, "silk"),
            VisualizerMode::Aurora => (2, VisualizerMode::Aurora, "aurora"),
            VisualizerMode::Lyrics | VisualizerMode::Pulse => (3, VisualizerMode::Lyrics, "lyrics_bg"),
        }
    }

    #[cfg(test)]
    fn compiled_pipeline_count(&self) -> usize {
        self.pipelines.iter().filter(|p| p.is_some()).count()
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

    #[inline]
    fn is_healthy(&self) -> bool {
        self.gpu_healthy.load(Ordering::Acquire)
    }

    fn render_bgra_into(
        &mut self,
        mode: VisualizerMode,
        uniforms: &AudioFrameUniforms,
        width: u32,
        height: u32,
        out_bgra: &mut Vec<u8>,
    ) -> anyhow::Result<()> {
        if !self.is_healthy() {
            return Err(anyhow::anyhow!("wgpu device is not healthy"));
        }

        let needs_realloc = match &self.target {
            Some(t) => t.width != width || t.height != height,
            None => true,
        };
        if needs_realloc {
            // Drop old target first so its texture/staging buffer are destroyed before allocating new ones
            self.target = None;
            self.target = Some(OffscreenTarget::new(&self.device, width, height));
        }

        // Lazily compile only the requested WGSL shader pipeline on first draw
        let (slot_idx, compile_mode, label) = Self::pipeline_slot(mode);
        if self.pipelines[slot_idx].is_none() {
            let compiled =
                Self::compile_pipeline(&self.device, &self.pipeline_layout, compile_mode, label)?;
            self.pipelines[slot_idx] = Some(compiled);
        }

        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(uniforms));

        let Some(pipeline) = self.pipelines[slot_idx].as_ref() else {
            return Err(anyhow::anyhow!("shader pipeline missing after compilation"));
        };
        let target = self
            .target
            .get_or_insert_with(|| OffscreenTarget::new(&self.device, width, height));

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

        // Zero-allocation map synchronization via reusable atomic flag
        self.map_status.store(MAP_PENDING, Ordering::Release);
        let status_flag = Arc::clone(&self.map_status);
        let slice = target.staging_buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |res| {
            status_flag.store(
                if res.is_ok() { MAP_OK } else { MAP_ERR },
                Ordering::Release,
            );
        });
        self.device.poll(wgpu::Maintain::Wait);
        if self.map_status.load(Ordering::Acquire) != MAP_OK {
            return Err(anyhow::anyhow!("staging buffer map failed or did not complete"));
        }

        let unpadded_row = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| anyhow::anyhow!("offscreen width overflow"))?;
        let height_usize = height as usize;
        let total_bytes = unpadded_row
            .checked_mul(height_usize)
            .ok_or_else(|| anyhow::anyhow!("offscreen byte size overflow"))?;
        let padded_row = target.padded_bytes_per_row as usize;
        let required_mapped = padded_row
            .checked_mul(height_usize)
            .ok_or_else(|| anyhow::anyhow!("padded buffer size overflow"))?;

        let mapped = slice.get_mapped_range();
        let mapped_len = mapped.len();
        if mapped_len < required_mapped {
            drop(mapped);
            target.staging_buffer.unmap();
            return Err(anyhow::anyhow!(
                "mapped staging buffer too small ({mapped_len} < {required_mapped})"
            ));
        }

        // Reuse caller's buffer capacity across frames with zero memset(0) overhead
        out_bgra.clear();
        if out_bgra.capacity() < total_bytes {
            out_bgra.reserve_exact(total_bytes);
        }
        if padded_row == unpadded_row {
            out_bgra.extend_from_slice(&mapped[..total_bytes]);
        } else {
            for row in 0..height_usize {
                let src_start = row * padded_row;
                out_bgra.extend_from_slice(&mapped[src_start..src_start + unpadded_row]);
            }
        }
        drop(mapped);
        target.staging_buffer.unmap();

        Ok(())
    }
}

enum EngineInner {
    Gpu(Box<GpuState>),
    CpuFallback,
}

/// Zeflux's `wgpu`/Metal offscreen WGSL Shader Visualizer Engine.
///
/// Prefers macOS hardware Metal GPU (`WGSL -> Naga -> MSL` at runtime, zero Xcode dependency)
/// and degrades gracefully to a fast CPU rasterizer only if no GPU adapter is present or if
/// Metal device recovery fails.
pub struct ShaderEngine {
    inner: Mutex<EngineInner>,
    backend: AtomicU8,
    adapter_name: String,
}

impl ShaderEngine {
    /// Initialize the GPU shader engine and compile all 4 WGSL pipelines.
    pub fn new() -> Self {
        match GpuState::try_init() {
            Ok((gpu, adapter_name)) => {
                info!(adapter = %adapter_name, "zeflux-gpu initialized wgpu hardware GPU shader engine");
                Self {
                    inner: Mutex::new(EngineInner::Gpu(Box::new(gpu))),
                    backend: AtomicU8::new(BACKEND_METAL_GPU),
                    adapter_name,
                }
            }
            Err(err) => {
                warn!(error = %err, "wgpu GPU adapter unavailable; activating CPU fallback rasterizer");
                Self {
                    inner: Mutex::new(EngineInner::CpuFallback),
                    backend: AtomicU8::new(BACKEND_CPU_FALLBACK),
                    adapter_name: "CPU Fallback".to_string(),
                }
            }
        }
    }

    /// Active rendering backend (`MetalGpu` on macOS hardware, `CpuFallback` in headless CI).
    pub fn backend(&self) -> RenderBackend {
        if self.backend.load(Ordering::Acquire) == BACKEND_METAL_GPU {
            RenderBackend::MetalGpu
        } else {
            RenderBackend::CpuFallback
        }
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
            if let Some(target) = gpu.target.take() {
                drop(target);
                gpu.device.poll(wgpu::Maintain::Wait);
            }
        }
    }

    /// Number of lazily compiled WGSL render pipelines currently resident on the GPU device.
    #[cfg(test)]
    pub(crate) fn compiled_pipeline_count(&self) -> usize {
        let guard = self.inner.lock();
        match &*guard {
            EngineInner::Gpu(gpu) => gpu.compiled_pipeline_count(),
            EngineInner::CpuFallback => 0,
        }
    }

    /// Zero-allocation steady-state render into a caller-reused BGRA `Vec<u8>` buffer.
    ///
    /// Reuses both the GPU offscreen texture/staging buffer AND `out_bgra`'s heap capacity across
    /// frames as long as dimensions remain unchanged. Returns `None` when `req.eco_policy` is
    /// `EcoRenderPolicy::Suspended0Fps`, viewport dimensions are zero, or `!req.mode.uses_wgpu_shader()`.
    pub fn render_into(
        &self,
        req: &ShaderRenderRequest,
        out_bgra: &mut Vec<u8>,
    ) -> Option<(u32, u32, RenderBackend)> {
        let (width, height) = resolve_target_extent_for_mode(
            req.mode,
            req.logical_width,
            req.logical_height,
            req.dpi_scale,
            req.eco_policy,
        )?;

        let uniforms = build_sanitized_uniforms(req, width, height);

        let mut guard = self.inner.lock();

        // Recover gracefully if the GPU reported device-lost or an uncaptured error
        let needs_recovery = matches!(&*guard, EngineInner::Gpu(gpu) if !gpu.is_healthy());
        if needs_recovery {
            warn!("attempting one-shot wgpu GPU device recovery after device-lost/error");
            match GpuState::try_init() {
                Ok((fresh_gpu, _)) => {
                    info!("wgpu GPU shader engine recovered cleanly");
                    *guard = EngineInner::Gpu(Box::new(fresh_gpu));
                    self.backend.store(BACKEND_METAL_GPU, Ordering::Release);
                }
                Err(err) => {
                    warn!(error = %err, "wgpu GPU recovery failed; switching to CPU fallback");
                    *guard = EngineInner::CpuFallback;
                    self.backend.store(BACKEND_CPU_FALLBACK, Ordering::Release);
                }
            }
        }

        match &mut *guard {
            EngineInner::Gpu(gpu) => {
                match gpu.render_bgra_into(req.mode, &uniforms, width, height, out_bgra) {
                    Ok(()) => Some((width, height, RenderBackend::MetalGpu)),
                    Err(err) => {
                        warn!(error = %err, "wgpu offscreen draw failed; releasing target & rendering CPU fallback frame");
                        gpu.target = None;
                        render_cpu_fallback_bgra_into(req.mode, &uniforms, width, height, out_bgra);
                        Some((width, height, RenderBackend::CpuFallback))
                    }
                }
            }
            EngineInner::CpuFallback => {
                render_cpu_fallback_bgra_into(req.mode, &uniforms, width, height, out_bgra);
                Some((width, height, RenderBackend::CpuFallback))
            }
        }
    }

    /// Render a single frame into an owned tightly packed BGRA `RenderedShaderFrame`.
    /// Returns `None` when `req.eco_policy == EcoRenderPolicy::Suspended0Fps` (0% GPU work)
    /// or when `req.mode` does not use a `wgpu` shader (e.g. pure-vector `VisualizerMode::Pulse`).
    pub fn render_frame(&self, req: &ShaderRenderRequest) -> Option<RenderedShaderFrame> {
        let mut bgra = Vec::new();
        let (width, height, backend) = self.render_into(req, &mut bgra)?;
        Some(RenderedShaderFrame {
            width,
            height,
            bgra,
            backend,
        })
    }

    /// Convenience wrapper producing an `Arc<gpui::RenderImage>` directly ready for `paint_image`.
    /// Remember to call `replace_render_image_slot` (or `window.drop_image`) on the old frame!
    pub fn render_image(&self, req: &ShaderRenderRequest) -> Option<Arc<RenderImage>> {
        self.render_frame(req)
            .map(RenderedShaderFrame::into_render_image)
    }

    /// Run a deterministic warm-up + timed render benchmark across all 4 WGSL shader modes
    /// (`orb`, `silk`, `aurora`, `lyrics_bg`) reusing a single BGRA readback buffer.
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
        let mut scratch_bgra = Vec::new();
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

            // Warm-up frame allocates Metal offscreen target + scratch_bgra once
            let warmup = self.render_into(&req, &mut scratch_bgra);
            let (width, height, backend) = match warmup {
                Some(meta) => meta,
                None => continue,
            };

            let start = std::time::Instant::now();
            for i in 0..iters {
                req.time_sec = 1.0 + (i as f32) * (1.0 / 60.0);
                let _ = self.render_into(&req, &mut scratch_bgra);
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

/// Zero-VRAM-startup lazy & re-releasable wrapper around [`ShaderEngine`].
///
/// - `LazyShaderEngine::new()` allocates **zero** `wgpu`/Metal devices, adapters, shader
///   pipelines, textures, or staging buffers at application startup.
/// - The underlying [`ShaderEngine`] is initialized strictly on the first active WGSL
///   [`render_into`], [`render_frame`], [`render_image`], or [`benchmark_shaders`] call.
/// - [`release_targets`] immediately destroys the offscreen texture & staging buffer while
///   keeping the GPU device ready for instant resume.
/// - [`release_device`] tears down the entire `wgpu::Device`, `wgpu::Queue`, and compiled
///   shader pipelines back to **0 MB `wgpu` RAM** during idle/off-Stage browsing, and
///   transparently re-initializes if a WGSL visualizer is opened again later.
pub struct LazyShaderEngine {
    inner: Mutex<Option<ShaderEngine>>,
    initialized: AtomicBool,
    cached_adapter_name: OnceLock<String>,
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<LazyShaderEngine>();
};

impl LazyShaderEngine {
    /// Construct a standby shader engine without touching Metal or allocating any VRAM.
    pub const fn new() -> Self {
        Self {
            inner: parking_lot::const_mutex(None),
            initialized: AtomicBool::new(false),
            cached_adapter_name: OnceLock::new(),
        }
    }

    /// Returns `true` while an underlying [`ShaderEngine`] device is currently live.
    pub fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    /// Active rendering backend if currently initialized; returns `None` while in lazy standby
    /// (never triggers GPU initialization).
    pub fn backend(&self) -> Option<RenderBackend> {
        if !self.is_initialized() {
            return None;
        }
        self.inner.lock().as_ref().map(ShaderEngine::backend)
    }

    /// Human-readable adapter name if currently initialized, or `"Standby"` before first render
    /// or after [`release_device`] (never triggers GPU initialization).
    pub fn adapter_name(&self) -> &str {
        if !self.is_initialized() {
            return "Standby";
        }
        self.cached_adapter_name
            .get()
            .map_or("Standby", String::as_str)
    }

    /// Release offscreen `Bgra8Unorm` texture and staging buffer immediately if initialized.
    /// Pure no-op while in lazy standby (never triggers GPU initialization).
    pub fn release_targets(&self) {
        if !self.is_initialized() {
            return;
        }
        if let Some(engine) = self.inner.lock().as_ref() {
            engine.release_targets();
        }
    }

    /// Full idle GPU teardown: destroys offscreen textures/staging buffers AND drops the entire
    /// `wgpu::Device`, `wgpu::Queue`, and compiled shader pipelines back to **0 MB `wgpu` RAM**.
    /// Transparently re-initializes on the next active WGSL shader render.
    pub fn release_device(&self) {
        if !self.is_initialized() {
            return;
        }
        let mut guard = self.inner.lock();
        if let Some(engine) = guard.take() {
            engine.release_targets();
            drop(engine);
            info!("zeflux-gpu released wgpu device and shader pipelines (0 MB GPU standby)");
        }
        self.initialized.store(false, Ordering::Release);
    }

    /// Zero-allocation steady-state render into a caller-reused BGRA `Vec<u8>` buffer.
    ///
    /// Returns `None` without initializing the GPU when `!req.mode.uses_wgpu_shader()`,
    /// `req.eco_policy` is `EcoRenderPolicy::Suspended0Fps`, or viewport dimensions are zero.
    pub fn render_into(
        &self,
        req: &ShaderRenderRequest,
        out_bgra: &mut Vec<u8>,
    ) -> Option<(u32, u32, RenderBackend)> {
        resolve_target_extent_for_mode(
            req.mode,
            req.logical_width,
            req.logical_height,
            req.dpi_scale,
            req.eco_policy,
        )?;
        self.with_engine(|engine| engine.render_into(req, out_bgra))
    }

    /// Render a single frame into a tightly packed BGRA [`RenderedShaderFrame`].
    ///
    /// Returns `None` without initializing the GPU when `req.mode` is pure-vector
    /// (`!req.mode.uses_wgpu_shader()`, e.g. `VisualizerMode::Pulse`), `req.eco_policy` is
    /// `EcoRenderPolicy::Suspended0Fps`, or viewport dimensions are zero.
    pub fn render_frame(&self, req: &ShaderRenderRequest) -> Option<RenderedShaderFrame> {
        resolve_target_extent_for_mode(
            req.mode,
            req.logical_width,
            req.logical_height,
            req.dpi_scale,
            req.eco_policy,
        )?;
        self.with_engine(|engine| engine.render_frame(req))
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
        self.with_engine(|engine| {
            engine.benchmark_shaders(
                logical_width,
                logical_height,
                dpi_scale,
                eco_policy,
                frames_per_mode,
            )
        })
    }

    fn with_engine<R>(&self, f: impl FnOnce(&ShaderEngine) -> R) -> R {
        let mut guard = self.inner.lock();
        let engine = guard.get_or_insert_with(|| {
            let created = ShaderEngine::new();
            let _ = self
                .cached_adapter_name
                .set(created.adapter_name().to_string());
            self.initialized.store(true, Ordering::Release);
            created
        });
        f(engine)
    }
}

impl Default for LazyShaderEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Build a fully finite, clamped 512-byte [`AudioFrameUniforms`] block so `NaN`/`Inf`
/// or unbounded session timestamps can never corrupt Metal WGSL shaders.
fn build_sanitized_uniforms(req: &ShaderRenderRequest, width: u32, height: u32) -> AudioFrameUniforms {
    let time_sec = if req.time_sec.is_finite() {
        req.time_sec.rem_euclid(86_400.0)
    } else {
        0.0
    };
    let delta_time = if req.delta_time.is_finite() {
        req.delta_time.clamp(0.001, 0.1)
    } else {
        1.0 / 60.0
    };
    let morph_t = if req.morph_t.is_finite() {
        req.morph_t.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let dpi_scale = if req.dpi_scale.is_finite() {
        req.dpi_scale.clamp(1.0, 3.0)
    } else {
        1.0
    };
    let playback_progress = if req.playback_progress.is_finite() {
        req.playback_progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let scene_seed = if req.scene_seed.is_finite() {
        req.scene_seed.clamp(0.0, 100.0)
    } else {
        1.25
    };

    let mut uniforms = AudioFrameUniforms {
        time_sec,
        delta_time,
        morph_t,
        resolution: [width as f32, height as f32],
        dpi_scale,
        is_playing: if req.is_playing { 1.0 } else { 0.0 },
        playback_progress,
        scene_seed,
        ..Default::default()
    };
    uniforms.set_atmosphere(req.atmosphere_t);
    uniforms.set_visualizer_mode(req.mode);
    uniforms.set_eco_policy(req.eco_policy);
    uniforms.set_track_palette(req.track_palette);
    uniforms.apply_metrics(&req.metrics);
    uniforms
}

/// Clean deterministic CPU fallback rasterizer writing BGRA8 bytes into a caller-reused buffer
/// matching the Dual-Atmosphere palette when no hardware GPU adapter exists.
fn render_cpu_fallback_bgra_into(
    mode: VisualizerMode,
    u: &AudioFrameUniforms,
    width: u32,
    height: u32,
    out: &mut Vec<u8>,
) {
    let w = width as usize;
    let h = height as usize;
    let total = w.saturating_mul(h).saturating_mul(4);
    out.resize(total, 0);
    if total == 0 {
        return;
    }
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
    let inv_w = 1.0 / (width as f32).max(1.0);
    let inv_h = 1.0 / (height as f32).max(1.0);
    let inv_min_dim = 1.0 / min_dim;
    let half_w = 0.5 * (width as f32);
    let half_h = 0.5 * (height as f32);
    let t = u.time_sec;
    let orb_r = 0.28 + u.sub_bass * 0.03 + u.beat_pulse * 0.015;
    let inv_orb_r = 1.0 / orb_r;
    let glow_gain = 0.35 + u.rms * 0.35;
    let glow_atm = 0.35 + 0.45 * atm;
    let lyrics_w = (0.16 + u.vocal * 0.14).clamp(0.0, 0.40);

    let pixels = out.as_chunks_mut::<4>().0;
    for py in 0..h {
        // Flip Y to upward gallery coordinates
        let y_up = (h - 1 - py) as f32 + 0.5;
        let ny = (y_up * inv_h) * 2.0 - 1.0;
        let py_norm = (y_up - half_h) * inv_min_dim;
        let row_pixels = &mut pixels[py * w..(py + 1) * w];

        for (px, dst) in row_pixels.iter_mut().enumerate() {
            let x_f = px as f32 + 0.5;
            let nx = (x_f * inv_w) * 2.0 - 1.0;
            let px_norm = (x_f - half_w) * inv_min_dim;

            let col = match mode {
                VisualizerMode::Orb => {
                    let ox = px_norm;
                    let oy = py_norm - 0.055;
                    let d2 = ox * ox + oy * oy;
                    let d = d2.sqrt();
                    let glow = (-d2 * 7.0).exp() * glow_gain;
                    if d < orb_r {
                        let dr = d * inv_orb_r;
                        let nz = (1.0 - dr * dr).max(0.0).sqrt();
                        let fres = (1.0 - nz).powf(2.6);
                        let sw = 0.5 + 0.5 * (ox * 4.5 + oy * 3.5 + t * 0.9).sin();
                        let tint = if sw < 0.5 {
                            lerp_rgb(c_a, c_c, sw * 2.0)
                        } else {
                            lerp_rgb(c_c, c_b, (sw - 0.5) * 2.0)
                        };
                        let light_body = lerp_rgb([0.96, 0.97, 1.0], tint, 0.45 + 0.50 * fres);
                        let dark_scale = 0.45 + 0.85 * fres;
                        let dark_body = [
                            tint[0] * dark_scale,
                            tint[1] * dark_scale,
                            tint[2] * dark_scale,
                        ];
                        lerp_rgb(light_body, dark_body, atm)
                    } else {
                        lerp_rgb(
                            bg,
                            lerp_rgb(c_a, c_b, 0.5 + 0.5 * oy.atan2(ox).sin()),
                            glow * glow_atm,
                        )
                    }
                }
                VisualizerMode::Silk => {
                    let mut acc = bg;
                    let env = (1.0 - nx * nx).max(0.0);
                    let amp = (0.10 + u.rms * 0.22) * env;
                    for s in 0..6 {
                        let fs = s as f32;
                        let frac = fs * 0.2;
                        let y_curve = (frac - 0.5) * 0.34
                            + (nx * (2.8 + fs * 0.55) + t * (0.7 + fs * 0.12) + fs).sin() * amp;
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
                    let amp = 0.12 + u.sub_bass * 0.08;
                    let energy_gain = 0.55 + u.rms * 0.3;
                    for k in 0..3 {
                        let fk = k as f32;
                        let ridge = -0.15
                            + fk * 0.08
                            + (nx * (1.8 + fk * 0.4) + t * 0.4 + fk).sin() * amp;
                        let dy = ny - ridge;
                        let veil = (dy.min(0.0) * 14.0).exp() * (-dy.max(0.0) * (1.0 / 0.38)).exp();
                        let ray = 0.65 + 0.35 * (nx * 9.0 + fk * 2.1 - t).sin();
                        let frac = ((dy.max(0.0) * 1.4) + fk * 0.22).clamp(0.0, 1.0);
                        let tint = if frac < 0.5 {
                            lerp_rgb(c_a, c_c, frac * 2.0)
                        } else {
                            lerp_rgb(c_c, c_b, (frac - 0.5) * 2.0)
                        };
                        acc = lerp_rgb(acc, tint, (veil * ray * energy_gain).clamp(0.0, 0.8));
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
                    lerp_rgb(bg, aura, (g1 + g2).clamp(0.0, 1.0) * lyrics_w)
                }
            };

            *dst = [
                (col[2].clamp(0.0, 1.0) * 255.0).round() as u8, // B
                (col[1].clamp(0.0, 1.0) * 255.0).round() as u8, // G
                (col[0].clamp(0.0, 1.0) * 255.0).round() as u8, // R
                255,                                            // A
            ];
        }
    }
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
