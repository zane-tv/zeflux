# Changelog

All notable changes to **Zeflux** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed
- **Sound & Picture:** The picture ran behind the sound: by `0.4–1.4 s` after a slow start, a seek or a visit to another page, and by `3–4 s` on live streams. It now stays within a few milliseconds of it, at `2×` speed too, where only `7` pictures per second were shown.
- **Frozen Video:** Leaving the Stage and coming right back stopped the picture for good.
- **Silent Songs:** On a busy computer a song could start without sound and end at once.
- **Full 1080p & 4K (macOS):** Every video was scaled down to `1280×720`. 1080p now shows all its pixels and 4K up to `2560×1440`.
- **4K on `M1` & `M2`:** 4K videos in AV1 or HDR showed as little as one picture per second, because these chips cannot decode AV1. Zeflux now takes the VP9 version, which they can.
- **Upright Phone Videos & Picture-in-Picture:** A local video filmed upright was squeezed into a wide picture, and the Picture-in-Picture window stretched every video. Both keep their proportions.
- **Command Palette (`⌘K`):** It opens with the previous text selected, so a link you paste takes its place. Before, it was added to the end of the old one.
- **Dark Glass:** The glass is darker and the quiet labels are lighter, so that they stay readable with a white window behind.

### Performance
- **Video (macOS):** A 1080p video needs `12%` of one processor core instead of `30%`, and `14%` instead of `34%` with the Dynamic Island on. The processor spends `0.07 W` on it instead of `0.59 W`. The app uses the video chip directly and the picture stays on the graphics chip.
- **Start & Seek:** Video now comes at the full speed of the connection. After a seek the picture is back in `0.4 s` instead of `2.1 s`.
- **Dynamic Island:** Music with the island on needs `6%` of one core instead of `8%`. The small island draws half as many frames.
- **Memory:** `219 MB` instead of `251 MB` during a 1080p video.

## [0.8.1] — 2026-12-25

### Fixed
- **Views, Likes & Subscribers:** With the app in Vietnamese, counts were read wrong or not at all: `1,4 N lượt xem` showed as `14 views`, `6,4 Tr` as `64`, and Listen showed none. They are right again and written in the language of the app, on every page and in the Info tab. Live streams now say how many people are watching.
- **Up Next:** Suggestions carried the view count in place of the date, in English too.
- **Artists on Listen:** Vietnamese search results named `Bài hát` as the artist, and names containing `play`, such as Coldplay, were lost.
- **`Orb` & `Aurora`:** Drawn in the true proportions of the window. The `Orb` was up to `14%` too tall.

### Performance
- **Memory:** Zeflux takes `70–80 MB` less with the window at its default size on a MacBook display: `201 MB` instead of `271 MB` on Watch and `224 MB` instead of `301 MB` during a 1080p video, as Activity Monitor counts it. The anti-aliasing copy of the window stays on the graphics chip instead of in memory.

## [0.8.0] — 2026-12-25

### Added — Two New Vector Visualizers
- **`Ridge` (`2`):** A scrolling landscape of the last few seconds of sound. Every ridgeline is a moment of the spectrum, the newest in front, with beats rolling back towards the horizon.
- **`Grille` (`6`):** A loudspeaker grille whose dots swell and light up as sound waves travel out from the centre.
- Both draw as pure vectors (`0 MB` `wgpu` VRAM) and adapt to Editorial Light, Obsidian Cinema and Dark Glass.

### Added — Choose a Browser Profile at Sign-In
- **Profile Picker:** When a browser has more than one profile, **Browser Session** now lists them with the name and account the browser shows, and tells which ones are signed in to YouTube. Pick one and Zeflux imports the login from it alone; before, it always took the profile used last.
- **Session Refresh:** Zeflux remembers the profile and renews the session from it, so a second profile with another account no longer gets in the way. Accounts imported earlier keep the old behaviour until you sign in again.
- Covers `Chrome`, `Edge` and `Brave` on macOS and `Firefox` on every system.

