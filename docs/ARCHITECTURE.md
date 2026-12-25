# Zeflux — Đặc tả Kiến trúc Hệ thống GPUI Rust, Media Pipeline, Real-Time FFT & GPU Shader

> **Tài liệu kỹ thuật gốc (Authoritative Systems Architecture Specification)**  
> **Nền tảng mục tiêu:** macOS-First Native Desktop (Apple Silicon `arm64` / Intel `x86_64`, ProMotion 120Hz Metal), thiết kế ranh giới trait sạch để mở rộng sang Linux (Vulkan/VAAPI) và Windows (D3D11/D3D12).  
> **UI Framework:** `gpui` (Zed Industries GPU-accelerated Rust UI framework) + Offscreen `wgpu` / Metal Custom Shader Pipeline.  
> **Đồng bộ tuyệt đối với:** [`DESIGN.md`](../DESIGN.md) (Dual-Atmosphere `Editorial Light` ↔ `Obsidian Cinema`, 5 hệ thống visual audio-reactive GPU, 6 tính năng desktop chuyên sâu).  
> **Lưu ý:** Đây là đặc tả ban đầu. Các cảnh `Silk` và `Contour` mô tả bên dưới không còn trong app; danh sách hiện hành (`Orb`, `Ridge`, `Aurora`, `Pulse`, `Lyrics`, `Grille`) nằm trong [`DESIGN.md`](../DESIGN.md).

---

## Mục lục

