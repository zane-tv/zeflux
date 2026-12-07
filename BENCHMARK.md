# Zeflux — Release Benchmark Report (`--release`, v0.1 → v0.6.0 Zero-Python Native Rust)

> **100% Measured Data — Zero Fabricated Numbers.**  
> All measurements below were collected directly from the optimized Rust `--release` binary and ad-hoc signed All-in-One macOS bundle (`dist/Zeflux.app/Contents/MacOS/Zeflux`) on local Apple Silicon hardware under a strict zero-Homebrew Finder environment (`env -i PATH=/usr/bin:/bin`) with `ZEFLUX_MUTE=1` (full DSP, FFT, Metal GPU, SQLite WAL, SSD thumbnail cache, and live YouTube/InnerTube pipelines active; speaker output silently muted).

---

## 1. `v0.6.0` Zero-Python Slim Bundle & RAM / Metal VRAM Optimization (`v0.5.1 → v0.6.0`)

Measured live on Apple M1 (`macOS 26.5`, `arm64`, bare `PATH=/usr/bin:/bin`, zero Python / zero `yt-dlp` inside `dist/Zeflux.app`):

| Metric | `v0.5.1` Baseline | **`v0.6.0` Measured (Zero-Python)** | Improvement / Engineering Change |
|---|---|---|---|
| **macOS All-in-One `.app` Size** | `190 MB` *(bundled onedir `yt-dlp` + `Python.framework`)* | **`109 MB`** *(ONLY `ffmpeg` + `ffprobe`)* | **`-81 MB` (`-42.6%`)** — 99% Native Rust engine (stream resolve, live HLS, browser cookies, parallel downloader); ZERO Python bundled |
| **macOS All-in-One `.dmg` Size** | `84.68 MiB` (`88.8 MB`) | **`48.58 MiB` (`50.9 MB`)** | **`-36.1 MiB` (`-42.6%`)** — nearly half the download size with zero extra setup |
| **Physical Footprint — Watch Home Idle** (`footprint`) | `540.8 MB` *(active browse baseline)* | **`288 MB`** | **`-252.8 MB` (`-46.7%`)** — Eliminated duplicate `rgba_src: Arc<RgbaImage>` (`encoded_bytes` 50× smaller) + `448×252` Retina cards + `960×540` hero (`max 6`) |
| **Physical Footprint — Watch + Listen + Library** (`vmmap -summary`) | `540.8 MB` (`730.5 MB` peak) | **`319.4 MB`** (**`322.9 MB` peak**) | **`-221.4 MB` (`-40.9%`) · `-407.6 MB` peak (`-55.8%`)** — Bounded LRU (`56` thumbs / `128` avatars / `2` `large_circle`) + full `window.drop_image` eviction |
| **Physical Footprint — Watch + Listen + Live 1080p Playback** (`vmmap -summary`) | `540.8 MB` (`730.5 MB` peak) | **`324.6 MB`** (**`328.8 MB` peak**) | **`-401.7 MB` peak (`-55.0%`)** — Off-lock triple-buffer VideoToolbox frames + `MALLOC_LARGE` held to `14.1 MB` (`2.8 MB` idle) |
| **`IOAccelerator` Metal Graphics VRAM** (`vmmap -summary`) | `190.8 MB` (`110` textures) | **`53.4 – 59.4 MB` dirty** (`53 MB` idle) | **`-131.4 – 137.4 MB` (`-68.9% – -72.2%`)** — Right-sized Retina atlas dimensions + complete variant `drop_image` hygiene |
| **Non-Object Heap Footprint** (`heap -sortBySize`) | `142.3 MB` *(just `912KB` buckets)* | **`55.6 MB`** *(Watch+Listen+Lib)* · **`64.4 MB`** *(+1080p)* | **`-60.9%`** total heap across the entire app vs prior `912KB` thumbnail buckets alone |
| **Live Click/Enter → Bundled `ffmpeg` Playback** (`dQw4w9WgXcQ`) | `12,957 ms` *(v0.4.0)* · `371.7 ms` *(v0.5.1)* | **`342.5 ms`** (`yt-dlp` never spawned!) | **`37.8×` faster** than `v0.4.0` — Multi-client Pure-Rust InnerTube cascade (`ANDROID_VR` → `IOS` + live HLS → Auth `/player`) |
| **Startup → First Frame (`ZEFLUX_FIRST_FRAME_MS`)** | `643.9 ms` *(v0.1)* | **`176.8 ms`** *(warm)* · **`212.8 – 216.3 ms`** *(cold)* | `LazyShaderEngine` (`0 MB` `wgpu` at boot) + `PRAGMA user_version` skip-migration + `48 MiB` SSD `cache/thumbs/` (`0o700`) |
| **Clean `Cmd+Q` Shutdown & Persistence** | — | **`0` orphan processes · `0 B` WAL · `0` `crash.log`** | Atomic process-group teardown + clean SQLite `TRUNCATE` checkpoint (`0o600`) |