### Changed — Lyrics, Pulse & Music Page
- **Lyrics Scene:** Large square cover with title and artist on the left, bold left-aligned lyrics on the right over a soft colour wash taken from the album art. The active line fills word by word, the next lines dim and blur with distance, and hovering brings every line into focus so you can click to seek. The words keep moving while you work in another app.
- **`Pulse` (`4`):** Redrawn as a detailed precision dial with a dense needle crown, falling peak caps, a graduated bezel, a track-progress arc, orbiting markers and layered horizon waves.
- **Listen (`Nghe nhạc`):** Redesigned around real cover art with a spotlight for the first pick, a shelf of large covers and an open track list with actions on hover.

### Performance
- **Browsing & Scrolling:** Drawing a frame takes `12×–19×` less time on Watch, Channel and the Inspector queue, and `8×` less on Listen. Scrolling a Watch page of 300 videos went from `23` frames per second to the full `60` of a MacBook display.
- **Listening While You Browse:** Music playing on the Watch page needs about `85×` less CPU power, and over `100×` less with the Picture-in-Picture window open. The Dynamic Island no longer redraws while it is idle.
- **Audio Engine:** The equalizer with limiter runs `14×` faster, the ambient soundscapes `11×` and the spectrum analysis `4×`, with no audible change.
- **Feeds & Library:** YouTube feeds, search, channels and playlists are read `10×–12×` faster once they arrive, and Library screens load `6×` faster.
- **Stage:** `Orb`, `Aurora`, `Pulse` and video need `2×–4×` less CPU power. `Orb` and `Aurora` frames are prepared in the background, so the interface no longer waits for the graphics card, and lyrics move at about `60` instead of `12` frames per second.

### Removed
- **`Arc` at Sign-In:** The browser is no longer offered. An account imported from it stays signed in until its session ends; sign in again with another browser then.
- **`Silk` Visualizer:** Replaced by `Ridge` on the same `2` key. If `Silk` was your default visualizer, Zeflux now opens `Ridge`; all other preferences stay as they were.

## [0.7.1] — 2026-12-15

### Fixed — Personalized Account Feeds & Session Auto-Refresh
- **Automatic Rotated Browser Cookie Refresh & `Set-Cookie` Persistence (`zeflux-core`, `zeflux-yt`, `zeflux-ui`):** Inspects YouTube's authoritative `responseContext` `logged_in` signal across Watch, Listen, and Up Next requests, persists rotated `Set-Cookie` headers (`SIDCC`, `__Secure-*PSIDTS`), automatically re-syncs fresh cookies from browser-imported accounts (single-flight with 5-minute cooldown) and retries immediately when Google rotates session cookies, and surfaces a clean 1-click **Refresh Session** banner/action if manual re-sign-in is required.
- **Clean First-Party Cookie Extraction & Origin Isolation (`browser_cookies.rs`, `auth.rs`):** Filters Chromium v24+ third-party CHIPS embedded iframe cookies (`top_frame_site_key = ''`), isolates `www.youtube.com` vs. `music.youtube.com` cookie headers with root path `/` priority, and excludes unrelated Google app subdomains (`mail`, `drive`, `gemini`, `chat`).
- **Account-Personalized Watch Filters, Listen Home & Dynamic Locale (`innertube.rs`, `sync.rs`, `state.rs`):** Removed hardcoded `gl: "US"` in favor of the account/IP region and active app language (`hl`), wired `X-YouTube-Client-Name/Version` headers, switched Watch **Music** / **Live** / **Long** tabs to personalized `FEwhat_to_watch` chips, subscriptions, and long-form home filtering when signed in, and upgraded **Listen Home** to follow `FEmusic_home` continuation hops plus Liked Music (`VLLM`) / Watch Music chip before falling back to Explore/Charts.

### Added & Fixed — Dynamic Island Polish
- **Specific Display Selection & Quick Switcher (`model.rs`, `macos_window.rs`, `settings_modal.rs`, `dynamic_island.rs`):** Added `DynamicIslandDisplayMode::Specific` with connected monitor enumeration (`NSScreen::localizedName` + resolution) in **Settings → Appearance** and a quick **Display Switcher** button on the Dynamic Island header for multi-monitor setups.
- **Complete Up Next Queue Tab (`state.rs`, `dynamic_island.rs`):** Synced Smart Autoplay (`autoplay_suggestions`, `autoplay_enabled`, `autoplay_loading`) into the Dynamic Island Queue tab with a scrollable 2-section list (**Your Queue** + **Up Next · Autoplay**), clickable rows, and an inline Autoplay toggle.
- **Persistent Pin Behavior (`dynamic_island.rs`):** Separated explicit `Pin` lock from temporary click-open so a pinned Dynamic Island remains open and fixed even when clicking or focusing outside on other apps.
- **Conveyor-Belt Track Title Marquee (`marquee.rs`, `dynamic_island.rs`):** Added seamless continuous conveyor-belt marquee scrolling (`render_conveyor_marquee`) across the Compact pill, Expanded Now Playing title/artist, and Track Changed Peek.

