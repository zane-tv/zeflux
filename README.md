<div align="center">

<img src="assets/readme/banner.png" alt="Zeflux — YouTube & Music, Sculpted in Light & Sound" width="100%" />

<br />
<br />

<p>
  <a href="https://github.com/zane-tv/zeflux/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/zane-tv/zeflux/ci.yml?branch=main&style=flat-square&label=CI&labelColor=1e1c19" alt="CI Status" /></a>
  <a href="https://github.com/zane-tv/zeflux/releases"><img src="https://img.shields.io/badge/Platforms-macOS%20%7C%20Windows%20%7C%20Linux-0b0a09?style=flat-square&labelColor=1e1c19" alt="macOS | Windows | Linux" /></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-1.89%2B-0b0a09?style=flat-square&logo=rust&logoColor=f7f5f2&labelColor=1e1c19" alt="Rust 1.89+" /></a>
  <a href="https://www.gpui.rs/"><img src="https://img.shields.io/badge/GPUI-0.2.2-0b0a09?style=flat-square&labelColor=1e1c19" alt="GPUI 0.2.2" /></a>
  <a href="https://wgpu.rs/"><img src="https://img.shields.io/badge/Shaders-Metal%20%7C%20DX12%20%7C%20Vulkan-0447ff?style=flat-square&labelColor=1e1c19" alt="Metal | DX12 | Vulkan" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-ff4704?style=flat-square&labelColor=1e1c19" alt="MIT License" /></a>
</p>

<h3>Cinema &amp; Sound in Pure Motion</h3>

<p>
  A whisper-quiet, fluid native desktop instrument for <strong>YouTube</strong> and <strong>YouTube Music</strong> across
  <strong>macOS</strong>, <strong>Windows</strong>, and <strong>Linux</strong>.
  Zero Electron, zero browser clutter, zero setup — instant launch, 120Hz motion, real-time acoustic visuals,
  studio-grade 64-bit audio, and a complete media engine bundled right inside every release.
</p>

<p>
  <a href="https://zane-tv.github.io/zeflux-web/"><strong>Website</strong></a>
  &nbsp;&middot;&nbsp;
  <a href="https://github.com/zane-tv/zeflux/releases/latest"><strong>Download Latest Release</strong></a>
  &nbsp;&middot;&nbsp;
  <a href="#screenshots">Screenshots</a>
  &nbsp;&middot;&nbsp;
  <a href="#features">Features</a>
  &nbsp;&middot;&nbsp;
  <a href="#benchmarks-apple-m1">Benchmarks</a>
  &nbsp;&middot;&nbsp;
  <a href="#keyboard-shortcuts">Shortcuts</a>
  &nbsp;&middot;&nbsp;
  <a href="#install--build">Install</a>
</p>

</div>

---

## Screenshots

<div align="center">
  <img src="assets/readme/watch-dark-glass.png" alt="Zeflux Watch Home in Dark Glass with full-window macOS vibrancy, cinematic lighting, Cinema Hero and Split Dual-Island Playbar" width="100%" />
  <sub><strong>Dark Glass ◈</strong> — Full-window smoked macOS vibrancy, 4-layer cinematic lighting, full-bleed Cinema Hero, circular channel avatars &amp; Split Dual-Island Playbar</sub>
</div>

<br />

<table>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/watch-obsidian.png" alt="Zeflux Watch Home in Obsidian Cinema" />
      <br />
      <sub><strong>Obsidian Cinema ☾</strong> — Deep velvety <code>#0b0a09</code> canvas, 5-pick Cinema Hero &amp; frameless 16:9 posters</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/watch-light.png" alt="Zeflux Watch Home in Editorial Light" />
      <br />
      <sub><strong>Editorial Light ☀</strong> — Warm Eggshell <code>#fdfcfc</code> workspace with adaptive 1→5 column cinema gallery</sub>
    </td>
  </tr>
</table>

<br />

<div align="center">
  <img src="assets/readme/inspector-info.png" alt="Zeflux Cinema Stage with On-Video Hover Glass HUD and 6-Tab Inspector Info Tab showing HD Thumbnail, Smart Description, Stream Telemetry and YouTube Comments" width="100%" />
  <sub><strong>Cinema Video + Hover Glass HUD + Inspector <code>Info</code> Tab</strong> — Live 1080p playback with speed/quality/CC HUD alongside HD thumbnail saver, clickable-timestamp description, <code>Geist Mono</code> stream telemetry &amp; live YouTube comments</sub>
</div>

<br />

