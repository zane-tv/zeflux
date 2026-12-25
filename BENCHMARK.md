# Zeflux — Release Benchmark Report (`--release`, v0.1 → v0.8.1)

> **100% Measured Data — Zero Fabricated Numbers.**  
> All measurements below were collected directly from the optimized Rust `--release` binary and ad-hoc signed All-in-One macOS bundle (`dist/Zeflux.app/Contents/MacOS/Zeflux`) on local Apple Silicon hardware under a strict zero-Homebrew Finder environment (`env -i PATH=/usr/bin:/bin`) with `ZEFLUX_MUTE=1` (full DSP, FFT, Metal GPU, SQLite WAL, SSD thumbnail cache, and live YouTube/InnerTube pipelines active; speaker output silently muted).

---

## 1. Speed Pass (`v0.7.3 → v0.8.0`)

Apple M1 (`macOS 26.5`, `arm64`), `--release` code, audio muted. Interface numbers come from a `1440×900` test window filled with offline sample data (300 videos, 200 queued tracks, a 200-track playlist), drawn off screen for A and on the display for B; both versions ran the same script on the same machine.

### A. Main-Thread Time per Frame

"Full" redraws everything after a change. "Playback" is a frame while music plays, where only the moving parts are redrawn. "Scroll" is one wheel step.

| Screen | Full | Playback | Scroll |
|---|---|---|---|
| **Watch, top** | `34.9 → 2.1 ms` (**`17×`**) | `33.7 → 0.6 ms` (**`59×`**) | — |
| **Watch, scrolled** | `35.6 → 2.9 ms` (**`12×`**) | `34.3 → 0.7 ms` (**`53×`**) | `34.9 → 2.1 ms` (**`16×`**) |
| **Channel, scrolled** | `35.2 → 2.9 ms` (**`12×`**) | `33.9 → 0.7 ms` (**`50×`**) | `34.3 → 1.7 ms` (**`20×`**) |
| **Inspector Queue, scrolled** | `73.4 → 4.2 ms` (**`18×`**) | `71.7 → 0.9 ms` (**`77×`**) | `72.1 → 2.7 ms` (**`27×`**) |
| **Inspector Lyrics** | `38.8 → 3.6 ms` (**`11×`**) | `37.6 → 0.8 ms` (**`50×`**) | — |
| **Command Palette** | `38.6 → 3.8 ms` (**`10×`**) | `37.4 → 2.1 ms` (**`18×`**) | — |
| **Listen** (redesigned) | `18.2 → 2.2 ms` (**`8×`**) | `17.0 → 1.2 ms` (**`14×`**) | — |
| **Library Playlist** | `14.1 → 2.6 ms` (**`5×`**) | `13.3 → 0.7 ms` (**`20×`**) | `13.6 → 1.9 ms` (**`7×`**) |
| **Library History, 50 rows** | `3.8 → 2.5 ms` (**`1.5×`**) | `3.4 → 0.7 ms` (**`5×`**) | — |
| **Stage, `Orb`** | `1.6 → 1.6 ms` (`1×`) | `1.5 → 0.5 ms` (**`3×`**) | — |

The background tick went from `77 µs` and `2,339` allocations to `3 µs` and `1`.

### B. Whole Process

CPU power is the energy macOS charges to the process per second (`ri_energy_nj`), read with the window on the built-in `60 Hz` Retina display; each value is the median of 3 or 4 runs. CPU percent would mislead here: the new build asks for so little that macOS moves it to the efficiency cores, where the same work takes longer but costs a fraction of the power.