## [0.7.0] — 2026-12-15

### Added — System-Wide Dynamic Island (Notch Mini-Hub & 120Hz Liquid Elastic Motion)
- **System-Wide Notch & Top-Edge Overlay (`dynamic_island.rs`, `macos_window.rs`, `docs/DYNAMIC_ISLAND_SPEC.md`):** Added a true borderless, transparent, always-on-top Dynamic Island overlay (`NSStatusWindowLevel + 2`, `Borderless | FullSizeContentView | NonactivatingPanel`, dynamic click-through outside island bounds) that fuses seamlessly into the MacBook hardware notch or centers cleanly as a virtual top-edge notch on non-notched macOS displays (with a detached top-center floating pill fallback on Windows and Linux).
- **120Hz Apple Liquid Elastic Spring Choreography (`zeflux-core`, `zeflux-gpu`, `zeflux-ui`):** Added calibrated elastic spring tokens (`SPRING_ISLAND_ELASTIC`, `SPRING_ISLAND_COLLAPSE`, `SPRING_ISLAND_PEEK`, `SPRING_ISLAND_TAB`, `SPRING_ISLAND_CONTENT`, `SPRING_ISLAND_REDUCED`), Cubic Bézier concave top-ear hardware silhouettes (`paint_dynamic_island_shell`), real GPUI Metal Gaussian drop shadows, phase-separated Compact ↔ Expanded cross-fades, Force Touch haptic detents, and adaptive Eco 0 FPS / FFT idle gating.
- **Full 5-Tab Zeflux Mini-Hub:** Compact wings (spinning Vinyl/cover art + real-time 5-bar DSP FFT spectrum + scroll-to-adjust volume) expand on smart 200ms hover dwell or click-to-pin into 5 spring-sliding tabs: **Now Playing** (marquee, Tactile Waveform Scrubber, beat-pulsing transport, Volume/Mute, Morph `M`, PiP `P`, Open Stage), **Synced Lyrics** (click any line to seek + sync offset), **Up Next Queue** (Shuffle & Repeat), **Ambient & Sleep Timer** (Vinyl/Rain/Brown Noise mixer + countdown), and **Downloads** (live progress ring, Play Now, Reveal, Cancel).
- **5 Prioritized Live Activity Peeks & Drag-and-Drop DropZone:** Automatic notch peeks for SponsorBlock auto-skip (with 1-click Undo & countdown bar), Control HUD (Volume/Mute/Morph/EQ), Download progress & completion, Track Changes, and Sleep Timer / Ambient changes — plus an auto-expanding **DropZone** for dragging local media files / `.webloc` YouTube bookmarks or pasting YouTube URLs directly into Play Now or Queue.
- **Background Keep-Alive, Settings & Bilingual EN/VI (`state.rs`, `app_bar.rs`, `settings_modal.rs`, `i18n.rs`, `main.rs`):** Added App Bar `Island` toggle & `⌘⇧I` shortcut, full Dynamic Island preferences under **Settings → Appearance** (enable/disable, Primary vs. Follow Cursor display, hover delay, Live Activities, keep running on Close `×`), Dock reopen support (`app.on_reopen`), and a runtime macOS guard preventing upstream `gpui 0.2.2`'s `windowDidBecomeKey:` self-deadlock on background/Dock restore.

## [0.6.5] — 2026-12-08

### Improved — Settings Polish
- **Language Picker Moved to Appearance (`settings_modal.rs`):** Moved the live English / Vietnamese (`EN` / `VI`) language switcher directly into **Settings → Appearance** right below *Atmosphere* for faster access.
- **Streamlined Settings → About Tab (`settings_modal.rs`, `i18n.rs`):** Focused **About (`Giới thiệu`)** cleanly on the **App Identity & Updates** card (`v{version}`, MIT License, 1-click Check for Updates, `Website` / `GitHub` / `Report Issue`) and **Creator Profile** card (`Zane · @zane-tv`, GitHub avatar & social links), removing the extra Other Projects and Donate/Support cards.