<table>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/stage-studio.png" alt="Zeflux Audio Studio Stage with Resonant Chromatic Orb and 10-Band Parametric EQ" />
      <br />
      <sub><strong>Audio Studio + 10-Band Parametric EQ</strong> — Live Metal Orb, Catmull-Rom EQ spline, <code>-14.0 LUFS</code> &amp; reactive Playbar aura</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/stage-pulse.png" alt="Zeflux Zero-Shader Pure-Vector Pulse Stage in Dark Glass" />
      <br />
      <sub><strong>Zero-Shader Pure-Vector <code>Pulse</code></strong> — <code>0 MB</code> <code>wgpu</code> VRAM, a precision dial with a needle crown, beat wavefronts &amp; a playback bezel around the spinning disc</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/listen-home.png" alt="Zeflux Listen Home in Dark Glass" />
      <br />
      <sub><strong>Listen Home</strong> — Artwork-lit spotlight, Quick Picks &amp; YouTube Music releases over smoked glass</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/settings-modal.png" alt="Zeflux Floating Smoked-Glass Settings Modal" />
      <br />
      <sub><strong>Floating Settings (<code>⌘,</code>)</strong> — Tri-Atmosphere, EN/VI Language, Cinematic Lighting, 120Hz/Eco frame rate, Downloads, Accounts &amp; About</sub>
    </td>
  </tr>
</table>

### Real-Time Metal Visualizers (Retina 120Hz)

<table>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/shader-orb-obsidian.png" alt="Resonant Chromatic Orb Metal WGSL shader in Obsidian Cinema" />
      <br />
      <sub><strong>Resonant Chromatic Orb (Obsidian)</strong> — Blown liquid-crystal glass, ridged curl caustics &amp; Fresnel beat dispersion</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/shader-orb-light.png" alt="Resonant Chromatic Orb Metal WGSL shader in Editorial Light" />
      <br />
      <sub><strong>Resonant Chromatic Orb (Editorial Light)</strong> — Dichroic studio crystal over warm Eggshell</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/shader-aurora-obsidian.png" alt="True 3D Volumetric Polar Aurora with Horizon Mirror Lake" />
      <br />
      <sub><strong>3D Volumetric Polar Aurora</strong> — Raymarched Nordic curtains, micro-starfield &amp; bass-rippled mirror lake</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/shader-aurora-light.png" alt="Nordic Dawn Polar Aurora in Editorial Light" />
      <br />
      <sub><strong>Nordic Dawn Aurora (Editorial Light)</strong> — Translucent prism curtains arching over a misty horizon reflection</sub>
    </td>
  </tr>
</table>

---

## Features