---

## 2. Instant Playback & Subsystem Speedup (`v0.4.0 → v0.5.1 → v0.6.0`)

| Workload | `v0.4.0` Baseline | **`v0.5.1 – v0.6.0` Measured** | Speedup / Engineering Change |
|---|---|---|---|
| **Live Enter → Bundled `ffmpeg` Playback** (`Zeflux.app`, `dQw4w9WgXcQ`) | `12,957 ms` | **`342.5 ms`** (`v0.6.0`) · `371.7 ms` (`v0.5.1`) | **`37.8×` faster** — Pure-Rust InnerTube `/player` cascade + direct bundled `ffmpeg` audio & VideoToolbox video |
| **Cold Stream Resolution** (`ZefluxYt::resolve_stream`, live network) | `12,957 ms` | **`409.1 ms`** (`+35.3 ms` `HTTP 206` audio probe) | **`31.7×` faster** — Pure-Rust pooled HTTP/2 `ANDROID_VR` / `IOS` `/player` |
| **Warm / Prefetched Next Track** (`30 min` LRU cache + background prefetch) | `12,957 ms` | **`0.14 – 0.81 ms`** | **`>16,000×` faster** — Bounded 64-entry LRU cache (`expire=` freshness check) + in-flight deduplication + Next-Track queue/Autoplay prefetch |
| **SQLite WAL Write** (`500` iterations, `zeflux-core`) | `7.89 µs` *(v0.2.1)* | **`3.76 µs`** | **`2.10×` faster (`-52.4%`)** — `PRAGMA mmap_size = 64 MiB` + `prepare_cached` (`64`-stmt pool) + `user_version` fast-open |
| **SQLite Waveform Peak Blob Roundtrip** (`500` iterations) | `12.25 µs` *(v0.2.1)* | **`3.58 µs`** | **`3.43×` faster (`-70.8%`)** — Memory-mapped SQLite reads + compiled VDBE statement reuse |
| **Watch Home Idle CPU** (`ZEFLUX_MUTE=1`, bare `PATH`) | `1.2% – 2.3%` *(v0.2.1 silent)* | **`1.04% – 1.5%`** | True `0 Hz` parked tick when paused & settled + `16 ms` coalesced thumbnail repaint batching |
| **Browsing While Playing Audio + Video** (adaptive cadence) | Full `120Hz` continuous | **`6.5% – 7.0%` settled CPU** | Adaptive `120Hz → 24Hz` tick cadence on settled browse routes + lock-free `AtomicDecoderStatus` + double-buffered FFT |

---

## 3. Test Environment & Packaging Evolution (`v0.1 → v0.6.0`)

