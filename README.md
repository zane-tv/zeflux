<div align="center">

<img src="assets/readme/banner.png" alt="Zeflux — YouTube & Music, Sculpted in Light & Sound" width="100%" />

<br />
<br />

<p>
  <a href="https://github.com/zane-tv/zeflux/releases"><img src="https://img.shields.io/badge/macOS-Apple%20Silicon%2014%2B-0b0a09?style=flat-square&logo=apple&logoColor=f7f5f2&labelColor=1e1c19" alt="macOS Apple Silicon 14+" /></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-1.89%2B-0b0a09?style=flat-square&logo=rust&logoColor=f7f5f2&labelColor=1e1c19" alt="Rust 1.89+" /></a>
  <a href="https://www.gpui.rs/"><img src="https://img.shields.io/badge/GPUI-0.2.2-0b0a09?style=flat-square&labelColor=1e1c19" alt="GPUI 0.2.2" /></a>
  <a href="https://wgpu.rs/"><img src="https://img.shields.io/badge/Metal-120Hz%20WGSL-0447ff?style=flat-square&labelColor=1e1c19" alt="Metal 120Hz WGSL" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-ff4704?style=flat-square&labelColor=1e1c19" alt="MIT License" /></a>
</p>

<h3>Cinema &amp; Sound in Pure Motion</h3>

<p>
  A whisper-quiet, fluid macOS instrument for <strong>YouTube</strong> and <strong>YouTube Music</strong>.
  Zero Electron. Zero browser clutter. Instant launch, 120Hz ProMotion tactility, real-time acoustic light,
  and studio-grade sound — distilled into a single <strong>~20 MB</strong> native macOS app.
</p>

<p>
  <a href="https://github.com/zane-tv/zeflux/releases/latest"><strong>Download macOS DMG</strong></a>
  &nbsp;&middot;&nbsp;
  <a href="#visual-showcase">Showcase</a>
  &nbsp;&middot;&nbsp;
  <a href="#signature-craft">Craft</a>
  &nbsp;&middot;&nbsp;
  <a href="#measured-benchmarks-apple-m1">Benchmarks</a>
  &nbsp;&middot;&nbsp;
  <a href="#architecture">Architecture</a>
  &nbsp;&middot;&nbsp;
  <a href="#quick-start">Quick Start</a>
</p>

</div>

---

## Why Zeflux

Watching a film or losing yourself in an album on macOS shouldn't require a `500 MB+` browser tab or an Electron wrapper burning idle CPU behind noisy grids and cluttered controls.

**Zeflux** treats YouTube and YouTube Music like a physical **acoustic & optical instrument** — shaped by Dieter Rams' industrial calm, Bauhaus editorial print, and cinema projection rooms:

- **Effortless, native speed** — wakes to its first frame in `106.4 ms` warm (`128.3 ms` cold), rests at `0.3% – 1.0%` native idle CPU with `0 KB` RSS drift, and ships as a single `21 MB` `.app` (`10.16 MiB` `.dmg`).
- **97% Achromatic Chrome, 100% Chromatic Sound & Film** — **Editorial Light** (`#fdfcfc` Eggshell), **Obsidian Cinema** (`#0b0a09`), and **Dark Glass** (balanced macOS frosted vibrancy with 4-layer cinematic lighting) step quietly aside so cinema frames, album art, and live acoustic shaders command the room.
- **Fluid Video ↔ Audio Morph (`M`)** — glide instantaneously between frameless `16:9` Cinema Video and full-stage acoustic light without breaking the song; the video pipeline winds down cleanly in the background while pure 64-bit audio plays on.
- **Zero visual noise, zero wasted power** — critically damped 120Hz springs settle cleanly to `0 FPS` at rest, and the GPU shader engine stays completely asleep until you step into the Audio Studio.

---

## Visual Showcase

### Tri-Atmosphere Cinematic Workspace (`Editorial Light` · `Obsidian Cinema` · `Dark Glass`)

