#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use gpui::{
    px, size, App, AppContext, Application, Bounds, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions,
};
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeflux_core::{
    default_logs_dir, ensure_private_dir, harden_file_permissions, EcoRenderPolicy, MediaItem,
    ZefluxStore,
};
use zeflux_gpu::{ShaderBenchResult, ShaderEngine};
use zeflux_media::{benchmark_dsp_and_fft, DspFftBenchmark};
use zeflux_ui::{
    configure_frameless_macos_window, register_keybindings, save_multisample_memory, IslandCommand,
    ZefluxAppShell, ZefluxServices,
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

    // 3. Hardware wgpu / Metal WGSL Shader Benchmarks (Orb & Aurora)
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

/// Ensure bundled runtime tools come first on `PATH` and append Homebrew / `/usr/local/bin`
/// after existing `PATH` as a fallback when `Zeflux.app` is launched from Finder or the Dock.
#[cfg(target_os = "macos")]
fn ensure_macos_gui_path() {
    let current = std::env::var("PATH").unwrap_or_default();
    let mut parts: Vec<String> = Vec::new();
    let mut push_unique = |dir: String| {
        if !dir.is_empty() && !parts.contains(&dir) {
            parts.push(dir);
        }
    };

    if let Some(dir) = zeflux_core::managed_override_bin_dir()
        .filter(|p| p.is_dir())
        .and_then(|p| p.to_str().map(str::to_owned))
    {
        push_unique(dir);
    }
    for dir in zeflux_core::bundled_bin_dirs()
        .into_iter()
        .filter(|p| p.is_dir())
        .filter_map(|p| p.to_str().map(str::to_owned))
    {
        push_unique(dir);
    }

    for entry in current.split(':') {
        push_unique(entry.to_string());
    }

    for dir in ["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin"] {
        push_unique(dir.to_string());
    }

    let joined = parts.join(":");
    if joined != current {
        std::env::set_var("PATH", joined);
    }
}

#[cfg(not(target_os = "macos"))]
fn ensure_macos_gui_path() {}

/// Maximum `crash.log` size (`1 MiB`) before automatic rotation/truncation.
const MAX_CRASH_LOG_BYTES: u64 = 1_048_576;

/// Redact any accidental credential/cookie fragments before writing a panic report.
fn sanitize_crash_text(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    for sensitive in [
        "sapisid",
        "authorization:",
        "cookie:",
        "set-cookie",
        "bearer ",
        "access_token",
        "refresh_token",
        "oauth_token",
    ] {
        if lower.contains(sensitive) {
            return "[redacted sensitive panic payload]".to_string();
        }
    }
    let trimmed: String = raw.chars().take(1024).collect();
    trimmed.replace(['\r', '\n'], " ")
}

fn crash_log_path() -> PathBuf {
    default_logs_dir().join("crash.log")
}

/// Install a sanitized production panic hook that records crash summaries to the platform
/// logs directory (`crash.log`, `0o700` dir / `0o600` file on Unix, `<= 1 MiB` auto-rotated).
fn install_crash_report_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let thread_name = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            *s
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.as_str()
        } else {
            "non-string panic payload"
        };
        let safe_msg = sanitize_crash_text(payload);
        let version = env!("CARGO_PKG_VERSION");

        let log_path = crash_log_path();
        if let Some(parent) = log_path.parent() {
            let _ = ensure_private_dir(parent);
        }
        if let Ok(meta) = fs::metadata(&log_path) {
            if meta.len() > MAX_CRASH_LOG_BYTES {
                let backup = log_path.with_extension("log.prev");
                let _ = fs::rename(&log_path, &backup);
                harden_file_permissions(&backup);
            }
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
            let _ = writeln!(
                f,
                "[unix={ts}] Zeflux v{version} panic on thread '{thread_name}' at {location}: {safe_msg}"
            );
            let _ = f.flush();
            harden_file_permissions(&log_path);
        }

        // Preserve default stderr reporting for debug diagnostics
        prev(info);
    }));
}

fn init_production_logging() {
    let default_level = if cfg!(debug_assertions) {
        "info"
    } else {
        "warn"
    };
    let filter = tracing_subscriber::EnvFilter::try_from_env("ZEFLUX_LOG")
        .or_else(|_| tracing_subscriber::EnvFilter::try_from_default_env())
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default_level));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn main() -> anyhow::Result<()> {
    let app_start = Instant::now();
    ensure_macos_gui_path();
    install_crash_report_hook();

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--bench") {
        return run_cli_benchmark();
    }

    init_production_logging();

    if std::env::var("ZEFLUX_MUTE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
    {
        tracing::info!("ZEFLUX_MUTE=1 active (speaker output muted; DSP & FFT live)");
    }

    // Compact Tokio pool (2 async workers + capped 4 blocking threads, 15s keep-alive)
    // saves ~12-20 MB of permanent OS thread stacks & allocator arenas (#398).
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(4)
            .thread_keep_alive(Duration::from_secs(15))
            .enable_all()
            .thread_name("zeflux-tokio")
            .build()?,
    );

    let store = Arc::new(
        ZefluxStore::open_default()
            .or_else(|_| ZefluxStore::open_in_memory())?,
    );

    let services = ZefluxServices::new(runtime, store, app_start);
    let services_for_quit = Arc::clone(&services);
    let services_for_reopen = Arc::clone(&services);
    let services_for_drop = Arc::clone(&services);

    save_multisample_memory();
    let app = Application::new();
    // Clicking the macOS Dock icon while Zeflux is hidden to the Dynamic Island restores the main window cleanly.
    app.on_reopen(move |_cx| {
        services_for_reopen
            .shared_bridge
            .write()
            .island_commands
            .push_back(IslandCommand::FocusMainWindow { open_stage: false });
        services_for_reopen.island_cmd_notify.notify_one();
    });

    app.run(move |cx: &mut App| {
        register_keybindings(cx);

        // Graceful shutdown hook: kill/reap active ffmpeg & audio workers, drop GPU targets,
        // and truncate/checkpoint SQLite WAL before process exit (#206).
        let quit_services = Arc::clone(&services_for_quit);
        cx.on_app_quit(move |_cx| {
            let svc = Arc::clone(&quit_services);
            async move {
                svc.media.shutdown();
                svc.shader_engine.release_targets();
                let _ = svc.store.shutdown();
            }
        })
        .detach();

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
        if let Err(err) = cx.open_window(options, move |window, cx| {
            window.set_window_title("Zeflux");
            configure_frameless_macos_window(window);
            cx.new(|cx| ZefluxAppShell::new(services_for_win, window, cx))
        }) {
            tracing::error!(error = %err, "failed to open main Zeflux window");
            cx.quit();
            return;
        }

        cx.activate(true);
    });

    // Final idempotent safety shutdown after run loop exits
    services_for_drop.media.shutdown();
    services_for_drop.shader_engine.release_targets();
    let _ = services_for_drop.store.shutdown();

    Ok(())
}