| State | `v0.7.3` | **`v0.8.0`** | Less power |
|---|---|---|---|
| **Music playing on the Watch page** | `800 mW` | **`9 mW`** | **`85×`** |
| **The same with the PiP window open** | `3,270 mW` | **`28 mW`** | **`117×`** |
| **Scrolling the Watch page** | `3,130 mW` at `23` frames/s | **`710 mW`** at **`60`** frames/s | **`4.4×`** (`11×` per frame) |
| **`Orb` on the Stage** | `460 mW` | **`200 mW`** | **`2.3×`** |
| **`Aurora` on the Stage** | `470 mW` | **`105 mW`** | **`4.4×`** |
| **`Pulse` on the Stage** (redrawn) | `290 mW` | **`75 mW`** | **`3.9×`** |
| **`Lyrics` on the Stage** (redesigned) | `360 mW` at `12` frames/s | **`105 mW`** at **`58`** frames/s | **`3.5×`** |
| **`Lyrics` while another app has focus** | `400 mW` at `8` frames/s | **`54 mW`** at **`33`** frames/s | **`7.4×`** |
| **1080p video on the Stage**, without the decoder process | `230 mW` | **`110 mW`** | **`2.1×`** |

| Also measured | `v0.7.3` | **`v0.8.0`** |
|---|---|---|
| **Interface thread waiting for the GPU**, `Orb` on a `100 Hz` display | `50%` of the time | **`< 1%`** |
| **Idle Dynamic Island** | `21` redraws/s | **`0`** redraws/s |
| **Resident memory with 300 videos on Watch** (RSS, which leaves out graphics; section D has the full memory) | `292 MB` | **`91 MB`** |
| **First frame after launch** | `105 ms` | `105 ms` |

### C. Audio, Feeds & Store

| Work | `v0.7.3` | **`v0.8.0`** | Faster |
|---|---|---|---|
| **Audio callback**, 512 frames, default settings | `40.4 µs` | **`2.9 µs`** | **`14×`** |
| **Audio callback**, `Cinema` preset + 3 ambient layers | `110.5 µs` | **`8.6 µs`** | **`13×`** |
| **Waveform scan**, 1 million stereo frames | `2,128 µs` | **`188 µs`** | **`11×`** |
| **Reading a Watch / Search / Channel / Listen response** | `23.8 / 17.8 / 14.7 / 15.0 ms` | **`1.9 / 1.6 / 1.3 / 1.3 ms`** | **`11× – 12×`** |
| **Reading Up Next / details / comments** | `2.9 / 2.2 / 0.31 ms` | **`0.46 / 0.38 / 0.08 ms`** | **`4× – 6×`** |
| **Library screen reads** | `589 µs` | **`98 µs`** | **`6×`** |

SQLite writes, the first read after launch, the `Orb` and `Aurora` shaders and the time to the first frame did not get faster: they wait for the disk, the GPU or the system.

### D. Memory as Activity Monitor Counts It

Physical footprint, graphics included, with live YouTube pages in a `1440×900` window on the built-in Retina display; mean of 2 runs that alternated between the versions.

| State | `v0.7.3` | `v0.8.0` | **`v0.8.1`** |
|---|---|---|---|
| **Watch page** | `304 MB` | `271 MB` | **`201 MB`** |
| **1080p video on the Stage** | `340 MB` | `301 MB` | **`224 MB`** |
| **The same with its `ffmpeg` decoders** | `392 MB` | `361 MB` | **`278 MB`** |
| **Music while browsing Watch** | `357 MB` | `291 MB` | **`214 MB`** |

Of the `201 MB`, `60 MB` are the three frames macOS keeps for a Retina window of this size and about `40 MB` the artwork on the graphics chip. `v0.8.1` no longer keeps the four samples per pixel that GPUI uses to smooth paths (`79 MB`) in memory.

---

## 2. `v0.6.1` 5-Crate RAM & CPU Optimization + Zero-Skip Proof (`v0.6.0 → v0.6.1`)

Measured live on Apple M1 (`macOS 26.5`, `arm64`, bare `PATH=/usr/bin:/bin`, `ZEFLUX_MUTE=1`, zero Python / zero `yt-dlp` inside `dist/Zeflux.app`) using identical 4-state `ps` + `vmmap -summary` + `footprint` + `sample` methodology before and after the 5-crate optimization pass:

### A. 4-State Live CPU & Physical Memory (`v0.6.0` Baseline vs `v0.6.1` Measured)

| Live App State | `v0.6.0` Baseline | **`v0.6.1` Measured** | Improvement / Root Cause Eliminated |
|---|---|---|---|
| **State 1 — Watch Home Idle** *(settled, post-shimmer)* | `1.2%` CPU (`15` idle `log10` FFT samples) · `203.6 MB` footprint · **`147.2 MB` `Stack`** (`74` regions) | **`0.00%` CPU** *(unfocused)* · **`0.40%` CPU** *(active window · `0` `log10` samples)* · `247 MB` footprint · **`26.4 – 31.5 MB` `Stack`** (`14 – 17` regions) | **`-67% – -100%` idle CPU** · **`-78.6%` thread stacks (`-115.7 MB`)** — capped Tokio (`worker_threads(2)`, `max_blocking_threads(4)`), parked FFT when silent, auto-stopped shimmer timer |
| **State 2 — Audio Playing Off-Stage** *(Watch Home)* | **`33.3%` Zeflux CPU** (`30.3–37.3%`) · `0.4%` `ffmpeg` · **`342.0 MB` footprint** (`375.0 MB` peak) · `49.0 MB` `MALLOC_LARGE` | **`4.0%` Zeflux CPU** · `0.8%` `ffmpeg` (`16.0 MiB` RSS) · **`232.7 MB` footprint** (`319.9 MB` peak) · **`9.3 MB` `MALLOC_LARGE`** | **`8.3×` lower CPU (`-88.0%`)** · **`-109.3 MB` footprint (`-32.0%`)** · **`-81.0%` `MALLOC_LARGE`** — removed dead `vinyl_angular_vel` `120 Hz` tick pump, `4 Hz` off-Stage playbar throttle, gated off-Stage FFT |
| **State 2b — Cinema 1080p Navigated Off-Stage** *(No PiP)* | **`25.4%` Zeflux + `28.8%` `ffmpeg` (`54.2%` combined)** · hidden video `ffmpeg` left alive at **`239.7 MiB` RSS** | **`1.40%` Zeflux + `0.9%` audio `ffmpeg` (`2.3%` combined)** · hidden VideoToolbox `ffmpeg` (`171.9 MiB` RSS) **terminated after 2s grace** (`children: 2 → 1`) | **`23.6×` lower combined CPU (`-95.8%`)** · **`-172 – -240 MiB` decoder RAM reclaimed** — automatic hidden video decoder suspend + seamless instant seek resume on return |
| **State 3A — Audio on Stage (`Pulse` Vector)** | **`30.6%` Zeflux CPU** · **`335.3 MB` footprint** (`344.5 MB` peak) · `62.7 MB` `IOAccelerator` | **`3.8%` Zeflux CPU** · `0.9%` `ffmpeg` · **`232.5 MB` footprint** · **`50.4 MB` `IOAccelerator`** | **`8.1×` lower CPU (`-87.6%`)** · **`-102.8 MB` footprint (`-30.7%`)** · **`-19.6%` `IOAccelerator`** — `60 Hz` `Pulse` cadence cap + zero-clone visualizer snapshots |
| **State 3B — Audio on Stage (`Orb` Metal `wgpu`)** | **`25.8%` Zeflux CPU** · **`322.5 MB` footprint** (`344.5 MB` peak) · `62.8 MB` `IOAccelerator` | **`2.1%` Zeflux CPU** · `0.4%` `ffmpeg` · **`232.7 MB` footprint** · **`51.0 MB` `IOAccelerator`** | **`12.3×` lower CPU (`-91.9%`)** · **`-89.8 MB` footprint (`-27.8%`)** · **`-18.8%` `IOAccelerator`** — reused `wgpu` readback staging pool + off-Stage GPU suspend |
| **State 4 — Cinema 1080p on Stage** (`kJQP7kiw5Fk`) | **`28.9%` Zeflux CPU** (`35.8%` peak) · `33.0%` `ffmpeg` · **`240.2 MB` footprint** (`245.3 MB` peak) · `14.1 MB` `MALLOC_LARGE` | **`5.0%` Zeflux CPU** · `31.6%` `ffmpeg` · **`198.6 MB` footprint** · **`7.2 MB` `MALLOC_LARGE`** | **`5.8×` lower app CPU (`-82.7%`)** · **`-41.6 MB` footprint (`-17.3%`)** · **`-48.9%` `MALLOC_LARGE`** — triple-buffered VideoToolbox handoff + settled `30 Hz` frame cadence |