<table>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/watch-light.png" alt="Zeflux Watch Home in Editorial Light with Apple TV+ Full-Bleed Cinema Hero, 5-Pick Switcher, Frameless 16:9 Posters and Split Dual-Island Playbar" />
      <br />
      <sub><strong>Editorial Light ☀</strong> — Full-bleed Cinema Hero with ambient aura bleed, 5-pick switcher, frameless 16:9 posters &amp; Split Dual-Island Playbar</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/watch-obsidian.png" alt="Zeflux Watch Home in Obsidian Cinema with Split Dual-Island Playbar" />
      <br />
      <sub><strong>Obsidian Cinema ☾</strong> — Deep velvety <code>#0b0a09</code> canvas, exact 16:9 cards, Sun/Moon/Glass App Bar &amp; Split Dual-Island Playbar</sub>
    </td>
  </tr>
</table>

> *Press **`L`** (or click `◈` in the top bar) to morph seamlessly into **Dark Glass** — full-window smoked macOS vibrancy illuminated edge-to-edge by 4-layer overhead &amp; corner cinematic lighting.*

### Real-Time Acoustic Light — Custom Metal Shaders (`1600×1066` Retina)

<table>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/shader-orb-obsidian.png" alt="Resonant Chromatic Orb Metal WGSL shader in Obsidian Cinema" />
      <br />
      <sub><strong>Resonant Chromatic Orb (Obsidian)</strong> — Blown liquid-crystal glass optics, ridged curl caustics &amp; Fresnel beat dispersion</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/shader-orb-light.png" alt="Resonant Chromatic Orb Metal WGSL shader in Editorial Light" />
      <br />
      <sub><strong>Resonant Chromatic Orb (Editorial Light)</strong> — Dichroic studio crystal floating calmly on warm Eggshell paper</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/shader-aurora-obsidian.png" alt="True 3D Volumetric Polar Aurora with Horizon Mirror Lake in Obsidian Cinema" />
      <br />
      <sub><strong>3D Volumetric Polar Aurora (Obsidian)</strong> — Raymarched Nordic sky curtains, micro-starfield &amp; bass-rippled mirror lake</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/shader-aurora-light.png" alt="Translucent Nordic Dawn Polar Aurora in Editorial Light" />
      <br />
      <sub><strong>Nordic Dawn Aurora (Editorial Light)</strong> — Ethereal prism curtains arching above a misty Eggshell horizon reflection</sub>
    </td>
  </tr>
</table>

### Brand Identity &amp; Optical Monogram System

<div align="center">
  <img src="assets/brand/zeflux-brand-board.png" alt="Zeflux Brand Identity & Optical Monogram System Board" width="100%" />
  <sub><strong>The Resonant Aperture "Z"</strong> — <code>64×64</code> Euclidean modular grid, Obsidian &amp; Ceramic macOS Sequoia Dock icons, typography specimen &amp; <code>16px</code> Menu Bar glyph (<a href="assets/brand/LOGO_SYSTEM.md">LOGO_SYSTEM.md</a>)</sub>
</div>

---

## Signature Craft