- **Tri-Atmosphere &amp; 120Hz Motion (`L`):** Morph fluidly across **Editorial Light (`☀`)**, **Obsidian Cinema (`☾`)**, and full-window **Dark Glass (`◈`)** over native macOS vibrancy with 4-layer overhead &amp; corner cinematic lighting and critically damped ProMotion springs that settle to `0 FPS` at rest.
- **Frameless Cinema Video, True Fullscreen &amp; Hover Glass HUD:** Hardware VideoToolbox decode on macOS (`H.264`/`HEVC`/`ProRes`) + cross-platform FFmpeg decode with a decoupled `3`-frame prefetch queue, native `24 / 25 / 30 fps` judder-free cadence, and `120 Hz` phase-lock polling (staying smooth in split-screen too); sticky playback mode that stays in Video (or Audio) across track switches; auto-fading glass transport (`-10s / Play / +10s`) hidden cleanly during loading and dismissed on outside click, edge-to-edge **Video-Only Fullscreen (`F`)** with built-in timeline scrubber, pitch-preserving **`0.5× – 2.0×`** speed, live quality switching (`Auto / 720p / 1080p / 4K`), on-video `CC` captions, `Fit / Fill`, 3-state **Repeat (`Off / All / One`)**, and zero-glitch **Video ↔ Audio Morph (`M`)**.
- **Six Audio Scenes (`1`–`6` / `V`):** Blown liquid-crystal **Orb** and **3D Volumetric Polar Aurora** + mirror lake shaders; three pure-vector instruments with `0 MB` `wgpu` VRAM: the **`Pulse`** precision dial, the **`Ridge`** scrolling spectral landscape and the **`Grille`** loudspeaker wavefield; and **Synced Lyrics** (LRCLIB) with large cover art, a colour wash taken from the album, and a karaoke-style word fill.
- **Split Dual-Island Playbar:** Audio-reactive artwork aura, spinning circular vinyl halo with rotational inertia, synced **Shuffle (`S`)** &amp; 3-state **Repeat (`R`)** controls (non-destructive queue shuffle + persisted playback order), and luminous Tactile Waveform Scrubber with optical lens magnifier, SponsorBlock markers, and chapter detents.
- **6-Tab Expandable Inspector (`I`):** Dedicated **`Info`** tab featuring a full-bleed `16:9` HD thumbnail saver, collapsible smart description with clickable seek timestamps &amp; URLs, live `Geist Mono` stream telemetry &amp; clickable tags, and real YouTube comments (`Top` / `Newest`, expandable replies, and authenticated comment composer) alongside **Queue**, **Lyrics**, **Chapters**, **EQ**, and **Ambient**.
- **Studio-Grade Audio DSP:** Lock-free 10-band `f64` parametric EQ with animated preset curves, `-14.0 LUFS` loudness normalization, `-0.5 dBFS` peak limiter, spatial width, procedural **Ambient Soundscape** mixer (*Vinyl Crackle*, *Warm Rain*, *Brown Noise*), cosine sleep timer, and live **Mic FFT** mode.
- **Personal YouTube &amp; YouTube Music (99% Native Rust — Zero Python):** Pure-Rust multi-client InnerTube engine (`VISIONOS` + `visitorData` → `ANDROID_VR` → `IOS` live HLS → Authenticated `/player` with past-64KB anti-403 probing) with instant pure-Rust browser cookie import from the browser profile you choose (`Firefox` across all OSes; `Chrome`, `Brave`, `Edge` on macOS) plus `cookies.txt`, 1-click **Paste Cookie / cURL**, and Device Code stored in **macOS Login Keychain** or your encrypted local vault; sticky headers + floating `↑` back-to-top, **Multi-Screen Hybrid Sorting** (server `Latest / Popular / Oldest` on Channel &amp; `Relevance / Newest / Views` on `⌘K` + instant persisted sorts across Watch, Listen &amp; all 7 Library tabs), server-backed Watch filters (`All · Music · Live · Long`) with infinite scroll, collapsible sidebar **Subscriptions** &amp; **Channel Pages**, **Smart Inbox**, **YouTube Playlist Import &amp; 1-Click Re-Sync** (dual-pane independent scroll, `200/page` + pagination, private &amp; YT Music support, sorted `Play All`, `Shuffle`, `Download All`), **Auto-Mix Radio**, **SponsorBlock** (`Z` undo), **Incognito**, and **100% Native Rust Parallel Offline Downloads** (`2 MiB` ranged chunks + `ffmpeg` muxing/tagging for `M4A`/`OPUS`/`MP3` &amp; `720p`–`4K` MP4; optional SHA-256 `yt-dlp` fallback in Settings).
- **Native Desktop Craft, Editorial Loading &amp; Auto-Updates:** Command Palette (`⌘K`), Floating Settings (`⌘,` with 6 tabs including **About**, updates &amp; creator info), pure-GPUI **Editorial Loading System** (`2px` top progress bar, dimmed-cover Stage + Liquid Arc Ring spinners, layout shimmer skeletons settling to `0%` idle CPU, frosted semantic `✓`/`!` toasts), **SHA-256 Verified In-App Auto-Updater** with release notes &amp; 1-click atomic upgrade, Right-Click Glass Context Menu, drag-and-drop Queue &amp; local audio/video playback, Picture-in-Picture (`P`), macOS Menu Bar controller, and live **English / Vietnamese (`EN` / `VI`)** localization.

---

## Benchmarks (Apple M1)

> **100% Real Measured Data** from the signed Zero-Python `--release` bundle (`dist/Zeflux.app`) on Apple M1 (8-core, 16 GB, macOS `arm64`, `rustc 1.89.0`, bare `PATH=/usr/bin:/bin`, zero Homebrew, zero Python). Full `vmmap` &amp; before/after breakdown in [BENCHMARK.md](BENCHMARK.md).

### Zeflux v0.6.1 Zero-Python Native Rust vs. Browser / Electron