### B. `v0.6.1` Zero-Skip Playback, Hybrid Server Sort & Reliability Proof

| Verification Probe | Measured Result (`v0.6.1` Release Build) | Engineering Notes |
|---|---|---|
| **Zero-Skip Cold Stream Resolve (`kJQP7kiw5Fk`)** | **`314.8 ms`** (`OPUS 131K` + `1080P`, past-64KB `HTTP 206` verified) | `VISIONOS` + `visitorData` InnerTube priority + past-64KB anti-403 range probe |
| **Zero-Skip Cold Stream Resolve (`dQw4w9WgXcQ`)** | **`95.6 ms`** (`OPUS 129K` + `1080P`, past-64KB `HTTP 206` verified) | Pure-Rust pooled HTTP/2; zero Python / zero `yt-dlp` spawned |
| **Live Click → Bundled `ffmpeg` Zero-Skip (`kJQP7kiw5Fk`)** | **`346.9 ms`** to both audio + VideoToolbox decoders · **`0` skips / `0` errors** over `+5.5 s` | Exact same 2 bundled `ffmpeg` PIDs held continuously + circuit-breaker backoff on errors |
| **Hybrid Server Sort (`search` + `channel`, live E2E)** | `search` (`UploadDate`/`ViewCount` top `220.7M`/`DurationDesc` × `20`) · `channel Popular` **1-RTT `335.3 ms`** (`30` videos) | Native InnerTube `params` sort chips + zero-network instant local sorts |
| **Startup → First Frame (`ZEFLUX_FIRST_FRAME_MS`)** | **`185.2 ms`** *(warm)* · **`241.1 ms`** *(cold)* | Editorial shimmer skeletons while async feeds load + `LazyShaderEngine` (`0 MB` `wgpu` at boot) |
| **Clean `Cmd+Q` Shutdown & Workspace Gate** | **`0` orphans · `0 B` WAL · `0` `crash.log`** · **`249 passed, 0 failed`** (`0` Clippy warnings) | Atomic process-group teardown + SQLite `TRUNCATE` checkpoint (`0o600`) |

---

## 3. `v0.6.0` Zero-Python Slim Bundle & Metal VRAM Optimization (`v0.5.1 → v0.6.0`)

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

## 4. Instant Playback & Subsystem Speedup (`v0.4.0 → v0.5.1 → v0.6.1`)