## [0.6.4] — 2026-12-08

### Added — Settings → About (`Giới thiệu`) Tab
- **Editorial About Tab inside Floating Settings (`⌘,`, `settings_modal.rs`, `state.rs`, `i18n.rs`):** Added `SettingsTab::About` as the 6th Settings tab (with sliding active rail pill across all 6 tabs and full EN/VI localization):
  - **App Identity & Updates Card:** Brand `Z` emblem, dynamic `CARGO_PKG_VERSION` badge, `MIT License` pill, 1-click **Check for Updates** button with inline `13px` Liquid Arc Ring spinner, and quick links (`Website`, `GitHub`, `Report Issue`).
  - **Creator Profile Card:** Displays **Zane (`@zane-tv` · Vietnam)** with live GitHub avatar (`44×44` circular badge), roles & bio, and external links (`GitHub`, `zanedev.pro`, `LinkedIn`).
  - **More Open-Source Projects:** Compact clickable rows linking to **SoftDB**, **agent-skills**, and **holdframe**.
  - **Support / Ủng hộ Card:** Includes `Techcombank · 19073075911015` with a 1-click clipboard copy button and semantic `✓` success toast.

## [0.6.3] — 2026-12-08

### Added — Collapsible Sidebar Subscriptions
- **Collapsible `SUBSCRIPTIONS` / `KÊNH ĐĂNG KÝ` Section (`rail.rs`, `state.rs`):** Turned the left-rail Subscriptions header into a sleek clickable `26px` pill row with live channel count (`SUBSCRIPTIONS · N`), a subtle violet unread dot when collapsed with unread channels, crisp `ChevronDown` / `ChevronRight` icons, bilingual EN/VI tooltips (`Collapse`/`Expand` · `Thu gọn`/`Mở rộng`), and persistent SQLite state (`rail_subs_collapsed`) so **Playlists** stay immediately accessible.

### Fixed — Preserve Active Video / Audio Mode on Track Switches
- **Sticky Cinema Video / Audio Studio Mode (`state.rs`, `command_palette.rs`, `inspector.rs`, `views/{library,listen}.rs`):** Added unified `mode_for_track_switch` so switching tracks during an active `CinemaVideo` (or `AudioStudio`) session preserves your chosen mode across Autoplay handoffs, Queue clicks, Playlists, History, Watch Later, Liked Music, Local files, `⌘K` Search, Radio, and Listen — while keeping explicit `Watch` / `Audio` buttons and audio-only offline files working as expected.

## [0.6.2] — 2026-12-08

### Added — Repeat (`Off / All / One`) & Non-Destructive Shuffle (`R` / `S`)
- **Spotify / Apple Music Playback Order Controls:** Upgraded loop into a full 3-state **Repeat (`Off → All → One`)** and non-destructive **Shuffle** (`unshuffled_queue` snapshot pinning the active track at index `0` and restoring exact original order without interrupting playback; `Repeat All + Shuffle` reshuffles at queue end without repeating the just-finished track).
- **Synced Across 3 Surfaces & Persisted:** Added compact **Shuffle (`S`)** & **Repeat (`R`)** controls directly on the **Floating Capsule**, upgraded the **Stage Video HUD** Loop control to 3-state Repeat with a `"1"` badge, added synced controls in **Inspector → Queue**, persisted choices in SQLite (`playback_order_prefs`), and localized all tooltips in EN & VI.

