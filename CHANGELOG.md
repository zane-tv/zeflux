# Changelog

All notable changes to **Zeflux** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.0] — 2026-12-07

### Added
- **Zero-Setup All-in-One Runtime Bundling:** Every macOS (`.dmg`), Windows (Inno Setup `.exe` & Portable `.zip`), and Linux (`.deb` & `.tar.gz`) release now bundles static `ffmpeg`, `ffprobe`, and standalone `yt-dlp` directly inside the package — zero Homebrew, WinGet, or apt setup required!
- **Authoritative Cross-Platform Tool Resolver (`zeflux-core::tools`):** Automatically prioritizes user override binaries (`app_data/bin/`) → bundled app binaries (`Contents/Resources/bin/`, `bin/`, `/usr/lib/zeflux/bin/`) → system `PATH`, with `--ffmpeg-location` propagation and native PyInstaller binary detection for `yt-dlp` cookie extraction.
- **Windows Inno Setup 6 Installer (`Zeflux-0.4.0-windows-x86_64.exe`):** Per-user (`PrivilegesRequired=lowest`, no admin UAC required) installer with native Zeflux icon, Start Menu & optional Desktop shortcuts, bundled `bin/` tools, and clean uninstaller alongside the portable `.zip`.

## [0.3.0] — 2026-12-07

### Added
- **2-Section Queue & Smart Autoplay (`Up Next`):** Compact `Your Queue (N)` with a sleek 1-line Crossfade bar and `Autoplay` (`Auto-Mix` / `Related`) recommendations featuring ON/OFF toggle persistence, trailing `+` promote-to-queue, infinite scroll, and seamless automatic end-of-queue handoff.
- **Cross-Platform CI/CD & Multi-OS Releases:** Native GitHub Actions CI (`macos-15`, `ubuntu-24.04`, `windows-latest`) and tagged Release workflow packaging macOS Apple Silicon & Intel `.dmg`, Windows x64 `.exe` & `.zip` (with native icon and version metadata), and Linux x64 `.deb` & `.tar.gz` with unified `SHA256SUMS.txt`.
- **True Video Fullscreen (`F` / Double-Click):** Dedicated edge-to-edge video-only fullscreen mode hiding all app chrome with an auto-fading built-in timeline scrubber, mute toggle, and `Esc` / `F` / double-click exit.
- **Startup Runtime Health Check:** Non-intrusive startup detection for `ffmpeg` and `yt-dlp` with exact per-OS install commands when missing.

### Improved
- **Instant Video HUD Dismissal:** Clicking outside the video stage or hovering away cleanly hides the On-Video Hover Glass HUD and open Speed/Quality popovers.
- **Queue & Telemetry Polish:** Fixed `Autoplay` and `Your Queue` header flex layout, prevented `1:01:01` duration wrapping in the Playbar, and refined `Geist Mono` Video telemetry tile spacing (`AVC1 · 1080p30`).

## [0.2.0] — 2026-12-07

### Added
- **Tri-Atmosphere Design (`L`):** Fluid optical morphing across **Editorial Light (`☀`)**, **Obsidian Cinema (`☾`)**, and full-window **Dark Glass (`◈`)** over native macOS vibrancy with 4-layer overhead & corner cinematic lighting.
- **Cinematic Watch Gallery:** Full-bleed `360px` Cinema Hero with ambient aura bleed and 5-pick switcher, frameless `16:9` posters with clickable `28×28` circular channel avatars, hover-only glass quick-actions, and responsive `1 → 5` column grids.
- **6-Tab Expandable Inspector (`I`):** Dedicated **`Info`** tab with full-bleed `16:9` HD thumbnail saver, collapsible smart description with clickable seek timestamps and URLs, live `Geist Mono` stream telemetry & clickable tags, and real YouTube comments (`Top` / `Newest`, expandable replies, authenticated Vietnamese-IME comment composer) alongside **Queue**, **Lyrics**, **Chapters**, **EQ**, and **Ambient**.
- **Apple TV+ / IINA On-Video Hover Glass HUD:** Auto-fading glass transport (`-10s / Play / +10s`) with center optical action ripple, pitch-preserving **`0.5× – 2.0×`** playback speed, seamless live quality switching (`Auto / 720p / 1080p / 4K`), on-video `CC` captions, `Fit / Fill` aspect toggle, Loop, and zero-glitch **Video ↔ Audio Morph (`M`)**.
- **Five Audio-Reactive Visual Instruments (`1`–`5` / `V`):** Blown liquid-crystal **Resonant Chromatic Orb**, **Silk Harmonic Ribbon**, raymarched **True 3D Volumetric Polar Aurora + Horizon Mirror Lake**, zero-shader pure-vector **`Pulse`** (`0 MB` `wgpu` VRAM), and **Kinetic Synced Lyrics** (LRCLIB).
- **Split Dual-Island Playbar & 120Hz ProMotion Liquid Springs:** Sub-bass artwork aura, spinning circular vinyl halo with rotational inertia, luminous Tactile Waveform Scrubber with optical lens magnifier, and critically damped springs settling cleanly to `0 FPS` at rest.
- **Studio-Grade Audio DSP:** Lock-free 10-band `f64` parametric EQ with animated preset curves (`NaN`/denormal-safe), `-14.0 LUFS` normalization, `-0.5 dBFS` anti-clipping limiter, M/S spatial width, procedural Ambient Soundscape mixer (*Vinyl Crackle*, *Warm Rain*, *Brown Noise*), cosine sleep timer, and live Mic FFT mode.
- **Personal YouTube & YouTube Music Integration:** Multi-account login encrypted in macOS Login Keychain (`Chrome`, `Arc`, `Brave`, `Safari`, `Firefox`, `Edge`, `cookies.txt`, Device Code), personalized `lockupViewModel` Watch & `WEB_REMIX` Listen feeds with infinite scroll, activity-sorted Subscriptions & dedicated Channel Pages, Smart Inbox (Shorts filter), two-way Likes/Playlists/Watch Later sync, Auto-Mix Radio, SponsorBlock (`Z` undo), strict Incognito mode, and concurrent offline Audio/Video downloads.
- **Native Desktop Ergonomics:** Command Palette (`⌘K`), Floating Smoked-Glass Settings (`⌘,`), Custom Right-Click Context Menu, drag-and-drop Queue & local media playback, Picture-in-Picture (`P`), macOS Menu Bar controller, and live English / Vietnamese (`EN` / `VI`) localization.

### Performance & Production Hardening
- **Zero-Alloc Retina Metal Shaders:** All 4 WGSL scenes clear 120Hz at `1600×900` Retina on Apple M1 (`Orb 130.2 FPS`, `Silk 205.3 FPS`, `Aurora 126.3 FPS`, `Lyrics 344.0 FPS`) via zero-allocation `render_into` readback; `LazyShaderEngine` stays `0 MB` at startup and in pure-vector `Pulse`.
- **Fast Startup & Low Footprint:** `118.2 ms` warm startup (`148.0 ms` cold), `0.3% – 1.0%` native idle CPU, `150.9 – 195.4 MiB` idle RSS (`210 MB` unified footprint), `21 MB` signed `.app` (`10.37 MiB` `.dmg`).
- **Hardened Reliability & Security:** Zero non-test `.unwrap()`/`.expect()`/`panic!()`, strict TLS 1.2+ with `10 MiB` bounded HTTP reads, `0o700`/`0o600` SQLite WAL permissions with automatic pruning and clean `⌘Q` truncate checkpoint, RAII zero-orphan `ffmpeg`/`yt-dlp` reaping, and sanitized crash logging.