| Metric | Chrome / YouTube Tab *(Typical)* | Electron Media App *(Typical)* | **Zeflux v0.6.1 Zero-Python (Measured M1)** |
|---|---|---|---|
| **All-in-One Installer** | `~450+ MB` (Chromium) | `~220 – 380 MB` | **`48.74 MiB` `.dmg`** (`110 MB` `.app` = `22.04 MiB` Rust binary + static `ffmpeg`/`ffprobe`; **ZERO Python**) |
| **Warm Startup → First Frame** | `1,200 – 2,800 ms` | `1,500 – 3,500 ms` | **`185.2 ms`** *(warm, SSD cache + `user_version` DB)* &middot; **`241.1 ms`** *(cold; `0 MB` `wgpu`)* |
| **Song Click → Stream Start** | `800 – 2,000 ms` *(JS + ads)* | `1,200 – 3,000 ms` | **`346.9 ms`** *(cold Zero-Python `VISIONOS` playback)* &middot; **`< 0.2 s`** *(prefetched next track)* |
| **Process Count** | 5–10 OS processes | 4–6 OS processes | **1 native process** (+ on-demand HW `ffmpeg`, hidden video auto-suspended off-Stage; `0` orphans on `⌘Q`) |
| **Physical Footprint (`vmmap`)** | `420 – 750 MB` | `320 – 580 MB` | **`198.6 MB`** live 1080p Stage &middot; **`232.7 MB`** Audio playing &middot; **`26.4–31.5 MB` `Stack`** (**`-78.6%`**) |
| **Metal GPU VRAM (`IOAccelerator`)** | `150 – 300 MB` | `120 – 250 MB` | **`50.4 – 51.0 MB`** dirty (**`-73%`** vs `v0.5.1`; full atlas eviction + lazy per-shader PSOs) |
| **Idle / Active Playback CPU** | `3 – 9%` / `15 – 35%` | `3 – 7%` / `12 – 28%` | **`0.00%` unfocused / `0.40%` active idle** &middot; **`2.1% – 5.0%` active playback** (`4.0%` off-Stage audio · `2.3%` off-Stage video) |
| **Audio DSP + 2048-pt FFT** | Web Audio + GC pauses | Web Audio + GC pauses | **`8.0 µs` combined** *(latest; `95.9 µs` in v0.6.1)* (`f64` EQ + `rustfft`, 0 GC, `NaN`/denormal-safe, `0%` FFT CPU when off-Stage) |

### Drawing the Interface (Main Thread per Frame, `1440×900`)

Measured with `--release` code in a test window filled with offline sample data.

| Screen | v0.7.3 | **Latest** | Faster |
|---|---|---|---|
| **Watch** (300 videos), scroll step | `34.9 ms` | **`2.1 ms`** | **`16×`** |
| **Watch**, while music plays | `33.7 ms` | **`0.6 ms`** | **`59×`** |
| **Channel** (300 videos), scroll step | `34.3 ms` | **`1.7 ms`** | **`20×`** |
| **Inspector Queue** (200 tracks), scroll step | `72.1 ms` | **`2.7 ms`** | **`27×`** |
| **Listen** (300 tracks), full redraw | `18.2 ms` | **`2.2 ms`** | **`8×`** |

### Audio DSP, Memory-Mapped SQLite WAL &amp; Visualizers

| Subsystem / Visualizer | Workload | Measured Avg | Throughput / Headroom |
|---|---|---|---|
| **10-Band `f64` Parametric EQ** | 512 stereo frames + Pre-Amp + `-0.5 dBFS` Limiter | **`5.17 µs`** | **`2,063×`** real-time @ 48 kHz |
| **2048-pt Hann `rustfft`** | FFT + 64 Bark bands + Spectral Flux beat onset | **`2.81 µs`** | **`2,847×`** under `< 8 ms` visual budget |
| **Procedural Ambient Synth** | Vinyl Crackle + Warm Rain + Brown Noise (512 frames) | **`2.84 µs`** | **`3,756×`** real-time @ 48 kHz |
| **SQLite WAL (`64 MiB mmap`)** | Write / Read / 140-bar waveform blob roundtrip | **`3.15 / 6.08 / 3.24 µs`** | **`164×`** or more faster than 1 ms (`prepare_cached`) |
| **Metal `Orb` Shader** | Blown liquid-crystal glass (`1280×720`) | **`6.09 ms`** | **`164 FPS`** (clears 120Hz ProMotion) |
| **Metal `Aurora` Shader** | True 3D Volumetric Polar Aurora + Mirror Lake (`1280×720`) | **`5.57 ms`** | **`180 FPS`** (clears 120Hz ProMotion) |
| **Pure-Vector `Pulse` / `Ridge` / `Grille`** | CPU time to paint one frame (`1216×600`) | **`0.12 – 0.36 ms`** | `0 MB` `wgpu` VRAM, native GPUI Retina vector canvas |