### Fixed — Butter-Smooth Native-FPS Cinema Video & Stage Loading Motion
- **Zero-Stutter Cinema Video Playback (`zeflux-media`, `zeflux-ui`):** Decoupled `ffmpeg` stdout frame reading onto a dedicated `zeflux-vid-read` thread feeding a strictly bounded `3`-frame prefetch queue (`~11 MB` cap, drained immediately on seek/switch/grace teardown) ahead of a two-stage precision PTS pacer, removed `-fflags nobuffer` demuxer starvation across HTTP chunk boundaries, preserved exact native `24 / 25 / 30 fps` cadences via `select_smooth_video_fps` (eliminating `24 → 30 fps` 3:2 pulldown judder), and restored `8 ms` (`120 Hz`) focused / `16 ms` unfocused split-screen phase-lock video polling.
- **Seamless Loading Spinner Motion & Clean Video Surface:** Fixed frozen loading spinners by keeping `Liquid Arc Ring` animating seamlessly (`~0.89s/rev`, C∞ periodic sweep) until frame 0 arrives (even when unfocused in split-screen, dropping straight to `0 Hz / 0%` idle CPU once settled), wired `ensure_tick_loop` across all 22 loading state transitions, hid ALL on-video HUD controls & action ripples cleanly during loading, and replaced the hardcoded About modal version string with dynamic `CARGO_PKG_VERSION`.

## [0.6.1] — 2026-12-08

### Fixed — Zero-Skip Playback & Input Polish
- **Zero-Skip Playback Fix (`VISIONOS` + `visitorData` + Past-64KB GVS Probe):** Promoted `VISIONOS` (`clientName: "VISIONOS"`, `clientVersion: "1.02"`) with 30-min cached `visitorData` (`/youtubei/v1/visitor_id`) to Tier 1 of the pure-Rust InnerTube cascade — resolving VOD audio/4K video and live HLS in `95–315 ms` with zero PO-Token and zero JS, eliminating the `LOGIN_REQUIRED → IOS 403` rapid track-skipping bug (`kJQP7kiw5Fk` starts in `346.9 ms` with `0` skips).
- **Past-64KB Anti-403 Reachability Probe & `ffmpeg` Error Surfacing:** Added a 512-byte `Range: bytes=131072-131583` reachability check rejecting PO-token-blocked `403` URLs before `ffmpeg` ever runs, wired bounded `4 KiB` `stderr` capture and strict exit-code / `> 0`-frame verification in `decode_via_ffmpeg` (returning `PlaybackState::Error` instead of false `Ended`), and added a 1-shot cache-invalidated retry (`invalidate_cached_stream`), strict `Playing → Ended` auto-advance guard, and 2-short-end circuit breaker in UI.
- **Playlist Import Input & Caret Polish:** Fixed Taffy `flex_wrap + flex_1` horizontal clipping on the `×` close circle in `Library → Playlists → Import YouTube`, rendered the blinking caret cleanly **before** muted placeholders when empty with tail-visible overflow scrolling across all 5 custom text inputs, and added `Ctrl+A/V/Backspace` support on Windows/Linux.

### Added — Hybrid Multi-Screen Sorting & Editorial Loading System
- **Multi-Screen Hybrid Sorting:** Added server-backed YouTube sorting (`Channel Page`: 1-tap `Latest | Popular | Oldest` in 1-RTT `335 ms` + client `Longest / Shortest / A–Z`; `Command Bar ⌘K`: 1-tap `Relevance | Newest | Views | Longest | Shortest`) plus non-destructive instant client sorting via compact `⇅` pills and frosted root-level popovers on **Watch**, **Listen**, and all **7 Library tabs** (persisted in SQLite under `library_sort_prefs`; **Play All** honors the active sorted order).
- **Apple / Linear Editorial Loading System (`loading.rs`):** Added a pure-GPUI `2px` luminous Top-Edge Progress Bar replacing `"Loading…"` popups, refined frosted semantic `✓` / `!` glass toasts, dimmed-cover Video Stage + tapered `Liquid Arc Ring` spinners across Stage, Capsule Play button, and inline buttons, plus layout-accurate horizontal shimmer skeletons across Watch, Listen, Channel, Playlists, `⌘K`, and Inspector (`60 FPS` strictly while loading → `0%` CPU on idle).