| Workload | `v0.4.0` Baseline | **`v0.5.1 – v0.6.1` Measured** | Speedup / Engineering Change |
|---|---|---|---|
| **Live Enter → Bundled `ffmpeg` Playback** (`Zeflux.app`) | `12,957 ms` | **`342.5 ms`** (`dQw4w9WgXcQ`, `v0.6.0`) · **`346.9 ms`** (`kJQP7kiw5Fk`, `v0.6.1`) | **`37.8×` faster** — Pure-Rust `VISIONOS` / `ANDROID_VR` / `IOS` InnerTube cascade + direct bundled `ffmpeg` |
| **Cold Stream Resolution** (`ZefluxYt::resolve_stream`, live network) | `12,957 ms` | **`95.6 ms`** (`dQw4w9WgXcQ`) · **`314.8 ms`** (`kJQP7kiw5Fk`, incl. past-64KB `HTTP 206` probe) | **`41× – 135×` faster** — Pure-Rust pooled HTTP/2 `VISIONOS` + `visitorData` `/player` |
| **Warm / Prefetched Next Track** (`30 min` LRU cache + background prefetch) | `12,957 ms` | **`0.14 – 0.81 ms`** | **`>16,000×` faster** — Bounded 64-entry LRU cache (`expire=` freshness check) + in-flight deduplication + Next-Track queue/Autoplay prefetch |
| **SQLite WAL Write** (`500` iterations, `zeflux-core`) | `7.89 µs` *(v0.2.1)* | **`3.76 µs`** | **`2.10×` faster (`-52.4%`)** — `PRAGMA mmap_size = 64 MiB` + `prepare_cached` (`64`-stmt pool) + `user_version` fast-open |
| **SQLite Waveform Peak Blob Roundtrip** (`500` iterations) | `12.25 µs` *(v0.2.1)* | **`3.58 µs`** | **`3.43×` faster (`-70.8%`)** — Memory-mapped SQLite reads + compiled VDBE statement reuse |
| **Watch Home Idle CPU** (`ZEFLUX_MUTE=1`, bare `PATH`) | `1.2% – 2.3%` *(v0.2.1)* | **`0.00%`** *(unfocused)* · **`0.40%`** *(active settled, `v0.6.1`)* | True `0 Hz` parked tick when settled + zero idle `log10` FFT wakeups + auto-stopped shimmer timer |
| **Browsing While Playing Audio / Video** (off-Stage) | `33.3%` audio · `54.2%` video *(v0.6.0)* | **`4.0%`** audio · **`2.3%`** combined video off-Stage *(v0.6.1)* | **`8.3× – 23.6×` lower CPU** — `4 Hz` off-Stage playbar throttle + 2s hidden video `ffmpeg` suspend + gated off-Stage FFT |

---

## 5. Test Environment & Packaging Evolution (`v0.1 → v0.6.1`)

| Property | v0.1 Baseline | v0.5.1 Onedir All-in-One | **v0.6.1 Zero-Python All-in-One (`dist/Zeflux.app`)** |
|---|---|---|---|
| **Machine** | Apple M1 (8 cores: 4P + 4E), 16 GB Unified | Apple M1 (8 cores: 4P + 4E), 16 GB Unified | Apple M1 (8 cores: 4P + 4E), 16 GB Unified |
| **OS / Toolchain** | macOS 26.5 (`25F71`, `arm64`) · `rustc 1.89.0` | macOS 26.5 (`25F71`, `arm64`) · `rustc 1.89.0` | macOS 26.5 (`25F71`, `arm64`) · `rustc 1.89.0` |
| **Release Profile** | Default `--release` | `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"` | `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"` |
| **Native Rust Mach-O Binary** | `25.01 MiB` (`26,222,528 B`) | `21.19 MiB` (`22,217,488 B`) | **`22.04 MiB` (`23,113,936 B`)** *(adds `VISIONOS` Zero-Skip Engine, 5-Crate Low-CPU/RAM Engine, Multi-Screen Hybrid Sorting, Editorial Shimmer Loading System)* |
| **All-in-One macOS Bundle / DMG** | — | `190 MB` `.app` / `84.68 MiB` `.dmg` *(with Python + `yt-dlp`)* | **`110 MB` `.app` / `48.74 MiB` (`51,106,371 B`) `.dmg`** *(Zero Python — bundles ONLY signed `ffmpeg` + `ffprobe` + license)* |
| **Workspace Quality Gate** | `64 passed, 0 failed` | `214 passed, 0 failed` | **`249 passed, 0 failed`** (`11` live-network E2E ignored by default) · **`0` Clippy warnings** · **`0` non-test panics/unwraps** |

---

## 6. Production `--bench` Microbenchmarks (Bare `PATH`, `ZEFLUX_MUTE=1`)