| Property | v0.1 Baseline | v0.5.1 Onedir All-in-One | **v0.6.0 Zero-Python All-in-One (`dist/Zeflux.app`)** |
|---|---|---|---|
| **Machine** | Apple M1 (8 cores: 4P + 4E), 16 GB Unified | Apple M1 (8 cores: 4P + 4E), 16 GB Unified | Apple M1 (8 cores: 4P + 4E), 16 GB Unified |
| **OS / Toolchain** | macOS 26.5 (`25F71`, `arm64`) · `rustc 1.89.0` | macOS 26.5 (`25F71`, `arm64`) · `rustc 1.89.0` | macOS 26.5 (`25F71`, `arm64`) · `rustc 1.89.0` |
| **Release Profile** | Default `--release` | `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"` | `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"` |
| **Native Rust Mach-O Binary** | `25.01 MiB` (`26,222,528 B`) | `21.19 MiB` (`22,217,488 B`) | **`21.65 MiB` (`22,697,984 B`)** *(adds Pure-Rust Browser Cookie Crypto, Multi-Client InnerTube + HLS, Parallel Ranged Downloader, Sticky/Dual-Scroll UI)* |
| **All-in-One macOS Bundle / DMG** | — | `190 MB` `.app` / `84.68 MiB` `.dmg` *(with Python + `yt-dlp`)* | **`109 MB` `.app` / `48.58 MiB` (`50,942,764 B`) `.dmg`** *(Zero Python — bundles ONLY signed `ffmpeg` + `ffprobe` + license)* |
| **Workspace Quality Gate** | `64 passed, 0 failed` | `214 passed, 0 failed` | **`229 passed, 0 failed`** (`9` live-network E2E ignored by default) · **`0` Clippy warnings** · **`0` non-test panics/unwraps** |

---

## 4. Production `--bench` Microbenchmarks (Bare `PATH`, `ZEFLUX_MUTE=1`)

Measured directly from `env -i PATH=/usr/bin:/bin ZEFLUX_MUTE=1 dist/Zeflux.app/Contents/MacOS/Zeflux --bench`:

### A. Real-Time Audio DSP, FFT & Memory-Mapped SQLite WAL (`2,000` / `500` iterations)

| Subsystem | Workload | Measured Avg | Budget / Target | Headroom |
|---|---|---|---|---|
| **10-Band Parametric EQ** (`zeflux-media`) | 512 stereo frames (`f64` DF-II Transposed + Pre-Amp + `-0.5 dBFS` Limiter + `NaN`/denormal guard) | **`81.06 µs`** | `10,666.67 µs` @ 48 kHz | **`131.6×`** real-time |
| **2048-pt Hann `rustfft`** (`zeflux-media`) | 2048-pt FFT + 64 Bark bands + Spectral Flux Beat Onset (double-buffered lock-free publish) | **`14.79 µs`** | `< 8,000 µs` (`< 8 ms`) | **`541×`** under budget |
| **Procedural Ambient Synth** (`zeflux-media`) | Vinyl Crackle + Warm Rain + Brown Noise (512 stereo frames) | **`37.42 µs`** | `10,666.67 µs` @ 48 kHz | **`285×`** real-time |
| **SQLite WAL Write** (`zeflux-core`) | Upsert record (`WAL`, `NORMAL`, `64 MiB mmap`, `prepare_cached`) | **`3.76 µs`** | `< 1,000 µs` | **`266×`** faster than 1 ms |
| **SQLite WAL Read** (`zeflux-core`) | Query history / preferences (`64 MiB mmap`, `prepare_cached`) | **`44.36 µs`** | `< 5,000 µs` (`⌘K` target) | **`112×`** faster than 5 ms |
| **Waveform Peak Blob Roundtrip** (`zeflux-core`) | Write + read 140-bar binary `f32` peak envelope | **`3.58 µs`** | `< 100 µs` | **`27.9×`** faster than 0.1 ms |

### B. Native Apple M1 Metal (`wgpu` 24) WGSL Shaders (Zero-Alloc `render_into` incl. Full BGRA Readback)