### Tri-Atmosphere &amp; Cinematic Watch Gallery
- **Three Signature Atmospheres (`L`):** Morph fluidly across **Editorial Light** (`☀` archival Eggshell `#fdfcfc`), **Obsidian Cinema** (`☾` deep film-black `#0b0a09`), and **Dark Glass** (`◈` full-window smoked glass over native macOS vibrancy with 4-layer overhead projector wash, reactive Cobalt/Ember corner spotlights illuminating Top Bar, Sidebar &amp; Stage edge-to-edge, glass rim catch-lights, and cursor specular sheen).
- **Full-Bleed Cinema Hero &amp; Aura Bleed:** An Apple TV+ / MUBI-inspired `360px` full-bleed hero illuminated by the featured film's dominant ambient glow, paired with a 5-pick featured switcher and frosted glass CTAs.
- **Frameless `16:9` Posters, Channel Avatars &amp; Adaptive `1 → 5` Grids:** Clean, gallery-calm thumbnails with clickable `28×28` circular channel avatars, hover-only glass quick-actions (`Audio Studio`, `Add to Queue`, `Download`), and responsive column layouts adapting smoothly from a 13" MacBook to a 4K ultrawide display.
- **120Hz ProMotion Liquid Springs:** Critically damped spring physics across segmented pills, Hero crossfades &amp; ambient color morphs, visualizer transitions, Apple Music-style kinetic lyric glide, animated 10-band EQ preset morphs, and vinyl platter rotational inertia — settling cleanly to `0 FPS` at rest.
- **Frameless Floating Cinema Video &amp; Hover Glass HUD:** Hardware-accelerated playback over a live 16×9 perimeter **Ambient Cinema Aura**, paired with an auto-fading Apple TV+ / IINA glass HUD (`-10s / Play / +10s`, optical click ripple, pitch-preserving **`0.5× – 2.0×`** speed, seamless live quality switch, on-video `CC` captions, `Fit / Fill`, and Loop) plus zero-glitch **Video ↔ Audio Morph (`M`)**.

### Split Dual-Island Floating Playbar
- **Sculpted Floating Islands:** Two translucent glass islands ringed by a live sub-bass artwork aura, traveling specular rim light, and a spinning circular vinyl artwork halo.
- **Luminous Tactile Waveform Scrubber:** Full-track amplitude envelope with an optical raised-cosine lens magnifier around the playhead, beat-reactive Ember `#ff4704` spark, SponsorBlock mint segments, chapter detents, and hover timecode preview.

### Five Audio-Reactive Visual Instruments (4 Metal Shaders + Zero-VRAM Vector `Pulse`)
Driven in real time by a 2048-pt Hann FFT analyzer feeding 64 Bark frequency bands, sub-bass, vocal presence, RMS energy, and spectral flux beat onset:
1. **Resonant Chromatic Orb (`1`):** Raymarched blown liquid-crystal glass with sub-pixel silhouette AA, dual-depth ridged curl caustics, and studio softbox reflections.
2. **Silk Harmonic Ribbon (`2`):** Translucent acoustic splines undulating across Bark bands with treble shimmer velocity.
3. **3D Volumetric Polar Aurora (`3`):** Raymarched 3D polar curtains in Nordic Cyan-Teal → Cobalt (`#0447ff`) → Rose (`#ff3d8b`) → Ember (`#ff4704`), twinkling micro-starfield, and a bass-rippled horizon mirror lake.
4. **Pure-Vector `Pulse` (`4` — Zero-Shader / `0 MB` VRAM):** Ultra-efficient Braun/Bauhaus native Retina vector instrument (`< 0.2 ms/frame`, zero `wgpu` initialization) featuring twin horizon harmonic curves, rotating orbital compass rings, a 64-band Bark radial crown, beat resonance ripples, and a centered spinning `176×176` vinyl artwork disc floating directly over Dark Glass vibrancy.
5. **Kinetic Synced Lyrics (`5`):** Vocal-reactive optical bokeh stage paired with real-time LRCLIB synced lyrics — click any line to seek.
- **Adaptive Eco Discipline:** `LazyShaderEngine` stays completely dormant until a Metal scene is opened, scaling smoothly across `120Hz`, `60Hz`, `30Hz`, and `0Hz` when paused, minimized, or running pure-vector `Pulse`.