`v0.8.0` code, median of 8 runs of `env -i PATH=/usr/bin:/bin ZEFLUX_MUTE=1 target/release/zeflux --bench`:

### A. Real-Time Audio DSP, FFT & Memory-Mapped SQLite WAL (`2,000` / `500` iterations)

| Subsystem | Workload | Measured Avg | Budget / Target | Headroom |
|---|---|---|---|---|
| **10-Band Parametric EQ** (`zeflux-media`) | 512 stereo frames (`f64` DF-II Transposed + Pre-Amp + `-0.5 dBFS` Limiter + `NaN`/denormal guard) | **`5.17 µs`** | `10,666.67 µs` @ 48 kHz | **`2,063×`** real-time |
| **2048-pt Hann `rustfft`** (`zeflux-media`) | 2048-pt FFT + 64 Bark bands + Spectral Flux Beat Onset (double-buffered lock-free publish) | **`2.81 µs`** | `< 8,000 µs` (`< 8 ms`) | **`2,847×`** under budget |
| **Procedural Ambient Synth** (`zeflux-media`) | Vinyl Crackle + Warm Rain + Brown Noise (512 stereo frames) | **`2.84 µs`** | `10,666.67 µs` @ 48 kHz | **`3,756×`** real-time |
| **SQLite WAL Write** (`zeflux-core`) | Upsert record (`WAL`, `NORMAL`, `64 MiB mmap`, `prepare_cached`) | **`3.15 µs`** | `< 1,000 µs` | **`317×`** faster than 1 ms |
| **SQLite WAL Read** (`zeflux-core`) | Query history / preferences (decoded rows kept in memory) | **`6.08 µs`** | `< 5,000 µs` (`⌘K` target) | **`822×`** faster than 5 ms |
| **Waveform Peak Blob Roundtrip** (`zeflux-core`) | Write + read 140-bar binary `f32` peak envelope | **`3.24 µs`** | `< 100 µs` | **`30.9×`** faster than 0.1 ms |

### B. Native Apple M1 Metal (`wgpu` 24) WGSL Shaders (Zero-Alloc `render_into` incl. Full BGRA Readback)

| Visualizer Mode | Full 120Hz (`1280 × 720`) | Eco 30Hz (`996 × 560`) |
|---|---|---|
| **`Orb`** (Blown liquid-crystal glass SDF + analytical AA + ridged curl caustics + Fresnel dispersion) | **`6.09 ms`** (**`164 FPS`**) | **`4.02 ms`** (**`249 FPS`**) |
| **`Aurora`** (True 3D Volumetric Polar Aurora + Micro-Starfield + Calm Horizon Mirror Lake) | **`5.57 ms`** (**`180 FPS`**) | **`3.36 ms`** (**`298 FPS`**) |

`Pulse`, `Ridge`, `Grille` and `Lyrics` draw without a shader (`0 MB` `wgpu` VRAM). CPU time to paint one `1216 × 600` frame: `Pulse` `0.12 – 0.18 ms`, `Ridge` `0.24 – 0.36 ms`, `Grille` `0.16 – 0.20 ms`; the `Lyrics` column takes `0.13 – 0.21 ms`.

---

## 7. Side by Side with Chrome and Electron (`v0.8.1`)

Measured on one Apple M1 (16 GB, `macOS 26.5`) in alternating rounds, muted, in a `1440×870` window on the built-in Retina display with another app in front. All three played the same YouTube video (`kJQP7kiw5Fk`, `1080p24` H.264) and the same song (`qHpE45b4INk`). Memory and CPU count every process of an app: for Zeflux its `ffmpeg` decoders, for the others their helpers. Zeflux ran in a test window built from the same `--release` code with the Dynamic Island off; the published app with the island on used `282 MB` and `56%` CPU for the same video in one check. Chrome is Chrome for Testing 151 with a new profile in every round. Electron is a bare Electron 45 window that opens `youtube.com` and `music.youtube.com`, the least an Electron player can need. Each value is the median of 3 to 7 rounds.