### Performance — 5-Crate Deep RAM & CPU Optimization (Measured on Apple M1)
- **8.3×–23.6× Lower Active Playback CPU & 0.00%–0.40% Idle CPU:** Removed the steady-state `120 Hz` `vinyl_angular_vel` tick pump, throttled off-Stage audio playbar ticks to `4 Hz` (`33.3% → 4.0%`, **`-88.0%`**) and unfocused windows to `2 Hz`, capped Stage `Pulse` / Video cadence to `60 Hz` (`Pulse 30.6% → 3.8%`, `Orb 25.8% → 2.1%`, Cinema 1080p app `28.9% → 5.0%`), gated `FftWorker` via `set_fft_active` (eliminating idle `log10` wakeups → **`0.00%`** unfocused / **`0.40%`** active), and added `set_video_surface_visible` suspending hidden off-Stage VideoToolbox `ffmpeg` after 2s grace (**`54.2% → 2.3%` combined CPU, `-95.8%`, reclaiming `172–240 MiB` decoder RSS**).
- **-17% to -32% App Footprint & -78.6% Thread Stacks:** Capped Tokio runtime (`worker_threads(2)`, `max_blocking_threads(4)`, `15s` keep-alive → thread stacks `147.2 MB → 26.4–31.5 MB`), replaced `TripleBufferSlot` with `LatestFrameSlot` (`-7.4 MB` dead frames), added lazy per-shader Metal PSOs + `LazyShaderEngine::release_device()` + sqrt Retina extent cap (`Lyrics ≤ 640×420`), lowered SQLite cache/mmap ceilings (`2 MiB` / `16 MiB`) + `store.shrink_memory()` + ephemeral GoogleVideo URL stripping on persistence, pruned caption tracks (`≤ 16`), tightened HTTP/2 & stream caches + `trim_idle_caches()`, and omitted RAM `encoded_bytes` when SSD thumbnail cache is active (Audio footprint `342.0 MB → 232.7 MB`, Cinema 1080p `240.2 MB → 198.6 MB`).

## [0.6.0] — 2026-12-07

### Added — 99% Native Rust YouTube Engine (Zero Python Bundled)
- **Zero-Python Slim All-in-One Bundles (`-42.6%` lighter):** Dropped bundled `yt-dlp` and `Python.framework` by default (`INCLUDE_YTDLP=0`), bundling **ONLY static `ffmpeg` + `ffprobe`** across macOS, Windows, and Linux — shrinking macOS `.app` from `190 MB → 109 MB` (`-81 MB`) and `.dmg` from `84.68 MiB → 48.58 MiB` (`-36.1 MiB`) with zero startup warnings and zero setup.
- **Multi-Client Pure-Rust InnerTube Stream Cascade (`342.5 ms` live playback):** Automatically cascades `ANDROID_VR` (`1.61.48`) → `IOS` (`20.10.4` + native live `hlsManifestUrl` support) → Authenticated `/player` (`ANDROID_VR` / `TVHTML5_SIMPLY_EMBEDDED_PLAYER` / `WEB` for private, age-gated, and members-only streams) in pure Rust — `37.8×` faster than `v0.4.0` without ever spawning Python.
- **100% Native Rust Parallel Offline Downloader:** Streams audio (and video concurrently via `tokio::join!`) + cover art using adaptive `2 MiB` HTTP `Range` chunks with live progress, speed, ETA, and instant `.part` cancellation, then muxes & tags (`M4A`, `OPUS`, `MP3`, `720p`–`4K` MP4) directly with bundled `ffmpeg`.
- **Pure-Rust Browser Cookie Reader (`zeflux-core::browser_cookies`):** Zero-new-dependency native SQLite & crypto reader (`PBKDF2-HMAC-SHA1`, `AES-128-CBC`, Chromium DB v24+ 32-byte host-hash stripping) reading Firefox across macOS/Windows/Linux and Chrome/Edge/Brave/Arc on macOS in `~30 ms` without `yt-dlp`.
- **Optional 1-Click SHA-256 `yt-dlp` Fallback (`Settings → Downloads`):** For edge-case streams, users can optionally install, update, or remove standalone `yt-dlp` right inside Settings with mandatory `SHA2-256SUMS` verification into `app_data/bin/`.
- **Sticky Headers (`~52px`), Dual-Scroll Playlists & Floating Back-to-Top (`↑`):** Pinned translucent headers across **Watch**, **Listen**, **Library**, and **Channel** (click title or active filter/tab to jump to top), floating `36×36` frosted-glass `↑` pill past `320px`, and true dual-pane independent scrolling in `Library → Playlists` with a collapsible `+ Import YouTube` bar.

