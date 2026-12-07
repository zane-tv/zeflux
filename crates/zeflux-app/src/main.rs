use gpui::{
    px, size, App, AppContext, Application, Bounds, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions,
};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use zeflux_core::{EcoRenderPolicy, MediaItem, ZefluxStore};
use zeflux_gpu::{ShaderBenchResult, ShaderEngine};
use zeflux_media::{benchmark_dsp_and_fft, DspFftBenchmark};
use zeflux_ui::{
    configure_frameless_macos_window, register_keybindings, ZefluxAppShell, ZefluxServices,
};

#[derive(Serialize)]
struct SqliteBenchResult {
    write_avg_us: f64,
    read_avg_us: f64,
    waveform_roundtrip_us: f64,
    iterations: usize,
}

#[derive(Serialize)]
struct ShaderBenchJson {
    mode: String,
    width: u32,
    height: u32,
    backend: String,
    avg_frame_ms: f64,
    fps: f64,
}

impl From<ShaderBenchResult> for ShaderBenchJson {
    fn from(r: ShaderBenchResult) -> Self {
        Self {
            mode: r.mode.label().to_string(),
            width: r.width,
            height: r.height,
            backend: format!("{:?}", r.backend),
            avg_frame_ms: r.avg_frame_ms,
            fps: r.fps,
        }
    }
}

#[derive(Serialize)]
struct FullBenchmarkReport {
    dsp_fft: DspFftBenchmark,
    sqlite: SqliteBenchResult,
    gpu_backend: String,
    gpu_adapter: String,
    shaders_120hz_policy: Vec<ShaderBenchJson>,
    shaders_eco30_policy: Vec<ShaderBenchJson>,
}

fn run_cli_benchmark() -> anyhow::Result<()> {
    // Guarantee 100% silent execution during automated benchmark runs
    std::env::set_var("ZEFLUX_MUTE", "1");

    // 1. Real-Time DSP 10-Band EQ + 2048-pt Hann FFT + 3-Layer Ambient synthesis
    let dsp_fft = benchmark_dsp_and_fft();

    // 2. Local SQLite WAL read/write & waveform BLOB latency
    let store = ZefluxStore::open_in_memory()?;
    const DB_ITERS: usize = 500;

    let t_w = Instant::now();
    for i in 0..DB_ITERS {
        let item = MediaItem::from_local_file(
            PathBuf::from(format!("/tmp/track_{i}.flac")),
            format!("Track {i}"),
            "Artist",
        );
        store.record_history(&item, (i as f64) * 1.5)?;
    }
    let write_avg_us = t_w.elapsed().as_secs_f64() * 1_000_000.0 / DB_ITERS as f64;

    let t_r = Instant::now();
    for _ in 0..DB_ITERS {
        let _ = store.list_history(50)?;
    }
    let read_avg_us = t_r.elapsed().as_secs_f64() * 1_000_000.0 / DB_ITERS as f64;

    let peaks: Vec<f32> = (0..140).map(|i| (i as f32 / 140.0).sin().abs()).collect();
    let t_wf = Instant::now();
    for i in 0..DB_ITERS {
        let key = format!("wf_{i}");
        store.save_waveform_peaks(&key, &peaks)?;
        let _ = store.load_waveform_peaks(&key)?;
    }
    let waveform_roundtrip_us = t_wf.elapsed().as_secs_f64() * 1_000_000.0 / DB_ITERS as f64;

    let sqlite = SqliteBenchResult {
        write_avg_us,
        read_avg_us,
        waveform_roundtrip_us,
        iterations: DB_ITERS,
    };

    // 3. Hardware wgpu / Metal WGSL Shader Benchmarks (all 4 scenes)
    let engine = ShaderEngine::new();
    let gpu_backend = format!("{:?}", engine.backend());
    let gpu_adapter = engine.adapter_name().to_string();
    let shaders_120hz_policy: Vec<ShaderBenchJson> = engine
        .benchmark_shaders(1280, 720, 2.0, EcoRenderPolicy::Full120Fps, 12)
        .into_iter()
        .map(Into::into)
        .collect();
    let shaders_eco30_policy: Vec<ShaderBenchJson> = engine
        .benchmark_shaders(1280, 720, 2.0, EcoRenderPolicy::Eco30Fps, 12)
        .into_iter()
        .map(Into::into)
        .collect();

    let report = FullBenchmarkReport {
        dsp_fft,
        sqlite,
        gpu_backend,
        gpu_adapter,
        shaders_120hz_policy,
        shaders_eco30_policy,
    };

    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

/// Ensure Homebrew & `/usr/local/bin` are on `PATH` when `Zeflux.app` is launched
/// directly from Finder, Spotlight, or the Dock (macOS LaunchServices provides only `/usr/bin:/bin`).
fn ensure_macos_gui_path() {
    let current = std::env::var("PATH").unwrap_or_default();
    let mut parts: Vec<&str> = current.split(':').filter(|s| !s.is_empty()).collect();
    let mut prefix: Vec<&str> = Vec::new();
    for dir in ["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin"] {
        if !parts.contains(&dir) {
            prefix.push(dir);
        }
    }
    if !prefix.is_empty() {
        prefix.append(&mut parts);
        std::env::set_var("PATH", prefix.join(":"));
    }
}

fn main() -> anyhow::Result<()> {
    let app_start = Instant::now();
    ensure_macos_gui_path();

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--bench") {
        return run_cli_benchmark();
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    if std::env::var("ZEFLUX_MUTE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
    {
        tracing::info!("ZEFLUX_MUTE=1 active (speaker output muted; DSP & FFT live)");
    }

    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .thread_name("zeflux-tokio")
            .build()?,
    );

    let store = Arc::new(
        ZefluxStore::open_default()
            .or_else(|_| ZefluxStore::open_in_memory())?,
    );

    let services = ZefluxServices::new(runtime, store, app_start);

    Application::new().run(move |cx: &mut App| {
        register_keybindings(cx);

        let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: None,
                appears_transparent: true,
                traffic_light_position: None,
            }),
            focus: true,
            show: true,
            is_movable: true,
            is_resizable: true,
            is_minimizable: true,
            window_background: WindowBackgroundAppearance::Blurred,
            window_decorations: Some(WindowDecorations::Client),
            window_min_size: Some(size(px(1024.0), px(700.0))),
            ..Default::default()
        };

        let services_for_win = Arc::clone(&services);
        cx.open_window(options, move |window, cx| {
            window.set_window_title("Zeflux");
            configure_frameless_macos_window(window);
            cx.new(|cx| ZefluxAppShell::new(services_for_win, window, cx))
        })
        .expect("failed to open main Zeflux window");

        cx.activate(true);
    });

    Ok(())
}