| | **Zeflux `v0.8.1`** | Electron | Chrome |
|---|---|---|---|
| **Memory, 1080p video** | **`272 MB`** | `612 MB` | `916 MB` |
| **Memory, music** | **`213 MB`** | `565 MB` | `1,146 MB` |
| **CPU, music** (share of one core) | **`2.3%`** | `7.1%` | `11.4%` |
| **CPU, 1080p video** | `43%` | **`22%`** | `27%` |
| **Click on a video → first frame** (48, 27 and 21 clicks) | **`336 ms`** | `576 ms` | `420 ms` |
| **Processes** | **2–3** | 5–6 | 12–14 |
| **macOS download** | **`49.7 MiB`** | `115.6 MiB` (the bare runtime, zipped) | `277.6 MiB` |

**Zeflux `v0.8.1` needs more CPU than a browser for 1080p video.** Its `ffmpeg` copies every decoded frame out of the video chip and pipes it to the app, while a browser leaves the frame on the graphics chip. [Chapter 8](#8-video-on-the-graphics-chip-after-v081) is about the change to that.

Two things came to light after these rounds. `v0.8.1` shows a 1080p video at `1280×720`. And its clock for muted playback ran at about `0.8×` of real time, which made its CPU shares look lower. Five more rounds with the right clock gave `30%` for video and `2.0%` for music, no more than in the table.

Other programs were running on the machine, so the CPU shares varied between rounds: during video `25–46%` for Zeflux, `19–42%` for Electron and `23–29%` for Chrome.

---

## 8. Video on the Graphics Chip (after `v0.8.1`)

On macOS the app now decodes H.264 and VP9 on the video chip itself and paints the picture from where the chip left it. `ffmpeg` only fetches the stream. A relay inside the app asks YouTube for it in pieces of `1–8 MB`, because a request for a whole file is slowed down: `0.82 MB/s` against `10.9 MB/s` for the same video.

Same Apple M1, video, song and window as in chapter 7, with the two versions in turn and the clock of `v0.8.1` corrected. CPU is the share of one core for the app and its `ffmpeg`. macOS spends another `2–3%` in its decoder service, with either version. Power is what macOS attributes to the two on the processor, without the video and graphics chips. Medians of 5 rounds, ranges in brackets.

| 1080p24 video (`kJQP7kiw5Fk`) | `v0.8.1` | **Now** |
|---|---|---|
| **Size of the picture** | `1280×720` | **`1920×1080`** |
| **CPU** | `30%` (`26–41%`) | **`12%`** (`11–13%`) |
| **CPU, Dynamic Island on** | `34%` (`32–43%`) | **`14%`** (`13–18%`) |
| **Power** | `589 mW` | **`68 mW`** |
| **Memory** | `251 MB` | **`219 MB`** |

| 4K60 video (`LXb3EKWsInQ`), one run | `v0.8.1` | **Now** |
|---|---|---|
| **Stream and size of the picture** | AV1 HDR, `1280×720` | **VP9, `2560×1440`** |
| **Pictures shown** | `0.9` of 30 per second | **30 of 30 per second** |
| **CPU** | `215%` | **`13.5%`** |
| **Memory** | `736 MB` | **`232 MB`** |

| Sound and picture | `v0.8.1` | **Now** |
|---|---|---|
| **Seek → picture** (15 seeks) | `2.1 s` (`0.7–5.5 s`) | **`0.44 s`** (`0.2–0.7 s`) |
| **Seek → picture within `80 ms` of the sound** | not once in `15 s` | **`0.46 s`** (`0.2–0.8 s`) |
| **Picture behind the sound, live streams** (2 streams) | `2.9 s` and `4.2 s` | **`3 ms`** |
| **Pictures shown at `2×`** | `7` per second | **`24` per second** |

Music with the Dynamic Island on went from `8.2%` to `5.8%`, because the small island draws 30 frames per second instead of 60. With the island off it stays at `2.0%`.