### Performance — Massive RAM & Metal VRAM Optimization
- **-41% to -56% Physical Footprint & -69% to -72% Metal `IOAccelerator` VRAM:** Eliminated duplicate uncompressed `rgba_src: Arc<RgbaImage>` from RAM (replaced with 50× smaller compressed `encoded_bytes`), right-sized Retina card (`448×252`) & hero (`960×540`, max `6`) textures, tightened LRU caps (`56` thumbs / `128` avatars / `2` `large_circle`) with complete `window.drop_image` atlas eviction — slashing Watch+Listen+Library footprint from `540.8 MB` (`730.5 MB` peak) down to **`319.4 MB` (`322.9 MB` peak, `-55.8%`)**, Watch idle to **`288 MB` (`-46.7%`)**, live 1080p to **`324.6 MB` (`328.8 MB` peak)**, and Metal `IOAccelerator` VRAM from `190.8 MB` down to **`53.0 – 59.4 MB` (`-72.2%`)**.

### Fixed
- **Private & YouTube Music Playlist Loading:** Fixed 2026 `FEplaylist_aggregation` `lockupViewModel` playlist ID resolution (`watchEndpoint`/`browseEndpoint` priority over `contentId`), added authenticated `WEB_REMIX` (`music.youtube.com`) browse fallback + `musicPlaylistShelfRenderer` parsing, returned valid empty playlists cleanly, passed authenticated `--cookies` on optional `yt-dlp` fallback, and added user-friendly unavailable-playlist messaging.
- **Vietnamese `Library → Playlists` Overflow & Sticky Header Width:** Locked all 4 main scroll views and Sticky Headers strictly to `content_width` with proper flex hosts so tabs (`Nhạc đã thích`), toolbars, and detail panels never clip or collapse horizontally in EN or VI.
- **macOS DMG CI Resilience:** Wrapped `hdiutil create` in a 3-attempt retry loop with symlink-preserving `cp -RP` to eliminate transient Spotlight `Resource busy` build flakes.

## [0.5.1] — 2026-12-07

### Performance — Instant Playback & Whole-App Optimization
- **35× Faster Instant Song Playback (`12,957 ms → 371.7 ms` live click-to-`ffmpeg`):** Added a pure-Rust HTTP/2 InnerTube `ANDROID_VR` `/youtubei/v1/player` fast-path (`409.1 ms` cold resolve + `35.3 ms` `HTTP 206` audio probe, with automatic `yt-dlp` fallback for private, age-gated, and live HLS streams) plus a bounded 64-entry 30-min LRU stream cache (`expire=` freshness check), cancellation-safe in-flight deduplication, and automatic background **Next-Track Prefetch** (queue & Autoplay) cutting next-track resolution to **`0.14 – 0.81 ms`**.
- **28–42× Faster Bundled `yt-dlp` (`10,687 ms → 256.1 ms` warm / `374.6 ms` cold):** Switched all 3 OS packaging pipelines (macOS `.dmg`, Windows Inno Setup `.exe` & Portable `.zip`, Linux `.deb` & `.tar.gz`) from PyInstaller `--onefile` to official onedir builds (`yt-dlp` + `_internal/`, including repaired & `codesign --verify --deep --strict`-signed `_internal/Python.framework` on macOS).
- **Low-Latency Media Pipeline (`zeflux-media`):** Added remote HTTP low-latency `ffmpeg` flags (`-probesize 32768 -analyzeduration 0 -fflags +nobuffer+discardcorrupt` audio; `-probesize 131072 -analyzeduration 250000 -fflags nobuffer` video), eliminated blocking `ffprobe` on remote HTTP streams, replaced decoder status locks with lock-free `AtomicDecoderStatus`, added `Condvar`-driven zero-poll decoder/video supervisors, upgraded `FftWorker` to 2-slot double-buffered metrics, and reduced `TripleBufferSlot` write-lock hold to ~15 ns off-lock pointer swaps.
- **2.1–3.4× Faster Memory-Mapped SQLite & Cached Tool Resolution (`zeflux-core`):** Enabled `PRAGMA mmap_size = 64 MiB`, expanded compiled statement cache (`prepare_cached` × 64) cutting WAL writes to **`3.76 µs`** (`-52.4%`) and waveform roundtrips to **`3.58 µs`** (`-70.8%`), added `PRAGMA user_version` fast-open skipping redundant schema migrations on launch, and cached bundled tool directories via `OnceLock`.
- **Zero-Churn 120Hz Vector Rendering (`zeflux-gpu`):** Replaced per-frame `Pulse` trig & `powf` calls with `OnceLock` unit-circle/envelope LUTs and 16-sector batched `PathBuilder`s, hoisted invariant math out of the Waveform scrubber loop, and moved the 91-point Catmull-Rom EQ spline to zero-alloc stack storage (`Orb 128.2`, `Silk 235.4`, `Aurora 145.5`, `Lyrics 479.6 FPS` at `1600×900` Retina).
- **Shared HTTP/2 Pool, Bounded SSD Thumbnail Cache & Adaptive `120Hz / 24Hz / 0Hz` Cadence (`zeflux-yt`, `zeflux-ui`):** Shared one process-wide TLS 1.3 / HTTP/2 `reqwest::Client` (`tcp_nodelay`, `gzip`, `90s` keep-alive) with bounded metadata micro-caches (Details, SponsorBlock, Lyrics), added an async `48 MiB` / `400`-file SSD thumbnail cache (`cache/thumbs/`, `0o700`) with `16 ms` coalesced UI repaints, and stepped browse-while-playing cadence down to `24Hz` (`6.5% – 7.0%` CPU, `150.0 MiB` RSS) while parking at `0 Hz` when idle (`1.04%` avg CPU, `130.0 MiB` avg RSS).