| Visualizer Mode | Full 120Hz (`1600 × 900` Retina) | Eco 30Hz (`1536 × 864`) |
|---|---|---|
| **`Orb`** (Blown liquid-crystal glass SDF + analytical AA + ridged curl caustics + Fresnel dispersion) | **`7.80 ms`** (**`128.2 FPS`**) | **`8.14 ms`** (**`122.9 FPS`**) |
| **`Silk`** (Harmonic translucent ribbons) | **`4.25 ms`** (**`235.4 FPS`**) | **`4.34 ms`** (**`230.6 FPS`**) |
| **`Aurora`** (True 3D Volumetric Polar Aurora + Micro-Starfield + Calm Horizon Mirror Lake) | **`6.87 ms`** (**`145.5 FPS`**) | **`6.24 ms`** (**`160.3 FPS`**) |
| **`Pulse`** (Zero-Shader Pure-Vector 64-Band Radial Crown + Orbital Rings — LUT + 16-sector batched) | **`0 MB` `wgpu` VRAM** *(pure native GPUI Retina vector canvas)* | **`0 MB` `wgpu` VRAM** *(pure native GPUI Retina vector canvas)* |
| **`Lyrics`** (Vocal-reactive optical bokeh backdrop) | **`2.08 ms`** (**`479.6 FPS`**) | **`2.28 ms`** (**`438.8 FPS`**) |

---

## 5. Architecture Comparison: Zeflux v0.6.0 Zero-Python Native Rust vs Browser / Electron

| Dimension | Chrome / YouTube Tab *(Typical Baseline)* | Electron Music/Video App *(Typical Baseline)* | **Zeflux v0.6.0 Zero-Python Rust (`dist/Zeflux.app`, Measured M1)** |
|---|---|---|---|
| **All-in-One Installer Size** | `~450+ MB` (Chromium) | `~220 – 380 MB` (Chromium + Node) | **`48.58 MiB` `.dmg`** (`109 MB` `.app` = `21.65 MiB` Rust binary + static `ffmpeg`/`ffprobe`; **ZERO Python**) |
| **Warm Startup → First Frame** | `1,200 – 2,800 ms` | `1,500 – 3,500 ms` | **`176.8 ms`** *(warm, SSD cache + `user_version` DB)* · **`212.8 ms`** *(cold; `0 MB` `wgpu`)* |
| **Song Click → Stream Start** | `800 – 2,000 ms` *(JS player + ads)* | `1,200 – 3,000 ms` | **`342.5 ms`** *(cold live playback)* · **`< 0.2 s`** *(prefetched next track, zero ads, zero Python)* |
| **Process Model** | 5–10 OS processes (Browser, Renderer, GPU, Network, Audio) | 4–6 OS processes | **1 native Rust process** (+ on-demand HW `ffmpeg`; `0` orphans on `Cmd+Q`) |
| **Physical Footprint (`vmmap`)** | `420 – 750 MB` across processes | `320 – 580 MB` across processes | **`288 MB` Watch idle** · **`319.4 MB`** Watch+Listen+Lib · **`324.6 MB`** (`328.8 MB` peak) + live 1080p (`53.4 MB` Metal) |
| **Idle / Browse-Playing CPU** | `3 – 9%` idle · `15 – 35%` playing | `3 – 7%` idle · `12 – 28%` playing | **`1.04% – 1.5%` idle** (`0 Hz` parked) · **`6.5% – 7.0%`** browsing while playing (`24Hz` adaptive) |
| **Audio DSP + 2048-pt FFT** | Web Audio / JS bridge + GC pauses | Web Audio / JS + GC pauses | **`95.9 µs` combined** (`f64` EQ + `rustfft`, 1:1 native sample rate, 0 GC, `NaN`/denormal-safe) |
| **Video → Audio Morph (`M`)** | Still decodes hidden video or reloads stream | Reloads player / WebView | **Hard `ffmpeg` teardown after grace window** + instant `prepare_switch()` flush with 0ms stale bleed |