### Studio-Grade Audio DSP &amp; Ambient Soundscapes
- **10-Band Parametric EQ:** Double-precision (`f64`) peaking biquads (`32 Hz` – `16 kHz`) with an interactive Catmull-Rom spline editor, presets, `-12..+12 dB` pre-amp, and click-free bypass.
- **Pure Acoustic Dynamics:** Soft-knee **LUFS Normalization** (`-14.0 LUFS`), `-0.5 dBFS` true anti-clipping limiter, phase-coherent M/S **Spatial Width**, and 1:1 native CoreAudio sample rate (`44.1 / 48 kHz`, `0.000%` clock drift).
- **Procedural Ambient Mixer &amp; Sleep Fade:** Layer synthesized *Vinyl Crackle*, *Warm Rain*, and *Brown Noise* beneath any track, set a cosine-curved sleep timer, or visualize your room with live **Microphone FFT** mode.

### Personal YouTube &amp; YouTube Music Experience
- **Multi-Account Sign-In via macOS Keychain:** 1-click browser session import (**Chrome, Arc, Brave, Safari, Firefox, Edge**), Netscape `cookies.txt`, or Device Code auth — encrypted exclusively inside macOS Login Keychain (`com.zeflux.auth`).
- **Personalized Feeds, Activity-First Subscriptions &amp; Channel Pages:** Authentic logged-in Watch &amp; Listen feeds with infinite scroll, real circular channel avatars sorted by unread activity and recent watches, dedicated **Editorial Channel Pages**, **Smart Subscription Inbox** (with Shorts filtering), two-way **Likes / Subscriptions / Watch Later / Playlists**, **Auto-Mix Radio**, **SponsorBlock** auto-skip with Undo (`Z`), and **Incognito Mode**.
- **Resilient Streams &amp; Offline Library:** Automatic multi-tier stream resolution (immune to YouTube `"The page needs to be reloaded."` errors) and concurrent offline downloads for **Audio** (`M4A`, `MP3`, `OPUS`, `FLAC`) and **Video** (`720p` – `4K`) with embedded cover art, metadata, and chapters.

### Tactile Desktop Ergonomics
- **Custom Glass Context Menu:** Right-click any video, track, or queue item for nested *Save to Playlist* and *Download* submenus, timestamped URL copy, radio launch, or Finder reveal.
- **Drag-and-Drop Queue &amp; Local Playback:** Reorder Up Next effortlessly or drop local `.flac`, `.mp3`, `.wav`, `.m4a`, `.opus`, `.mp4`, `.mov`, `.mkv` files directly onto the window.
- **Command Palette (`⌘K`), Floating Settings (`⌘,`) &amp; Bilingual UI:** Instant search and URL paste, 5-pane floating preferences, live **English / Vietnamese (`EN` / `VI`)** switching, floating Picture-in-Picture (`P`), macOS Menu Bar controller, and localized tooltips on every icon button.

---

## Measured Benchmarks (Apple M1)

> **100% Measured Data — Zero Fabricated Numbers.**  
> Collected directly from the optimized `--release` binary and packaged `dist/Zeflux.app` on an Apple M1 (8-core, 16 GB Unified Memory, macOS `arm64`, `rustc 1.89.0`) via `./target/release/zeflux --bench` with `ZEFLUX_MUTE=1`. See [BENCHMARK.md](BENCHMARK.md) for the complete hardware report.

### Native Zeflux vs. Browser / Electron

| Metric | Chrome / YouTube Tab *(Typical)* | Electron Media App *(Typical)* | **Zeflux Native (Measured M1)** |
|---|---|---|---|
| **App Bundle / Installer** | `~450+ MB` | `~220 – 380 MB` | **`21 MB` `.app`** &middot; **`10.16 MiB` `.dmg`** (`19.83 MiB` binary) |
| **Warm Startup → First Frame** | `1,200 – 2,800 ms` | `1,500 – 3,500 ms` | **`106.4 ms`** *(silent clock)* &middot; **`232.6–273.9 ms`** *(w/ BT CoreAudio)* |
| **Process Count** | 5–10 OS processes | 4–6 OS processes | **1 native process** (+ on-demand HW `ffmpeg`, `0` orphans) |
| **Idle CPU (Watch Home)** | `3 – 9%` | `3 – 7%` | **`0.3% – 1.4%`** across all 3 Atmospheres (true `0 FPS` spring settle) |
| **Idle Memory** | `420 – 750 MB` | `320 – 580 MB` | **`150.9 – 154.5 MiB` RSS** (`210 MB` idle unified footprint; `0 KB` drift) |
| **Audio DSP + 2048-pt FFT** | Web Audio + GC pauses | Web Audio + GC pauses | **`56.9 µs` combined** (`f64` EQ + `rustfft`, 0 GC) |