## [0.5.0] — 2026-12-07

### Added
- **SHA-256 Verified In-App Auto-Updater:** Silent startup update check (configurable in Settings `⌘,` → *Updates*), frosted-Ember Top Bar pill (`↑ vX.Y.Z` / live `%`), smoked-glass Update Modal with scrollable release notes and `Skip This Version`, mandatory pure-Rust FIPS 180-4 `SHA-256` verification against `SHA256SUMS.txt` over trusted GitHub HTTPS hosts, and atomic install & relaunch on macOS (`.app`), Windows (Inno Setup), and Linux (user tarball / `.deb`).
- **YouTube Playlist Import & 1-Click Re-Sync (`Library → Playlists`):** Fast InnerTube playlist fetcher (`200 tracks/page` + `Load More` pagination + `yt-dlp` fallback) accepting YouTube / YouTube Music URLs and bare IDs, 2-section sidebar (`Local Playlists` + `YouTube Playlists` with 2026 `lockupViewModel` support), unified header actions (`Play All`, `Shuffle`, `Add to Queue`, `Download All`, `Save to App` / `Re-sync` with order-preserving deduplication), and idempotent SQLite migration.
- **Server-Backed Watch Filters (`All · Music · Live · Long`):** Dedicated InnerTube filter feeds with per-tab caching and infinite scroll, accurate live/music badge & duration parsing, and localized EN/VI empty states with `Refresh`, `Show All`, and `Re-sign in` actions.
- **1-Click `Paste Cookie / cURL` Sign-In:** Instant clipboard sign-in supporting Netscape `cookies.txt`, raw `Cookie:` headers, and DevTools `Copy as cURL` (Bash & Windows CMD `^`-escaped) to bypass Windows Chrome SQLite file locks and Chrome 127+ App-Bound Encryption.

### Fixed
- **Expired-Session Watch Feed Recovery:** Automatically follows lazy continuation hops and falls back cleanly to live anonymous Watch discovery when expired cookies return empty HTTP 200 shells — preventing empty `All` feeds.
- **Windows & Linux Sign-In Experience:** Gated `Safari` strictly to macOS, prioritized `Firefox` first on Windows with actionable `yt-dlp#7271` / DPAPI guidance, and updated non-macOS storage copy to reference the encrypted local vault.
- **On-Video `CC` Subtitle Pill Width:** Removed `.line_clamp(2)` intrinsic-width collapse on centered GPUI caption pills so on-video subtitles render wide (`max 680px`), crisp, and legible over bright scenes.
- **Linux Process-Group Reaping (`util-linux`):** Passed `/bin/kill -s KILL -- -<pid>` on POSIX systems so GNU `util-linux` reliably terminates nested subprocess trees on Linux.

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