1. [Nguyên lý Kiến trúc & Bố cục Cargo Multi-Crate Workspace](#1-nguyên-lý-kiến-trúc--bố-cục-cargo-multi-crate-workspace)
2. [Sơ đồ Kiến trúc Hệ thống (Media, Threading & State Machine)](#2-sơ-đồ-kiến-trúc-hệ-thống-media-threading--state-machine)
3. [macOS-First Native GPUI Bridge & Cross-Platform Trait Boundaries](#3-macos-first-native-gpui-bridge--cross-platform-trait-boundaries)
4. [Audio DSP & Real-Time FFT Engine (`zeflux-dsp`)](#4-audio-dsp--real-time-fft-engine-zeflux-dsp)
5. [Kiến trúc GPU Shader & Hợp đồng Uniform (`AudioFrameUniforms` Rust + WGSL)](#5-kiến-trúc-gpu-shader--hợp-đồng-uniform-audioframeuniforms-rust--wgsl)
6. [Hybrid Local-First YouTube & Metadata Engine (`zeflux-yt` + `zeflux-store`)](#6-hybrid-local-first-youtube--metadata-engine-zeflux-yt--zeflux-store)
7. [Chiến lược Tối ưu RAM, CPU, GPU & Pin (So với Browser/Electron)](#7-chiến-lược-tối-ưu-ram-cpu-gpu--pin-so-với-browserelectron)
8. [Lộ trình Triển khai 5 Giai đoạn (Phased Implementation Roadmap)](#8-lộ-trình-triển-khai-5-giai-đoạn-phased-implementation-roadmap)

---

## 1. Nguyên lý Kiến trúc & Bố cục Cargo Multi-Crate Workspace

### 1.1 Bốn Nguyên lý Cốt lõi (Architectural Invariants)

1. **Zero-Copy GPU Media Path:** Khung hình video giải mã phần cứng (`AV_PIX_FMT_VIDEOTOOLBOX` → `CVPixelBuffer`) và texture visualizer custom (`wgpu` / Metal offscreen `IOSurface` → `CVPixelBuffer`) được đưa thẳng vào trình tổng hợp Metal của GPUI thông qua `gpui::surface()` mà **tuyệt đối không có thao tác sao chép pixel qua CPU (0 CPU readback)**.
2. **Hard Real-Time Audio Safety Boundary:** Luồng callback của `cpal` (CoreAudio I/O Proc) tuân thủ kỷ luật âm thanh thời gian thực nghiêm ngặt: **không cấp phát heap (`malloc`/`Vec`/`String`), không khóa `Mutex`/`RwLock`, không gọi syscall/I/O, không panic**. Mọi giao tiếp đều qua hàng đợi lock-free SPSC (`ringbuf`) và cấu trúc trạng thái nguyên tử (`Atomic*` / triple-buffer).
3. **Continuous Dual-Atmosphere Interpolation:** Chuyển đổi giữa **Editorial Light** (`#fdfcfc`, `#f5f3f1`, `#ebe8e4`, `#000000`) và **Obsidian Cinema** (`#0b0a09`, `#141311`, `#1e1c19`, `#f7f5f2`) được điều khiển bởi biến liên tục `atmosphere_t: f32 ∈ [0.0, 1.0]` trong `520ms` (`cubic-bezier(0.22, 1, 0.36, 1)`), đồng bộ trên cả GPUI `ZefluxPalette` lẫn `AudioFrameUniforms` của GPU shader. Màu sắc điểm sáng (`#0447ff`, `#ff4704`, `#ff3d8b`) được tách biệt ở mức kiểu dữ liệu để **không bao giờ rò rỉ vào chrome UI**.
4. **Adaptive Thermal & Power Discipline:** Mọi vòng lặp render GPU tuân theo `EcoRenderPolicy` (`120fps` khi focus & cắm nguồn → `60fps` khi dùng pin → `30fps` khi ở nền/Low Power Mode → `0fps` khi thu nhỏ, bị che khuất hoặc tạm dừng nhạc).

### 1.2 Cấu trúc Workspace 9 Crates

```text
zeflux/
├── Cargo.toml                  # Workspace manifest, resolver = "2", shared dependencies
├── rust-toolchain.toml         # Pinned stable toolchain + clippy/rustfmt
├── crates/
│   ├── zeflux-theme/           # [Tier 0] Dual-Atmosphere tokens, lerp_palette, spring/optics physics
│   ├── zeflux-dsp/             # [Tier 0] RT-safe DSP graph, 10-band EQ, LUFS, Ambient synth, 2048-pt FFT
│   ├── zeflux-os/              # [Tier 0] Cross-platform traits + macOS objc2/Metal/IOSurface/MediaPlayer
│   ├── zeflux-store/           # [Tier 0] SQLite WAL + FTS5 schema, repositories, waveform/offline cache DB
│   ├── zeflux-yt/              # [Tier 1] Direct InnerTube API + yt-dlp fallback, SponsorBlock, LRCLIB
│   ├── zeflux-gpu/             # [Tier 2] wgpu/Metal offscreen IOSurface engine, 5 WGSL shader pipelines
│   ├── zeflux-media/           # [Tier 2] FFmpeg VideoToolbox + Symphonia local fast-path, A/V clock, Morph
│   ├── zeflux-ui/              # [Tier 3] GPUI views, gpui::surface(), gpui::canvas Waveform & EQ, Inspector
│   └── zeflux-app/             # [Tier 4] Binary entry point, GPUI Application, Window/MenuBar/PiP orchestration
└── assets/
    ├── fonts/                  # Waldenburg/Plus Jakarta Sans 300, Inter 400/500, Geist Mono 400
    ├── textures/               # Precomputed 64x64 tileable Void-and-Cluster Blue-Noise texture
    └── shaders/                # WGSL sources (embedded via include_str! in release, hot-reload in dev)
```

### 1.3 Ma trận Trách nhiệm & Crate Phụ thuộc (Zero-Cycle DAG)

| Crate | Tầng DAG | Phụ thuộc Nội bộ | Thư viện Chính (External Crates) | Trách nhiệm Cốt lõi & Ràng buộc |
|---|---|---|---|---|
| `zeflux-theme` | Tier 0 | *(không)* | `gpui` (types), `serde` | Định nghĩa `Atmosphere`, `ZefluxPalette`, `lerp_palette(t)`, tách riêng `VisualSparks` (`#0447ff`, `#ff4704`, `#ff3d8b`), hằng số spring (`spring_snappy`, `spring_morph`, `optics_atmosphere`), thang chữ đa ngôn ngữ hỗ trợ dấu tiếng Việt. |
| `zeflux-dsp` | Tier 0 | *(không)* | `cpal`, `rustfft`, `realfft`, `ringbuf`, `ebur128`, `rubato`, `bytemuck` | Toàn bộ đồ thị xử lý PCM thời gian thực (RT-safe): 10-Band Parametric Biquad EQ, Spatial M/S Width, EBU R128 LUFS + True-Peak Limiter, Crossfade/Gapless Mixer, Procedural Ambient Soundscape (Vinyl/Rain/Brown), Sleep Timer Fade, SPSC PCM Tap và bộ phân tích 2048-pt FFT → 64 Bark bands + Beat Onset. |
| `zeflux-os` | Tier 0 | *(không)* | `objc2`, `objc2-foundation`, `objc2-app-kit`, `objc2-media-player`, `core-video`, `core-foundation`, `io-surface`, `metal`, `security-framework` | Định nghĩa các trait đa nền tảng (`VideoSurfaceBridge`, `VisualizerSurfaceBridge`, `OsMediaBridge`, `EcoPowerMonitor`) và bản triển khai native macOS: `CVPixelBuffer`/`IOSurface`, `MPRemoteCommandCenter`, `MPNowPlayingInfoCenter`, `NSStatusItem`, `NSPanel` PiP, `NSHapticFeedbackManager`, theo dõi `thermalState` & pin, lưu cookie vào Keychain. |
| `zeflux-store` | Tier 0 | *(không)* | `rusqlite` (`bundled`, `fts5`) *(hoặc `sqlx` sqlite)*, `serde`, `serde_json`, `zstd`, `uuid`, `chrono` | Cơ sở dữ liệu local-first SQLite (chế độ WAL), migration versioned, full-text search FTS5 cho Command Palette `Cmd+K` (<5ms), lưu trữ Subscriptions, Playlists, History, Waveform Peak Pyramid BLOBs, SponsorBlock/Lyrics cache, DSP presets và sổ cái Offline Smart Cache. Chọn `rusqlite` (`bundled` SQLite 3.46+) kết hợp dedicated DB actor nhằm loại bỏ chi phí runtime async cho truy vấn cục bộ cực nhanh (`<0.2ms`), dễ thay đổi sang `sqlx` nếu cần compile-time SQL check. |
| `zeflux-yt` | Tier 1 | `zeflux-store` | `tokio`, `reqwest` (`rustls-tls`, `http2`), `serde`, `sha2`, `regex`, `url` | Client InnerTube API trực tiếp + `yt-dlp` sidecar fallback có Circuit Breaker, chọn luồng thích ứng (AV1/VP9 + Opus 160k/AAC 256k), trích xuất SponsorBlock (privacy SHA-256 prefix), lấy synced lyrics từ LRCLIB, đồng bộ tùy chọn tài khoản/cookie, tải offline stream. |
| `zeflux-gpu` | Tier 2 | `zeflux-theme`, `zeflux-dsp`, `zeflux-os` | `wgpu`, `bytemuck`, `metal`, `io-surface`, `core-video`, `parking_lot` | Engine render offscreen 120fps trên `wgpu` (ép backend Metal trên macOS), quản lý triple-buffer `IOSurface` swapchain bọc `CVPixelBuffer`, đóng gói `AudioFrameUniforms`, vận hành compute pass 16×9 Ambient Cinema Aura, Blue-Noise Film Grain, và 4 shader sân khấu (Orb, Silk Ribbon, Bauhaus Contour, Lyrics Backdrop). |
| `zeflux-media` | Tier 2 | `zeflux-dsp`, `zeflux-os`, `zeflux-yt`, `zeflux-store` | `ffmpeg-next`, `symphonia`, `tokio`, `crossbeam-channel`, `notify` | Điều phối giải mã A/V thống nhất: FFmpeg `AV_PIX_FMT_VIDEOTOOLBOX` cho video/DASH, `symphonia` fast-path thuần Rust cho file nhạc lossless nội bộ (`FLAC`/`ALAC`/`WAV`/`MP3`), bộ đồng bộ Master Audio Clock, bộ điều khiển Seamless Video ↔ Audio Morph không ngắt mẫu âm thanh, trình phân tích Waveform Pyramid nền và watcher thư mục nhạc cục bộ. |
| `zeflux-ui` | Tier 3 | `zeflux-theme`, `zeflux-gpu`, `zeflux-media`, `zeflux-dsp`, `zeflux-yt`, `zeflux-store`, `zeflux-os` | `gpui`, `lucide-icons` / custom SVG paths | Toàn bộ giao diện GPUI: Custom Frameless Hardware-Grade App Bar (`52px`, `WindowDecorations::Client`, nút điều khiển monochrome-until-hover), Collapsible Editorial Rail (`224px`/`64px`), Watch Home, Listen Home, Library/Offline, Unified Stage (`gpui::surface()` video + visualizer + Kinetic Lyrics), Floating Playback Capsule (`68px`, `9999px`), 5-tab Right Inspector (`340px`), Command Palette (`Cmd+K`), Menu Bar Popover, PiP Mini-Player, và `gpui::canvas` cho Tactile Waveform Scrubber & 10-Band EQ curve. |
| `zeflux-app` | Tier 4 | Tất cả 8 crates trên | `gpui`, `tokio`, `tracing`, `tracing-subscriber`, `anyhow` | Binary entry point `zeflux`: khởi tạo Tokio multi-thread runtime song song GPUI `Application`, đăng ký global actions & keybindings (`M`, `V`, `L`, `I`, `P`, `Cmd+K`, `Space`), kết nối sự kiện OS (media keys, menu bar, thermal throttling), graceful shutdown & flush SQLite WAL. |

### 1.4 Sơ đồ Phụ thuộc Workspace (Dependency DAG — Zero Cycles)

```mermaid
flowchart TD
    APP["zeflux-app (Binary Orchestrator)"]
    UI["zeflux-ui (GPUI Views + Canvas)"]
    GPU["zeflux-gpu (wgpu/Metal Shaders)"]
    MEDIA["zeflux-media (FFmpeg VT + Symphonia)"]
    YT["zeflux-yt (InnerTube + yt-dlp + LRCLIB)"]
    THEME["zeflux-theme (Dual-Atmosphere Tokens)"]
    DSP["zeflux-dsp (RT Audio + 2048-pt FFT)"]
    OS["zeflux-os (Native macOS Bridges)"]
    STORE["zeflux-store (SQLite WAL + FTS5)"]

    APP --> UI
    APP --> GPU
    APP --> MEDIA
    APP --> YT
    APP --> THEME
    APP --> DSP
    APP --> OS
    APP --> STORE

    UI --> THEME
    UI --> GPU
    UI --> MEDIA
    UI --> DSP
    UI --> YT
    UI --> STORE
    UI --> OS

    GPU --> THEME
    GPU --> DSP
    GPU --> OS

    MEDIA --> DSP
    MEDIA --> OS
    MEDIA --> YT
    MEDIA --> STORE

    YT --> STORE
```

> **Kiểm chứng DAG:** Đồ thị có thứ tự topo nghiêm ngặt `Tier 4 → Tier 3 → Tier 2 → Tier 1 → Tier 0`. Không có cạnh ngược và không có phụ thuộc vòng; mỗi crate tầng 0 (`zeflux-theme`, `zeflux-dsp`, `zeflux-os`, `zeflux-store`) đều biên dịch và chạy unit test độc lập không cần khởi tạo GPUI window.

---

## 2. Sơ đồ Kiến trúc Hệ thống (Media, Threading & State Machine)

### 2.1 End-to-End Media, Real-Time FFT & Dual GPU Surface Pipeline

Sơ đồ dưới đây mô tả đường đi hoàn chỉnh của dữ liệu từ nguồn mạng/ổ đĩa đến khung hình 120Hz trên màn hình ProMotion, đảm bảo hai đường **zero-copy GPU surface** song song:

```mermaid
flowchart LR
    subgraph SRC["Sources and Metadata"]
        YT["zeflux-yt (InnerTube / yt-dlp)"]
        LOCAL["Local Media and Offline Cache"]
        META["SponsorBlock and LRCLIB"]
    end

    subgraph MEDIA["zeflux-media (Demux and Decode)"]
        DEMUX["Adaptive Demuxer (DASH / Symphonia)"]
        VDEC["FFmpeg VideoToolbox (AV_PIX_FMT_VIDEOTOOLBOX)"]
        ADEC["Audio Decoder (Opus / AAC / FLAC to f32 PCM)"]
        PEAK["Background Waveform Pyramid Analyzer"]
    end

    subgraph AUDIO["zeflux-dsp (Lock-Free Audio and FFT)"]
        GRAPH["RT DSP Graph (10-Band EQ / LUFS / Ambient / Crossfade)"]
        CPAL["cpal CoreAudio Output (48kHz / 256 frames)"]
        TAP["Lock-Free SPSC PCM Tap (ringbuf)"]
        FFT["2048-pt Hann rustfft (64 Bark + Beat Onset)"]
    end

    subgraph GPU["zeflux-gpu (Offscreen wgpu / Metal)"]
        AURA["Compute Pass (16x9 Perimeter Aura + EMA)"]
        SHADER["Fragment Pipelines (Orb / Silk / Contour / Grain)"]
        SWAP["Triple-Buffer IOSurface to CVPixelBuffer"]
    end

    subgraph GPUI["zeflux-ui (GPUI 120Hz Metal Compositor)"]
        VSURF["gpui::surface (Video CVPixelBuffer)"]
        VIZSURF["gpui::surface (Visualizer CVPixelBuffer)"]
        CANVAS["gpui::canvas (Tactile Waveform + EQ Curve)"]
        CHROME["Dual-Atmosphere Chrome + Kinetic Lyrics"]
        COMP["Metal CAMetalLayer (120Hz ProMotion)"]
    end

    YT --> DEMUX
    LOCAL --> DEMUX
    META --> CHROME

    DEMUX --> VDEC
    DEMUX --> ADEC
    ADEC --> PEAK
    PEAK --> CANVAS

    VDEC -->|"Zero-Copy CVPixelBuffer"| VSURF
    VDEC -->|"Shared Retained Ref"| AURA

    ADEC -->|"Lock-Free SPSC PCM"| GRAPH
    GRAPH --> CPAL
    GRAPH --> TAP
    TAP --> FFT
    FFT -->|"Atomic AudioFrameUniforms"| SHADER
    FFT -->|"RMS and Beat Pulse"| CANVAS
    FFT -->|"Vocal RMS"| CHROME

    AURA --> SHADER
    SHADER --> SWAP
    SWAP -->|"Zero-Copy CVPixelBuffer"| VIZSURF

    VSURF --> COMP
    VIZSURF --> COMP
    CANVAS --> COMP
    CHROME --> COMP
```

### 2.2 Threading & Real-Time Lock-Free Audio Boundary

Toàn bộ Zeflux phân tách cứng thành **6 miền thực thi (Execution Domains)** để đảm bảo luồng âm thanh không bao giờ bị nghẽn (zero xruns/glitches) và luồng UI GPUI giữ vững khung thời gian `< 8.33ms` ở `120Hz`:

```mermaid
flowchart TD
    subgraph T1["Domain 1: GPUI Main UI Thread (120Hz CVDisplayLink)"]
        UI_LOOP["Layout, Input, Spring Physics, atmosphere_t Lerp, gpui::canvas"]
    end

    subgraph T2["Domain 2: Tokio Async I/O Runtime (Multi-Thread Pool)"]
        IO_NET["InnerTube HTTP/2, yt-dlp Sidecar, SponsorBlock, LRCLIB, SQLite Async"]
    end

    subgraph T3["Domain 3: Media Demux and VideoToolbox Decode Thread"]
        V_LOOP["FFmpeg Packet Read, VideoToolbox HW Decode, A/V PTS Pacing"]
    end

    subgraph T4["Domain 4: Real-Time cpal CoreAudio Thread (Mach RT Priority)"]
        RT_CB["ZERO MALLOC / ZERO MUTEX: Pop PCM -> Biquad EQ -> LUFS -> Ambient -> DAC"]
    end

    subgraph T5["Domain 5: Real-Time FFT Analysis Worker (High Priority)"]
        FFT_LOOP["Drain SPSC Tap (256-sample hop) -> 2048-pt rustfft -> Beat/Bark Snapshot"]
    end

    subgraph T6["Domain 6: GPU Visualizer Render Thread (wgpu / Metal)"]
        GPU_LOOP["Encode Aura Compute + WGSL Visualizer -> Signal MTLSharedEvent -> Swap IOSurface"]
    end

    IO_NET -->|"crossbeam bounded channel (StreamManifest / Packets)"| V_LOOP
    IO_NET -->|"AsyncApp cx.update (UI State / Lyrics / Feed)"| UI_LOOP
    V_LOOP -->|"SPSC HeapRb f32 PCM (Decoded Audio)"| RT_CB
    V_LOOP -->|"Atomic Triple-Buffer (RetainedCVPixelBuffer)"| UI_LOOP
    V_LOOP -->|"Shared Retained Ref (Video Texture)"| GPU_LOOP
    UI_LOOP -->|"SPSC HeapRb (DspCommand: EQ / Gain / Seek / Ambient)"| RT_CB
    RT_CB -->|"AtomicU64 (Master Audio Sample Clock)"| V_LOOP
    RT_CB -->|"AtomicU64 (Master Audio Sample Clock)"| UI_LOOP
    RT_CB -->|"Lock-Free SPSC HeapRb f32 (Post-EQ PCM Tap)"| FFT_LOOP
    FFT_LOOP -->|"Atomic Triple-Buffer (AudioFrameUniforms)"| GPU_LOOP
    FFT_LOOP -->|"Atomic Triple-Buffer (UiAudioMetrics)"| UI_LOOP
    GPU_LOOP -->|"Atomic Mailbox Slot (Visualizer CVPixelBuffer)"| UI_LOOP
```

#### Bảng Quy ước Đồng bộ & Ngân sách Độ trễ theo Luồng

| Luồng / Miền | Mức ưu tiên OS | Cơ chế Nhận Dữ liệu | Cơ chế Gửi Dữ liệu | Quy tắc An toàn Cứng |
|---|---|---|---|---|
| **GPUI UI Thread** | macOS Main Thread (QoS `UserInteractive`) | `AsyncApp` wakeup, Atomic Triple-Buffer (Metrics + Surfaces) | SPSC `DspCommand`, `crossbeam` Media Commands | Không thực hiện disk/network I/O hay FFT; mỗi frame `< 4ms` CPU để đạt 120Hz mượt. |
| **cpal Audio Callback** | CoreAudio Real-Time Workgroup (`AUDIO_TIME_CONSTRAINT`) | SPSC `ringbuf` PCM vào + SPSC `DspCommand` | SPSC `ringbuf` PCM tap + `AtomicU64` sample clock | **Tuyệt đối cấm** `Box`/`Vec`/`Mutex`/`RwLock`/file/log. Mọi hệ số EQ được tính sẵn hoặc làm mượt bằng 1-pole filter trên stack. |
| **FFT Analysis Worker** | High Priority (`QoS UserInitiated`) | Event-driven wake (hoặc park 2ms) trên SPSC PCM tap | Triple-buffer `AudioFrameUniforms` + `UiAudioMetrics` | Pre-allocate toàn bộ buffer 2048-pt & `rustfft` scratch buffer 1 lần lúc khởi tạo; thực thi `< 0.18ms`. |
| **VideoToolbox Decode** | Normal/High (`QoS UserInitiated`) | Bounded packet channel (`cap = 64`) | Atomic slot `RetainedCVPixelBuffer` | Giải phóng (detach) decoder khi chuyển sang Audio Studio; giữ nguyên buffer audio. |
| **GPU Visualizer Thread** | High (`QoS UserInitiated`) | Triple-buffer `AudioFrameUniforms` + `EcoRenderPolicy` | Atomic mailbox slot `IOSurface`-backed `CVPixelBuffer` | Tự ngủ hoàn toàn (`Condvar::wait`) khi `EcoRenderPolicy::Suspended0Fps`. |

### 2.3 State Machine: Dual-Atmosphere (`atmosphere_t`) & Seamless Video ↔ Audio Morph

#### 2.3.1 Trạng thái Dual-Atmosphere & Stage Morph

```mermaid
stateDiagram-v2
    [*] --> EditorialBrowse

    state EditorialBrowse {
        [*] --> WatchHome
        WatchHome --> ListenHome : Switch Rail Tab
        ListenHome --> LibraryOffline : Switch Rail Tab
        LibraryOffline --> WatchHome : Switch Rail Tab
    }

    state UnifiedStage {
        [*] --> CinemaVideo
        CinemaVideo --> AudioStudioObsidian : Hotkey M (Morph to Audio)
        AudioStudioObsidian --> CinemaVideo : Hotkey M (Morph to Video)
        AudioStudioObsidian --> AudioStudioLight : Hotkey L (Light Override)
        AudioStudioLight --> AudioStudioObsidian : Hotkey L (Cinema Override)
        AudioStudioLight --> CinemaVideo : Hotkey M (Auto Cinema Exposure)
    }

    EditorialBrowse --> UnifiedStage : Open Video or Visualizer (atmosphere_t 0.0 to 1.0 in 520ms)
    UnifiedStage --> EditorialBrowse : Minimize to Capsule (atmosphere_t to 0.0 in 520ms)
```

#### 2.3.2 Trình tự Chuyển đổi Không Ngắt Âm thanh (Sample-Accurate Video ↔ Audio Morph)

Một trong những điểm đặc trưng của Zeflux là phím tắt `M` chuyển đổi tức thì giữa **Cinema Video** và **Audio Studio** (hoặc ngược lại) mà **không hề có tiếng tách (click/pop), không re-buffer âm thanh và không lệch nhịp dù chỉ 1 sample**.

Kiến trúc tách biệt hai luồng DASH ngay từ đầu (`audio_stream`: Opus 160k / AAC 256k sống bền bỉ suốt thời lượng bài; `video_stream`: AV1/VP9 4K60 là luồng phụ có thể gắn/gỡ động theo Master Audio Clock):

```mermaid
sequenceDiagram
    participant User as User (Hotkey M)
    participant UI as zeflux-ui (GPUI Stage)
    participant Media as zeflux-media (MorphController)
    participant VDec as VideoToolbox Decoder
    participant Audio as cpal RT Audio Clock
    participant GPU as zeflux-gpu (Visualizer)

    Note over Audio: Audio stream runs continuously (sample_clock = T0)

    User->>UI: Press M (Cinema Video to Audio Studio)
    UI->>UI: Start spring_morph (stiffness 240, damping 28, morph_t 0.0 to 1.0)
    UI->>Media: MorphCommand::DetachVideoKeepAudio
    Media->>VDec: Pause fetch and keep last frame cached 5s before draining
    UI->>GPU: Enable active Visualizer Mode (Orb / Silk / Contour / Lyrics)
    Note over Audio: Zero interruption - cpal callback reads unbroken PCM ringbuf
    GPU-->>UI: 120fps IOSurface frames crossfade in via morph_t
    Media->>VDec: After 5s grace window release VideoToolbox session and stop video HTTP range requests

    User->>UI: Press M (Audio Studio to Cinema Video)
    UI->>UI: Start spring_morph (morph_t 1.0 to 0.0) and optics_atmosphere (atmosphere_t to 1.0)
    UI->>Media: MorphCommand::AttachVideoAtAudioClock
    Media->>Audio: Read AtomicU64 master_sample_clock to target_pts_us
    Media->>VDec: Seek video DASH range to nearest keyframe at or before target_pts_us
    VDec->>VDec: Fast-forward HW decode silently until frame.pts reaches target_pts_us
    VDec-->>UI: Emit exact synced CVPixelBuffer at target_pts_us
    UI->>GPU: Switch stage shader to Ambient Cinema Aura and Reactive Grain
```

> **Cơ chế Grace Window 5 giây:** Khi người dùng bấm `M` từ Video sang Audio Studio, decoder video tạm ngừng tải segment mới nhưng giữ kết nối VideoToolbox ở trạng thái ngủ trong `5s` đề phòng người dùng bấm `M` quay lại ngay (phục hồi tức thì trong `< 16ms`). Sau `5s`, phiên VideoToolbox và băng thông tải video được giải phóng hoàn toàn, giúp tiết kiệm ~70–85% băng thông mạng và năng lượng GPU trong khi vẫn phát luồng âm thanh chất lượng cao liên tục.

---

## 3. macOS-First Native GPUI Bridge & Cross-Platform Trait Boundaries

Crate `zeflux-os` định nghĩa các trait bất biến nền tảng để `zeflux-media`, `zeflux-gpu`, và `zeflux-ui` không bao giờ gọi trực tiếp API Objective-C/Metal thô rải rác trong codebase.

### 3.1 `VideoSurfaceBridge` — Zero-Copy VideoToolbox → `gpui::surface()`

Trên macOS, FFmpeg giải mã H.264 / HEVC / VP9 / AV1 (trên Apple Silicon M3/M4+) bằng phần cứng VideoToolbox và xuất ra `AVFrame` có định dạng `AV_PIX_FMT_VIDEOTOOLBOX`, trong đó `frame->data[3]` chính là con trỏ `CVPixelBufferRef` nằm trực tiếp trong bộ nhớ thống nhất (Unified Memory / `IOSurface`).

GPUI hỗ trợ sẵn phần tử `gpui::surface(cv_pixel_buffer)` trên macOS: bên trong renderer Metal của GPUI, `CVPixelBuffer` được bọc bằng `CVMetalTextureCacheCreateTextureFromImage` để đọc trực tiếp các mặt phẳng NV12 (`Y` 8-bit + `CbCr` 8-bit) hoặc P010 (10-bit HDR) trong fragment shader của GPUI mà không sao chép CPU.

```rust
// crates/zeflux-os/src/video_bridge.rs

use std::sync::Arc;

/// Handle bất biến nền tảng đại diện cho một khung hình video đã giải mã nằm trên GPU.
#[derive(Clone)]
pub enum NativeVideoFrame {
    #[cfg(target_os = "macos")]
    MacOs(RetainedCVPixelBuffer),
    #[cfg(target_os = "linux")]
    LinuxDmaBuf(DmaBufHandle),
    #[cfg(target_os = "windows")]
    WindowsD3D11(D3D11SharedHandle),
}

pub struct VideoFramePacket {
    pub frame: NativeVideoFrame,
    pub pts_us: i64,
    pub duration_us: i64,
    pub width: u32,
    pub height: u32,
    pub is_hdr10: bool,
}

/// Trait cầu nối đưa khung hình video từ bộ giải mã phần cứng sang GPU UI surface.
pub trait VideoSurfaceBridge: Send + Sync {
    /// Trích xuất handle zero-copy từ frame phần cứng của FFmpeg.
    /// # Safety
    /// `hw_surface_ptr` phải là `AVFrame->data[3]` hợp lệ ứng với backend hiện tại.
    unsafe fn import_ffmpeg_hw_frame(
        &self,
        hw_surface_ptr: *mut std::ffi::c_void,
    ) -> anyhow::Result<NativeVideoFrame>;

    /// Trả về kích thước (width, height) của pixel buffer.
    fn dimensions(&self, frame: &NativeVideoFrame) -> (u32, u32);
}

#[cfg(target_os = "macos")]
#[derive(Clone)]
pub struct RetainedCVPixelBuffer {
    inner: core_video::pixel_buffer::CVPixelBuffer,
}

// SAFETY: CVPixelBuffer (IOSurface-backed) là immutable sau khi VideoToolbox hoàn tất decode;
// CFRetain/CFRelease là thread-safe trên CoreFoundation.
#[cfg(target_os = "macos")]
unsafe impl Send for RetainedCVPixelBuffer {}
#[cfg(target_os = "macos")]
unsafe impl Sync for RetainedCVPixelBuffer {}

#[cfg(target_os = "macos")]
impl RetainedCVPixelBuffer {
    /// Chuyển sang đối tượng `CVImageBuffer` tương thích trực tiếp với `gpui::surface(...)`.
    pub fn as_gpui_image_buffer(&self) -> core_video::image_buffer::CVImageBuffer {
        self.inner.clone().into()
    }

    /// Lấy IOSurface gốc để bind thẳng vào `wgpu`/Metal compute pass trích xuất Ambient Cinema Aura.
    pub fn io_surface(&self) -> Option<io_surface::IOSurface> {
        self.inner.get_io_surface()
    }
}
```

#### Lộ trình Triển khai Đa Nền tảng cho `VideoSurfaceBridge`

| Nền tảng | Hardware Decoder FFmpeg | Handle Zero-Copy | Đích Hiển thị GPUI |
|---|---|---|---|
| **macOS (Primary)** | `AV_HWDEVICE_TYPE_VIDEOTOOLBOX` (`AV_PIX_FMT_VIDEOTOOLBOX`) | `CVPixelBuffer` (`IOSurface` NV12 / P010) | `gpui::surface(CVImageBuffer)` → `CVMetalTextureCache` |
| **Linux (Future)** | `AV_HWDEVICE_TYPE_VAAPI` (`AV_PIX_FMT_VAAPI`) | `VADRMPRIMESurfaceDescriptor` → `DMABUF fd` | GPUI Blade/Vulkan `VK_EXT_external_memory_dma_buf` |
| **Windows (Future)** | `AV_HWDEVICE_TYPE_D3D11VA` (`AV_PIX_FMT_D3D11`) | `ID3D11Texture2D` → Shared NT `HANDLE` | GPUI DirectX 11/12 surface texture import |

### 3.2 `VisualizerSurfaceBridge` — Offscreen `wgpu`/Metal `IOSurface` 120fps → `gpui::surface()` + `gpui::canvas`

#### Tại sao cần Offscreen `IOSurface` Swapchain?

GPUI quản lý trọn vẹn `CAMetalLayer` của cửa sổ và chỉ lộ ra tập primitive dựng sẵn (`quad`, `path`, `text`, `surface`) để tối ưu batching 120Hz. Để chạy các custom fragment/compute shader WGSL phức tạp (3D Simplex Raymarched Orb, Silk Harmonic Ribbon persistence, Bauhaus Iso-Contour, Ambient Cinema Aura) mà vẫn được GPUI **bo góc `24px`, cắt clip, xếp lớp bên dưới Floating Playback Capsule mờ kính và dưới lớp chữ Kinetic Lyrics sắc nét**, Zeflux sử dụng **Triple-Buffered `IOSurface` Mailbox Swapchain**:

1. **Khởi tạo 3 slot bề mặt (`N = 3`)** trong `zeflux-gpu` mỗi khi viewport sân khấu thay đổi kích thước (có debounce `16ms` và làm tròn theo Retina scale factor `2.0x` × `eco_scale`):
   - Cấp phát `IOSurface` với định dạng `kCVPixelFormatType_32BGRA` (`IOSurfacePixelFormat = 'BGRA'`, 8-bit sRGB/unorm hoặc `RGBA16Float` cho HDR pass trước tone-mapping).
   - Tạo `MTLTexture` gắn trực tiếp vào `IOSurface` qua `MTLDevice::newTextureWithDescriptor:iosurface:plane:0` và bọc vào `wgpu::Texture` thông qua `wgpu::hal::api::Metal::texture_from_raw(...)`.
   - Bọc cùng `IOSurface` đó thành `CVPixelBuffer` qua `CVPixelBufferCreateWithIOSurface(...)`.
2. **Vòng lặp render 120Hz (không chặn UI Thread):**
   - Luồng `zeflux-gpu` chọn slot rảnh tiếp theo (`back_idx`), encode các pass WGSL vào `wgpu::Queue`, submit command buffer lên Metal GPU.
   - Đăng ký completion callback (hoặc `MTLSharedEvent` signal); khi GPU hoàn tất rasterization slot `back_idx`, chỉ số `ready_slot: AtomicUsize` được cập nhật nguyên tử (`Release`) và đánh thức GPUI qua `cx.notify()` (nếu cửa sổ đang active).
   - Luồng GPUI đọc `ready_slot.load(Acquire)`, lấy `RetainedCVPixelBuffer` tương ứng và truyền vào `gpui::surface(buf).size_full().rounded(px(24.0))`.
3. **Kết hợp lai với `gpui::canvas` cho đồ họa vector siêu sắc nét:**
   - **Tactile Waveform Scrubber** (trong Floating Capsule, Stage Bar và Menu Bar Popover) và **Đường cong 10-Band Parametric EQ** (trong Right Inspector) được vẽ trực tiếp bằng `gpui::canvas` sử dụng `paint_quad` / `PathBuilder` của GPUI. Cách làm này tránh mờ chữ/nét do scale texture, đạt độ sắc nét `0.5px` Retina thật và có thời gian vẽ `< 0.35ms`.

```rust
// crates/zeflux-os/src/visualizer_bridge.rs

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceExtent {
    pub width: u32,
    pub height: u32,
    pub scale_factor_x100: u32, // e.g., 200 for Retina 2.0x
}

pub trait VisualizerSurfaceBridge: Send + Sync {
    /// Tạo lại triple-buffer IOSurface/DMABUF/DXGI swapchain khi Stage resize hoặc đổi Eco scale.
    fn resize(&self, extent: SurfaceExtent) -> anyhow::Result<()>;

    /// Trả về slot texture mục tiêu để wgpu render khung hình kế tiếp (không block GPUI).
    fn acquire_back_slot(&self) -> Option<usize>;

    /// Đánh dấu slot đã render xong trên GPU để GPUI tiêu thụ ở frame CVDisplayLink kế tiếp.
    fn publish_ready_slot(&self, slot_idx: usize);

    /// Lấy khung hình mới nhất ở định dạng zero-copy cho `gpui::surface()`.
    fn latest_present_frame(&self) -> Option<NativeVideoFrame>;
}
```

### 3.3 `OsMediaBridge` & Native macOS Companions (`zeflux-os`)

```rust
// crates/zeflux-os/src/media_bridge.rs

#[derive(Clone, Debug)]
pub struct NowPlayingMetadata {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_sec: f64,
    pub elapsed_sec: f64,
    pub playback_rate: f32, // 0.0 khi pause, 1.0 khi play
    pub artwork_png: Option<Arc<[u8]>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteMediaCommand {
    Play,
    Pause,
    TogglePlayPause,
    NextTrack,
    PreviousTrack,
    SeekToSeconds(u64),
    SkipForward(u32),
    SkipBackward(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HapticDetent {
    /// Khớp nam châm khi kéo Tactile Waveform Scrubber chạm vạch Chapter
    ChapterMagneticSnap,
    /// Phản hồi nhẹ khi tự động bỏ qua đoạn SponsorBlock hoặc bấm M Morph
    ActionConfirm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EcoRenderPolicy {
    /// Cắm nguồn AC, nhiệt độ Nominal, cửa sổ đang focus: 120fps, dynamic shader 0.75x (75%) / Aura 0.50x
    Full120Fps { res_scale_pct: u8 },
    /// Dùng pin hoặc nhiệt độ Fair: 60fps, dynamic shader 0.65x (65%)
    Balanced60Fps { res_scale_pct: u8 },
    /// Ở nền, Low Power Mode, hoặc nhiệt độ Serious: 30fps, dynamic shader 0.50x (50%)
    Eco30Fps { res_scale_pct: u8 },
    /// Cửa sổ thu nhỏ/occluded/đổi Space hoặc âm thanh đang tạm dừng & hết idle decay: 0fps (0% GPU)
    Suspended0Fps,
}

pub trait OsMediaBridge: Send + Sync {
    fn register_remote_commands(&self, tx: crossbeam_channel::Sender<RemoteMediaCommand>);
    fn update_now_playing(&self, meta: &NowPlayingMetadata);
    fn trigger_haptic(&self, detent: HapticDetent);
    fn toggle_pip_window(&self, visible: bool);
    fn set_display_sleep_guard(&self, active: bool);
    fn update_menubar_indicator(&self, is_playing: bool, rms_level: f32);
    fn current_eco_policy(&self, window_focused: bool, window_occluded: bool, is_playing: bool) -> EcoRenderPolicy;
}
```

#### Chi tiết Hiện thực macOS Native (`objc2`)

1. **System Media Controls & Control Center (`objc2-media-player`):**
   - Đăng ký target/action trên `MPRemoteCommandCenter::sharedCommandCenter()` cho phím cứng bàn phím Mac, AirPods stem click, và Now Playing widget trên Control Center.
   - Đồng bộ thời gian thực `MPNowPlayingInfoCenter::defaultCenter()` khi chuyển bài, seek, play/pause, bao gồm ảnh bìa vuông `MPMediaItemArtwork` (resize `512×512` trên background thread).
2. **Menu Bar Companion (`NSStatusItem` + Anchored GPUI Popover):**
   - Khởi tạo `NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength)` với icon template đơn sắc thích ứng Dark/Light macOS Menu Bar + thanh equalizer micro cập nhật nhẹ (`10Hz` khi đang phát để tiết kiệm năng lượng).
   - Khi nhấn, mở một GPUI `WindowKind::PopUp` không viền (`width: 320px`, `radius: 18px`, định vị ngay dưới `statusItem.button.window.frame`), chứa artwork nhỏ, transport, nút Morph `M` và **Tactile Waveform Scrubber** mini chạy trực tiếp qua `gpui::canvas`.
3. **Floating Always-On-Top PiP / Mini-Player (`NSPanel`):**
   - Tạo cửa sổ GPUI phụ rồi tùy biến `NSWindow` thành `NSPanel` với cờ `NSWindowStyleMask::NonactivatingPanel`, mức nổi `NSFloatingWindowLevel`, hành vi không gian `NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary`.
   - Người dùng kéo thả tự do ở góc màn hình ngay cả khi đang mở Xcode/VS Code toàn màn hình; bên trong vẫn render được video `gpui::surface()` hoặc mini visualizer + mini waveform scrubber mà không cướp focus bàn phím của ứng dụng chính.
4. **Fullscreen Screensaver Visualizer (`F` — Native macOS Fullscreen Space & `IOPMAssertion`):**
   - Nhấn `F` chuyển cửa sổ sang native macOS Fullscreen Space (`NSWindow::toggleFullScreen`), tự động đổi bo góc Stage từ `24px → 0px` và morph sang Obsidian Cinema (`atmosphere_t = 1.0`), sau `3s` không di chuyển chuột tự động ẩn con trỏ (`NSCursor::setHiddenUntilMouseMoves(true)`) và toàn bộ HUD chrome để chìm trọn vào màn hình âm-hình.
   - Trong lúc đang phát nhạc/video ở chế độ Fullscreen Screensaver, `OsMediaBridge::set_display_sleep_guard(true)` tạo `IOPMAssertionCreateWithName(kIOPMAssertionTypeNoDisplaySleep)` của IOKit nhằm ngăn màn hình tắt giữa chừng; assertion được giải phóng ngay lập tức (`IOPMAssertionRelease`) khi người dùng Pause, thoát Fullscreen (`Esc`/`F`) hoặc Sleep Timer kết thúc.
5. **Haptic Chapter Detents (`NSHapticFeedbackManager`):**
   - Khi người dùng scrub trên Tactile Waveform Scrubber đi qua ranh giới `±6px` của một Chapter, GPUI hút nam châm (`chapter_snap`) và gọi `NSHapticFeedbackManager::defaultPerformer().performFeedbackPattern(NSHapticFeedbackPattern::Alignment, NSHapticFeedbackPerformanceTime::Now)` tạo cảm giác cơ học như núm xoay Braun trên Force Touch Trackpad.
6. **Thermal & Power Eco Monitor (`NSProcessInfo` + `IOKit`):**
   - Lắng nghe `NSProcessInfoThermalStateDidChangeNotification`, `NSProcessInfoPowerStateDidChangeNotification`, `NSWindowDidChangeOcclusionStateNotification`, và trạng thái nguồn AC/Battery từ `IOPSCopyPowerSourcesInfo`.
   - Ánh xạ trực tiếp sang `EcoRenderPolicy` (`120fps → 60fps → 30fps → 0fps`) và truyền thông số `eco_quality` xuống GPU shader (giảm số bước raymarch Orb từ `48` xuống `28` khi ở chế độ Eco30).

### 3.4 Custom Frameless Hardware-Grade App Bar (`52px`, `WindowDecorations::Client` & `NSVisualEffectView`)

Thay vì dùng thanh tiêu đề mặc định của hệ điều hành cùng 3 chấm traffic light đỏ/vàng/xanh sặc sỡ gây xung đột trực tiếp với nguyên lý **97% Achromatic Chrome** (trên giấy Eggshell `#fdfcfc` lẫn phòng chiếu Obsidian `#0b0a09`), Zeflux thay thế hoàn toàn thanh tiêu đề gốc bằng một **Custom Frameless Hardware-Grade App Bar cao `52px`** vẽ trực tiếp bằng GPUI, đồng nhất 100% giữa macOS, Linux (Wayland/X11 CSD) và Windows.

#### 1. Khởi tạo Cửa sổ GPUI & Ẩn Traffic Lights Native (`zeflux-os` + `zeflux-app`)

- Cấu hình `gpui::WindowOptions` mở cửa sổ với:
  - `window_decorations: Some(WindowDecorations::Client)` (tắt viền/chrome mặc định phía OS).
  - `titlebar: Some(TitlebarOptions { title: None, appears_transparent: true, traffic_light_position: None })` (mở rộng bề mặt vẽ GPUI lên tận mép trên `y = 0`).
  - `window_background: WindowBackgroundAppearance::Blurred` để kích hoạt lớp vibrancy phần cứng của macOS phía sau thanh điều khiển.
- Ngay sau khi `NSWindow` được GPUI tạo ra trên macOS, `zeflux-os` gọi hook `configure_custom_appbar_window(&ns_window)` qua `objc2-app-kit`:
  - Giữ nguyên cờ `NSWindowStyleMask::Titled | Closable | Miniaturizable | Resizable | FullSizeContentView` để **bảo toàn 100% hành vi native của macOS** (đổ bóng cửa sổ, bo góc OS, kéo cạnh resize, Mission Control, macOS Window Tiling/Snap và native Fullscreen Space).
  - Ẩn sạch 3 nút gốc bằng `ns_window.standardWindowButton(NSWindowButton::CloseButton | MiniaturizeButton | ZoomButton)` → `button.setHidden(true)`.
  - Gắn lớp `NSVisualEffectView` (`NSVisualEffectMaterial::HUDWindow` / `UnderWindowBackground`, `NSVisualEffectBlendingMode::WithinWindow`, `state: Active`) làm nền mờ kính quang học phía sau vùng `52px` trên cùng (tự động điều chỉnh cường độ mờ theo `atmosphere_t`).
  - Đăng ký xử lý double-click vùng trống của App Bar gọi `ns_window.performZoom(None)` (tôn trọng tùy chọn `AppleActionOnDoubleClick` trong `NSUserDefaults`: Zoom hoặc Miniaturize giống hệt cửa sổ Apple native).

```rust
// crates/zeflux-os/src/macos_window.rs

#[cfg(target_os = "macos")]
use objc2_app_kit::{
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindow, NSWindowButton,
};

#[cfg(target_os = "macos")]
pub fn configure_custom_appbar_window(ns_window: &NSWindow) {
    // 1. Ẩn hoàn toàn 3 nút traffic lights mặc định nhưng vẫn giữ native window shadows & Fullscreen Space
    for btn_kind in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(btn) = ns_window.standardWindowButton(btn_kind) {
            btn.setHidden(true);
        }
    }
    ns_window.setTitlebarAppearsTransparent(true);
    ns_window.setMovableByWindowBackground(false); // Giao toàn quyền kéo cửa sổ cho WindowControlArea::Drag của GPUI
}

#[cfg(target_os = "macos")]
pub fn perform_native_titlebar_double_click(ns_window: &NSWindow) {
    // Tôn trọng tùy chọn hệ thống macOS (Zoom hoặc Minimize khi double-click vùng kéo App Bar)
    ns_window.performZoom(None);
}

#[cfg(target_os = "macos")]
pub fn configure_appbar_vibrancy(effect_view: &NSVisualEffectView, atmosphere_t: f32) {
    let material = if atmosphere_t > 0.5 {
        NSVisualEffectMaterial::HUDWindow
    } else {
        NSVisualEffectMaterial::UnderWindowBackground
    };
    effect_view.setMaterial(material);
    effect_view.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
    effect_view.setState(NSVisualEffectState::Active);
}
```

#### 2. Cấu trúc Phần tử GPUI 3 Vùng của Custom App Bar (`crates/zeflux-ui/src/app_bar.rs`)

Thanh App Bar `52px` được chia 3 vùng rõ ràng, gán vùng kéo cửa sổ `WindowControlArea::Drag` cho toàn bộ khoảng trống và ghi đè `WindowControlArea::{Close, Minimize, Maximize}` cho 3 nút điều khiển cửa sổ tự vẽ:

```rust
// crates/zeflux-ui/src/app_bar.rs (GPUI 3-Zone Custom Hardware-Grade App Bar)

pub fn render_custom_app_bar(
    palette: &ZefluxPalette,
    atmosphere_t: f32,
    cinema_immersion_hover: bool,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    // Obsidian Cinema Auto-Immersion: dịu xuống 0.72 khi đang chiếu video, mượt lên 1.0 khi hover
    let bar_opacity = if atmosphere_t > 0.8 && !cinema_immersion_hover { 0.72 } else { 1.0 };

    div()
        .id("zeflux-custom-appbar")
        .h(px(52.0))
        .w_full()
        .px(px(14.0))
        .flex()
        .items_center()
        .justify_between()
        .bg(palette.appbar_translucent(atmosphere_t))
        .border_b_1()
        .border_color(palette.border_hairline)
        .opacity(bar_opacity)
        // Vùng trống kéo cửa sổ native & double-click zoom trên cả macOS / Linux / Windows
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, cx.listener(|shell, ev, window, cx| {
            if ev.click_count == 2 {
                shell.handle_appbar_double_click(window, cx); // performZoom / Theater Toggle
            }
        }))
        // === ZONE 1 (LEFT): Monochrome-Until-Hover Window Controls + Rail/History + Monogram/Breadcrumb ===
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                // Nhóm 3 nút 11px hình tròn vô sắc lúc nghỉ (Stone/Cinder), chỉ hiện micro-glyph (×, –, ⤢) & tint tinh tế khi hover nhóm
                .child(render_monochrome_window_controls(palette, cx)) // WindowControlArea::Close / Minimize / Maximize
                .child(div().w(px(1.0)).h(px(14.0)).bg(palette.border_hairline)) // Hairline divider 14px
                .child(render_rail_and_history_capsule(palette, cx))             // Rail Toggle + Back/Forward ‹ ›
                .child(render_workspace_context_pill(palette, cx))               // Zeflux Geometric Monogram + Breadcrumb
        )
        // === ZONE 2 (CENTER): Sculpted Command & Live-Signal Pill (34px, radius 9999px) ===
        .child(
            render_command_signal_pill(palette, cx) // Height 34px, specular inset edge, live mini-bars + "⌘K" keycap
        )
        // === ZONE 3 (RIGHT): Hardware-Grade Instrument Cluster (Zero Orphan Buttons) ===
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(render_live_telemetry_pill(palette, cx))       // Geist Mono 11px tabular-nums: "OPUS 160K · 120Hz" (click = Eco)
                .child(render_atmosphere_sliding_switch(palette, cx)) // 9999px segmented pill "Editorial ◐ Cinema" (spring_snappy, hotkey L)
                .child(render_unified_companion_cluster(palette, cx)) // Menu Bar Popover + PiP (P) + Inspector (I) chung 1 pill hairline
        )
}
```

#### 3. Kiểm soát Quy ước Hình học & Hành vi Đa Nền tảng

| Thành phần Custom App Bar | Thông số & Hành vi Kỹ thuật trong GPUI | Lợi ích Kiến trúc |
|---|---|---|
| **Window Controls (`×`, `–`, `⤢`)** | 3 giếng tròn `11px` màu vô sắc ấm (`#dcd8d2` Light / `#2a2723` Cinema) khi nghỉ; hover vào nhóm kích hoạt micro-glyph `×`, `–`, `⤢` kèm tint cực nhẹ qua `spring_snappy`; gán `WindowControlArea::{Close, Minimize, Maximize}`. | Triệt tiêu xung đột màu traffic light trên cả hai atmosphere; hỗ trợ macOS Window Tiling popup khi hover giữ nút Maximize. |
| **Workspace Context Pill** | Vẽ biểu tượng hình học **Zeflux Monogram** trực tiếp bằng `gpui::canvas` (`PathBuilder` tọa độ chuẩn hóa từ `assets/brand/LOGO_SYSTEM.md`) + breadcrumb ngữ cảnh (`Watch`, `Listen`, `Cinema · 4K60`, `Audio Studio · Orb`). | Luôn sắc nét tuyệt đối ở mọi mức DPI, 0 chi phí decode ảnh bitmap. |
| **Sculpted Command Pill (`⌘K`)** | Cao `34px`, bo `9999px`, cạnh trên specular inset `rgba(255,255,255,0.06)`, nhúng `gpui::canvas` 5-bar micro-signal khi đang phát, phím tắt toàn cục `Cmd/Ctrl+K`. | Điểm neo điều hướng trung tâm duy nhất cho tìm kiếm FTS5 `<5ms`, dán URL YouTube và thực thi lệnh. |
| **Hardware Instrument Cluster** | Gom 3 khối mạch lạc (không nút lẻ trôi nổi): `Live Telemetry Pill` (`Geist Mono 11px tabular-nums`, bấm để đổi Eco), `Atmosphere Segmented Switch` (thumb trượt `spring_snappy`), và `Unified Companion Pill` (`Menu Bar` + `PiP` + `Inspector`). | Cảm giác thiết bị âm thanh Braun/Teenage Engineering đồng nhất trên macOS, Linux và Windows. |
| **Cinema Auto-Immersion** | Khi đang xem Cinema Video (`atmosphere_t = 1.0`), App Bar tự dịu độ mờ về `0.72` trên nền `NSVisualEffectView` (`HUDWindow`), lướt mượt về `1.0` khi con trỏ tiến vào vùng `52px` trên cùng. | Giữ khung hình 16:9 điện ảnh hoàn toàn không bị phân tâm bởi thanh chrome trên cùng. |

---

## 4. Audio DSP & Real-Time FFT Engine (`zeflux-dsp`)

### 4.1 Luồng Xử lý Tín hiệu DSP (Signal Flow & Real-Time Safety)

Toàn bộ âm thanh (từ YouTube DASH Opus/AAC hoặc file nội bộ FLAC/ALAC/WAV) đều được chuẩn hóa về `f32` stereo interleaved tại tần số lấy mẫu native của thiết bị xuất âm (`48,000 Hz` mặc định trên macOS CoreAudio; sử dụng bộ nội suy sinc `rubato` trên decoder thread nếu nguồn ở `44.1 kHz` hoặc `96 kHz`).

```text
[Deck A PCM RingBuf] ──┐
                       ├─▶ (1) Gapless / Equal-Power Crossfade Mixer (0..12s)
[Deck B PCM RingBuf] ──┘              │
                                      ▼
                       (2) 10-Band Parametric Biquad EQ (f64 DF-II Transposed)
                                      │
                                      ▼
                       (3) Spatial Width M/S Processor (Bass Mono < 120Hz)
                                      │
                                      ▼
                       (4) EBU R128 LUFS Gain (-14.0 LUFS) + True-Peak Limiter (-1.0 dBTP)
                                      │
                      ┌───────────────┴───────────────┐
                      ▼                               ▼
     [Lock-Free SPSC PCM Tap]             (5) Procedural Ambient Mixer
        (Post-EQ, Pre-Sleep)              (Vinyl Crackle + Warm Rain + Brown Noise)
              │                                       │
              ▼                                       ▼
     [2048-pt rustfft Worker]             (6) Master Volume + Sleep Timer Fade-Out
                                                      │
                                                      ▼
                                            [cpal CoreAudio DAC]
```

> **Lý do đặt PCM Tap sau EQ/LUFS và trước Ambient/Volume:** Nhờ vậy, khi người dùng kéo thanh trượt 10-Band EQ (ví dụ tăng 64Hz Sub-Bass +6dB), **Resonant Chromatic Orb** và **Silk Harmonic Ribbon** phản ứng ngay lập tức theo đúng chất âm họ nghe; ngược lại, vặn nhỏ âm lượng tổng hoặc bật tiếng mưa nền sẽ không làm sụp đổ biên độ visualizer của bản nhạc chính.

### 4.2 Ngân sách Độ trễ Audio-to-Visual (`< 8ms`)

| Giai đoạn trong Pipeline | Thời gian Thực thi Dự kiến (Apple Silicon) | Ghi chú Tối ưu |
|---|---|---|
| CoreAudio Hardware Period (`cpal` buffer = `256` frames @ `48kHz`, tùy chọn `128` frames Low-Latency) | `2.67 ms – 5.33 ms` | Sử dụng `cpal::BufferSize::Fixed(256)` (hoặc `128` cho thiết bị Pro Audio) |
| Ghi SPSC `ringbuf` PCM Tap trong Audio Callback | `< 0.02 ms` | Ghi trực tiếp 256 mẫu mono `(L+R)*0.5`, không khóa |
| Đánh thức FFT Worker + Hann Window + 2048-pt `rustfft` (NEON SIMD) + 64 Bark + Spectral Flux | `0.18 ms` | Sliding window hop `256` mẫu (`187.5 Hz` refresh rate > `120 Hz` màn hình) |
| Publish `AudioFrameUniforms` sang Atomic Triple-Buffer | `< 0.01 ms` | Zero-copy pointer swap |
| GPU Shader Execution (`wgpu` / Metal M1–M4) + Swap `IOSurface` | `0.90 ms – 1.40 ms` | Pass Aura + Visualizer song song pipeline |
| **Tổng độ trễ Audio-to-Photon (không tính độ trễ scanout màn hình)** | **`3.78 ms – 6.94 ms`** | **Đạt chặt mục tiêu `< 8.0 ms`** |

### 4.3 Bộ phân tích 2048-pt `rustfft` & Trích xuất Đặc trưng Âm học

1. **Cửa sổ trượt (Sliding Window):** Bộ đệm vòng cục bộ 2048 mẫu (`42.67 ms` độ phân giải tần số `Δf = 23.4375 Hz` tại `48 kHz`), dịch bước `hop = 256` mẫu. Áp dụng hàm cửa sổ **Hann** tiền tính toán:
   $$w[n] = 0.5 \cdot \left(1 - \cos\left(\frac{2\pi n}{N - 1}\right)\right), \quad N = 2048$$
   với hệ số bù độ lợi kết hợp (coherent gain) `2.0 / N`.
2. **Biến đổi FFT (`realfft` dựa trên `rustfft`):** Tính phổ thực-sang-phức cho ra `1025` bin biên độ `M[k] = |X[k]|` (`0 Hz .. 24,000 Hz`).
3. **Ngân hàng Lọc 64 Băng tần Nhận thức (Bark/Mel Filterbank):**
   - Chia dải `20 Hz .. 20,000 Hz` thành 64 băng tần tam giác gối đầu theo thang **Zwicker Bark**:
     $$z(f) = 13 \arctan(0.00076 f) + 3.5 \arctan\left(\left(\frac{f}{7500}\right)^2\right)$$
   - Áp dụng độ nghiêng bù phổ nhạc (pink-tilt `+3.0 dB/octave` xoay quanh `1 kHz`), chuyển sang thang dBFS `20 * log10(mag + 1e-7)`, ánh xạ tuyến tính từ `[-72 dB, -3 dB]` về `[0.0, 1.0]`.
4. **5 Đường bao Vĩ mô (Macro Envelopes)** sử dụng bộ lọc Attack/Release bất đối xứng (tấn công nhanh bắt trống `τ_attack = 12ms`, nhả chậm tự nhiên `τ_release = 140ms`):
   - `sub_bass`: `20 – 80 Hz` (điều khiển bán kính chất lỏng Orb, nhịp thở `±3%` Ambient Cinema Aura)
   - `bass`: `80 – 250 Hz` (điều khiển độ nâng nền Contour & Silk băng trầm)
   - `mid`: `250 – 1,000 Hz` (điều khiển xoáy curl bên trong Orb & sóng bậc trung)
   - `vocal`: `1,000 – 4,000 Hz` (điều khiển tỷ lệ & độ sáng Kinetic Lyrics `1.0 → 1.04`, độ rộng dải Silk trung tâm)
   - `treble`: `4,000 – 18,000 Hz` (điều khiển tốc độ lấp lánh shimmer và độ nhiễu vi mô)
5. **Bộ phát hiện Nhịp rơi (Spectral Flux Beat Onset Detector):**
   - Tính thông lượng phổ chỉnh lưu nửa sóng tập trung vào dải năng lượng nhịp (`30 – 400 Hz` trọng số `1.5×` + toàn dải trọng số `0.5×`):
     $$\text{SF}(t) = \sum_{k} W_k \cdot \max\left(0,\; M_k(t) - M_k(t-1)\right)$$
   - So sánh với ngưỡng thích ứng trượt trên `43` khung (~`230 ms`):
     $$\theta(t) = \mu_{\text{SF}}(t) + 1.65 \cdot \sigma_{\text{SF}}(t) + \epsilon$$
   - Khi `SF(t) > θ(t)` và đã vượt thời gian trơ (`refractory = 140 ms`), kích hoạt xung `beat_pulse = 1.0` (sau đó suy giảm hàm mũ `exp(-dt / 0.18)` để tạo hiệu ứng tán sắc RGB Fresnel mượt mà trên Orb và nháy hạt `#ff4704` trên Scrubber).
6. **Spectral Centroid & Idle Organic Breathing:**
   - Trọng tâm phổ chuẩn hóa `C ∈ [0, 1]` đo "độ sáng" âm sắc để dịch nhiệt độ màu nhẹ trong shader.
   - Khi tạm dừng (`is_playing == false`), bộ phân tích chuyển mềm trong `600 ms` sang tín hiệu thở hữu cơ tần số thấp (`rms ≈ 0.08`, pha sine `0.22 Hz`) để giao diện sống động nhưng cực kỳ tĩnh tại trước khi Eco Engine đưa về `0fps` nếu cửa sổ ẩn.

### 4.4 Kim tự tháp Biên độ Sóng Toàn bài (Waveform Peak Envelope Pyramid)

Để **Tactile Waveform Scrubber** hiển thị sắc nét ở mọi kích thước (Menu Bar `260px`, Floating Capsule `420px`, Full Stage `1200px`) mà không phải giải mã lại âm thanh khi kéo:

- Khi bắt đầu phát hoặc cache bài mới, worker nền của `zeflux-media` giải mã nhanh các gói PCM (hoặc tính tăng dần theo các chunk HTTP DASH đang tải) và tạo **Kim tự tháp 3 mức độ phân giải**:
  - `Level 0`: `2048` thanh (Peak `u8` + RMS `u8` = `4 KB`) — dùng cho zoom sâu / Fullscreen Stage.
  - `Level 1`: `512` thanh (`1 KB`) — dùng cho Stage Bar tiêu chuẩn.
  - `Level 2`: `140` thanh (`280 bytes`) — dùng cho Floating Playback Capsule, PiP và Menu Bar Popover.
- Tổng dung lượng lưu nén `zstd` trong bảng SQLite `waveform_cache` chỉ khoảng **`~1.8 – 2.5 KB / bài hát`**. Khi gặp bài YouTube mới chưa tải xong, các thanh chưa có dữ liệu hiển thị đường nền siêu mảnh và tự lấp đầy mượt mà (progressive fill) theo tốc độ buffer.

### 4.5 Các Mô-đun Hi-Fi Audio DSP Chi tiết

#### 10-Band Parametric Biquad EQ
- 10 tần số trung tâm chuẩn ISO: **`32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000 Hz`** (`gain ∈ [-12.0, +12.0] dB`, băng `32Hz` là Low-Shelf, băng `16kHz` là High-Shelf, 8 băng giữa là Peaking `Q = 1.41`).
- Tính hệ số theo Robert Bristow-Johnson Audio EQ Cookbook; lưu trạng thái nội bộ ở độ chính xác **`f64` Direct Form II Transposed** để triệt tiêu nhiễu lượng tử hóa ở băng `32Hz/64Hz`.
- Hỗ trợ 6 preset chuẩn (`Flat`, `Studio`, `Warm`, `Bass`, `Vocal`, `Cinema`) và preset tùy chỉnh lưu trong SQLite.

#### EBU R128 LUFS Loudness Normalization & True-Peak Limiter
- Chuẩn hóa độ lớn mục tiêu về **`-14.0 LUFS`** (tận dụng trường `loudnessDb` sẵn có của YouTube InnerTube cho phản hồi tức thì ở giây đầu tiên, đồng thời tinh chỉnh bằng bộ đo `ebur128` cho file nhạc nội bộ).
- Cuối chuỗi EQ đặt **Lookahead True-Peak Limiter (`4×` oversampled, lookahead `3 ms`, ceiling `-1.0 dBTP`)** bảo vệ hoàn toàn hiện tượng vỡ tiếng kỹ thuật số khi người dùng bật EQ tăng bass mạnh.

#### Gapless & Equal-Power Crossfade Mixer (`0 – 12s`)
- Sử dụng 2 deck bộ đệm lock-free `Deck A` / `Deck B`. Khi bài hiện tại còn `crossfade_sec` (hoặc `5s` trước khi hết đối với chế độ Gapless `0s`), `zeflux-media` nạp sẵn bài kế tiếp vào deck dự phòng.
- Trộn theo đường cong công suất đồng nhất (equal-power):
  $$y[n] = \cos\left(\frac{\pi}{2} u\right) \cdot x_A[n] + \sin\left(\frac{\pi}{2} u\right) \cdot x_B[n], \quad u \in [0, 1]$$

#### Procedural Ambient Soundscape Synthesizer & Sleep Timer
Tất cả 3 lớp âm thanh không gian đều được tổng hợp toán học hoàn toàn **không cần file WAV/MP3 đi kèm**, tốn `< 0.15% CPU`, chạy lock-free ngay trong `zeflux-dsp`:

| Lớp Âm thanh | Thuật toán Tổng hợp Thời gian thực (Lock-Free) | Cảm giác Âm học |
|---|---|---|
| **Vinyl Crackle** | Bộ sinh xung Poisson xác suất thấp (xung hạt bụi 1-pole resonant decay `0.8–3ms`) + tiếng rì rầm bề mặt lọc thông dải (`1.2–6 kHz`) + tiếng mô-tơ mâm than `22 Hz` cực nhỏ | Ấm áp như đĩa than vật lý, không lặp chu kỳ |
| **Warm Rain** | 2 kênh tiếng ồn hồng Voss-McCartney giải tương quan stereo đi qua cặp bộ lọc thông dải dịch chuyển chậm (`420 Hz` nền mưa + `2.8 kHz` sương mịn) + hạt mưa ngẫu nhiên điều biên mềm | Tự nhiên, rộng không gian, không chói gắt |
| **Brown Noise** | Bộ tích phân Brownian có rò (`y[n] = 0.996·y[n-1] + 0.04·white[n]`) kèm lọc thông thấp mềm `180 Hz` và LFO hô hấp `0.07 Hz` | Trầm ấm, bao bọc tập trung sâu |

- **Sleep Timer Fade-Out Curve:** Trong `60 giây` cuối trước khi hết giờ (`Off`, `15m`, `30m`, `60m`, hoặc hết bài hiện tại), âm lượng tổng (gồm cả nhạc và Ambient Soundscape) giảm theo đường cong `cos²(u · π / 2)` êm ái, sau đó tự động Pause và chuyển GPU visualizer về `Suspended0Fps`.

---

## 5. Kiến trúc GPU Shader & Hợp đồng Uniform (`AudioFrameUniforms` Rust + WGSL)

### 5.1 Hợp đồng Uniform Chuẩn 16-Byte Alignment (Rust `#[repr(C)]` ↔ WGSL)

Để tuyệt đối không gặp lỗi layout giữa Rust/`bytemuck` và trình biên dịch shader `naga`/`wgpu` (trong đó mọi phần tử mảng trong không gian địa chỉ `uniform` của WGSL bắt buộc có stride là bội số của 16 bytes), 64 băng tần Bark được đóng gói thành `[[f32; 4]; 16]` (`array<vec4<f32>, 16>`). Tổng kích thước struct là **`496 bytes`** (`496 % 16 == 0`).

```rust
// crates/zeflux-gpu/src/uniforms.rs

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct AudioFrameUniforms {
    // --- Block 0 (Offset 0..16): Time & Dual-Atmosphere Morph ---
    pub time_sec: f32,          // 0
    pub delta_time: f32,        // 4
    pub atmosphere_t: f32,      // 8   (0.0 = Editorial Light, 1.0 = Obsidian Cinema)
    pub morph_t: f32,           // 12  (0.0 = Cinema Video, 1.0 = Audio Studio)

    // --- Block 1 (Offset 16..32): Viewport & Playback State ---
    pub resolution: [f32; 2],   // 16..24 (physical pixels)
    pub dpi_scale: f32,         // 24
    pub is_playing: f32,        // 28  (smoothed 0.0..1.0)

    // --- Block 2 (Offset 32..48): Macro Frequency Envelopes ---
    pub sub_bass: f32,          // 32  (20-80 Hz)
    pub bass: f32,              // 36  (80-250 Hz)
    pub mid: f32,               // 40  (250-1000 Hz)
    pub vocal: f32,             // 44  (1000-4000 Hz)

    // --- Block 3 (Offset 48..64): Dynamics & Spectral Shape ---
    pub treble: f32,            // 48  (4000-18000 Hz)
    pub rms: f32,               // 52
    pub beat_pulse: f32,        // 56  (sharp 1.0 onset, exponential decay)
    pub spectral_centroid: f32, // 60  (normalized 0.0..1.0 brightness)

    // --- Block 4 (Offset 64..80): Flux, Progress & Mode Flags ---
    pub spectral_flux: f32,     // 64
    pub playback_progress: f32, // 68  (0.0..1.0)
    pub visualizer_mode: u32,   // 72  (0=CinemaAura, 1=Orb, 2=Silk, 3=Contour, 4=LyricsBackdrop)
    pub eco_quality: u32,       // 76  (0=Full120, 1=Balanced60, 2=Eco30)

    // --- Blocks 5..14 (Offset 80..240): Linear RGB Colors (10 x vec4<f32>) ---
    pub spark_violet: [f32; 4],    // 80..96   (#0447ff linear)
    pub spark_ember: [f32; 4],     // 96..112  (#ff4704 linear)
    pub spark_rose: [f32; 4],      // 112..128 (#ff3d8b linear)
    pub canvas_color: [f32; 4],    // 128..144 (lerped #fdfcfc <-> #0b0a09 linear)
    pub track_accent_a: [f32; 4],  // 144..160 (extracted artwork dominant A)
    pub track_accent_b: [f32; 4],  // 160..176 (extracted artwork dominant B)
    pub aura_edge_top: [f32; 4],   // 176..192 (EMA smoothed perimeter RGB)
    pub aura_edge_bottom: [f32; 4],// 192..208
    pub aura_edge_left: [f32; 4],  // 208..224
    pub aura_edge_right: [f32; 4], // 224..240

    // --- Blocks 15..30 (Offset 240..496): 64 Perceptual Bark Bands ---
    pub bark_bands: [[f32; 4]; 16], // 240..496 (64 f32 packed as 16 vec4)
}

const _: () = assert!(std::mem::size_of::<AudioFrameUniforms>() == 496);
```

```wgsl
// assets/shaders/common_uniforms.wgsl

struct AudioFrameUniforms {
    time_sec: f32,
    delta_time: f32,
    atmosphere_t: f32,
    morph_t: f32,

    resolution: vec2<f32>,
    dpi_scale: f32,
    is_playing: f32,

    sub_bass: f32,
    bass: f32,
    mid: f32,
    vocal: f32,

    treble: f32,
    rms: f32,
    beat_pulse: f32,
    spectral_centroid: f32,

    spectral_flux: f32,
    playback_progress: f32,
    visualizer_mode: u32,
    eco_quality: u32,

    spark_violet: vec4<f32>,
    spark_ember: vec4<f32>,
    spark_rose: vec4<f32>,
    canvas_color: vec4<f32>,
    track_accent_a: vec4<f32>,
    track_accent_b: vec4<f32>,
    aura_edge_top: vec4<f32>,
    aura_edge_bottom: vec4<f32>,
    aura_edge_left: vec4<f32>,
    aura_edge_right: vec4<f32>,

    bark_bands: array<vec4<f32>, 16>,
};

@group(0) @binding(0)
var<uniform> u: AudioFrameUniforms;

@group(0) @binding(1)
var blue_noise_tex: texture_2d<f32>;
@group(0) @binding(2)
var linear_sampler: sampler;

fn sample_bark(idx: u32) -> f32 {
    let clamped = min(idx, 63u);
    return u.bark_bands[clamped >> 2u][clamped & 3u];
}

/// Blue-Noise dithering / reactive film grain (2.5% trong Obsidian Cinema, 0% trong Editorial Light)
fn sample_blue_noise_grain(frag_xy: vec2<f32>, frame_seed: f32) -> f32 {
    let weyl = fract(frame_seed * vec2<f32>(0.75487766, 0.56984029));
    let uv = fract(frag_xy / 64.0 + weyl);
    let n = textureSampleLevel(blue_noise_tex, linear_sampler, uv, 0.0).r;
    return (n - 0.5) * 0.025 * u.atmosphere_t;
}
```

### 5.2 Thuật toán Shader Chi tiết cho Toàn bộ 5 Hệ thống Visual

#### Hệ thống 1: Resonant Chromatic Orb (`assets/shaders/orb.wgsl`)

- **Hình học & Biến dạng (3D Simplex Curl SDF):**
  - Thực hiện sphere-tracing (`48 bước` ở `Full120`, `36 bước` ở `Balanced60`, `28 bước` ở `Eco30`) với trường khoảng cách dấu:
    $$d(\mathbf{p}) = \|\mathbf{p}\| - \left(R_0 + 0.14 \cdot \text{sub\_bass} + A_{\text{curl}} \cdot \text{fbm3}(\mathbf{p} \cdot 1.8 + \mathbf{v}_{\text{swirl}})\right)$$
  - Trong đó `v_swirl` tích lũy theo `mid + vocal` tạo dòng xoáy thủy tinh lỏng bên trong mà không làm méo gai góc.
- **Quang học Fresnel & Tán sắc RGB theo Nhịp (Chromatic Dispersion):**
  - Tính pháp tuyến `N` bằng phương pháp tứ diện (tetrahedron 4-tap finite difference) để tối ưu số lần đánh giá SDF.
  - Tính hệ số Schlick Fresnel `F = pow(1.0 - max(dot(N, V), 0.0), 3.2)`.
  - Khi `beat_pulse > 0.01`, tách hướng khúc xạ 3 kênh R/G/B với độ lệch tỷ lệ `disp = 0.038 * u.beat_pulse * F`:
    - Kênh Red dịch về phía `spark_ember` (`#ff4704`)
    - Kênh Green bám trung tâm cầu kết hợp `spark_rose` (`#ff3d8b`)
    - Kênh Blue dịch đối xứng về `spark_violet` (`#0447ff`)
- **Thích ứng Dual-Atmosphere (`u.atmosphere_t`):**
  - `atmosphere_t = 0.0` (**Editorial Light** trên `#fdfcfc`): Vật liệu thủy tinh khúc xạ tinh khiết (ink-tinted glass), phần lõi trong trẻo phảng phất ánh `#0447ff` / `#ff4704` kết hợp quầng tán xạ mềm rất khẽ trên giấy trứng gà.
  - `atmosphere_t = 1.0` (**Obsidian Cinema** trên `#0b0a09`): Tinh vân phát sáng nội tại cộng hưởng bloom hai bán kính (tight rim + wide ambient halo) lan mượt lên nền `#0b0a09` kèm lớp hạt phim blue-noise `2.5%`.

```wgsl
// Trích đoạn lõi tính toán quang học & Dual-Atmosphere của Resonant Chromatic Orb
fn shade_resonant_orb(p: vec3<f32>, n: vec3<f32>, view_dir: vec3<f32>) -> vec3<f32> {
    let ndotv = clamp(dot(n, view_dir), 0.0, 1.0);
    let fresnel = pow(1.0 - ndotv, 3.2);
    let disp = 0.038 * u.beat_pulse * (0.4 + fresnel);

    // Tán sắc 3 kênh R/G/B theo xung beat_pulse
    let swirl_r = fbm3(p * 2.1 + vec3<f32>(disp, 0.0, u.time_sec * 0.25));
    let swirl_g = fbm3(p * 2.1 + vec3<f32>(0.0, u.time_sec * 0.25, 0.0));
    let swirl_b = fbm3(p * 2.1 + vec3<f32>(-disp, 0.0, u.time_sec * 0.25));

    let caustic = vec3<f32>(swirl_r, swirl_g, swirl_b) * 0.5 + 0.5;
    let palette_core = mix(u.spark_violet.rgb, u.spark_rose.rgb, caustic.g);
    let palette_hot  = mix(palette_core, u.spark_ember.rgb, smoothstep(0.45, 0.92, caustic.r + u.vocal * 0.35));

    // Editorial Light: thủy tinh khúc xạ ánh sắc trong nền giấy #fdfcfc
    let light_body = mix(u.canvas_color.rgb * 0.96, palette_hot, 0.42 + 0.52 * fresnel);
    // Obsidian Cinema: cầu tinh vân phát sáng cộng hưởng năng lượng
    let cinema_body = palette_hot * (0.65 + 1.35 * fresnel + 0.45 * u.beat_pulse);

    return mix(light_body, cinema_body, u.atmosphere_t);
}
```

#### Hệ thống 2: Silk Harmonic Ribbon (`assets/shaders/silk.wgsl` + Ping-Pong Persistence)

- **Kiến trúc 2-Pass:**
  - **Pass 1 (Analytic Multi-Strand Ribbon Fragment):** Vẽ **6 dải lụa Bark cốt lõi (`i ∈ 0..5`)** (+ **1 dải hòa âm phụ mờ tùy chọn** ở chế độ `Full120Fps` nâng chiều sâu quang học) chạy liên tục theo trục ngang `x ∈ [-1, 1]` mà **không cần lưới tam giác (zero tessellation)**, giúp đường cong siêu mịn ở mọi độ phân giải 5K/6K Retina. Mỗi dải cốt lõi gắn với 1 trong 6 nhóm băng Bark (`sub_bass → treble`):
    $$y_i(x, t) = A_i \cdot \sin\left(k_i x + \phi_i(t)\right) + 0.45 A_i \cdot \sin\left(2.1 k_i x - 1.3 \phi_i(t) + i\right)$$
    Khoảng cách vuông góc ước lượng bằng hiệu chỉnh độ dốc `d_perp = |y - y_i(x)| / sqrt(1 + (dy_i/dx)^2)` để bề dày nét lụa không bị bóp méo ở đoạn dốc đứng. Độ nâng trung tâm khuếch đại bởi `u.vocal`; vận tốc gợn ánh lấp lánh (shimmer) điều khiển bởi `u.treble + u.spectral_flux`.
  - **Pass 2 (Adaptive Persistence & Dual-Atmosphere Composite):**
    - Trong **Editorial Light (`atmosphere_t = 0.0`)**: Tắt hoàn toàn vết cháy additive; mỗi dải lụa được pha theo cơ chế **thư pháp mực lụa bán trong suốt (subtractive/multiply tint)** pha giữa `#0447ff`, `#ff4704` và nét chì graphite trên nền giấy `#fdfcfc`.
    - Trong **Obsidian Cinema (`atmosphere_t = 1.0`)**: Bật bộ đệm ping-pong phân giải `0.5×` giữ vết mờ quang học (`prev * 0.86`), tổng hợp **cộng sáng (additive optical filaments)** với lõi sợi trắng ngà `#f7f5f2` và quầng `#0447ff`/`#ff4704` + blue-noise grain.

#### Hệ thống 3: Tactile Waveform Scrubber (`crates/zeflux-ui/src/waveform_scrubber.rs` via `gpui::canvas`)

Không chạy qua offscreen texture mà vẽ trực tiếp trong cây render vector của GPUI (`gpui::canvas`) để đạt độ sắc nét tuyệt đối cho từng vạch `2px` trên màn hình Retina:

- **Dữ liệu đầu vào:** Chọn mức `L2 (140 bars)` cho Floating Capsule/PiP/Menu Bar hoặc `L1 (512 bars)` cho Stage Bar; nội suy mượt về đúng số cột vừa khít chiều rộng khung (`bar_w = 2.5px`, `gap = 2.0px`, `corner_radius = 1.25px`).
- **Phản xạ âm học tại đầu đọc (Live Playhead Energy Halo):** Các thanh nằm trong bán kính `±6` cột quanh vị trí `progress` được nâng biên độ tức thời bằng hàm Gaussian:
  $$h_{\text{live}}(j) = h_{\text{peak}}(j) \cdot \left(1.0 + 0.35 \cdot \text{rms} \cdot e^{-\frac{(j - j_p)^2}{8.0}}\right) + 0.08 \cdot \text{beat\_pulse} \cdot e^{-\frac{(j - j_p)^2}{3.0}}$$
- **Phân lớp Màu sắc theo `DESIGN.md` (nội suy theo `atmosphere_t`):**
  - Chưa phát: `#dcd8d2` (Light) ↔ `#2e2b27` (Cinema)
  - Đã phát: `#000000` Ink (Light) ↔ `#f7f5f2` Chalk (Cinema)
  - Đầu đọc (Playhead Spark): Đường đứng `2px` + chấm sáng `#ff4704` (Ember Orange) mở rộng quầng sáng nhẹ theo `beat_pulse`.
- **SponsorBlock & Chapter Magnetic Detents:**
  - Đoạn SponsorBlock vẽ vạch gạch chân mảnh `3px` màu **Sponsor Skip Mint (`#12a574`)** nằm chính xác dưới khoảng thời gian tương ứng.
  - Các mốc Chapter hiển thị vạch khắc hairline `1px`; khi chuột kéo scrub tiến vào vùng `±6px` quanh mốc Chapter, con trỏ hút mượt về mốc đó và kích hoạt `OsMediaBridge::trigger_haptic(HapticDetent::ChapterMagneticSnap)`.

#### Hệ thống 4: Ambient Cinema Aura & Reactive Grain (`aura_downsample.wgsl` + `aura_composite.wgsl`)

- **Pass 1 — GPU Compute 16×9 Perimeter MIP Downsample (`@workgroup_size(16, 9, 1)`):**
  - Đọc trực tiếp từ `MTLTexture` gắn với `CVPixelBuffer` của video đang phát (hoặc ảnh bìa album khi ở Audio Studio) — **0 CPU readback**.
  - Mỗi invocation trong nhóm `16×9` lấy mẫu vùng biên tương ứng, bỏ qua dải đen letterbox điện ảnh (`luma < 0.04`), quy đổi nhẹ sang không gian độ bão hòa (boost chroma `1.22×`, trần độ sáng `0.62` để không bao giờ lấn át chữ Chalk `#f7f5f2`).
  - Gom trung bình 4 cạnh (`top`, `bottom`, `left`, `right`) và lọc làm mượt theo thời gian **Exponential Moving Average (EMA)** lưu trong `StorageBuffer`:
    $$\mathbf{c}_{\text{ema}}(t) = \text{mix}\left(\mathbf{c}_{\text{ema}}(t - \Delta t),\; \mathbf{c}_{\text{raw}}(t),\; 1 - e^{-\Delta t / 0.22}\right)$$
    Hằng số thời gian `220 ms` triệt tiêu hoàn toàn hiện tượng chớp giật khó chịu khi phim cắt cảnh nhanh.
- **Pass 2 — Composite & Blue-Noise Reactive Grain:**
  - Khuếch tán 4 nguồn sáng cạnh bằng hàm suy giảm Gauss hai thùy quanh khung video 16:9, mở rộng nhịp thở vi mô `±3%` theo `u.sub_bass`.
  - Nhân toàn bộ cường độ với `u.atmosphere_t` (tự động tắt về `0%` khi trở về Editorial Light).
  - Cộng hạt phim **Blue-Noise** `sample_blue_noise_grain(...)` ở mức `2.5%` opacity giúp chuyển sắc trên nền `#0b0a09` mượt như phim nhựa 35mm và loại bỏ hiện tượng gãy dải màu (8-bit color banding).

#### Hệ thống 5: Kinetic Lyrics & Bauhaus Contour Field (`contour.wgsl` + GPUI Depth-of-Field Text)

- **Bauhaus Contour Field (`assets/shaders/contour.wgsl`):**
  - Dựng trường độ cao địa hình 2D+thời gian bằng nhiễu Simplex biến dạng miền (domain-warped scalar field `h(uv, t)`), trong đó độ cao nền dịch chuyển theo `sub_bass` và hướng chảy xoáy theo `mid`.
  - Trích xuất `N = 14` đường đồng mức (iso-contours) siêu mảnh có **khử răng cưa đạo hàm không gian màn hình (`fwidth`)**:
    ```wgsl
    let scaled = h * 14.0;
    let contour_idx = floor(scaled);
    let dist_iso = abs(fract(scaled - 0.5) - 0.5);
    let aa_width = max(fwidth(scaled), 0.0015);
    let line_mask = 1.0 - smoothstep(0.0, aa_width * 1.35, dist_iso);
    ```
  - Các đường đồng mức chính (`u32(abs(contour_idx)) % 4u == 0u`) sẽ bừng sáng tinh tế theo `#0447ff` / `#ff4704` tương ứng với năng lượng băng Bark tại tầng đó và xung `beat_pulse`.
  - Trên **Editorial Light**: Đường đồng mức nét mảnh màu Graphite (`#44403b` opacity `0.22`) trên giấy `#fdfcfc`. Trên **Obsidian Cinema**: Mạng lưới địa hình Chalk (`#f7f5f2` opacity `0.18`) kèm tia `#ff4704`/`#0447ff` rực nhẹ ở đỉnh sóng.
- **Kinetic Lyrics Layer (GPUI CoreText Subpixel + Optical Depth-of-Field):**
  - Không rasterize lời bài hát vào WebGL/WGSL texture (tránh nhòe dấu thanh tiếng Việt chồng tầng như `ế`, `ộ`, `ử`). Thay vào đó, GPUI vẽ trực tiếp lời bài hát bằng font `Waldenburg` / `Plus Jakarta Sans` weight `300`, cỡ `38px`, tracking `-0.02em` trên nền shader Contour/Orb nhẹ.
  - Dòng hiện tại (`active_line`) cập nhật mỗi frame với:
    - Tỷ lệ phóng đại siêu tinh tế `scale = 1.0 + 0.04 * vocal_smooth`
    - Độ sáng chữ tăng từ `0.88 → 1.0` theo `vocal_smooth` (và tô sáng từng âm tiết nếu LRCLIB cung cấp Enhanced LRC)
    - Cuộn định tâm bằng lò xo `spring_morph` (`stiffness: 240, damping: 28, mass: 1.1`)
  - Các dòng quá khứ/tương lai giảm độ mờ theo khoảng cách dòng (`distance = |i - active|`): độ mờ quang học (`0px` active → `1.5px` dòng kế → `3.5px` dòng xa qua layer blur) và độ trong suốt giảm mượt (`1.0 → 0.42 → 0.18`). Nhấn vào bất kỳ dòng nào sẽ gọi lệnh seek chuẩn xác đến mốc timestamp của dòng đó.

---

## 6. Hybrid Local-First YouTube & Metadata Engine (`zeflux-yt` + `zeflux-store`)

### 6.1 Kiến trúc Trích xuất Luồng Hai Tầng (Direct InnerTube + `yt-dlp` Fallback)

Để vừa đạt tốc độ mở video/nhạc gần như tức thì (`< 250ms`), không bị quảng cáo, vừa không bao giờ gãy khi YouTube đổi thuật toán chữ ký (cipher / PO-token), `zeflux-yt` áp dụng mô hình **Two-Tier Extractor với Circuit Breaker**:

```text
Request(video_id)
   │
   ├──▶ [L1 In-Memory Stream Cache (TTL 4.5h, proactive refresh at 80%)] ──▶ Hit (~0.1ms)
   │
   ├──▶ [Tier 1: Direct InnerTube Client (reqwest HTTP/2)]
   │      • Endpoints: /youtubei/v1/player, /next, /browse, /search
   │      • Context rotation: ANDROID_VR / IOS (video) & WEB_REMIX (YT Music)
   │      • Trả về: Adaptive DASH URLs (AV1/VP9 4K60 HDR + Opus 251 / AAC 141),
   │                Chapters, loudnessDb, Channel info, zero ad-pod URLs
   │      └── Lỗi 403 / LOGIN_REQUIRED / Cipher đổi? ──▶ Trip Circuit Breaker (15m)
   │
   └──▶ [Tier 2: Managed yt-dlp Sidecar Fallback (tokio::process::Command)]
          • Thực thi: yt-dlp --dump-single-json --no-playlist --format-sort ...
          • Hỗ trợ cập nhật binary sidecar tự động ở thư mục app support
          • Chuẩn hóa về cùng struct `ResolvedMediaStream` đưa vào `zeflux-media`
```

### 6.2 Ad-Free Playback, SponsorBlock, LRCLIB & Optional Account Sync

1. **Ad-Free Playback theo Thiết kế:** Thay vì nhúng WebView YouTube, Zeflux chọn trực tiếp các adaptive media stream sạch từ manifest và giải mã native bằng FFmpeg, bỏ qua hoàn toàn các gói chèn quảng cáo (ad breaks / mid-roll manifests).
2. **SponsorBlock Integration (Bảo vệ Quyền riêng tư):**
   - Băm `video_id` bằng `SHA-256`, chỉ gửi **4 ký tự hex đầu tiên** lên `GET https://sponsor.ajay.app/api/skipSegments/{prefix}?categories=["sponsor","selfpromo","interaction","intro","outro","music_offtopic"]` rồi lọc khớp cục bộ.
   - Cache kết quả vào bảng `sponsorblock_cache` (TTL `7 ngày`).
   - Luồng điều phối phát theo dõi `master_audio_clock`: khi đi vào khoảng `[start_ms, end_ms]` của một đoạn bật auto-skip, kích hoạt seek mượt qua `end_ms`, phát thông báo toast tinh gọn (có nút `Undo` trong `4s`), kích hoạt `HapticDetent::ActionConfirm`, và ghi nhận vào tab **Chapters & Info** của Right Inspector.
3. **LRCLIB Synced Lyrics:**
   - Chuẩn hóa tiêu đề trước khi tra cứu (loại bỏ hậu tố nhiễu như `(Official Music Video)`, `[4K Remaster]`, `(Live)`), gọi `GET https://lrclib.net/api/get?track_name=...&artist_name=...&duration=...` (fallback sang `/api/search` với chấm điểm độ lệch thời lượng `±3s`).
   - Phân tích cả chuẩn LRC dòng `[mm:ss.xx]` và Enhanced LRC âm tiết `<mm:ss.xx>`, lưu vĩnh viễn vào `lyrics_cache`.
4. **Local-First & Optional Google/Cookie Sync:**
   - Mặc định **100% không cần đăng nhập**: Subscriptions (theo dõi qua InnerTube/RSS feed của từng kênh), Playlists, Watch History, Liked Tracks đều lưu cục bộ hoàn toàn trong SQLite.
   - **Đồng bộ tùy chọn:** Người dùng có thể nhập cookie phiên YouTube (mã hóa AES-GCM lưu trong **macOS Keychain** qua `security-framework`) hoặc đăng nhập OAuth Device Flow để đồng bộ 2 chiều Subscriptions, Liked Music và Private Playlists trong nền.
5. **Offline Smart Cache & Local Media Library:**
   - Bộ quản lý dung lượng đĩa (`~/Library/Application Support/Zeflux/cache/`) với hạn mức tùy chỉnh (mặc định `10 GB`), tách biệt giữa **Pinned Offline Downloads** (không bao giờ tự xóa) và **Smart LRU Cache** (tự lưu đệm những bài nghe lặp lại nhiều lần).
   - Dùng crate `notify` theo dõi các thư mục nhạc cục bộ của người dùng (`FLAC`, `ALAC`, `WAV`, `MP3`, `Opus`, `M4A`), đọc tag bằng `symphonia` và đưa vào chung kho tìm kiếm `Cmd+K` FTS5.

### 6.3 Lược đồ Cơ sở Dữ liệu SQLite Hoàn chỉnh (`crates/zeflux-store/migrations/0001_init.sql`)

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA temp_store = MEMORY;
PRAGMA mmap_size = 268435456; -- 256MB memory-mapped reads

-- 1. Kênh đăng ký / Nghệ sĩ (Local-First Subscriptions)
CREATE TABLE channels (
    id              TEXT PRIMARY KEY,              -- YouTube channel_id (UC...) hoặc 'local:artist_hash'
    name            TEXT NOT NULL,
    handle          TEXT,
    avatar_url      TEXT,
    avatar_cached   TEXT,                          -- Đường dẫn ảnh cache cục bộ
    is_subscribed   INTEGER NOT NULL DEFAULT 0,
    is_music_artist INTEGER NOT NULL DEFAULT 0,
    last_checked_at INTEGER,                       -- Unix epoch seconds
    unread_count    INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL DEFAULT (unixepoch())
);

-- 2. Kho Media Hợp nhất (YouTube Video, YouTube Music, và File Nhạc Cục bộ)
CREATE TABLE media_items (
    id              TEXT PRIMARY KEY,              -- YouTube video_id (11 chars) hoặc 'local:<sha256_prefix>'
    source_kind     TEXT NOT NULL CHECK (source_kind IN ('yt_video', 'yt_music', 'local_audio', 'local_video')),
    channel_id      TEXT REFERENCES channels(id) ON DELETE SET NULL,
    title           TEXT NOT NULL,
    artist_or_chan  TEXT NOT NULL,
    album           TEXT,
    duration_ms     INTEGER NOT NULL DEFAULT 0,
    published_at    INTEGER,
    thumbnail_url   TEXT,
    local_file_path TEXT,                          -- Non-null nếu là local file
    audio_codec     TEXT,                          -- e.g. 'opus', 'flac', 'aac', 'alac'
    audio_bitrate   INTEGER,                       -- kbps
    video_spec      TEXT,                          -- e.g. '4K60 HDR', '1080p60', NULL cho audio-only
    loudness_lufs   REAL,                          -- EBU R128 integrated LUFS (ví dụ -11.4)
    bpm             REAL,                          -- Nhịp độ ước lượng
    palette_hex     TEXT,                          -- JSON array ["#0447ff", "#ff4704", ...] trích từ artwork
    chapters_json   TEXT,                          -- JSON array [{title, start_ms, end_ms}]
    is_liked        INTEGER NOT NULL DEFAULT 0,
    play_count      INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at      INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE INDEX idx_media_source_kind ON media_items(source_kind);
CREATE INDEX idx_media_channel ON media_items(channel_id);
CREATE INDEX idx_media_liked ON media_items(is_liked) WHERE is_liked = 1;

-- 3. Chỉ mục Tìm kiếm Toàn văn FTS5 cho Command Palette (Cmd+K < 5ms)
CREATE VIRTUAL TABLE media_fts USING fts5(
    title,
    artist_or_chan,
    album,
    content='media_items',
    content_rowid='rowid',
    tokenize='unicode61 remove_diacritics 2'       -- Tìm kiếm không dấu/có dấu tiếng Việt chính xác
);

CREATE TRIGGER trg_media_ai AFTER INSERT ON media_items BEGIN
    INSERT INTO media_fts(rowid, title, artist_or_chan, album)
    VALUES (new.rowid, new.title, new.artist_or_chan, coalesce(new.album, ''));
END;
CREATE TRIGGER trg_media_ad AFTER DELETE ON media_items BEGIN
    INSERT INTO media_fts(media_fts, rowid, title, artist_or_chan, album)
    VALUES ('delete', old.rowid, old.title, old.artist_or_chan, coalesce(old.album, ''));
END;
CREATE TRIGGER trg_media_au AFTER UPDATE ON media_items BEGIN
    INSERT INTO media_fts(media_fts, rowid, title, artist_or_chan, album)
    VALUES ('delete', old.rowid, old.title, old.artist_or_chan, coalesce(old.album, ''));
    INSERT INTO media_fts(rowid, title, artist_or_chan, album)
    VALUES (new.rowid, new.title, new.artist_or_chan, coalesce(new.album, ''));
END;

-- 4. Danh sách phát (Playlists) & Mục trong Playlist
CREATE TABLE playlists (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    description     TEXT,
    remote_yt_id    TEXT UNIQUE,                   -- Nullable; điền khi đồng bộ YouTube
    is_pinned       INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at      INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE playlist_items (
    playlist_id     TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    media_id        TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position        INTEGER NOT NULL,
    added_at        INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (playlist_id, position)
);
CREATE INDEX idx_playlist_items_media ON playlist_items(media_id);

-- 5. Lịch sử Phát & Tiếp tục Xem (Continue Watching / Listening)
CREATE TABLE playback_history (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    media_id        TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position_ms     INTEGER NOT NULL DEFAULT 0,
    duration_ms     INTEGER NOT NULL DEFAULT 0,
    completed       INTEGER NOT NULL DEFAULT 0,
    last_mode       TEXT NOT NULL CHECK (last_mode IN ('cinema_video', 'audio_studio')),
    played_at       INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX idx_history_media_time ON playback_history(media_id, played_at DESC);
CREATE INDEX idx_history_recent ON playback_history(played_at DESC);

-- 6. Bộ đệm Kim tự tháp Sóng Âm (Tactile Waveform Scrubber Pyramid)
CREATE TABLE waveform_cache (
    media_id        TEXT PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    version         INTEGER NOT NULL DEFAULT 1,
    sample_rate     INTEGER NOT NULL,
    peaks_l0_zstd   BLOB,                          -- 2048 bars (peak+rms u8, nén zstd)
    peaks_l1_zstd   BLOB,                          -- 512 bars
    peaks_l2_raw    BLOB NOT NULL,                 -- 140 bars không nén để vẽ Capsule tức thì <0.1ms
    is_complete     INTEGER NOT NULL DEFAULT 0,    -- 0 khi đang progressive-fill
    updated_at      INTEGER NOT NULL DEFAULT (unixepoch())
);

-- 7. Bộ đệm SponsorBlock & Synced Lyrics (LRCLIB)
CREATE TABLE sponsorblock_cache (
    media_id        TEXT PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    segments_json   TEXT NOT NULL,                 -- [{uuid, category, start_ms, end_ms, action}]
    fetched_at      INTEGER NOT NULL DEFAULT (unixepoch()),
    expires_at      INTEGER NOT NULL
);

CREATE TABLE lyrics_cache (
    media_id        TEXT PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    source          TEXT NOT NULL,                 -- 'lrclib', 'embedded', 'user'
    is_synced       INTEGER NOT NULL DEFAULT 1,
    has_word_timing INTEGER NOT NULL DEFAULT 0,
    lrc_content     TEXT NOT NULL,
    fetched_at      INTEGER NOT NULL DEFAULT (unixepoch())
);

-- 8. Cấu hình DSP / 10-Band EQ & Ambient Soundscape Presets
CREATE TABLE dsp_presets (
    id              TEXT PRIMARY KEY,              -- 'flat', 'studio', 'warm', 'bass', 'vocal', 'cinema', hoặc UUID
    name            TEXT NOT NULL UNIQUE,
    is_builtin      INTEGER NOT NULL DEFAULT 0,
    eq_gains_db     TEXT NOT NULL,                 -- JSON [f32; 10] cho 32Hz..16kHz
    lufs_enabled    INTEGER NOT NULL DEFAULT 1,
    lufs_target_db  REAL NOT NULL DEFAULT -14.0,
    spatial_width   REAL NOT NULL DEFAULT 1.0,     -- 0.0..1.6
    crossfade_sec   REAL NOT NULL DEFAULT 0.0,     -- 0.0..12.0
    ambient_vinyl   REAL NOT NULL DEFAULT 0.0,     -- 0.0..1.0
    ambient_rain    REAL NOT NULL DEFAULT 0.0,
    ambient_brown   REAL NOT NULL DEFAULT 0.0,
    updated_at      INTEGER NOT NULL DEFAULT (unixepoch())
);

-- 9. Sổ cái Offline Smart Cache (LRU + Pinned Downloads)
CREATE TABLE offline_cache_entries (
    media_id        TEXT PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    audio_blob_path TEXT NOT NULL,                 -- Đường dẫn tương đối trong thư mục cache
    video_blob_path TEXT,                          -- Null nếu chỉ tải âm thanh offline
    quality_label   TEXT NOT NULL,                 -- e.g. 'OPUS 160K', '1080p VP9 + OPUS'
    size_bytes      INTEGER NOT NULL,
    is_pinned       INTEGER NOT NULL DEFAULT 0,    -- 1 = user tải thủ công, miễn LRU eviction
    last_accessed   INTEGER NOT NULL DEFAULT (unixepoch()),
    created_at      INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX idx_offline_lru ON offline_cache_entries(is_pinned, last_accessed ASC);

-- 10. Cấu hình Ứng dụng Dạng Key-Value
CREATE TABLE app_settings (
    key             TEXT PRIMARY KEY,
    value_json      TEXT NOT NULL,
    updated_at      INTEGER NOT NULL DEFAULT (unixepoch())
);
```

---

## 7. Chiến lược Tối ưu RAM, CPU, GPU & Pin (So với Browser/Electron)

Trình duyệt web (Chrome / Arc / Brave) và các ứng dụng Electron đóng gói YouTube tiêu tốn lượng RAM và năng lượng khổng lồ bởi chúng phải gánh **kiến trúc đa tiến trình Chromium (Browser + Renderer + GPU + Network + Audio Service)**, trình thông dịch JavaScript V8/GC, cây DOM khổng lồ của giao diện YouTube (`base.js` > 2 MB + hàng nghìn DOM node bình luận/gợi ý), và lớp Media Source Extensions (MSE) sao chép bộ đệm qua JS Heap.

Zeflux giải quyết triệt để vấn đề này ngay từ kiến trúc gốc Rust + GPUI + Metal, hướng tới mức tiêu thụ tài nguyên **thấp hơn 6× đến 12×** so với xem/nghe YouTube trên trình duyệt.

### 7.1 Bảng Ngân sách Tài nguyên Định lượng (Quantitative Resource Budget)

Đo kiểm mục tiêu trên Apple Silicon (M1/M2/M3, macOS 14/15, màn hình Retina ProMotion 120Hz):

| Kịch bản Hoạt động (Workload) | Chrome / YouTube Tab | Electron (YT Music Desktop) | **Zeflux (GPUI Rust Native)** | Cơ chế Cắt giảm Cốt lõi của Zeflux |
|---|---|---|---|---|
| **1. Nghe nhạc nền / Idle / Menu Bar** *(Audio-Only Background)* | `420 – 750 MB` RAM · `4 – 9%` CPU · `3 – 8%` GPU | `320 – 580 MB` RAM · `3 – 7%` CPU · `2 – 6%` GPU | **`35 – 55 MB` RAM · `< 1.5%` CPU · `0%` GPU** | Thuần luồng `itag 251 Opus` (~160kbps), hủy sạch `VTDecompressionSession`, GPUI & GPU Visualizer ngủ hoàn toàn (`0 FPS`), FFT dừng khi không mở Stage/Popover. |
| **2. Audio Studio + Live GPU Visualizer** *(Cửa sổ Active Focus)* | `550 – 950 MB` RAM · `10 – 22%` CPU · `18 – 35%` GPU | `450 – 820 MB` RAM · `8 – 18%` CPU · `15 – 30%` GPU | **`75 – 110 MB` RAM · `2.5 – 4.5%` CPU · `6 – 14%` GPU** | Dynamic Shader Resolution Scaling (`0.5× – 0.75×`) cho hiệu ứng mềm + adaptive `60/120Hz`, không có V8 GC pauses, `gpui::canvas` vector siêu nhẹ. |
| **3. Xem Video 4K60 HDR** *(Cinema Video + Ambient Cinema Aura)* | `800 MB – 1.8 GB` RAM · `18 – 45%` CPU · `22 – 45%` GPU | `700 MB – 1.5 GB` RAM · `15 – 40%` CPU · `20 – 40%` GPU | **`140 – 220 MB` RAM · `4 – 8%` CPU · `10 – 18%` GPU** | Zero-copy NV12/P010 `CVPixelBuffer` → `gpui::surface()`, giải mã phần cứng VideoToolbox, bộ đệm packet giới hạn cứng (`16 MB`), Aura compute ở lưới `16×9`. |

#### Phân bổ RAM Chi tiết của Zeflux theo Từng Thành phần (`Memory Footprint Breakdown`)

| Thành phần Bộ nhớ | Nghe nhạc nền (Idle) | Audio Studio + Orb | Cinema Video 4K60 HDR |
|---|---|---|---|
| Binary mã máy + GPUI Runtime + Font Atlas + SQLite WAL (`mmap`) | `~18 – 24 MB` | `~22 – 28 MB` | `~24 – 30 MB` |
| Audio Pipeline (`Opus` decoder + `1.5 MB` PCM `ringbuf` + DSP EQ/LUFS) | `~6 – 10 MB` | `~8 – 12 MB` | `~8 – 12 MB` |
| Thumbnail / Artwork Bounded LRU Cache (tối đa `24 MB` RAM) | `~8 – 14 MB` | `~12 – 20 MB` | `~14 – 24 MB` |
| `wgpu` / Metal Pipeline + Triple-Buffer `IOSurface` Visualizer (`0.75×`) | `0 MB` *(released/parked)* | `~25 – 38 MB` | `~12 – 18 MB` *(Aura half-res)* |
| VideoToolbox `VTDecompressionSession` + 3–4 NV12/P010 `CVPixelBuffer` + `16 MB` Packet Queue | `0 MB` *(hard teardown)* | `0 MB` *(hard teardown)* | `~82 – 136 MB` |
| **Tổng cộng Thực tế (Physical Footprint / RSS)** | **`35 – 55 MB`** | **`75 – 110 MB`** | **`140 – 220 MB`** |

### 7.2 Bảy Kỹ thuật Tối ưu Cấp Hệ thống trong Rust & GPUI

#### 1. Triệt tiêu Toàn bộ Chi phí Blink / V8 / DOM / JS Garbage Collector
- **Không có trình duyệt nhúng:** Zeflux biên dịch trực tiếp thành một tiến trình Rust native duy nhất (`single process`), loại bỏ ngay lập tức `~250 – 400 MB` RAM nền của mô hình đa tiến trình Chromium và toàn bộ JS Heap / JIT Compiler của V8.
- **Immediate/Retained Hybrid Scene Graph & Virtualized Lists:** GPUI sử dụng bộ dàn trang Taffy siêu nhẹ và **không lưu trữ cây DOM nặng nề** như trình duyệt. Mọi danh sách dài (*Watch Subscriptions*, *Listen Albums*, *Queue*, *Library*, *Comments*) đều chạy qua **`gpui::uniform_list`** (chỉ khởi tạo và dàn trang đúng `12 – 20` phần tử đang nhìn thấy trong viewport thay vì hàng nghìn node DOM).

#### 2. Luồng Audio-Only Thực thụ (`itag 251 Opus`) & Hard Teardown `VTDecompressionSession`
- **Không tải video ẩn khi nghe nhạc:** Khi phát nhạc ở Listen Home hoặc Audio Studio, `zeflux-yt` chỉ mở luồng DASH âm thanh độc lập **`itag 251` (`Opus ~160 kbps`)** hoặc **`itag 141` (`AAC 256 kbps`)** — lưu lượng mạng chỉ `< 20 KB/s`, không tải bất kỳ byte khung hình video nào.
- **Hard Teardown sau Grace Window `5 giây`:** Khi người dùng nhấn `M` chuyển từ Cinema Video sang Audio Studio:
  - Trong `5s` đầu: giữ nguyên phiên giải mã ở trạng thái ngủ để phục hồi tức thì `< 16ms` nếu người dùng bấm `M` quay lại.
  - Sau `5s`: `zeflux-media` thực hiện **Hard Teardown** — gọi `VTDecompressionSessionInvalidate`, `drop` toàn bộ `AVCodecContext`, xả sạch hàng đợi packet video (`16 MB`) và trả toàn bộ pool `CVPixelBuffer` về hệ điều hành. Thao tác này **giải phóng ngay `80 – 150 MB` RAM/Unified Memory** trong khi âm thanh Opus tiếp tục phát liền mạch `0ms` gián đoạn.

#### 3. Zero-Copy `CVPixelBuffer` / `IOSurface` (NV12 / P010 — Không Sao chép `33 MB/Frame` 4K RGBA qua CPU)
- Một khung hình 4K (`3840 × 2160`) khi bung sang `RGBA8` chiếm **`33.18 MB / frame`** (và `66.36 MB / frame` với 16-bit HDR). Trên các player làm chuyển đổi YUV→RGB bằng CPU hoặc copy buffer nhiều tầng, chỉ riêng 6–8 frame trong hàng đợi đã ngốn `250 – 400 MB` RAM và làm bão hòa băng thông bộ nhớ.
- Trong Zeflux, VideoToolbox xuất trực tiếp **`CVPixelBuffer` nén phần cứng dạng `NV12` (`12 bits/pixel` ≈ `12.4 MB / frame 4K`)** hoặc **`P010` (`24 bits/pixel` ≈ `24.9 MB / frame 4K HDR`)** nằm sẵn trên `IOSurface`.
- `gpui::surface()` liên kết trực tiếp `IOSurface` vào Metal texture cache (`CVMetalTextureCache`) và giải mã ma trận màu YCbCr→RGB ngay trên thanh ghi GPU fragment shader trong 1 pass duy nhất (**0 byte sao chép qua CPU RAM**), với trần cứng tối đa **3–4 khung hình đang bay (in-flight)** tại mọi thời điểm.

#### 4. Chính sách Bộ đệm Giới hạn Cứng (Strict Bounded Memory Pools & Downscaled LRU Image Cache)
Mọi cấu trúc lưu đệm trong Zeflux đều có trần kích thước cố định lúc biên dịch/khởi tạo, đảm bảo xem podcast 6 tiếng hay mở app liên tục cả tuần cũng **không bao giờ rò rỉ hay phình RAM**:
- **Fixed-Size Ringbuffers (`ringbuf`):**
  - PCM Audio Ringbuffer: cố định `~1.5 MB` (`4s` âm thanh stereo `48kHz f32`).
  - Compressed Audio Packet Queue: trần `2 MB` (~100 giây Opus).
  - Compressed Video Packet Queue: trần `16 MB` (~4–8 giây 4K60 DASH, áp dụng backpressure tự động tạm dừng đọc HTTP socket khi đầy).
- **Bounded LRU Thumbnail & Artwork Cache:**
  - Trần cứng **`24 MB` Decoded CPU RAM** và **`48 MB` GPU Texture Atlas**.
  - **Decode-Time Downscaling:** Ảnh bìa YouTube (thường là `1280×720` = `3.6 MB` RGBA) được thu nhỏ ngay trên worker giải mã ảnh về đúng kích thước hiển thị × Retina DPI (ví dụ thẻ `320×180 @ 2x` → `640×360` = `0.9 MB`, **giảm ngay 75% VRAM/RAM**). Ảnh rời khỏi vùng nhìn + vùng đệm 1 màn hình được ưu tiên evict khỏi GPU texture ngay khi đạt ngưỡng trần.
- **Zero-Allocation RT Audio & Allocator Tuning:** Luồng callback `cpal` cấm tuyệt đối cấp phát heap (`assert_no_alloc`). Toàn workspace ưu tiên allocator hiện đại (như `mimalloc` với chu kỳ trả trang rảnh về OS) tránh hiện tượng phân mảnh RSS giữ RAM không nhả.

#### 5. Event-Driven `0 FPS` Idle & Background Suspend
- **Không có vòng lặp vẽ thừa:** Khác với các trang web còn timer JS/CSS animation chạy ngầm hoặc game engine vẽ liên tục 60/120fps, GPUI vận hành theo mô hình **event-driven** — chỉ tổng hợp lại khung hình khi có sự kiện nhập liệu, hoạt ảnh lò xo đang chạy, hoặc `cx.notify()` từ dữ liệu mới.
- **Tự động Ngủ sâu (`Suspended0Fps`) khi ở Nền:** Khi người dùng thu nhỏ cửa sổ (`minimized`), chuyển sang macOS Space khác, hoặc ứng dụng bị cửa sổ khác che kín (`NSWindowOcclusionState`):
  - `zeflux-os` phát tín hiệu ngay lập tức xuống `zeflux-gpu` → chuyển sang `EcoRenderPolicy::Suspended0Fps`, luồng GPU vào trạng thái `Condvar::wait` (**0% GPU, 0 Metal command buffer, 0 wakeups/sec**).
  - Nếu đồng thời cả cửa sổ chính, Floating PiP và Menu Bar Popover đều đang đóng, **FFT Analysis Worker** cũng tạm ngủ — chỉ còn duy nhất đường giải mã âm thanh Opus + DSP EQ + `cpal` CoreAudio (`< 1.5% CPU`, giúp MacBook phát nhạc nền cả ngày gần như không tụt pin).

#### 6. Smart Half-Res / Dynamic-Res Shader Pass & Adaptive `EcoRenderPolicy`
- **Tách riêng Độ phân giải Hiệu ứng Mềm vs Chữ/Vector:** Các shader sân khấu như **Resonant Chromatic Orb**, **Ambient Cinema Aura**, và lớp vết mờ **Silk Persistence** có bản chất quang học mềm mại (fluid glow & soft bloom). Zeflux render offscreen `IOSurface` của các pass này ở **`0.65× – 0.75×`** độ phân giải vật lý (và `0.50×` khi ở `Eco30Fps`) rồi phóng lớn mượt bằng bộ lọc bilinear phần cứng của Metal trong `gpui::surface()`.
  - Về thị giác: **gần như không thể phân biệt bằng mắt thường** trên nền cầu lỏng và hào quang mềm.
  - Về tài nguyên: **giảm ngay `44% – 75%` số lượng pixel fragment shader và dung lượng VRAM của triple-buffer `IOSurface`**.
  - Trong khi đó, **Kinetic Lyrics (`38px/300`)**, **Tactile Waveform Scrubber (`gpui::canvas`)**, và toàn bộ đường kẻ hairline `0.5px` của UI chrome **luôn vẽ ở `1.0×` Native Retina DPI** để giữ độ sắc nét tuyệt đối như in ấn.
- **Điều tiết Tần số & Chất lượng Tự động (`EcoRenderPolicy`):**

| Trạng thái Hệ thống (`NSProcessInfo` / Pin / Cửa sổ) | Chính sách `EcoRenderPolicy` | Tần số Quét | Tỷ lệ Shader (`res_scale`) | Bước Raymarch Orb |
|---|---|---|---|---|
| Cắm nguồn AC + Focus + Nhiệt `Nominal` | `Full120Fps` | `120 Hz` | `0.75×` (Orb/Silk), `0.50×` (Aura) | `48` bước |
| Dùng Pin hoặc Nhiệt `Fair` | `Balanced60Fps` | `60 Hz` | `0.65×` (Orb/Silk), `0.50×` (Aura) | `36` bước |
| Cửa sổ ở nền (vẫn nhìn thấy) / Low Power Mode / Nhiệt `Serious` | `Eco30Fps` | `30 Hz` | `0.50×` | `28` bước |
| Thu nhỏ / Bị che kín (Occluded) / Đổi Space / Đã Pause | `Suspended0Fps` | **`0 Hz`** | *(Halted — 0% GPU)* | `0` |

#### 7. Hardware Codec Selection Policy (Tránh Giải mã Phần mềm VP9/AV1 Đốt CPU & Pin)
Một nguyên nhân phổ biến khiến YouTube trên trình duyệt ăn `40 – 80% CPU` và làm quạt MacBook kêu lớn là YouTube mặc định phục vụ luồng **AV1** hoặc **VP9 4K60** kể cả trên máy không có bộ giải mã phần cứng cho codec đó. `zeflux-yt` kết hợp với `zeflux-os` truy vấn trực tiếp năng lực phần cứng thật sự của máy qua `VTIsHardwareDecodeSupported` trước khi chọn luồng DASH:

```rust
// crates/zeflux-os/src/codec_policy.rs

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferredVideoCodec {
    Av1,
    Vp9,
    Hevc,
    H264,
}

pub struct HardwareCodecCapabilities {
    pub hw_av1: bool,   // true trên Apple M3 / M4+
    pub hw_vp9: bool,   // true trên Apple M1 / M2 / M3 / M4+
    pub hw_hevc: bool,  // true trên mọi Apple Silicon & Intel Mac 2017+
    pub hw_h264: bool,  // true trên mọi Mac
}

impl HardwareCodecCapabilities {
    /// Trả về thứ tự ưu tiên codec CHỈ chọn giải mã phần cứng VideoToolbox (tránh 100% SW decode 4K).
    pub fn ranked_dash_codecs(&self, on_battery: bool) -> Vec<PreferredVideoCodec> {
        let mut order = Vec::with_capacity(4);
        if self.hw_av1 {
            order.push(PreferredVideoCodec::Av1);
        }
        if self.hw_vp9 {
            // Trên Intel Mac cũ (hw_vp9 == false), tuyệt đối bỏ qua VP9 4K để tránh đốt CPU phần mềm
            order.push(PreferredVideoCodec::Vp9);
        }
        if self.hw_hevc {
            order.push(PreferredVideoCodec::Hevc);
        }
        if self.hw_h264 || on_battery {
            order.push(PreferredVideoCodec::H264);
        }
        order
    }
}
```

- **Apple M3 / M4+:** Ưu tiên `AV1` phần cứng (nhẹ băng thông nhất, mát máy nhất) → `VP9` → `HEVC/H.264`.
- **Apple M1 / M2:** Tự động bỏ qua AV1 (tránh software `dav1d` ngốn CPU), chọn thẳng `VP9` hoặc `HEVC/H.264` phần cứng VideoToolbox (`< 6% CPU` ở 4K60).
- **Intel Mac cũ:** Tự động bỏ qua cả AV1 lẫn VP9 4K phần mềm, chọn `H.264` / `HEVC` VideoToolbox để phát video mượt mà không nóng máy.

---

## 8. Lộ trình Triển khai 5 Giai đoạn (Phased Implementation Roadmap)

Mỗi giai đoạn kết thúc bằng các **Cổng Kiểm định (Verification Gates)** định lượng rõ ràng, buộc phải đạt 100% trước khi chuyển sang giai đoạn tiếp theo.

### Milestone 1: Foundation, Cargo Workspace & Dual-Atmosphere GPUI Shell
- **Phạm vi:**
  - Thiết lập Cargo Workspace 9 crates với kiểm tra biên dịch không chu trình (`cargo check --workspace`).
  - Triển khai `zeflux-theme`: toàn bộ bảng màu Editorial Light (`#fdfcfc`, `#f5f3f1`, `#ebe8e4`, `#000000`) ↔ Obsidian Cinema (`#0b0a09`, `#141311`, `#1e1c19`, `#f7f5f2`), hàm `lerp_palette(t)`, bộ giải lò xo `spring_snappy` / `spring_morph`, và nạp font đa ngôn ngữ (`Waldenburg`/`Plus Jakarta Sans 300`, `Inter 400/500`, `Geist Mono`).
  - Dựng vỏ GPUI native macOS với **Custom Frameless Hardware-Grade App Bar (`52px`)** (`WindowDecorations::Client`, ẩn `NSWindowButton` traffic lights qua `objc2-app-kit`, `WindowControlArea::{Close, Minimize, Maximize, Drag}`, `NSVisualEffectView` vibrancy), Collapsible Editorial Rail (`224px/64px`), Floating Playback Capsule (`68px` pill `9999px`), Toggleable Right Inspector (`340px`), Command Palette (`Cmd+K`).
  - Triển khai `zeflux-store` với lược đồ SQLite WAL + FTS5 ở Mục 6.3.
- **Verification Gates:**
  - [ ] Custom `52px` App Bar hoạt động hoàn chỉnh với traffic lights native đã ẩn sạch: nút `×`/`–`/`⤢` monochrome-until-hover, kéo cửa sổ mượt qua `WindowControlArea::Drag`, double-click gọi `performZoom`, và Cinema Auto-Immersion mờ `0.72 → 1.0` trên nền `NSVisualEffectView`.
  - [ ] Chuyển đổi Dual-Atmosphere (`L`) nội suy liên tục `520ms` ở `120fps` trên ProMotion với `0` frame drop (`frame_time < 4ms` CPU).
  - [ ] Kiểm toán tĩnh: `#0447ff` và `#ff4704` không xuất hiện trong bất kỳ widget chrome nào của `zeflux-ui`.
  - [ ] Tìm kiếm FTS5 trên `10,000` bản ghi tiếng Việt có/không dấu qua Command Palette `Cmd+K` phản hồi `< 5ms`.

### Milestone 2: Real-Time Audio DSP, 2048-pt FFT & `gpui::canvas` Tactile Waveform
- **Phạm vi:**
  - Triển khai `zeflux-dsp`: output `cpal` CoreAudio (`48kHz / 256 frames`), chuỗi 10-Band Parametric Biquad EQ (`f64` DF-II Transposed), Spatial Width, EBU R128 LUFS `-14dB` + True-Peak Limiter, Gapless/Crossfade Mixer, Procedural Ambient Soundscape (Vinyl/Rain/Brown), Sleep Timer Fade-Out.
  - Triển khai Lock-Free SPSC PCM tap + 2048-pt Hann `rustfft` → 64 Bark bands, 5 macro envelopes, Spectral Flux Beat Onset detector, Spectral Centroid.
  - Triển khai `symphonia` local audio playback + Background Waveform Peak Pyramid analyzer + widget `gpui::canvas` cho **Tactile Waveform Scrubber** & **10-Band EQ Bode Curve**.
- **Verification Gates:**
  - [ ] Kiểm thử `assert_no_alloc` (trình bọc allocator kiểm tra cấp phát) xác nhận **0 heap allocations** và **0 mutex locks** trong suốt `1,000,000` chu kỳ callback của `cpal`.
  - [ ] Đo độ trễ Audio-to-Visual từ bước nạp xung impulse vào PCM tap đến lúc cập nhật `AudioFrameUniforms`: **`< 8.0 ms`** (p99).
  - [ ] Kiểm thử đáp ứng tần số Biquad EQ sai số `< ±0.1 dB` tại 10 tần số tâm và True-Peak Limiter đảm bảo đầu ra không vượt `-1.0 dBTP` ngay cả khi kéo cả 10 băng lên `+12 dB`.

### Milestone 3: Zero-Copy VideoToolbox & Custom `wgpu`/Metal 120fps Visualizers
- **Phạm vi:**
  - Triển khai `zeflux-os` (`VideoSurfaceBridge`, `VisualizerSurfaceBridge`) với triple-buffered `IOSurface` → `CVPixelBuffer` → `gpui::surface()`.
  - Triển khai `zeflux-media`: FFmpeg `AV_PIX_FMT_VIDEOTOOLBOX` zero-copy decode, A/V sync bám `AtomicU64` Master Audio Clock, và **Seamless Video ↔ Audio Morph (`M`)** có grace window `5s`.
  - Triển khai `zeflux-gpu` với toàn bộ 5 hệ thống visual: (1) Resonant Chromatic Orb, (2) Silk Harmonic Ribbon + persistence, (3) Tactile Waveform Scrubber (đồng bộ playhead glow), (4) Ambient Cinema Aura 16×9 compute downsample + EMA + Blue-Noise Grain, (5) Bauhaus Contour Field + GPUI Kinetic Lyrics Depth-of-Field.
  - Tích hợp `EcoRenderPolicy` (`120fps / 60fps / 30fps / 0fps`).
- **Verification Gates:**
  - [ ] Instruments Metal System Trace xác nhận **0 CPU-GPU texture copy** cho cả luồng video 4K60 HDR lẫn luồng visualizer 120fps; mức sử dụng GPU `< 18%` trên Apple M1/M2 khi chạy Orb 120fps ở tỷ lệ dynamic shader `0.75×`.
  - [ ] Kiểm thử chuyển đổi `M` (Video ↔ Audio) `50 lần` liên tiếp: **0 xrun / 0 sample drop** trên luồng âm thanh, video bám lại đúng PTS trong `< 250ms`, và sau grace window `5s` bộ nhớ giảm ngay `≥ 80 MB` nhờ Hard Teardown `VTDecompressionSession`.
  - [ ] Khi thu nhỏ cửa sổ, bị che kín (occluded) hoặc Pause `> 2s`, GPU render thread ngủ hoàn toàn (`0% GPU`, `0 wakeups/sec`).

### Milestone 4: Hybrid YouTube Engine, SponsorBlock, LRCLIB & Offline Smart Cache
- **Phạm vi:**
  - Triển khai `zeflux-yt`: InnerTube HTTP/2 client (Watch Home, Listen Home, Search, Channel Subscriptions, DASH adaptive stream picker), `yt-dlp` sidecar fallback với Circuit Breaker.
  - Tích hợp SponsorBlock (SHA-256 prefix lookup, đánh dấu `#12a574` Mint trên Scrubber, auto-skip + Undo toast) và LRCLIB synced lyrics gắn thẳng vào Kinetic Lyrics Stage & Lyrics Inspector tab.
  - Triển khai Offline Smart Cache (LRU eviction + Pinned downloads), bộ theo dõi thư mục nhạc cục bộ (`notify`), và đồng bộ tài khoản tùy chọn qua macOS Keychain.
- **Verification Gates:**
  - [ ] Thời gian từ lúc bấm phát video YouTube mới đến khung hình đầu tiên (Time-To-First-Frame): **`< 450 ms`** qua đường InnerTube chính.
  - [ ] Giả lập lỗi HTTP 403 / đổi chữ ký InnerTube: Circuit Breaker tự động chuyển mạch sang `yt-dlp` sidecar trong `< 1.5s` không crash ứng dụng.
  - [ ] Kiểm thử độ chính xác đồng bộ Kinetic Lyrics tiếng Việt có dấu (không lệch `> 30ms` so với audio clock, không cắt dấu thanh).

### Milestone 5: Native macOS Desktop Companions, Polish & Release Hardening
- **Phạm vi:**
  - Hoàn thiện `OsMediaBridge` trên macOS: `MPRemoteCommandCenter`, `MPNowPlayingInfoCenter` (kèm artwork), Menu Bar `NSStatusItem` + GPUI Popover với mini waveform, Always-On-Top Floating PiP `NSPanel` xuyên Spaces/Fullscreen, Fullscreen Screensaver Visualizer (`F`, native Fullscreen Space + `IOPMAssertion` display-sleep guard), và `NSHapticFeedbackManager` cho chapter magnetic detents.
  - Kiểm thử dài hạn (soak test) rò rỉ bộ nhớ `CVPixelBuffer` / `IOSurface` / `CFRelease` và kiểm thử độ bền nhiệt (`ProcessInfo.thermalState`).
  - Đóng gói Universal Binary (`arm64 + x86_64`), ký mã (Code Signing) và Apple Notarization `.dmg`, kèm đánh giá ranh giới trait sẵn sàng cho Linux/Windows.
- **Verification Gates:**
  - [ ] Đo kiểm ngân sách tài nguyên bằng Xcode Instruments (`VM Tracker` + `Energy Log`) đạt chuẩn Mục 7.1: Nghe nhạc nền `≤ 55 MB` RAM / `< 1.5%` CPU / `0%` GPU; Audio Studio + Visualizer `≤ 110 MB` RAM; Video 4K60 HDR `≤ 220 MB` RAM (không bật software AV1/VP9 trên máy không hỗ trợ phần cứng).
  - [ ] Soak test phát liên tục `4 giờ` (xoay vòng 4K60 Video, Morph `M`, 4 Visualizers, chuyển bài Crossfade): tăng trưởng RSS/VRAM ổn định (`< 2%` trôi sau ấm máy, `0` rò rỉ `IOSurface` trong `vmmap`).
  - [ ] Mọi phím cứng Media Key, AirPods, Menu Bar Popover, PiP trên Fullscreen Space, Fullscreen Screensaver (`F` + giải phóng `IOPMAssertion` đúng lúc khi Pause/Esc) và Trackpad Haptic Detent hoạt động ổn định trên macOS 14/15+.
  - [ ] Kiểm tra `cargo clippy --workspace --all-targets -- -D warnings` và toàn bộ bộ unit/integration tests pass 100%.