### Subsystem Microbenchmarks &amp; Metal WGSL Shader Performance

| Subsystem / Shader | Workload | Measured Avg | Throughput / Headroom |
|---|---|---|---|
| **10-Band `f64` Parametric EQ** | 512 stereo frames + Pre-Amp + `-0.5 dBFS` Limiter | **`45.99 µs`** | **`231.9×`** real-time @ 48 kHz |
| **2048-pt Hann `rustfft`** | FFT + 64 Bark bands + Spectral Flux onset | **`10.95 µs`** | **`730×`** under `< 8 ms` visual budget |
| **Procedural Ambient Synth** | Vinyl Crackle + Warm Rain + Brown Noise (512 frames) | **`21.92 µs`** | **`486×`** real-time @ 48 kHz |
| **SQLite WAL Write / Read** | History upsert / 50-row query / 140-bar waveform blob | **`6.10 / 36.52 / 5.42 µs`** | **`> 136×`** faster than `⌘K` 5 ms budget |
| **Metal `Orb` Shader** | Blown liquid-crystal glass (`1600×1066` Retina) | **`8.69 ms`** | **`115.1 FPS`** (analytical AA + ridged caustics) |
| **Metal `Silk` Shader** | Harmonic translucent ribbons (`1600×1066` Retina) | **`4.92 ms`** | **`203.3 FPS`** |
| **Metal `Aurora` Shader** | True 3D Volumetric Polar Aurora + Mirror Lake (`1600×1066`) | **`8.10 ms`** | **`123.5 FPS`** (clears 120Hz ProMotion) |
| **Pure-Vector `Pulse`** | 64-band Bark radial crown + orbital rings + spinning disc | **`0 MB` `wgpu` VRAM** | Pure native GPUI Retina vector canvas |
| **Metal `Lyrics` Backdrop** | Vocal-reactive optical bokeh (`1600×1066` Retina) | **`2.38 ms`** | **`420.3 FPS`** |

---

## Architecture

Under the hood, Zeflux is engineered as a modular **6-crate Rust workspace** powered by GPUI `0.2.2`, `wgpu` 24 Metal shaders, VideoToolbox hardware decode, and lock-free `cpal` audio DSP:

| Crate | Responsibility | Core Stack |
|---|---|---|
| [`zeflux-core`](crates/zeflux-core) | Domain models, Dual-Atmosphere theme interpolation, SQLite WAL store, macOS Login Keychain auth store, `64×64` brand geometry | `rusqlite` (bundled WAL), `serde`, macOS Keychain |
| [`zeflux-media`](crates/zeflux-media) | Lock-free real-time audio graph, 10-band `f64` EQ, LUFS limiter, 2048-pt FFT, ambient synth, mic tap, VideoToolbox triple-buffered video engine | `cpal`, `symphonia`, `rustfft`, `ringbuf`, `ffmpeg` VideoToolbox |
| [`zeflux-gpu`](crates/zeflux-gpu) | `LazyShaderEngine`, 4 WGSL shaders (`Orb`, `Silk`, `3D Aurora`, `Lyrics`), zero-VRAM pure-vector `Pulse`, 4-layer Cinematic Lighting &amp; GPU canvas helpers | `wgpu` 24 (Metal), `bytemuck`, `gpui::canvas` |
| [`zeflux-yt`](crates/zeflux-yt) | InnerTube `WEB` (`lockupViewModel`, `/guide`, Channel browse) &amp; `WEB_REMIX` clients, `SAPISID` auth, two-way sync, resilient `yt-dlp` resolver &amp; downloader, LRCLIB &amp; SponsorBlock | `reqwest` (rustls HTTP/2), `tokio`, `yt-dlp` |
| [`zeflux-ui`](crates/zeflux-ui) | Native 120Hz GPUI shell, frameless macOS window bridge, Cinematic Watch, Channel Pages, Dual-Island Playbar, Stage, Inspector, Command Palette, Settings, Context Menu, PiP, Menu Bar, EN/VI i18n | `gpui` 0.2.2, `objc2` / `objc2-app-kit`, `rfd` |
| [`zeflux-app`](crates/zeflux-app) | Native macOS executable entrypoint, keybinding registration, `--bench` benchmark harness | `gpui::Application`, `tracing` |