---

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Space` | Play / Pause |
| `M` | Morph seamlessly between **Cinema Video** and **Audio Studio** |
| `V` / `1`–`6` | Cycle or jump directly to `Orb`, `Ridge`, `Aurora`, `Pulse`, `Lyrics`, or `Grille` |
| `L` | Cycle **Tri-Atmosphere** (`Editorial Light` → `Obsidian Cinema` → `Dark Glass`) |
| `I` / `P` / `F` | Toggle Right Inspector / Picture-in-Picture / Fullscreen Stage |
| `←` / `→` / `↑` / `↓` | Seek `±10s` / Volume up &amp; down (`Shift+M` Mute, `Z` Undo SponsorBlock) |
| `R` / `S` | Cycle **Repeat** (`Off → All → One`) / Toggle non-destructive **Shuffle** |
| `⌘K` / `/` | Command Palette / Focus search &amp; URL paste |
| `⌘,` / `⌘\` | Floating Settings / Collapse Editorial Rail |
| `⌘1` – `⌘4` | Switch views (`Watch`, `Listen`, `Stage`, `Library`) |

---

## Install &amp; Build

### Zero-Python All-in-One Releases — Zero Setup ([GitHub Releases](https://github.com/zane-tv/zeflux/releases/latest))

Every official release runs on Zeflux's **99% Native Rust YouTube Engine** and bundles static **`ffmpeg`** + **`ffprobe`** directly inside the app package (**zero Python, zero `yt-dlp` required** — optional 1-click SHA-256 `yt-dlp` fallback available in *Settings → Downloads*). Future releases notify you quietly via a Top Bar pill and verify every download against `SHA256SUMS.txt` before updating in-app.

| Platform | Artifacts | What's Bundled |
|---|---|---|
| **macOS** *(Apple Silicon &amp; Intel, 13.0+)* | `Zeflux-<ver>-macos-arm64.dmg` &middot; `macos-x86_64.dmg` | Native Rust engine + signed `ffmpeg` &amp; `ffprobe` (`~49 MB` DMG, zero Python) |
| **Windows** *(x64)* | `Zeflux-<ver>-windows-x86_64.exe` *(Inno Setup)* &middot; `.zip` *(Portable)* | No-admin installer &amp; portable bundle with static `ffmpeg` &amp; `ffprobe` |
| **Linux** *(x64)* | `Zeflux-<ver>-linux-x86_64.deb` &middot; `.tar.gz` | Self-contained `/usr/lib/zeflux` package &amp; tarball with `install.sh` |

> **macOS Gatekeeper note:** First launch of an ad-hoc signed `.app` requires right-click **Zeflux.app → Open** (or `xattr -dr com.apple.quarantine /Applications/Zeflux.app`).

### Compile &amp; Package from Source (Rust `1.89+`)

When running unbundled from `cargo run`, install `ffmpeg` via your package manager (`brew install ffmpeg` / `winget install Gyan.FFmpeg` / `sudo apt install ffmpeg`) — or build a full Zero-Python All-in-One package using the scripts below (which automatically bundle static `ffmpeg` + `ffprobe`; pass `INCLUDE_YTDLP=1` if you want a custom build with `yt-dlp` pre-bundled):

```bash
git clone https://github.com/zane-tv/zeflux.git
cd zeflux

# Launch optimized release app from source
cargo run --release --locked -p zeflux-app

# Package slim Zero-Python All-in-One installers (auto-bundles static ffmpeg & ffprobe)
./scripts/build-macos-app.sh       # macOS .app + .dmg (~49 MB)
./scripts/package-linux.sh         # Linux .tar.gz + .deb
./scripts/package-windows.ps1      # Windows Inno Setup .exe + Portable .zip

# Run silent test suite & local hardware benchmarks
ZEFLUX_MUTE=1 cargo test --workspace --locked
./target/release/zeflux --bench
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for Linux &amp; Windows build dependencies, [CHANGELOG.md](CHANGELOG.md) for release history, and [SECURITY.md](SECURITY.md) for our security architecture.

---

## Privacy &amp; License

Account cookies and tokens are stored strictly in **macOS Login Keychain** (`com.zeflux.auth`) on macOS or a private user-only local vault (`0o600` on Unix) on Windows and Linux. History and preferences stay local in SQLite WAL with zero telemetry, in-app updates require mandatory `SHA-256` verification, and Incognito strips all auth headers from every request.

Released under the [MIT License](LICENSE) &copy; 2026 [zane-tv](https://github.com/zane-tv).