```mermaid
flowchart LR
    subgraph App["zeflux-app · macOS Entrypoint"]
        UI["zeflux-ui\nGPUI 0.2.2 · 120Hz Shell\nWatch · Channel · Stage · Playbar · Inspector"]
    end

    subgraph Data["Domain & Network"]
        CORE["zeflux-core\nSQLite WAL · Keychain · Theme"]
        YT["zeflux-yt\nInnerTube · Guide · Auth · Sync\nyt-dlp · LRCLIB · SponsorBlock"]
    end

    subgraph Engine["Real-Time Media & GPU"]
        MEDIA["zeflux-media\ncpal · f64 EQ · 2048-pt FFT\nVideoToolbox Triple-Buffer"]
        GPU["zeflux-gpu\nLazyShaderEngine · wgpu Metal\nOrb · Silk · 3D Aurora · Lyrics"]
    end

    UI <--> CORE
    UI <--> YT
    UI <--> MEDIA
    UI <--> GPU
    YT --> CORE
    YT --> MEDIA
    MEDIA -- "AudioMetrics (64 Bark + Beat)" --> GPU
    MEDIA -- "Arc<RenderImage> BGRA" --> UI
    GPU -- "Metal BGRA RenderImage" --> UI
```

---

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Space` | Play / Pause |
| `M` | Morph seamlessly between **Cinema Video** and **Audio Studio** |
| `V` | Cycle audio visualizers (`Orb` → `Silk` → `Aurora` → `Pulse` → `Lyrics`) |
| `1` – `5` | Jump directly to `Orb`, `Silk`, `Aurora`, `Pulse`, or `Lyrics` |
| `L` | Cycle **Tri-Atmosphere** (`Editorial Light` → `Obsidian Cinema` → `Dark Glass`) |
| `I` | Toggle Right Inspector Drawer (Queue, Lyrics, Chapters, DSP/EQ, Ambient) |
| `P` | Toggle floating Picture-in-Picture mini-player |
| `F` | Toggle Fullscreen Stage |
| `←` / `→` | Seek backward / forward |
| `↑` / `↓` | Volume up / down |
| `Shift + M` | Mute / Unmute |
| `Z` | Undo last SponsorBlock auto-skip |
| `⌘K` / `/` | Open Command Palette / Focus unified search &amp; URL bar |
| `⌘,` | Open Floating Settings Modal |
| `⌘\` | Collapse / Expand Editorial Rail |
| `⌘1` – `⌘4` | Switch views (`Watch`, `Listen`, `Stage`, `Library`) |
| `Esc` | Dismiss active modal, menu, or palette |

---

## Requirements

- **macOS 14.0+ (Sonoma / Sequoia)** on **Apple Silicon (`arm64`)**
- **[Homebrew](https://brew.sh/) runtime media tools:**
  - `ffmpeg` (hardware VideoToolbox video decode, stream transcoding &amp; offline muxing)
  - `yt-dlp` (resilient YouTube / YouTube Music stream resolution &amp; downloads)
- **For compiling from source:**
  - **Rust `1.89+`** (`rustup`) and Apple **Command Line Tools** (`xcode-select --install` — full Xcode is *not* required thanks to GPUI `runtime_shaders`)

```bash
brew install ffmpeg yt-dlp
```

---

## Quick Start

### Option 1 — Download Pre-Built macOS App (Apple Silicon)

1. Download **`Zeflux-0.2.0-arm64.dmg`** from [GitHub Releases](https://github.com/zane-tv/zeflux/releases/latest).
2. Open the `.dmg` and drag **Zeflux.app** into **Applications**.
3. Ensure `ffmpeg` and `yt-dlp` are installed (`brew install ffmpeg yt-dlp`).
4. Because the app is currently ad-hoc signed, right-click **Zeflux.app → Open** on first launch (or clear quarantine via `xattr -dr com.apple.quarantine /Applications/Zeflux.app`).

### Option 2 — Compile &amp; Run from Source

```bash
git clone https://github.com/zane-tv/zeflux.git
cd zeflux

# Install runtime media dependencies
brew install ffmpeg yt-dlp

# Launch in optimized release mode
cargo run --release -p zeflux-app
```

### Package Native macOS `.app` Bundle &amp; `.dmg` Installer

```bash
./scripts/build-macos-app.sh
```

This compiles the Thin-LTO stripped release binary, renders the 10-slot Retina `Zeflux.icns` from [`assets/brand/zeflux-app-icon-dark.svg`](assets/brand/zeflux-app-icon-dark.svg), assembles and ad-hoc signs `dist/Zeflux.app`, and packages `dist/Zeflux-0.2.0-arm64.dmg`.

### Run Tests &amp; Local Hardware Benchmarks

```bash
# Run full workspace test suite silently (0 speaker audio)
ZEFLUX_MUTE=1 cargo test --workspace

# Run real hardware DSP, FFT, SQLite WAL & Metal WGSL benchmarks
./target/release/zeflux --bench
```

---

## Privacy &amp; Security

- **macOS Login Keychain Encryption:** Account cookies, `SAPISID` hashes, and OAuth tokens live exclusively inside macOS Login Keychain (`com.zeflux.auth`) — never written to plaintext SQLite databases, config files, or logs.
- **Local-First SQLite Storage:** Playback history, custom playlists, EQ presets, waveform peak caches, and preferences stay strictly on your Mac in a local SQLite WAL database. Zero analytics, zero telemetry, zero tracking servers.
- **Strict Incognito Mode:** Toggling Incognito strips all authentication headers and session cookies from every InnerTube and `yt-dlp` request and pauses history recording.
- **Ephemeral Cookie Files:** When `yt-dlp` requires a cookie file for authenticated streams, Zeflux creates a `0600` owner-only temporary file and deletes it immediately on drop.
- **On-Demand Microphone Access:** Microphone input is never accessed unless you explicitly enable live **Mic FFT** visualization.

---

## Documentation

- [DESIGN.md](DESIGN.md) — Dual-Atmosphere design tokens, typography scale, motion physics &amp; GPU visual grammar
- [BENCHMARK.md](BENCHMARK.md) — Full measured Apple Silicon startup, memory `footprint`, DSP &amp; Metal WGSL shader report
- [assets/brand/LOGO_SYSTEM.md](assets/brand/LOGO_SYSTEM.md) — Resonant Aperture "Z" geometric grid, scale matrix &amp; macOS icon specs
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — Deep dive into workspace boundaries, threading &amp; audio/video synchronization
- [docs/DESIGN_SPEC.md](docs/DESIGN_SPEC.md) — Complete desktop UX &amp; component specification

---

## License

Zeflux is released under the [MIT License](LICENSE) &copy; 2026 [zane-tv](https://github.com/zane-tv).
