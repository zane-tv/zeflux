# Zeflux — Đặc Tả Thiết Kế UI/UX, Hệ Thống Thị Giác & Chuyển Động (Design Specification)

> **Tài liệu kỹ thuật gốc:** Kế thừa tuyệt đối hệ thống Dual-Atmosphere trong [`DESIGN.md`](../DESIGN.md) và đồng bộ hợp đồng kiến trúc GPUI/Rust với [`ARCHITECTURE.md`](./ARCHITECTURE.md).  
> **Đối tượng sử dụng:** Kỹ sư GPUI/Rust, Kỹ sư GPU Shader (WGSL/Metal), Product Designer, và QA Visual Verifier.  
> **Nền tảng mục tiêu:** Native Desktop macOS-first (GPUI 120Hz ProMotion, Apple Silicon/Metal), thiết kế sẵn biên chuẩn cho Windows/Linux.  
> **Phiên bản:** `1.0 — Locked Product & Visual Systems Spec`  
> **Lưu ý:** Đây là đặc tả ban đầu. Các cảnh `Silk` và `Contour` mô tả bên dưới không còn trong app; danh sách hiện hành (`Orb`, `Ridge`, `Aurora`, `Pulse`, `Lyrics`, `Grille`) nằm trong [`DESIGN.md`](../DESIGN.md).

---

## Mục Lục

1. [Tầm Nhìn Sản Phẩm & 11 Quyết Định Đã Khóa](#1-tầm-nhìn-sản-phẩm--11-quyết-định-đã-khóa)
2. [Hệ Thống Dual-Atmosphere & Token Quy Chuẩn](#2-hệ-thống-dual-atmosphere--token-quy-chuẩn)
3. [Kiến Trúc Khung Ứng Dụng Desktop (Native macOS GPUI Shell Anatomy)](#3-kiến-trúc-khung-ứng-dụng-desktop-native-macos-gpui-shell-anatomy)
4. [Bố Cục Khám Phá Chống Rập Khuôn (Anti-Generic Discovery & Library Layouts)](#4-bố-cục-khám-phá-chống-rập-khuôn-anti-generic-discovery--library-layouts)
5. [Unified Seamless Stage — Sân Khấu Hợp Nhất Video ↔ Audio](#5-unified-seamless-stage--sân-khấu-hợp-nhất-video--audio)
6. [Đặc Tả 5 Hệ Thống Hình Ảnh GPU Phản Ứng Âm Thanh](#6-đặc-tả-5-hệ-thống-hình-ảnh-gpu-phản-ứng-âm-thanh)
7. [Đề Xuất Thị Giác Độc Bản Bổ Sung (Curated Non-Generic Visual Proposals)](#7-đề-xuất-thị-giác-độc-bản-bổ-sung-curated-non-generic-visual-proposals)
8. [Thành Phần Đồng Hành Native OS (Desktop Companions)](#8-thành-phần-đồng-hành-native-os-desktop-companions)
9. [Ma Trận Chuyển Động — Precision Spring + Film Optics Choreography](#9-ma-trận-chuyển-động--precision-spring--film-optics-choreography)
10. [Ma Trận Phím Tắt & Command Palette (`⌘K`)](#10-ma-trận-phím-tắt--command-palette-k)
11. [Bảng Thông Số Component GPUI & Visual QA Gate](#11-bảng-thông-số-component-gpui--visual-qa-gate)

---

## 1. Tầm Nhìn Sản Phẩm & 11 Quyết Định Đã Khóa

**Zeflux** là ứng dụng desktop bản địa viết bằng **Rust + GPUI**, hợp nhất trải nghiệm **YouTube Video** và **YouTube Music** thành một **nhạc cụ quang – âm vật lý (Physical Acoustic & Optical Instrument)**. Thay vì lặp lại khuôn mẫu lưới thumbnail tối màu với thanh màu neon công nghiệp của các trình phát đại trà, Zeflux kết hợp ba di sản thẩm mỹ:

- **Sự tiết chế kiến trúc của Dieter Rams / Braun:** Đường nét mảnh chính xác, tỷ lệ rõ ràng, mỗi phần tử điều khiển đều có công năng vật lý trực quan.
- **Sự tinh khiết biên tập Bauhaus (ElevenLabs Editorial Reference):** Giấy kem `Eggshell (#fdfcfc)`, mực đen tuyệt đối `Ink (#000000)`, chữ hiển thị mỏng thì thầm `weight 300`, hình học viên thuốc `9999px`.
- **Quang học phòng chiếu phim (Obsidian Cinema):** Nền obsidian ấm `#0b0a09`, quầng sáng biên thực thời từ khung hình phim (`Ambient Cinema Aura`), và hạt phim `blue-noise` tinh tế.

### Nguyên Tắc Bất Biến: "97% Achromatic Chrome, 100% Chromatic Sound & Film"

> **Quy tắc khóa cứng:** Toàn bộ chrome giao diện (thanh điều hướng, đường kẻ hairline, nhãn nút, nền thẻ, văn bản, thanh Inspector) duy trì **97% sắc độ vô sắc ấm (warm achromatic)**. Hai sắc độ điện quang **Violet Spark (`#0447ff`)**, **Ember Orange (`#ff4704`)** và cầu nối **Rose Harmonic (`#ff3d8b`)** **CHỈ ĐƯỢC PHÉP** xuất hiện bên trong 5 hệ thống GPU audio-reactive visuals, bìa album, khung hình video, và đầu tia playhead sống — **TUYỆT ĐỐI KHÔNG** dùng cho nút CTA chuẩn, chữ sidebar, liên kết hay viền bố cục.

### Bảng Tổng Hợp 11 Quyết Định Sản Phẩm Đã Khóa

| # | Quyết Định Khóa | Quy Chuẩn Thị Giác & Trải Nghiệm | Bề Mặt / GPUI Primitive Ánh Xạ |
|---|---|---|---|
| **D1** | **Dual-Atmosphere Optical Morph** | `Editorial Light` (`#fdfcfc/#f5f3f1/#ebe8e4/#000000`) ↔ `Obsidian Cinema` (`#0b0a09/#141311/#1e1c19/#f7f5f2`) chuyển đổi liên tục qua GPU exposure fade `520ms` (`atmosphere_t: 0.0..1.0`) + `Ambient Cinema Aura`. | `lerp_palette()` mỗi khung hình + uniform `atmosphere_t` truyền vào WGSL shader. |
| **D2** | **Whisper Typography & 9999px Pills** | Display `Waldenburg / Plus Jakarta Sans` trọng lượng `300` duy nhất, tracking `-0.02em`, an toàn dấu tiếng Việt; `Geist Mono` `tabular-nums` cho telemetry; toàn bộ nút/tab/chip/capsule bo `9999px`. | GPUI Text Layout + bundled font fallback stack. |
| **D3** | **Unified Seamless Stage (`M`)** | 1 phím tắt `M` morph bằng GPUI spring (`360ms`) giữa **Cinema Video** và **Audio Studio** (tách luồng video, giữ âm thanh liên tục 0ms gián đoạn + Visualizer + Synced Lyrics). | Chuyển đổi nguồn `gpui::surface()` giữa VideoToolbox `CVPixelBuffer` và `wgpu`/Metal `IOSurface`. |
| **D4** | **Dedicated Anti-Generic Discovery** | Tách biệt **Watch Home** (Hero Magazine + Continue Watching Filmstrip + Asymmetric Subscriptions), **Listen Home** (Audio Sphere Quick Picks + Editorial Vinyl Grid), và **Library / Offline Smart Cache & Local Media**. | GPUI Scrollable Editorial Views trên `Editorial Light`. |
| **D5** | **Custom Frameless Desktop App Bar & Shell** | **Custom Desktop App Bar `52px`** thay thế hoàn toàn titlebar OS mặc định (Monochrome-Until-Hover Window Controls `×`/`–`/`⤢`, Monogram & Context Breadcrumb, Sculpted `34px` `⌘K` Command & Live-Signal Pill, Telemetry Chip, Sliding Dual-Atmosphere Switch, Unified Companion Pill Group), Collapsible Rail (`224px/64px`), Floating Playback Capsule (`68px`, `9999px`). | `WindowDecorations::Client` + `TitlebarOptions { title: None, appears_transparent: true, traffic_light_position: None }` + `WindowControlArea`. |
| **D6** | **Toggleable Right Inspector (5 Tabs)** | Panel `340px` (`280–440px`) với 5 tab studio: `Queue`, `Lyrics` (LRCLIB), `Chapters & Info/Comments` (SponsorBlock), `DSP / EQ` (10-Band EQ, LUFS `-14dB`, Spatial, Crossfade), `Ambient` (Vinyl/Rain/Brown + Sleep Timer). | GPUI Push/Overlay Drawer + `gpui::canvas` cho EQ curve. |
| **D7** | **5 Signature Audio-Reactive GPU Visuals** | (1) Resonant Chromatic Orb, (2) Silk Harmonic Ribbon, (3) Tactile Waveform Scrubber, (4) Ambient Cinema Aura & Reactive Grain, (5) Kinetic Lyrics & Bauhaus Contour Field — độ trễ âm-hình `<8ms`. | `wgpu`/Metal `IOSurface` → `gpui::surface()` & vector `gpui::canvas`. |
| **D8** | **Curated Non-Generic Visual Proposals** | Acoustic Vinyl/Orb Morph, Chapter-Magnetic Haptic Detents, Geist Mono Codec/LUFS Micro-Telemetry Pill, Optical Parallax Hero, Reactive Window Edge Aura, Acoustic Silence Breathing State. | Kết hợp `NSHapticFeedbackManager`, `gpui::canvas`, và shader uniforms. |
| **D9** | **Native OS Desktop Companions** | macOS Menu Bar Popover (`NSStatusItem` + mini-waveform), Always-on-top Floating PiP (`NSPanel` giữ nguyên GPU waveform), Fullscreen Screensaver Visualizer, `MPNowPlayingInfoCenter`. | `zeflux-os` bridge (AppKit / MediaPlayer). |
| **D10** | **Precision Spring + Film Optics & Eco GPU** | 3 tầng chuyển động (`spring_snappy`, `spring_morph`, `optics_atmosphere`), shared-element Card→Stage & Video↔Audio morph, điều tiết tự động `120fps → 30fps → 0fps` theo focus/pin/nhiệt độ. | GPUI Animation Loop + `ProcessInfo.thermalState`. |
| **D11** | **Keyboard-First & Command Palette (`⌘K`)** | Toàn bộ thao tác nghe/xem/morph/DSP/tìm kiếm thực thi tức thì qua phím đơn và Raycast-grade Command Palette (hỗ trợ dán URL YouTube, lọc nhanh tiền tố `>`, `@`, `#`, `/`). | GPUI Global `KeyContext` + Fuzzy Index Engine. |

---

## 2. Hệ Thống Dual-Atmosphere & Token Quy Chuẩn

### 2.1 Cơ Chế Optical Exposure Morph (`atmosphere_t: 0.0 → 1.0`)

Thay vì "bật/tắt dark mode" bằng một cú chớp màu đột ngột, Zeflux mô phỏng **khẩu độ phơi sáng ống kính phim (film exposure fade)**:

- Biến trạng thái liên tục `atmosphere_t: f32` nội suy từ `0.0` (`Editorial Light`) đến `1.0` (`Obsidian Cinema`) trong đúng **`520ms`** theo đường cong `cubic-bezier(0.22, 1, 0.36, 1)` (`optics_atmosphere`).
- Mỗi khung hình 120Hz, `lerp_palette(&light, &cinema, atmosphere_t)` tính bảng màu hiện hành theo không gian màu cảm nhận (perceptual HSLA/Oklab nhằm tránh vùng xám đục ở `t = 0.5`), đồng thời ghi thẳng `atmosphere_t` vào `AudioFrameUniforms` của GPU Shader.
- Nhờ đó, khi `t` tiến về `1.0`: nền `Eggshell` dịu dần thành `Obsidian`, đường `Stone` chìm thành `Soot Hairline`, chữ `Ink` nghịch đảo mượt sang `Chalk`, đồng thời **Ambient Cinema Aura** và **Blue-Noise Film Grain (`2.5%`)** nở sáng dần lên.

```mermaid
stateDiagram-v2
    state "Editorial Light (t = 0.0)" as EditorialLight {
        [*] --> BrowseViews
        state "Watch / Listen / Library" as BrowseViews
        state "Light Audio Studio" as LightAudioStudio
        BrowseViews --> LightAudioStudio : Mở từ Listen Quick Pick
    }

    state "Obsidian Cinema (t = 1.0)" as ObsidianCinema {
        [*] --> CinemaVideoStage
        state "Cinema Video Stage (16x9 + Aura)" as CinemaVideoStage
        state "Obsidian Audio Studio (GPU Visuals)" as ObsidianAudioStudio
        state "Fullscreen Screensaver (0px)" as FullscreenVisualizer
        CinemaVideoStage --> ObsidianAudioStudio : Nhấn M (spring_morph 360ms)
        ObsidianAudioStudio --> CinemaVideoStage : Nhấn M (spring_morph 360ms)
        ObsidianAudioStudio --> FullscreenVisualizer : Nhấn F
    }

    [*] --> EditorialLight
    EditorialLight --> ObsidianCinema : 520ms optics_atmosphere (Mở Video / Bấm L)
    ObsidianCinema --> EditorialLight : 520ms optics_atmosphere (Về Browse / Bấm L)
```

#### Quy Tắc Tự Động vs Ghi Đè Thủ Công (`L`)

| Ngữ Cảnh Màn Hình | Atmosphere Mặc Định | Cho Phép Ghi Đè Bằng Phím `L` | Ghi Chú Hành Vi |
|---|---|---|---|
| **Watch Home / Listen Home / Library** | `Editorial Light` (`t = 0.0`) | Có (tùy chọn giữ Obsidian nếu user khóa) | Mặc định luôn mở giấy `Eggshell` sạch, thoáng |
| **Stage — Cinema Video Mode** | `Obsidian Cinema` (`t = 1.0`) | Có (hiển thị badge `Manual Light`, tắt Aura) | Tự động morph sang Obsidian khi vào phát video |
| **Stage — Audio Studio Mode** | Kế thừa Atmosphere hiện tại (mặc định `Obsidian` khi morph từ Video, `Editorial Light` khi mở từ Listen Quick Pick) | Có — trọng tâm trải nghiệm Dual-Atmosphere | Cả 4 Visualizer đều có bản tinh chỉnh riêng cho Light & Obsidian |
| **Fullscreen Screensaver Visualizer (`F`)** | `Obsidian Cinema` (`t = 1.0`) | Có (`L` chuyển giữa Paper Gallery Light & Dark Nebula) | Tràn viền `0px`, tự ẩn HUD sau `3.0s` |

---

### 2.2 Bảng Token Màu Quy Chuẩn (Đồng Bộ 100% Với `DESIGN.md`)

#### A. Atmosphere A — Editorial Light (`atmosphere_t = 0.0`)

| Tên Màu | Hex | Token | GPUI `Rgba` | Vai Trò & Tương Phản |
|---|---|---|---|---|
| **Eggshell** | `#fdfcfc` | `--surface-canvas` | `rgb(0xfdfcfc)` | Nền cửa sổ chính, nút outline pill, thẻ nổi — dịu mắt như giấy mỹ thuật, không chói `#ffffff` |
| **Warm Taupe** | `#f5f3f1` | `--surface-panel` | `rgb(0xf5f3f1)` | Editorial Rail, Hero Feature Card, Inspector Panel, Album Studio Cards |
| **Stone** | `#ebe8e4` | `--surface-plate` | `rgb(0xebe8e4)` | Đường chia hairline `1px` (`0.5px` Retina), icon plate, trạng thái hover well, thanh track scrubber chưa chạy |
| **Pebble** | `#dcd8d2` | `--border-strong` | `rgb(0xdcd8d2)` | Viền nút outline pill, track slider, thanh waveform chưa phát ở Editorial Light |
| **Ink** | `#000000` | `--text-primary` | `rgb(0x000000)` | Tiêu đề display, nền CTA pill chính, nhãn điều hướng active, đỉnh waveform đã phát (WCAG `20.5:1` trên Eggshell) |
| **Graphite** | `#44403b` | `--text-secondary` | `rgb(0x44403b)` | Tên kênh, nghệ sĩ, tiêu đề nhóm trong Inspector (WCAG `10.1:1`) |
| **Smoke** | `#777169` | `--text-muted` | `rgb(0x777169)` | Lượt xem, mô tả ngắn, mục điều hướng chưa chọn, timestamp phụ (WCAG `4.8:1`) |
| **Ash** | `#a59f97` | `--text-tertiary` | `rgb(0xa59f97)` | Gợi ý phím tắt keycap, micro-telemetry thứ cấp, nhãn chú thích chân trang |

#### B. Atmosphere B — Obsidian Cinema (`atmosphere_t = 1.0`)

| Tên Màu | Hex | Token | GPUI `Rgba` | Vai Trò & Tương Phản |
|---|---|---|---|---|
| **Obsidian** | `#0b0a09` | `--cinema-canvas` | `rgb(0x0b0a09)` | Nền sân khấu phim đen ấm — tuyệt đối không dùng đen lạnh `#000010` hay `#000000` phẳng |
| **Basalt** | `#141311` | `--cinema-panel` | `rgb(0x141311)` | Editorial Rail, Right Inspector Drawer, thẻ cinema cấp 1 |
| **Cinder** | `#1e1c19` | `--cinema-plate` | `rgb(0x1e1c19)` | Hover well, nền kính mờ Floating Capsule (`rgba(30, 28, 25, 0.72)`), track thanh trượt EQ |
| **Soot Hairline** | `#2a2723` | `--cinema-border` | `rgb(0x2a2723)` | Đường viền `1px`, kết hợp hairline quang học `rgba(255, 250, 244, 0.09)` & mép sáng đỉnh `rgba(255, 255, 255, 0.06)` |
| **Waveform Slate** | `#2e2b27` | `--cinema-wave-unplayed` | `rgb(0x2e2b27)` | Thanh waveform chưa phát trên nền Obsidian (đủ tách khối mà không gây nhiễu) |
| **Chalk** | `#f7f5f2` | `--cinema-text-primary` | `rgb(0xf7f5f2)` | Tiêu đề chính, dòng lyric active, nền nút CTA pill chính trong Cinema (WCAG `18.3:1` trên Obsidian) |
| **Sandstone** | `#b8b2aa` | `--cinema-text-secondary` | `rgb(0xb8b2aa)` | Tên nghệ sĩ, metadata phụ, lyric chưa tới/đã qua (WCAG `9.6:1`) |
| **Umber** | `#7a746c` | `--cinema-text-muted` | `rgb(0x7a746c)` | Timestamp, micro-telemetry tĩnh, điều khiển bị khóa (WCAG `4.5:1`) |

#### C. Chromatic Visual Sparks & Semantic Micro-Signals (Giới Hạn Nghiêm Ngặt)

| Tên Màu | Hex | Token | Phạm Vi Cho Phép Duy Nhất |
|---|---|---|---|
| **Violet Spark** | `#0447ff` | `--spark-violet` | Băng năng lượng sub-bass/khúc xạ lõi trong Resonant Orb, Silk Ribbon, Contour Field. **Cấm dùng cho UI chrome.** |
| **Ember Orange** | `#ff4704` | `--spark-ember` | Đỉnh vocal/beat dispersion trong Orb, Silk Ribbon, và tia đầu phát (`playhead spark`) rộng `2px` trên Tactile Waveform Scrubber. **Cấm dùng cho nút/text.** |
| **Rose Harmonic** | `#ff3d8b` | `--spark-rose` | Cầu nối trung tần bên trong gradient shader của Orb & Ribbon. **Cấm dùng ngoài shader.** |
| **Sponsor Skip Mint** | `#12a574` | `--semantic-sponsor` | Vạch đánh dấu đoạn SponsorBlock cao `3px` dưới chân Waveform Scrubber và chấm chỉ báo `6px` trong toast tự bỏ qua. |
| **Live Signal** | `#e53935` | `--semantic-live` | Chấm tròn `6px` duy nhất trên nhãn phát trực tiếp (`LIVE`) và đèn báo đang thu `Live Mic FFT`. |

---

### 2.3 Hệ Thống Typography Đa Ngôn Ngữ & An Toàn Dấu Tiếng Việt

Zeflux xử lý đồng thời tiêu đề YouTube & lời bài hát tiếng Anh, **tiếng Việt đầy đủ dấu chồng** (`ế`, `ộ`, `ử`, `ặ`, `ẫ`) và CJK. Trọng lượng `300` phải giữ được sự thanh thoát mà không bị cắt đỉnh dấu hay gãy nét trên màn hình Retina và non-Retina.

| Vai Trò | Stack Chính | Fallback Tiếng Việt & Desktop Bundled | Trọng Lượng |
|---|---|---|---|
| **Display (`--font-display`)** | `Waldenburg`, `Söhne Leicht` | `Plus Jakarta Sans` (`300`) → `Inter` (`300`) | **`300` (Light ONLY)** |
| **UI & Body (`--font-sans`)** | `Inter` | `Be Vietnam Pro` → `-apple-system` | `400` (Regular), `500` (Medium) |
| **Technical Mono (`--font-mono`)** | `Geist Mono` | `JetBrains Mono` → `SF Mono` | `400` (Regular) |

#### Bảng Type Scale Chính Xác

| Token | Size | Weight | Line Height | Letter Spacing | GPUI Padding An Toàn Dấu | Ứng Dụng Cụ Thể |
|---|---|---|---|---|---|---|
| `--text-hero` | `48px` | `300` | `1.08` (`52px`) | `-0.02em` (`-0.96px`) | `py: 4px` (chống cắt dấu mũ) | Editorial Magazine Hero title, Full-Stage Track Title |
| `--text-lyric-active` | `38px` | `300` | `1.22` (`46px`) | `-0.02em` (`-0.76px`) | `py: 2px` | Kinetic Synced Lyrics (dòng đang hát) |
| `--text-heading` | `36px` | `300` | `1.16` (`42px`) | `-0.02em` (`-0.72px`) | `py: 2px` | Tiêu đề không gian (`Watch`, `Listen`, `Library`) |
| `--text-heading-sm` | `28px` | `300` | `1.18` (`33px`) | `-0.02em` (`-0.56px`) | `py: 2px` | Tiêu đề video trên Stage, tiêu đề Album/Playlist |
| `--text-subheading` | `18px` | `400` | `1.45` (`26px`) | `0` | `0` | Tiêu đề hàng biên tập, tiêu đề panel Inspector |
| `--text-body` | `15px` | `400` | `1.50` (`22.5px`) | `+0.01em` | `0` | Tiêu đề thẻ media, mô tả, bình luận |
| `--text-ui` | `13px` | `500` | `1.35` (`18px`) | `+0.01em` | `0` | Nút pill, mục điều hướng Rail, dòng Command Palette |
| `--text-caption` | `12px` | `400` | `1.40` (`17px`) | `+0.01em` | `0` | Tên kênh, lượt xem, năm phát hành, phụ đề thẻ |
| `--text-mono-micro` | `11px` | `400` | `1.45` (`16px`) | `+0.03em` | `0` | Timecode (`02:14 / 04:38`), `OPUS 160K`, `4K60 HDR`, `LUFS -14.0`, keycap (`⌘K`, `M`, `V`) |

> **Quy tắc `tabular-nums` bắt buộc:** Mọi bộ đếm thời gian, tần số EQ (`32Hz`–`16kHz`), độ lợi (`+2.5 dB`), chỉ số `LUFS`, FPS, và thời lượng hàng đợi đều phải bật `font-variant-numeric: tabular-nums` để chữ số không rung ngang theo từng giây phát.

---

### 2.4 Lưới Không Gian, Bán Kính Đồng Tâm & Độ Nổi Quang Học

- **Base Grid:** `4px` (`4, 8, 12, 16, 20, 24, 32, 40, 48, 64`).
- **Quy Tắc Bán Kính Đồng Tâm (Concentric Border Radii):**

| Phần Tử | Border Radius | Nguyên Lý Hình Học |
|---|---|---|
| Nút Pill, Tabs, Filter Chips, Unified Command Pill, Floating Playback Capsule | `9999px` | Hình bóng viên thuốc đặc trưng không thỏa hiệp |
| Editorial Magazine Hero Card & Video Stage Frame | `24px` (`0px` khi Fullscreen) | Độ bo khung phim kiến trúc |
| Standard Media Cards & Inspector Panels | `20px` | Sự mềm mại vật lý trên nền giấy/obsidian |
| Command Palette, Menu Bar Popover, Floating PiP Mini-Player | `18px` | Cửa sổ kính nổi macOS sắc nét |
| Media Thumbnail lồng bên trong Card | `14px` | Đồng tâm chính xác: `outer 20px − padding 6px = 14px` |
| Text Inputs & Keyboard Shortcut Keycaps | `6px` | Tương phản thực dụng tinh tế bên cạnh pill tròn |

- **Độ Nổi & Đường Kẻ Hairline (Zero Muddy Drop Shadows):**
  - **Editorial Light Hairline:** `1px solid #ebe8e4` (kết xuất `0.5px` vật lý trên màn hình `2x` Retina trong GPUI).
  - **Obsidian Cinema Hairline:** `1px solid rgba(255, 250, 244, 0.09)` + viền phản chiếu đỉnh `inset 0 1px 0 rgba(255, 255, 255, 0.06)` + viền phụ `rgba(255, 252, 245, 0.08)`.
  - **Whisper Shadow** *(chỉ dùng cho Floating Playback Capsule, Command Palette, và Floating PiP)*:
    - Light: `0 0 0 1px rgba(0, 0, 0, 0.06), 0 8px 28px rgba(24, 20, 16, 0.08)`
    - Cinema: `0 0 0 1px rgba(255, 250, 244, 0.10), 0 16px 48px rgba(0, 0, 0, 0.55)`

---

### 2.5 Hệ Thống Nhận Diện Thương Hiệu & Biểu Trưng Quang Học (Brand Identity & Logo System)

> **Tài liệu nguồn chuẩn:** Toàn bộ file SVG master, macOS Dock Icon, bảng nhận diện `3200×2400` và mã nguồn `gpui::PathBuilder` nằm tại [`assets/brand/LOGO_SYSTEM.md`](../assets/brand/LOGO_SYSTEM.md).

#### A. Ý Tưởng — *The Resonant Aperture / Kinetic Flux "Z"* (`64×64` Euclidean Modular Grid)

Zeflux bác bỏ hoàn toàn các sáo ngữ media (không tam giác Play YouTube, không 3 thanh equalizer dọc, không khối gradient bo tròn vô hồn). Biểu trưng là một **khí cụ quang – âm hình học thuần Euclid (`0° / 45° / 90°`)**:

- **Hai lưỡi lăng kính đối xứng tâm `180°` (`UPPER_BLADE` & `LOWER_BLADE`):** Biểu trưng cho 2 bầu khí quyển đối lập cân bằng (`Editorial Light ↔ Obsidian Cinema`) và cửa trập anamorphic của máy chiếu phim; dùng `currentColor` để tự nghịch đảo sắc nét giữa `Ink (#000000)` và `Chalk (#f7f5f2)`.
- **Khe quang học chéo `45°` (`58 < x + y < 70`):** Rãnh âm bản rộng `12u` (`8.49u ⊥`) chạy xuyên tâm `x + y = 64`, đóng vai trò trục pha sóng âm và khe khẩu độ.
- **Tỷ lệ vàng trong khe `3 : 6 : 3`:** Ở phiên bản Optical Mark (`≥ 18px`) và macOS App Icon, tia khúc xạ Fresnel **`OPTICAL_BEAM`** (`6u`, `61 ≤ x + y ≤ 67`, chuyển sắc `#0447ff → #ff3d8b → #ff4704`) đi qua chính giữa khe, cách đều 2 lưỡi lăng kính đúng `3u` không khí mỗi bên. Khi phát nhạc, chỉ riêng tia khúc xạ này được phép thở nhẹ theo `rms` / `beat_pulse` trong khi 2 lưỡi lăng kính đứng bất động sắc như dao.

```text
  64×64 EUCLIDEAN MODULAR GRID (Active Glyph 48×48 · Inset 8u · Stroke 12u · Slit 12u [3:6:3])
  0   8                    32              50 53 56  64
  +---+---------------------+---------------+--+--+---+ 0
  |   +=====================================+  +--+   | 8   <- UPPER_BLADE (y=8..20, 12u)
  |   |       UPPER APERTURE PRISM         /  /  /|   |        OPTICAL_BEAM tip (53,8)-(56,11)
  |   +=============+                     /  /  / |   | 20
  |                /      12u SLIT       /  /  /+--+  | 26  <- LOWER_BLADE diagonal cap
  |               /       (3:6:3)       /  /  / /  |  |
  |   +----------+                     /  /  / /   |  | 38  <- UPPER_BLADE diagonal foot
  |   |  +----------------------------+  /  / +====+  | 44  <- LOWER_BLADE (y=44..56, 12u)
  |   +--+  +=====================================+   | 56  <- OPTICAL_BEAM foot (8,53)-(11,56)
  +---+--+--+-------------------------------------+---+ 64
```

#### B. Quy Tắc Thang Kích Thước, Clearspace & `16px` Menu Bar Monochrome Discipline

| Kích Thước Hiển Thị | Tài Sản Chuẩn (`assets/brand/`) | Quy Tắc Ứng Dụng Bắt Buộc |
|---|---|---|
| **`16px – 18px`** | [`zeflux-mark-mono.svg`](../assets/brand/zeflux-mark-mono.svg) | **Đơn sắc tuyệt đối (`currentColor`)** — bắt buộc cho **macOS Menu Bar (`NSStatusItem`)** và Favicon `16×16`. **Ẩn hoàn toàn tia màu dưới `18px`** để khe `12u` (`3.0px` ngang / `2.12px ⊥` khớp pixel nguyên) giữ hình bóng sắc lẹm. |
| **`18px – 28px`** | [`zeflux-mark.svg`](../assets/brand/zeflux-mark.svg) / `zeflux-mark-mono.svg` | Optical dual-tone cho **Custom `52px` App Bar (`#zeflux-appbar-logo`, `18–20px`)**; bản đơn sắc cho Collapsed Editorial Rail (`64px`) và Menu Bar Popover header (`16px`). |
| **`32px – 64px`** | [`zeflux-wordmark-light.svg`](../assets/brand/zeflux-wordmark-light.svg) & [`zeflux-wordmark-dark.svg`](../assets/brand/zeflux-wordmark-dark.svg) | Horizontal lockup `220×48` vector thuần (zero font dependency) cho **Expanded Editorial Rail (`224px`)**, Empty States, và **About Zeflux Modal**. |
| **`64px – 1024px`** | [`zeflux-app-icon-dark.svg`](../assets/brand/zeflux-app-icon-dark.svg) & [`zeflux-app-icon-light.svg`](../assets/brand/zeflux-app-icon-light.svg) | **macOS `.icns` Dock App Icons** (`512×512` → `1024×1024` @2x, Apple Sequoia G2 superellipse `412×412` trong biên bóng `50px`): bản chính **Obsidian Cinema Anodized** (nhôm đen + buồng thấu kính tròn âm `r = 166` + lõi Fresnel + 2 lưỡi Chalk-Titanium) và bản tùy chọn **Editorial Ceramic Light** (gốm matte Eggshell `#fdfcfc → #ede9e3` + 2 lưỡi Ink `#0b0a09`). |

- **Clearspace tối thiểu:** `0.25 × W` (`12u`) quanh Standalone Mark; bằng chiều cao chữ `x` (`22u` trong khung `220×48`) quanh Horizontal Wordmark.
- **Tích hợp GPUI Native 120Hz (0 sai số `f32`):** Toàn bộ đỉnh trên lưới `64×64` đều là phân số nhị phân chính xác (`k / 64`) — `UPPER_BLADE`, `LOWER_BLADE`, `OPTICAL_BEAM` trong `zeflux-ui/src/brand_mark.rs` (`zeflux_brand_mark()` trên `gpui::canvas` + `PathBuilder`, tự tắt `OPTICAL_BEAM` khi `size < 18.0px`). Tổng quan bảng nhận diện xem tại [`assets/brand/zeflux-brand-board.png`](../assets/brand/zeflux-brand-board.png).

---

## 3. Kiến Trúc Khung Ứng Dụng Desktop (Native macOS GPUI Shell Anatomy)

### 3.1 Sơ Đồ Khung Ứng Dụng Tổng Thể (ASCII Master Wireframe — `1440 × 900`)

```text
+----------------------------------------------------------------------------------------------------------+
| (•)(•)(•) | [|] (‹ ›) [Z · Watch]   ( ||| Search YouTube, Music, URL... [⌘K] )  [OPUS·120Hz] (Ed◐Ci) [≡PI]| <- Custom App Bar 52px
+--------------------+--------------------------------------------------------------+----------------------+
|  zeflux  (•)       |                                                              | Queue|Lyr|Ch|EQ|Amb  | <- Inspector Top
+--------------------+                                                              +----------------------+
|                    |   MAIN WORKSPACE CANVAS                                      |                      |
|  [ Watch        ]  |   (Editorial Light #fdfcfc  <-->  Obsidian Cinema #0b0a09)   |  TOGGLEABLE RIGHT    |
|  ( Listen       )  |                                                              |  INSPECTOR           |
|  ( Stage    ||| )  |   Padding ngang: 32px (1440px) / 24px (1280px)               |  Width: 340px        |
|  ( Library      )  |   Padding đáy:   104px (chừa không gian cho Floating Capsule)|  (Resize: 280–440px) |
|  ( Offline/Local)  |                                                              |                      |
|                    |   Chế độ hoạt động:                                          |  1px Hairline Border |
|  SUBSCRIPTIONS     |   - Watch Home (Editorial Magazine Hero + Filmstrip)         |  trái tách bề mặt    |
|  (o) Nils Frahm  • |   - Listen Home (Audio Sphere Quick Picks + Album Studio)    |  Warm Taupe #f5f3f1  |
|  (o) A24 Acoustics |   - Unified Stage (Cinema Video 16:9 <-> Audio Studio GPU)   |  / Basalt #141311    |
|  (o) Cercle      • |   - Library / Offline Smart Cache & Local Media              |                      |
|  (o) NPR Tiny Desk |                                                              |                      |
|                    |                                                              |                      |
|  PLAYLISTS         |                                                              |                      |
|   # Late Night     |      +------------------------------------------------+      |                      |
|   # Acoustic Study |      | [44px] Title · OPUS  |< (>) >| |||i|||||•||||  |      |                      |
|                    |      |        Artist        [M] [V]  [Vol] [P] [I]    |      |                      |
+--------------------+      +------------------------------------------------+      |                      |
| [+ Local] [Mic FFT]|             ^ Floating Playback Capsule (68px, 9999px)       |                      |
+--------------------+--------------------------------------------------------------+----------------------+
  Editorial Rail                    Floating margin-bottom: 16px                       Inspector 340px
  224px (or 64px)                   Max-width: 860px (căn giữa vùng Main)              (ẩn khi đóng)
```

---

### 3.2 Custom Frameless Desktop App Bar (`height: 52px`)

Zeflux **loại bỏ hoàn toàn thanh tiêu đề mặc định của hệ điều hành** để chế tác một **Custom Hardware-Grade Desktop App Bar (`52px`)** nhất quán trên macOS/Linux/Windows và tuân thủ tuyệt đối kỷ luật Dual-Atmosphere (97% vô sắc ấm):

- **Kiến trúc GPUI Client-Side Chrome:** Khởi tạo cửa sổ với `WindowDecorations::Client` cùng `TitlebarOptions { title: None, appears_transparent: true, traffic_light_position: None }`, ẩn sạch các nút `NSWindowButton` mặc định trên macOS qua `objc2-app-kit` (`standardWindowButton:` → `setHidden(true)`), và gán vùng tương tác bản địa `WindowControlArea::Close`, `WindowControlArea::Minimize`, `WindowControlArea::Maximize`, và `WindowControlArea::Drag` trực tiếp lên phần tử GPUI.
- **Kéo & Zoom Cửa Sổ Bản Địa:** Mọi khoảng trống giữa 3 vùng của App Bar là vùng `WindowControlArea::Drag`; **double-click** vào vùng trống kích hoạt native macOS `zoom:` (hoặc chuyển nhanh chế độ Theater Focus khi đang ở Stage).

```text
  TRẠNG THÁI NGHỈ (RESTING — 97% ACHROMATIC) · HEIGHT: 52px
  +----------------------------------------------------------------------------------------------------------+
  |  (•) (•) (•)  |  [|]  ( ‹  › )  ( [Z] Watch )     [WindowControlArea::Drag]                              |
  |  ^ 11px muted |   ^    ^52px     ^ Brand & Route                                                         |
  |    stone/char |                                                                                          |
  |               |   ( |||  Search YouTube, Music, paste URL...        [⌘K] )     <-- Center 34px Pill      |
  |                                                                                                          |
  |               |   ( OPUS 160K · 120Hz )  ( [Editorial] ◐ Cinema )  ( [|||] [P] [I] )  <-- Right Cluster  |
  +----------------------------------------------------------------------------------------------------------+

  HOVER TRÊN CỤM WINDOW CONTROLS (REVEALS MICRO-GLYPHS & MUTED SEMANTIC TINTS):
  [ (×) (–) (⤢) ]  -> Close (#d9534f muted) · Minimize (#d4a038 muted) · Zoom/Fullscreen (#4f9c6b muted)
```

| Vùng | Thành Phần | Kích Thước & Vị Trí | Trạng Thái & Hành Vi Chi Tiết |
|---|---|---|---|
| **Left Zone** | **Custom Monochrome-Until-Hover Window Controls** (`Close`, `Minimize`, `Maximize`) | 3 nút tròn `11 × 11px`, `gap: 8px`, `pl: 16px` (vùng hit-target `22 × 22px` quanh mỗi nút, gắn `WindowControlArea`) | **Resting:** hoàn toàn vô sắc ấm (`#dcd8d2` Pebble ở Light / `#33302c` Cinder ở Obsidian, viền `0.5px` tinh tế) để không bao giờ xung đột với nền giấy `Eggshell` hay rạp `Obsidian`. **Hover cụm:** hiện đồng thời micro-glyph căn giữa siêu nét `×`, `–`, `⤢` (`stroke: 1.25px`) cùng sắc độ ngữ nghĩa tiết chế; cửa sổ inactive tự hạ `opacity: 0.45`. |
| **Left Zone** | Hairline Vertical Divider | `width: 1px`, `height: 14px`, `mx: 10px` | Màu `--surface-plate` (`#ebe8e4`) ở Light / `--cinema-border` (`#2a2723`) ở Cinema |
| **Left Zone** | Rail Toggle (`⌘\`), History Capsule (`‹ ›`), & **Workspace Context Pill** | Rail toggle `28 × 28px` (`9999px`); History capsule `52 × 28px` (`9999px`, `1px` hairline); Context Pill `height: 28px`, `px: 10px`, `gap: 7px` | Context Pill chứa khe Zeflux Geometric Monogram (`18 × 18px`, `#zeflux-appbar-logo`, tham chiếu `assets/brand/LOGO_SYSTEM.md`) + breadcrumb ngữ cảnh sống động (`Watch`, `Listen`, `Cinema · 4K60`, `Audio Studio · Orb`). |
| **Center Zone** | **Sculpted Command & Live-Signal Pill (`⌘K`)** | `width: clamp(280px, 34vw, 440px)`, `height: 34px`, `radius: 9999px`, `px: 12px`, `gap: 8px` | Nền `--surface-panel`, viền hairline `1px` + **inset specular top highlight** (`inset 0 1px 0 rgba(255,255,255,0.75)` Light / `rgba(255,255,255,0.06)` Cinema). Trái là kính lúp `13px` khi dừng và tự chuyển thành **live micro-audio pulse (`14 × 12px`)** khi đang phát; giữa là prompt tìm kiếm/dán URL `--text-muted`; phải là keycap `⌘K` (`Geist Mono 11px`, `radius: 6px`). |
| **Right Zone** | **Live Signal Telemetry Chip** | `height: 28px`, `px: 10px`, `radius: 9999px`, `Geist Mono 11px tabular-nums` | Hiển thị tức thời `OPUS 160K · 120Hz` hoặc `4K60 HDR · VT HW` (chuyển thành `... · ECO` khi Eco bật). Click trực tiếp để chuyển vòng **Eco Mode** (`Auto/120Hz ↔ Eco 30Hz`). |
| **Right Zone** | **Dual-Atmosphere Sliding Segmented Switch** (`Editorial` ◐ `Cinema`) | `height: 28px`, `padding: 2px`, `radius: 9999px`, `gap: 2px` | Chứa 2 nhãn `Editorial` và `Cinema` kèm biểu tượng ◐; viên trượt (sliding thumb `Ink` / `Chalk`) di chuyển bằng `spring_snappy` (`420 / 32 / 1.0`), đồng bộ 2 chiều với phím `L`. |
| **Right Zone** | **Unified Companion Pill Group** (Menu Bar, PiP `P`, Inspector `I`) | 1 khung pill liền khối `height: 28px`, `padding: 2px`, `radius: 9999px`, `pr: 14px` (0 nút rời rạc) | Gom 3 công cụ đồng hành desktop vào một khối hairline duy nhất: nút Menu Bar Popover (hiển thị live mini-bars siêu nhỏ khi đang phát), PiP (`P`), và Inspector (`I`). Nút đang mở dùng active fill `Ink`/`Chalk` + icon nghịch đảo. |

#### Obsidian Cinema Auto-Immersion Cho Custom App Bar

- Khi bước vào **Cinema Video Mode** (`atmosphere_t = 1.0`), Custom App Bar tự động dịu xuống trạng thái **whisper-translucent cinema chrome** (`opacity: 0.72`, `backdrop-filter: blur(18px)` kết hợp `NSVisualEffectView` vibrancy phía sau) và hòa mờ thêm theo chu kỳ idle `2.5s` để không bao giờ chia cắt sự chú ý khỏi khung hình 16:9.
- Ngay khi con trỏ di chuyển vào vùng `64px` mép trên cửa sổ hoặc người dùng bấm `⌘K` / `L` / `I`, App Bar trượt mượt về `opacity: 1.0` sắc nét trong **`160ms`** (`cinema_hud_fade`).

---

### 3.3 Collapsible Editorial Rail (`224px` Expanded / `64px` Collapsed)

Nằm trên nền `--surface-panel` (`#f5f3f1` Light / `#141311` Cinema), phân tách với Main Workspace bằng `1px` hairline (`0.5px` Retina).

```text
EXPANDED (224px)                    COLLAPSED (64px)
+------------------------+          +--------+
|  zeflux  (•)           | 44px     |  z (•) |
+------------------------+          +--------+
|  [ ● Watch          ]  | 36px     |  [ ● ] |  <- Tooltip hover sau 280ms
|    ○ Listen            | 36px     |    ○   |
|    ◈ Stage       |||   | 36px     |    ◈   |  <- Chấm sống khi đang phát
|    ▤ Library           | 36px     |    ▤   |
|    ↓ Offline & Local   | 36px     |    ↓   |
+------------------------+          +--------+
|  SUBSCRIPTIONS     v   | 28px     |  (o)   |  <- Avatar 26px căn giữa
|  (o) Nils Frahm     •  | 32px     |  (o)   |
|  (o) A24 Acoustics     | 32px     |  (o)   |
|  (o) Cercle         •  | 32px     |  (o)   |
|  (o) Teenage Eng.      | 32px     |        |
|                        |          |        |
|  PLAYLISTS         v   | 28px     |        |
|   # Studio Focus   14  | 30px     |        |
|   # Late Cinema    09  | 30px     |        |
+------------------------+          +--------+
|  [+ Import]  [Mic •]   | 44px     |  [ + ] |
+------------------------+          +--------+
```

| Phần Tử Trong Rail | Thông Số Đo Lường Chính Xác | Quy Cách Trạng Thái |
|---|---|---|
| **Wordmark Header** | `height: 44px`, `px: 14px`; Expanded hiển thị **Custom Vector Wordmark** (`zeflux-wordmark-light/dark.svg`, `110 × 24px`); Collapsed (`64px`) hiển thị `zeflux-mark-mono.svg` (`20 × 20px`) căn giữa | Tia khúc xạ trong biểu trưng thở nhẹ theo `rms`/`beat_pulse` khi đang phát (2 lưỡi lăng kính giữ tĩnh `currentColor` Ink ↔ Chalk). Click vào Wordmark (hoặc `⌘K` → `About Zeflux`) mở **About & Brand Identity Modal** trưng bày 2 biểu tượng macOS Dock (`Obsidian Cinema` & `Editorial Ceramic Light`). |
| **Primary Nav Pill** | `height: 36px`, `px: 12px`, `mx: 10px`, `radius: 9999px`, `gap: 10px`, font `--text-ui` (`13px / 500`) | **Active:** nền `Ink #000000` + chữ `Eggshell #fdfcfc` (Light); nền `Chalk #f7f5f2` + chữ `Obsidian #0b0a09` (Cinema). **Hover:** `--surface-plate`. **Sliding Indicator:** dùng `spring_snappy` |
| **Stage Live Indicator** | 3 vạch micro-spectrum rộng `2px`, cao biến thiên `3–11px` bên phải mục `Stage` | Chỉ hiển thị khi có phiên media đang nạp; hoạt hóa ở `30fps` theo `metrics.bass/mid/treble` |
| **Section Header** | `height: 28px`, `px: 16px`, `mt: 16px`, `Geist Mono 10px` uppercase tracking `+0.08em`, màu `--text-tertiary` | Click để đóng/mở nhóm bằng `spring_snappy` |
| **Subscription Item** | `height: 32px`, `px: 12px`, `mx: 10px`, `radius: 9999px`, avatar tròn `22 × 22px`, `gap: 8px` | Chấm unread `5px` màu `--text-primary` (`opacity 0.65`) ở mép phải — không dùng chấm đỏ gây lo âu |
| **Rail Footer** | `height: 44px`, `px: 10px`, viền đỉnh `1px` hairline; 2 nút pill phụ (`+ Local Audio` & `Mic FFT`) | Khi `Mic FFT` đang hoạt động: xuất hiện chấm `--semantic-live` (`#e53935`, `6px`) theo đúng quy tắc `DESIGN.md` |

---

### 3.4 Floating Playback Capsule (`height: 68px`, `radius: 9999px`)

Trái tim điều khiển luôn hiện diện: nổi cách đáy vùng Main Workspace đúng `16px`, `max-width: 860px`, `min-width: 580px` (tự co dãn gọn về `calc(100% - 32px)` khi thu hẹp cửa sổ).

```text
+====================================================================================================+
|  [ 44×44 ]  Spaces (Live in Berlin)          |<  ( ▶ )  >|   02:14  |||||█|||||||||•|||||  04:38   |
|  [Artwork]  Nils Frahm  [OPUS 160K]                          [========= mint =========]            |
|                                               [ Video | Audio (M) ] [V] [)))──o] [P] [I]           |
+====================================================================================================+
   ^ Left 220px                                 ^ Center Flex (Transport + Scrubber)      ^ Right 210px
```

*(Ghi chú bố cục 1 hàng chuẩn ở chiều rộng ≥ 760px: Left `210px` | Transport `108px` | Inline Tactile Waveform Scrubber `flex: 1` (`min-w: 180px`, có timecode 2 đầu) | Action Cluster `196px`.)*

| Khu Vực | Thành Phần | Kích Thước Chính Xác | Tương Tác & Micro-Details |
|---|---|---|---|
| **Capsule Container** | Glass Pill Container | `height: 68px`, `px: 12px`, `radius: 9999px`, `backdrop-blur: 20px` | Light: `rgba(253, 252, 252, 0.84)` + Whisper Shadow Light; Cinema: `rgba(30, 28, 25, 0.72)` + hairline `rgba(255, 250, 244, 0.10)` + Whisper Shadow Cinema |
| **Left — Media Anchor** | Artwork / Live Mini-Preview + Metadata | Thumb `44 × 44px` (`radius: 9999px` cho Audio hoặc `12px` cho Video), `gap: 10px`; Title `13px / 500` truncate; Artist `12px / 400` `--text-muted` + badge `OPUS` / `4K60` (`Geist Mono 10px`) | Click vào Artwork thực hiện **Shared-Element Morph** phóng mượt sang Unified Stage. Khi đang xem Cinema, thumb hiển thị mini-frame video sống |
| **Center-Left — Transport** | Prev, Play/Pause, Next | Prev/Next: `28 × 28px`; **Play/Pause Primary Circle:** `38 × 38px`, `radius: 9999px` | Play/Pause dùng nền `Ink #000000` (Light) / `Chalk #f7f5f2` (Cinema), icon đối lập. Nhấn co tỷ lệ `0.94` với `spring_snappy` |
| **Center-Right — Scrubber** | **Inline Tactile Waveform Scrubber** | `flex: 1`, `min-width: 170px`, `height: 36px` (vùng hit-target `44px`); 2 đầu đặt timecode `Geist Mono 11px` `tabular-nums` | Vẽ bằng `gpui::canvas` 120Hz (chi tiết mục 6.4). Hover bật floating pill phía trên capsule (`-10px`) hiện chính xác `02:14 · Chapter 03: Sub-Bass Study` |
| **Right — Studio Cluster** | Morph Pill (`M`), Visualizer (`V`), Volume Popover/Slider, PiP (`P`), Inspector (`I`) | Morph Pill `height: 30px`, `px: 10px`, `radius: 9999px`; Icon buttons `30 × 30px`, `gap: 4px` | Nút `M` hiển thị trạng thái đang ở `Video` hay `Audio` bằng trượt nội bộ. Volume là icon + thanh trượt ngang `64px` (ẩn thành vertical popover khi capsule `< 680px`) |

---

### 3.5 Toggleable Right Inspector (`340px`, Resizable `280–440px`)

- **Chế độ bố cục:**
  - Màn hình rộng `≥ 1360px`: **Push Drawer** (đẩy nhẹ Main Workspace với `spring_morph`, không che khuất cạnh phải Video Stage).
  - Màn hình gọn `< 1360px`: **Slide-over Overlay** phủ lên mép phải kèm `backdrop-blur: 16px` và bóng Whisper Shadow dọc mép trái.
- **Tay kéo thay đổi chiều rộng (Resize Handle):** vùng nắm `6px` dọc cạnh trái, đổi con trỏ `col-resize` và sáng hairline lên `--border-strong` khi kéo.
- **Top Pill Tab Switcher (`height: 52px`, `px: 14px`):** Thanh segmented pill `9999px` đặt trên `--surface-plate` (`height: 32px`, `padding: 2px`), chứa **5 Tab Studio** với indicator trượt bằng `spring_snappy`:

```text
+------------------------------------------+
| ( Queue | Lyrics | Info | DSP | Ambient )| <- Segmented Pill Switcher (32px, 9999px)
+------------------------------------------+
|  [Ví dụ Tab 4: HI-FI AUDIO DSP / EQ]     |
|                                          |
|  10-BAND PARAMETRIC EQ          [Reset]  |
|  +------------------------------------+  |
|  | +12dB         .-"""-.              |  | <- gpui::canvas smooth spline curve
|  |   0dB  ------'-------'------.----  |  |    (hairline Ink/Chalk + subtle fill)
|  | -12dB                         '--  |  |
|  |  32  64 125 250 500 1k 2k 4k 8k 16k|  | <- Geist Mono 10px tabular-nums
|  +------------------------------------+  |
|  (Flat) (Studio) [Warm] (Bass) (Vocal)   | <- Preset Chips (9999px)
|                                          |
|  LOUDNESS NORMALIZATION         [ ●══ ]  |
|  Target: -14.0 LUFS · True Peak -1.2 dB  | <- Live EBU R128 Micro-Meter
|                                          |
|  SPATIAL WIDTH                    35 %   |
|  ●━━━━━━━○─────────────────────────────  |
|                                          |
|  GAPLESS CROSSFADE                4.0 s  |
|  ●━━━━━━━━━━○──────────────────────────  |
+------------------------------------------+
|  [Ví dụ Tab 5: AMBIENT & SLEEP TIMER]    |
|  SOUNDSCAPE MIXER (PROCEDURAL AUDIO)     |
|  Vinyl Crackle    ●━━━━━━○────────  32%  |
|  Warm Rain        ●━━━○───────────  18%  |
|  Brown Noise      ○───────────────   0%  |
|                                          |
|  SLEEP TIMER (60s cos² Smooth Fade-Out)   |
|  (Off) (15m) [30m] (45m) (60m) (End)     |
|  Remaining: 24:18 · Smooth Fade Armed    |
+------------------------------------------+
```

#### Đặc Tả Chi Tiết 5 Tab Trong Right Inspector

| Tab | Nội Dung & Điều Khiển Cốt Lõi | Quy Cách Hiển Thị & Phản Hồi |
|---|---|---|
| **1. Queue (`Up Next`)** | Danh sách phát tiếp theo (hỗ trợ kéo-thả reorder bằng grip `6-dot`), nút `Clear` / `Save as Playlist`, công tắc `Auto-mix`, thanh trượt nhanh `Crossfade (0–12s)`. | Mỗi dòng cao `54px`, thumb `38 × 38px` (`radius: 10px`), thời lượng `Geist Mono 11px tabular-nums`. Dòng đang phát có 3 vạch micro-spectrum sống. Chân panel hiện tổng số bài & tổng thời lượng. |
| **2. Synced Lyrics (`LRCLIB`)** | Dòng thời gian lời bài hát đồng bộ từng câu/từng âm tiết lấy từ **LRCLIB**; thanh công cụ nhỏ ở đáy cho phép chỉnh độ trễ (`-100ms` / `+100ms`) và bật/tắt `Auto-follow`. | Dòng active chữ `16px / 500` màu `--text-primary`; dòng khác `14px / 400` màu `--text-muted`. Click bất kỳ câu nào sẽ seek ngay lập tức. Nếu cuộn tay, hiện pill `Sync to Playhead` để quay lại tự động cuộn. |
| **3. Chapters & Info / Comments** | Danh sách **Smart Chapters** (timestamp + tiêu đề + độ dài), mục **SponsorBlock** (công tắc Auto-Skip + nhật ký các phân đoạn đã bỏ qua gắn chấm `#12a574`), mô tả video thu gọn, và tab phụ **Comments** (tải lười khi mở). | Chapter đang phát được tô nền `--surface-plate` + hairline viền rõ. Comments giữ nguyên kiểu biên tập phẳng: avatar `24px`, không hộp lồng hộp, hỗ trợ lọc `Top` / `Newest`. |
| **4. Hi-Fi Audio DSP / EQ** | Đồ thị **10-Band Parametric EQ** vẽ bằng `gpui::canvas` (`32, 64, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz`, dải `-12dB..+12dB`), 6 preset chips (`Flat`, `Studio`, `Warm`, `Bass`, `Vocal`, `Cinema`), **LUFS Normalization (`-14.0 LUFS`)** kèm live meter & True-Peak Limiter (`-1.0 dBTP`), **Spatial Width (`0–100%`)**, **Crossfade (`0–12s`)**. | Có thể kéo trực tiếp từng nút tần số trên đồ thị canvas hoặc 10 thanh trượt đứng bên dưới; đường cong nội suy Catmull-Rom cập nhật ở `120fps`. Double-click bất kỳ band nào đặt về `0.0 dB`. |
| **5. Ambient & Sleep** | Bộ trộn **Procedural Ambient Soundscape** độc lập: *Vinyl Crackle* (nhiễu đĩa than ấm), *Warm Rain* (mưa stereo hồng lọc mềm), *Brown Noise* (nhiễu nâu trầm sâu) + **Sleep Timer** (`Off`, `15m`, `30m`, `45m`, `60m`, `End of Track`). | Âm thanh môi trường hòa trực tiếp trong `zeflux-dsp` (không cần file tải ngoài), vẫn có thể chạy song song nhạc hoặc chạy độc lập để tập trung. Sleep Timer tự động giảm âm lượng theo đường cong `cos²(u · π / 2)` êm ái trong `60 giây` cuối rồi Pause và đưa GPU về `Suspended0Fps`. |

---

## 4. Bố Cục Khám Phá Chống Rập Khuôn (Anti-Generic Discovery & Library Layouts)

Zeflux **cấm tuyệt đối** bố cục lưới 4×4 các ô thumbnail đồng dạng dày đặc gây mỏi thị giác. Mọi trang khám phá tuân theo cấu trúc **Nhịp Điệu Tạp Chí Biên Tập (Editorial Rhythm)**:

1. **Neo Thị Giác Đơn (Single Hero Anchor):** Một tác phẩm nổi bật duy nhất chiếm không gian thở rộng ở đỉnh trang.
2. **Dải Phim Ngang Có Nhịp (Rhythmic Filmstrip):** Dải cuộn ngang nhẹ nhàng cho nội dung đang xem dở hoặc tuyển chọn nhanh.
3. **Lưới Bất Đối Xứng (Asymmetric Curated Grid):** Kết hợp tỷ lệ cột `60 / 40` hoặc thẻ tiêu điểm kèm cặp thẻ phụ — không bao giờ lồng thẻ trong thẻ trong thẻ (`card-in-card-in-card`).

### 4.1 Watch Home (`Editorial Light` mặc định)

```text
  Watch                                      ( All ) ( Cinema ) ( Music Live ) ( Essays ) ( Tech )
  --------------------------------------------------------------------------------------------------
  +----------------------------------------------------------------------------------------------+
  |  FEATURED CINEMA SESSION  ·  4K60 HDR  ·  OPUS 160K      +--------------------------------+  |
  |                                                          |                                |  |
  |  The Architecture of                                     |   [16:9 Live Preview Canvas]   |  |
  |  Light & Analog Sound                                    |   Radius: 14px (concentric)    |  |
  |                                                          |   Optical Parallax ±4px        |  |
  |  A24 Acoustics · 42:18 · 6 Chapters · 1 Sponsor Skip     |                                |  |
  |                                                          |                  [ 42:18 ]     |  |
  |  ( ▶ Watch in Cinema )   ( ◎ Audio Studio )              +--------------------------------+  |
  +----------------------------------------------------------------------------------------------+
   ^ Editorial Magazine Hero Card (Warm Taupe #f5f3f1, radius 24px, padding 28px, split 46% / 54%)

  Continue Watching                                                                      View all →
  +-------------------------+  +-------------------------+  +-------------------------+  +--------
  | [16:9 Thumb · r:14px]   |  | [16:9 Thumb · r:14px]   |  | [16:9 Thumb · r:14px]   |  |
  | ━━━━━━━━━━━━─────────── |  | ━━━━━━━──────────────── |  | ━━━━━━━━━━━━━━━━━━───── |  |
  | Spaces Live in Berlin   |  | Field System Study      |  | Chiều Khói Sương (Live) |  |
  | Nils Frahm · 14m left   |  | Teenage Eng. · 28m left |  | Indie Studio · 04m left |  |
  +-------------------------+  +-------------------------+  +-------------------------+  +--------
   ^ Filmstrip Card: 280px × 206px, gap 16px, hairline progress bar 2px

  From Your Subscriptions (Asymmetric Editorial Grid — 2-Tier 58% / 42%)
  +----------------------------------------------------+  +--------------------------------------+
  | [Large 16:9 Lead Feature · r:14px]                 |  | [Thumb 120×68]  Ólafur Arnalds Live  |
  |                                                    |  |                 Cercle · 58:12       |
  | Why Analog Tape Still Shapes Modern Cinema         |  +--------------------------------------+
  | Film Craft Studio · 24:10 · 8 Chapters             |  | [Thumb 120×68]  Tiny Desk: Kiasmos   |
  |                                                    |  |                 NPR Music · 18:45    |
  | Subtle 2-line editorial excerpt in Smoke #777169   |  +--------------------------------------+
  +----------------------------------------------------+  | [Thumb 120×68]  Designing 120Hz UI   |
                                                          |                 Studio Notes · 16:20 |
                                                          +--------------------------------------+
```

#### Thông Số Đo Lường Watch Home

| Thành Phần | Kích Thước & Khoảng Cách | Quy Cách Thị Giác |
|---|---|---|
| **Page Header** | `pt: 24px`, `pb: 20px`; Tiêu đề `Watch` (`--text-heading`, `36px / 300`); Filter Chips `9999px` (`height: 30px`, `px: 14px`, `gap: 8px`) | Chip active: nền `Ink #000000` + chữ `Eggshell`; Chip thường: `transparent` + viền `1px #ebe8e4` |
| **Editorial Magazine Hero Card** | `radius: 24px`, `padding: 28px`, `min-height: 312px`, nền `--surface-panel` (`#f5f3f1`), hairline `1px #ebe8e4` | Cột trái (`46%`): Mono eyebrow `11px`, Headline `44–48px / 300` (tối đa 2 dòng), Metadata `13px`, 2 nút pill `height: 40px` (`px: 20px`, `gap: 10px`). Cột phải (`54%`): khung preview `16:9` bo `14px` có Optical Parallax nhẹ |
| **Continue Watching Filmstrip** | Thẻ `280px` rộng, `padding: 10px`, `radius: 20px`, `gap: 16px`; thumb `16:9` bo `14px` | Thanh tiến độ cao `2px` (`Ink #000000` trên `Pebble #dcd8d2`) nằm sát đáy thumb; badge nhỏ `6 Ch · SB` góc dưới phải |
| **Asymmetric Subscriptions Grid** | Khoảng cách từ Filmstrip `36px`; 2 cột tỷ lệ `1.38fr : 1fr`, `gap: 20px` | Cột trái: 1 Lead Editorial Card (`radius: 20px`, `padding: 16px`). Cột phải: 3 Compact Horizontal Rows (`height: 92px`, `padding: 12px`, `radius: 20px`, phân tách `gap: 12px`). Hover nâng `-2px` bằng `spring_snappy` |

---

### 4.2 Listen Home (`Editorial Light` mặc định)

```text
  Listen                                          ( Quick Picks ) ( Sessions ) ( Albums ) ( Radio )
  --------------------------------------------------------------------------------------------------
  Audio Sphere Quick Picks
  +--------------------+  +--------------------+  +--------------------+  +--------------------+
  |                    |  |                    |  |                    |  |                    |
  |     .::::::::.     |  |     .::::::::.     |  |     .::::::::.     |  |     .::::::::.     |
  |    ::  (▶)   ::    |  |    ::  (▶)   ::    |  |    ::  (▶)   ::    |  |    ::  (▶)   ::    |
  |     '::::::::'     |  |     '::::::::'     |  |     '::::::::'     |  |     '::::::::'     |
  |                    |  |                    |  |                    |  |                    |
  |  Late Night Synth  |  |  Chiều Khói Sương  |  |  Berlin Piano      |  |  Analog Rain Mix   |
  |  Ambient · 118 BPM |  |  Acoustic · OPUS   |  |  Neo-Classical     |  |  Lo-Fi · 48kHz     |
  +--------------------+  +--------------------+  +--------------------+  +--------------------+
   ^ 4 Equal Columns (gap 16px), Warm Taupe #f5f3f1, radius 20px, live Mini Resonant Orb (116×116px)

  Editorial Albums & Live Sessions
  +------------------------+  +------------------------+  +------------------------+  +------------+
  | [ Square Artwork 1:1 ] |  | [ Square Artwork 1:1 ] |  | [ Square Artwork 1:1 ] |  |            |
  | [    radius: 14px    ] |  | [    radius: 14px    ] |  | [    radius: 14px    ] |  |            |
  |                        |  |                        |  |                        |  |            |
  | Spaces                 |  | Island Songs           |  | Khung Trời Tĩnh Lặng   |  |            |
  | Nils Frahm · 2013      |  | Ólafur Arnalds · 2016  |  | Studio Session · 2025  |  |            |
  | [OPUS 160K] [LYRICS]   |  | [FLAC 24/96]  [LYRICS] |  | [OPUS 160K]   [LYRICS] |  |            |
  +------------------------+  +------------------------+  +------------------------+  +------------+
```

- **Audio Sphere Quick Picks:** 4 thẻ chữ nhật đứng (`aspect ~ 0.88`, `radius: 20px`, `padding: 18px`, nền `--surface-panel`). Tâm trên đặt canvas `116 × 116px` kết xuất `Resonant Chromatic Orb` thu nhỏ mang sắc thái riêng của từng tuyển tập (Violet/Ember/Rose/Amber), chuyển động thở siêu chậm khi idle và tăng biên độ ngay khi hover. Ở tâm quả cầu là vòng tròn play `36 × 36px` bán trong suốt (`rgba(253, 252, 252, 0.86)`). Click mở thẳng **Audio Studio** ở `Editorial Light` để chuyển tiếp không gây chói.
- **Editorial Albums & Live Sessions:** Lưới 4 cột (3 cột ở `1280px`), khoảng trống `20px`, bìa vuông `1:1` bo đồng tâm `14px` trong khung `20px` padding `10px`. Hiển thị micro-badge `OPUS 160K` / `FLAC 24/96` và `LYRICS` bằng `Geist Mono 10px` màu `--text-muted` trên nền `--surface-plate`.

---

### 4.3 Library, Offline Smart Cache & Local Media

```text
  Library & Offline                               ( Offline Cache ) ( Local Media ) ( Liked ) ( History )
  -------------------------------------------------------------------------------------------------------
  +---------------------------------------------------------------------------------------------------+
  |  OFFLINE SMART CACHE                           3.42 GB / 10.0 GB Used     [ Smart Sync: Active ]  |
  |  ██████████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░   48 Audio Tracks · 6 Cinema Videos Cached Locally   |
  +---------------------------------------------------------------------------------------------------+
   ^ Storage Strip: height 76px, radius 20px, Warm Taupe #f5f3f1, hairline 1px, progress bar 3px Ink

  +--------------------------------------------------------+  +---------------------------------------+
  |  LOCAL AUDIO DROP ZONE (FLAC · WAV · MP3 · OGG)        |  |  LIVE AUDIO INPUT (REAL-TIME FFT)     |
  |  Kéo thả tệp âm thanh hoặc thư mục vào đây để phát     |  |  Thử nghiệm 5 GPU Visualizers trực    |
  |  với độ phân giải nguyên bản & phân tích Waveform      |  |  tiếp từ Microphone / Loopback        |
  |  ( + Chọn Tệp / Thư Mục )                              |  |  ( ● Bật Live Mic FFT )               |
  +--------------------------------------------------------+  +---------------------------------------+
   ^ Dashed hairline border 1px #dcd8d2, radius 20px           ^ Warm Taupe card, live dot #e53935 khi bật

  Cached & Local Tracks (Clean Editorial Table — Hairline Rows 52px)
  #   TITLE                                 FORMAT               DURATION   STATUS
  01  Spaces (Live in Berlin)               OPUS 160K · -14 LUFS   09:22    ● Cached  [Play] [Studio]
  02  Chiều Khói Sương (Master Take)        FLAC 24-BIT / 96KHZ    05:14    ● Local   [Play] [Studio]
  03  The Architecture of Light & Sound     AV1 4K60 · 1.24 GB     42:18    ● Cached  [Cinema]
```

### 4.4 Responsive Breakpoints Desktop

| Breakpoint | Chiều Rộng Cửa Sổ | Rail Mặc Định | Inspector Mode | Watch Grid | Floating Capsule |
|---|---|---|---|---|---|
| **Minimum Window** | `1024 × 700` | Tự thu về `64px` | Slide-over Overlay (`320px`) | Hero dọc / 2 cột | `calc(100% - 32px)`, Volume chuyển popover |
| **Compact Laptop** | `1280 × 800` | `224px` (thu tay `64px`) | Slide-over Overlay (`340px`) | Hero 46/54 + 3 cột Listen | `max-w: 780px` |
| **Studio Standard** | `1440 × 900` | `224px` | Push Drawer (`340px`) | Hero 46/54 + 4 cột Listen | `max-w: 860px` |
| **Wide / 4K Display** | `≥ 1920 × 1080` | `224px` | Push Drawer (`380px`) | Max content container `1360px` căn giữa | `max-w: 860px` |

---

## 5. Unified Seamless Stage — Sân Khấu Hợp Nhất Video ↔ Audio

Sân khấu hợp nhất là điểm đột phá trải nghiệm cốt lõi của Zeflux: **Video và Audio không phải 2 trang tách biệt** mà là **2 trạng thái hình thái của cùng một phiên phát (playback session)**.

### 5.1 So Sánh Hai Trạng Thái Sân Khấu (ASCII Wireframe)

```text
  TRẠNG THÁI A: CINEMA VIDEO MODE (t = 1.0 Obsidian #0b0a09 + Ambient Cinema Aura)
  +----------------------------------------------------------------------------------------------+
  |   ( [● Cinema] | Audio (M) )        [4K60 HDR · VT HW · -14.0 LUFS]       (L) (Eco) (F)      | <- Auto-hide 2.5s
  |                                                                                              |
  |         . · * ` Ambient Cinema Aura (16x9 Perimeter Soft Light Bleed ±3% Sub-Bass) ` * · .   |
  |       +----------------------------------------------------------------------------------+   |
  |       |                                                                                  |   |
  |       |                    16:9 HARDWARE VIDEOTOOLBOX SURFACE                            |   |
  |       |                    gpui::surface() — Zero-Copy CVPixelBuffer                     |   |
  |       |                    Radius: 24px (0px in Fullscreen)                              |   |
  |       |                    Hairline specular edge: rgba(255,250,244,0.09)                |   |
  |       |                                                                                  |   |
  |       |   (● Skipped Sponsor · 0:42  [Undo Z])                                           |   | <- Toast pill (4s)
  |       +----------------------------------------------------------------------------------+   |
  |       The Architecture of Light & Analog Sound      A24 Acoustics · 4K60 HDR                 |
  |                                                                                              |
  |                [ Floating Playback Capsule — Frosted Cinder rgba(30,28,25,0.72) ]            |
  +----------------------------------------------------------------------------------------------+

                     ========== Nhấn phím [ M ] — spring_morph 360ms ==========
                     (Audio pipeline cpal giữ nguyên 0ms gián đoạn; Video decode tạm dừng tiết kiệm GPU)

  TRẠNG THÁI B: AUDIO STUDIO MODE (Obsidian Cinema t = 1.0 HOẶC Editorial Light t = 0.0 via [L])
  +----------------------------------------------------------------------------------------------+
  |   ( Cinema | [● Audio (M)] )   ( [Orb] | Silk | Contour | Lyrics )   [OPUS 160K · 120HZ] (L) |
  |                                                                                              |
  |                                                                                              |
  |                                      . : * * : .                                             |
  |                                   .:  #0447ff /   :.                                         |
  |                                  :   #ff4704 Orb    :     <- Full-bleed wgpu/Metal IOSurface |
  |                                   ':  Fresnel SDF :'         (120fps Audio-Reactive Shader)  |
  |                                      ' : * * : '                                             |
  |                                                                                              |
  |                                 Spaces (Live in Berlin)   <- --text-hero 48px / weight 300   |
  |                                 Nils Frahm · 2013         <- --text-body 15px muted          |
  |                                                                                              |
  |                [ Floating Playback Capsule — Live Tactile Waveform Scrubber ]                |
  +----------------------------------------------------------------------------------------------+
```

### 5.2 Quy Tắc Tương Tác Trên Unified Stage

1. **Stage Top Pill Cluster (`height: 36px`, cách mép trên workspace `16px`):**
   - **Trái:** Segmented Morph Switch `( Cinema | Audio Studio )` gắn nhãn phím tắt `M`.
   - **Giữa (chỉ hiện trong Audio Studio):** Visualizer Scene Switcher `( Orb | Silk | Contour | Lyrics )` gắn phím `V` (hoặc chọn thẳng `1–4`).
   - **Phải:** Micro-Telemetry Pill (`Geist Mono 11px`), nút Atmosphere Toggle (`L`), Eco Mode Toggle, và Fullscreen (`F`).
2. **Cinema Auto-Hide Chrome:** Trong chế độ **Cinema Video** khi đang phát, nếu chuột đứng yên quá **`2.5 giây`** (và không mở Inspector / Command Palette), Top Pill Cluster, dòng tiêu đề dưới video, và Floating Playback Capsule mờ mượt về `opacity: 0` trong `320ms`. Di chuột bất kỳ hoặc hover vùng `96px` đáy cửa sổ sẽ hồi lại tức thì (`160ms`).
3. **SponsorBlock Auto-Skip Toast:** Khi đầu phát bước vào đoạn đã đánh dấu SponsorBlock (`#12a574`), player tự nhảy qua cuối phân đoạn và hiển thị viên thuốc mảnh (`height: 32px`, `radius: 9999px`) ở góc dưới trái khung video trong `4.0 giây`: chấm `6px` màu `#12a574` + `Skipped Sponsor · 0:38` + nút pill phụ `Undo (Z)` để quay lại đoạn vừa bỏ nếu cần.
4. **Liên Tục Âm Thanh Tuyệt Đối & Grace Window 5 Giây:** Nhấn `M` chuyển từ Cinema Video sang Audio Studio sẽ đưa bộ giải mã VideoToolbox vào trạng thái ngủ (giữ phiên sẵn sàng trong **grace window `5 giây`** để nếu người dùng bấm `M` quay lại ngay sẽ khôi phục khung hình trong `< 16ms`; quá `5 giây` mới giải phóng hoàn toàn decoder và dừng tải video DASH để tiết kiệm `70–85%` băng thông & GPU), trong khi bộ đệm PCM vòng (`cpal` lock-free `ringbuf`) tiếp tục phát **0ms ngắt quãng, 0 sample drop**.

---

## 6. Đặc Tả 5 Hệ Thống Hình Ảnh GPU Phản Ứng Âm Thanh

### 6.1 Hợp Đồng Dữ Liệu Âm Học Đầu Vào (Acoustic FFT Input Contract)

Tất cả 5 hệ thống hình ảnh đọc từ cùng một cấu trúc `AudioFrameUniforms` cập nhật ở `120Hz` với độ trễ âm-hình **`< 8ms`** (xem chi tiết cấu trúc Rust/WGSL trong [`ARCHITECTURE.md`](./ARCHITECTURE.md)):

| Tham Số Âm Học | Dải Tần / Nguồn | Miền Giá Trị | Bộ Lọc Envelope (Attack / Release) |
|---|---|---|---|
| `sub_bass` | `20 – 80 Hz` | `0.0 .. 1.0` | Attack `12ms` / Release `140ms` (bán kính Orb, Aura `±3%`) |
| `bass` | `80 – 250 Hz` | `0.0 .. 1.0` | Attack `12ms` / Release `140ms` (nền Contour & Silk băng trầm) |
| `mid` | `250 – 1,000 Hz` | `0.0 .. 1.0` | Attack `12ms` / Release `140ms` (curl swirl Orb & sóng trung) |
| `vocal` | `1,000 – 4,000 Hz` | `0.0 .. 1.0` | Attack `12ms` / Release `140ms` (Kinetic Lyrics `1.0 → 1.04`, đỉnh Silk) |
| `treble` | `4,000 – 18,000 Hz` | `0.0 .. 1.0` | Attack `10ms` / Release `110ms` (shimmer velocity & vi chi tiết) |
| `rms` | Năng lượng tổng chuẩn hóa | `0.0 .. 1.0` | Mượt hóa theo cảm nhận logarit; idle breathing `~0.08` (`0.22 Hz`) |
| `beat_pulse` | Spectral Flux Onset Detector | `0.0 .. 1.0` | Bật tức thì `1.0` khi phát hiện kick/drop, suy giảm mũ `τ = 180ms` |
| `spectral_flux` | Thông lượng biến thiên phổ | `0.0 .. 1.0` | Phản ánh độ động tức thời của tiết tấu & shimmer |
| `spectral_centroid` | Trọng tâm phổ sáng tối | `0.0 .. 1.0` | Điều chỉnh nhiệt độ màu nội bộ shader (trầm ấm ↔ sáng sắc) |
| `bark_bands[64]` | 64 dải Zwicker Bark từ 2048-pt Hann FFT (`[[f32; 4]; 16]`) | `0.0 .. 1.0` | Cung cấp phân giải phổ chi tiết cho 6–7 dải Silk Ribbon & Contour |
| `atmosphere_t` | Trạng thái Dual-Atmosphere | `0.0 .. 1.0` | `0.0 = Editorial Light`, `1.0 = Obsidian Cinema` |

---

### 6.2 Visual 1 — Resonant Chromatic Orb (Quả Cầu Sắc Độ Cộng Hưởng)

*Tiến hóa trực tiếp từ biểu tượng Audio Sphere của `DESIGN.md` thành vật thể lỏng quang học 3D phản ứng từng nhịp thở âm thanh.*

- **Vị trí xuất hiện:** Audio Studio Scene 1 (`Orb`), phiên bản thu gọn `116 × 116px` trong Listen Quick Picks, và hình thái morph từ bìa đĩa (Vinyl/Orb Morph).
- **Giải phẫu thị giác (Visual Anatomy):**
  - Hình cầu SDF lỏng 2.5D/3D (raymarched hoặc analytical sphere normal + multi-octave 3D Simplex curl noise) chiếm đường kính **`min(48vh, 420px)`** tại tâm sân khấu.
  - Vành viền **Fresnel rim light** mượt như thủy tinh lỏng; bên trong là các dải tụ quang (internal iridescent caustics) hòa quyện **Violet Spark (`#0447ff`)**, **Ember Orange (`#ff4704`)**, **Rose Harmonic (`#ff3d8b`)** và tối đa 2 màu chiết xuất từ bìa album hiện tại.
  - Xung quanh biên ngoài là quầng tán xạ quang học mềm (không có cạnh cắt cứng).
- **Ánh xạ âm học FFT:**
  - `sub_bass`: Phồng nén bán kính cầu tổng thể (`scale 1.00 → 1.14`) và biên độ uốn bề mặt SDF (`displacement 0.04 → 0.22`).
  - `mid` + `vocal`: Tăng vận tốc xoáy nội bộ (curl swirl velocity) và độ sáng tụ quang lõi.
  - `beat_pulse`: Kích hoạt **RGB Chromatic Dispersion** (tách tia quang sai R/G/B quanh viền Fresnel `0.0px → 4.5px`) và xung sáng ngắn dọc vành cầu.
  - `spectral_centroid`: Dịch chuyển tỷ lệ sắc độ lõi giữa Violet trầm (`centroid` thấp) và Ember/Rose sáng (`centroid` cao).
- **Hành vi Dual-Atmosphere:**
  - **Editorial Light (`t = 0.0`):** Quả cầu thủy tinh khúc xạ mực quang học lơ lửng trên nền giấy `Eggshell (#fdfcfc)` với bóng tán xạ cực nhẹ dưới đáy (`rgba(4, 71, 255, 0.08)` hòa `#ff4704` `0.06`), sắc màu trong trẻo có chiều sâu như vật thể thủy tinh đặt trên giấy sáng.
  - **Obsidian Cinema (`t = 1.0`):** Biến đổi thành tinh vân cầu tự phát sáng trên nền `Obsidian (#0b0a09)`, tỏa quầng bloom sâu ra xung quanh kèm lớp `blue-noise film grain (2.5%)`.
- **Trạng thái nghỉ & Eco:** Khi tạm dừng, chuyển mềm trong `600ms` về nhịp thở `0.22 Hz` cực êm (`rms ≈ 0.08`, `displacement 0.035`); ở `Eco30Fps` giảm số bước sphere-tracing từ `48` xuống `28` và hạ `30fps`.
- **GPUI Surface:** `wgpu`/Metal offscreen `IOSurface` → `gpui::surface()`.

---

### 6.3 Visual 2 — Silk Harmonic Ribbon (Dải Lụa Hài Hòa 120fps)

*Sự diễn giải tinh tế của phổ tần số: không còn những thanh EQ giật cục thô cứng mà là 6 dải lụa quang học trôi xuyên ngang sân khấu.*

- **Vị trí xuất hiện:** Audio Studio Scene 2 (`Silk`) và màn chuyển cảnh mềm (Transition Veil) khi đổi bài.
- **Giải phẫu thị giác (Visual Anatomy):**
  - **6 dải spline lụa điều hòa lõi (6 layered cubic harmonic silk strands)** bám sát `DESIGN.md` — vẽ bằng analytic fragment shader (zero tessellation, siêu mịn ở màn hình 5K/6K Retina) chạy ngang toàn bộ chiều rộng sân khấu (`width: 100%`, biên độ dọc tối đa `42vh`), mỗi dải vuốt mảnh ở hai đầu (`1.5px`) và nở mềm tới `18–36px` ở vùng sóng giao thoa. *(Ở chế độ `Full120Fps` có thể bật thêm dải hòa âm thứ 7 siêu mờ `opacity 0.14` tăng chiều sâu không gian).*
  - Hai đầu trái và phải của khung sân khấu tự mờ dần về `0%` opacity trong khoảng `12%` lề để dải lụa nổi lơ lửng vô tận không chạm mép cứng.
- **Ánh xạ âm học FFT (6 Dải Lõi → 6 Nhóm Băng Bark):**
  - Strand 1 (`sub_bass`, Bark 0–5): Sóng bước dài nhất, tần số không gian thấp, nâng nền trọng lực phía dưới, tông sâu `#0447ff`.
  - Strand 2 (`bass`, Bark 6–14): Sóng nền thứ cấp pha lệch `π/3`, hòa `#0447ff` → `#5c3dff`.
  - Strand 3 (`low-mid`, Bark 15–25): Dải trung trầm tạo độ dày lụa, tông chuyển `#ff3d8b` dịu.
  - Strand 4 (`mid`, Bark 26–38): Nhịp chuyển động chính, độ cong mềm theo `mid` & `rms`.
  - Strand 5 (`vocal`, Bark 39–51): Dải trung tâm sắc nét nhất — `vocal` nâng trực tiếp biên độ đỉnh và độ sắc nét viền lụa, pha sáng `#ff4704`.
  - Strand 6 (`treble`, Bark 52–63): Sợi tơ sáng mảnh nhất (`1–3px`), vận tốc gợn lấp lánh (shimmer phase velocity) tỷ lệ thuận với `treble + spectral_flux`.
- **Hành vi Dual-Atmosphere:**
  - **Editorial Light (`t = 0.0`):** Dùng chế độ hòa trộn tựa **mực lụa thư pháp (multiply / translucent ink-silk)** — sắc chàm sâu, đỏ cam cháy và than chì lướt mềm trên giấy kem `Eggshell (#fdfcfc)`, sắc nét tuyệt đối không bị bạc màu.
  - **Obsidian Cinema (`t = 1.0`):** Dùng chế độ hòa trộn **cộng quang học (screen / additive optical filaments)** trên nền `Obsidian (#0b0a09)` với hiệu ứng dư ảnh siêu mảnh (`persistence trail 0.86`) như sợi cáp quang rung trong phòng tối.
- **GPUI Surface:** `wgpu`/Metal fragment/mesh spline shader → `gpui::surface()`.

---

### 6.4 Visual 3 — Tactile Waveform Scrubber (Thanh Dạng Sóng Xúc Giác)

*Thành phần audio-reactive luôn hiện diện — kết nối thị giác biên độ toàn bài với nhịp đập trực tiếp tại điểm đang phát.*

- **Vị trí xuất hiện:** Floating Playback Capsule (bản tiêu chuẩn), Cinema Stage Bottom Bar (bản mở rộng), macOS Menu Bar Popover & PiP Mini-Player (bản rút gọn).
- **Giải phẫu thị giác (Visual Anatomy):**

```text
                        [ 02:14 · Ch 03: Sub-Bass Study ]   <- Hover Tooltip Pill (9999px)
                                       v
  02:14   | |||| ||||| |||||| |||| ||||█||||| |||| ||| |||| || |||   04:38
          '--- played (Ink/Chalk) ----'^'-- unplayed (Pebble/Slate)
                ▲                      │           ▲        ▲
         Chapter Notch 1        Playhead Spark  Sponsor   Chapter 2
         (1.5px vertical)       (#ff4704, 2px)  (#12a574)
                                                [=======] <- 3px SponsorBlock underline
```

- **Thông số hình học chuẩn Retina (`gpui::canvas`):**
  - Nguồn dữ liệu từ **Waveform Peak Envelope Pyramid** 3 mức lưu trong SQLite (`L2: 140 bars` cho Capsule/PiP/Menu Bar, `L1: 512 bars` cho Stage Bar, `L0: 2048 bars` cho chế độ zoom/Fullscreen), tự nội suy vừa khít chiều rộng khung.
  - Độ rộng mỗi thanh: `2.5px`, khoảng hở: `2.0px`, bo tròn đầu `1.25px`, chiều cao tối thiểu `3px`, tối đa `26px` (Capsule) / `36px` (Stage).
  - **Playhead Spark:** Đường tia dọc rộng `2px` màu **Ember Orange (`#ff4704`)**, kèm vầng sáng mềm dọc theo thân tia (bán kính `6px`, `opacity 0.25..0.55`).
  - **SponsorBlock Segment:** Gạch nền ngang cao `3px` bo tròn `9999px`, màu **Sponsor Skip Mint (`#12a574`)**, đặt cách đáy waveform `3px` đúng theo khung thời gian đoạn tài trợ/intro.
  - **Chapter Notches:** Vạch chia mỏng `1px–1.5px × 6px` tại đúng mốc bắt đầu mỗi chapter; khi con trỏ hover hoặc kéo gần trong `±6px`, vạch nở cao lên `12px` và kích hoạt lực hít từ tính + xúc giác (`Chapter-Magnetic Haptic Detents`).
- **Ánh xạ âm học FFT:**
  - Các thanh biên độ trong bán kính `±6` cột quanh playhead nẩy gợn sóng nhẹ theo hàm phân bố Gaussian (`+35% · rms` kết hợp xung `beat_pulse`) tạo **Live Playhead Energy Halo** xúc giác.
  - Độ sáng vầng halo của `#ff4704` spark đập nhẹ theo `beat_pulse` (không nhấp nháy gắt).
- **Hành vi Dual-Atmosphere:**
  - **Editorial Light (`t = 0.0`):** Chưa phát = `Pebble (#dcd8d2)`; Đã phát = `Ink (#000000)`; Đang hover preview = `Graphite (#44403b)`; Playhead spark = `#ff4704`.
  - **Obsidian Cinema (`t = 1.0`):** Chưa phát = `Waveform Slate (#2e2b27)`; Đã phát = `Chalk (#f7f5f2)`; Đang hover preview = `Sandstone (#b8b2aa)`; Playhead spark = `#ff4704` có quầng sáng rõ hơn.
- **GPUI Surface:** `gpui::canvas` (vector instanced rounded rects sắc nét 100% ở mọi tỷ lệ DPI).

---

### 6.5 Visual 4 — Ambient Cinema Aura & Reactive Grain (Quầng Quang Học & Hạt Phim)

*Biến toàn bộ nền `Obsidian (#0b0a09)` quanh khung video 16:9 thành không gian chiếu phim có hơi thở ánh sáng thực.*

- **Vị trí xuất hiện:** Tự động kích hoạt trong **Cinema Video Mode** và các chế độ **Obsidian Cinema**.
- **Giải phẫu thị giác (Visual Anatomy):**
  - Lớp nền quang học đặt ngay sau khung video `16:9` (`radius: 24px`), mở rộng ra xung quanh khung hình từ `72px` đến `160px` bằng hàm suy giảm Gaussian mượt (không tạo dải bậc màu).
  - Lớp phủ **Blue-Noise Film Grain** đồng nhất toàn màn hình ở độ mờ cố định **`2.5%` opacity** (`0.025`), trượt seed nhẹ mỗi `2` khung hình (~60Hz hoặc `24fps` kiểu phim điện ảnh) nhằm tạo kết cấu hữu cơ như nhựa phim 35mm và triệt tiêu hoàn toàn hiện tượng color banding 8-bit.
- **Ánh xạ video & âm học FFT:**
  - **Trích xuất màu biên 16×9:** Lấy mẫu 4 cạnh của khung hình video (hoặc ảnh bìa) đã downsample về lưới `16×9`, tính màu trung bình có trọng số cho 4 góc/4 cạnh.
  - **Làm mượt thời gian (Temporal EMA):** Áp dụng bộ lọc mũ với hằng số `τ = 220ms` (`1 - exp(-Δt / 0.22)`) cùng ngưỡng lọc dải đen letterbox (`luma < 0.04`) để khi video cắt cảnh đột ngột (hard cut), ánh sáng Aura chuyển sắc êm ái, tuyệt đối không gây nhấp nháy mỏi mắt.
  - **Hô hấp Sub-Bass:** Bán kính lan tỏa và cường độ Aura thở nhẹ trong biên độ tiết chế **`±3%`** theo `sub_bass` (`0.97 .. 1.03`), đủ cảm nhận bằng tiềm thức mà không giành sự chú ý khỏi hình ảnh phim.
- **Hành vi Dual-Atmosphere:**
  - Nhân trực tiếp cường độ hiển thị của cả Aura và Film Grain với `smoothstep(0.15, 1.0, atmosphere_t)`: ở **Obsidian Cinema (`t = 1.0`)** hoạt động trọn vẹn (`aura_alpha_max = 0.42`, `grain = 0.025`); khi morph về **Editorial Light (`t = 0.0`)** tắt hoàn toàn về **`0%` opacity** giữ mặt giấy `Eggshell` sạch tinh khiết.
- **GPUI Surface:** GPU shader pass tích hợp trong `VisualizerSurfaceBridge` (`wgpu`/Metal `IOSurface`).

---

### 6.6 Visual 5 — Kinetic Lyrics & Bauhaus Contour Field (Lời Động Học & Địa Hình Đồng Mức)

*Hai hệ thống tinh xảo có thể vận hành độc lập (`Contour` = Scene 3, `Lyrics` = Scene 4) hoặc xếp lớp đồng bộ (Contour làm nền tĩnh lặng sau Kinetic Lyrics).*

#### A. Bauhaus Contour Field (Trường Địa Hình Đồng Mức)

- **Giải phẫu thị giác:** Bản đồ **`N = 14` đường đồng mức địa hình** (topographic iso-contour map) trích xuất từ trường độ cao 2D+thời gian Perlin-Simplex biến dạng miền. Các đường đồng mức mảnh sắc nét hoàn hảo nhờ khử răng cưa không gian màn hình (**screen-space anti-aliasing `fwidth()`**), chia làm 2 cấp: đường đồng mức phụ (`0.75px`) và đường đồng mức chính mỗi 4 bậc (`idx % 4 == 0`, `1.4px`).
- **Ánh xạ âm học FFT:**
  - `sub_bass` + `bass`: Nâng độ cao đỉnh địa hình (terrain elevation) làm các vòng đồng mức giãn nở và hội tụ hữu cơ.
  - `mid`: Điều khiển tốc độ trôi và hướng xoáy chậm của trường nhiễu (contour drift).
  - `beat_pulse` & `vocal`: Khi năng lượng đạt đỉnh, các đường đồng mức chính gần tâm trường độ cao lóe sáng tinh tế dọc theo nét đường bằng `#0447ff` (đỉnh trầm) và `#ff4704` (đỉnh vocal/nhịp).
- **Hành vi Dual-Atmosphere:**
  - **Editorial Light (`t = 0.0`):** Đường địa hình than chì mảnh (`Graphite #44403b`, `opacity 0.22`) trên nền giấy kem `Eggshell` — mang cảm giác bản vẽ kỹ thuật kiến trúc Bauhaus; điểm nhấn điện quang `#0447ff`/`#ff4704` sắc gọn trên đường chính.
  - **Obsidian Cinema (`t = 1.0`):** Lưới đồng mức phấn ấm phát quang nhẹ (`Chalk #f7f5f2`, `opacity 0.18`) trên nền `Obsidian`, các đường đỉnh bừng sáng ánh Ember & Violet.

#### B. Kinetic Lyrics (Lời Bài Hát Động Học)

- **Giải phẫu thị giác:** Bố cục căn giữa (hoặc lệch trái biên tập khi mở Inspector), chiều rộng tối đa `720px`, khoảng cách giữa các dòng `24px`. Chữ luôn được kết xuất trực tiếp qua **GPUI CoreText Subpixel Text Layer** (tuyệt đối không rasterize thành texture mờ dấu tiếng Việt) đặt lên lớp khí quyển glass/orb siêu tiết chế hoặc Bauhaus Contour ở độ mờ `22%`.
- **Kiểu chữ & Quang học Độ Sâu Trường Ảnh (Optical Depth-of-Field):**
  - **Dòng đang hát (Active Line):** `--text-lyric-active` (`38px`, weight `300`, line-height `1.22`, tracking `-0.02em`), sắc nét tuyệt đối (`blur: 0px`, `opacity: 1.0`). Hỗ trợ **syllable/word-synced sweep** khi LRCLIB cung cấp Enhanced LRC `<mm:ss.xx>`.
  - **Dòng kế cận (`±1` line):** `30px`, weight `300`, `opacity: 0.42`, `optical blur: 1.5px`.
  - **Dòng xa (`±2` lines trở lên):** `26px`, weight `300`, `opacity: 0.18`, `optical blur: 3.5px`.
  - **Di chuột vào bất kỳ dòng nào:** Toàn bộ độ mờ blur tạm giảm về `0px` cho dòng đang hover, hiện con trỏ bàn tay + timestamp nhỏ `Geist Mono 11px` bên trái; click sẽ tua tức thì đến đúng câu đó.
- **Ánh xạ âm học FFT:**
  - `vocal` RMS điều khiển độ phóng đại vi mô của dòng đang hát (**`scale: 1.000 → 1.040`**) và độ rọi quang học (trong Obsidian: tăng nhẹ text luminance halo `0 → 14px` cực dịu; trong Light: giữ nét mực đen tuyệt đối sắc, chỉ nâng nhẹ scale `1.000 → 1.032`).
  - Cuộn chuyển dòng sử dụng **`spring_morph`** (`stiffness: 240, damping: 28, mass: 1.1`) không giật cục.

---

### 6.7 Bảng Tổng Hợp 5 Hệ Thống Hình Ảnh GPU

| # | Hệ Thống | GPUI Render Path | Light Blend / Look | Obsidian Blend / Look | Chế Độ Eco (30fps / Battery) |
|---|---|---|---|---|---|
| **1** | **Resonant Chromatic Orb** | `wgpu`/Metal `IOSurface` → `gpui::surface()` | Thủy tinh khúc xạ `#0447ff`/`#ff4704` trên Eggshell | Tinh vân cầu phát quang + bloom + grain | Giảm octave noise 50%, tắt dispersion phụ |
| **2** | **Silk Harmonic Ribbon** | `wgpu`/Metal `IOSurface` → `gpui::surface()` | 6 dải mực lụa sâu (multiply-like) trên Eggshell | 6 dải cáp quang additive + persistence trail | Tắt ghost strand thứ 7, giảm trail buffer |
| **3** | **Tactile Waveform Scrubber** | `gpui::canvas` (vector Retina) | `Pebble` / `Ink` + `#ff4704` spark + `#12a574` SB | `Slate` / `Chalk` + glowing spark + `#12a574` SB | Giữ vector sắc nét, cập nhật ở 30Hz |
| **4** | **Ambient Cinema Aura & Grain** | `wgpu`/Metal `IOSurface` → `gpui::surface()` | Tự mờ về `0%` opacity | 16×9 perimeter glow + `±3%` sub-bass + `2.5%` grain | Tắt film grain, giảm tần suất lấy mẫu 16×9 về 10Hz |
| **5** | **Kinetic Lyrics & Contour** | Contour: `gpui::surface()` · Lyrics: GPUI Text Layer | Hairline than chì + chữ đen mực sắc nét | Đường đồng mức phấn phát sáng + chữ Chalk mềm | Tắt blur động các dòng xa (chỉ giữ opacity) |

---

## 7. Đề Xuất Thị Giác Độc Bản Bổ Sung (Curated Non-Generic Visual Proposals)

Các chi tiết nâng tầm Zeflux từ "ứng dụng đẹp" thành **tác phẩm thiết kế công nghiệp đáng nhớ** — tất cả đều tuân thủ nghiêm ngặt quy tắc 97% vô sắc:

| # | Đề Xuất | Cơ Chế Thị Giác & Tương Tác | Giá Trị Trải Nghiệm & Giới Hạn Kỹ Thuật |
|---|---|---|---|
| **P1** | **Acoustic Vinyl / Orb Morph** | Khi mở album trong Audio Studio, bìa đĩa vuông (`radius: 14px`) có thể bấm nút chuyển (hoặc tự morph khi nhấn Play sau `1.2s`) bo tròn dần thành hình đĩa `9999px` có rãnh vi mô xoay đúng tốc độ (`33⅓ RPM`), rồi hòa tan biên vào **Resonant Chromatic Orb** kế thừa đúng 2 màu chủ đạo từ chính bìa album đó. | Kết nối tính vật lý của đĩa nhạc với nghệ thuật shader trừu tượng; dùng chung `spring_morph` (`360ms`). |
| **P2** | **Chapter-Magnetic Haptic Detents** | Khi người dùng kéo đầu phát trên **Tactile Waveform Scrubber** ngang qua mốc Chapter hoặc mép phân đoạn SponsorBlock trong bán kính **`±6px`**, con trỏ tự hít nhẹ về mốc thời gian chính xác, vạch notch nở cao `6px → 12px`, đồng thời gọi macOS `NSHapticFeedbackManager::Alignment` tạo cú "tách" xúc giác tinh tế trên trackpad. | Biến thao tác tua timeline vốn vô hồn thành trải nghiệm vặn núm cơ khí Braun có khấc rõ ràng. |
| **P3** | **Geist Mono Codec / LUFS Micro-Telemetry Pill** | Một viên thuốc nhỏ (`height: 24px`, `px: 10px`, `radius: 9999px`, `Geist Mono 11px tabular-nums`) đặt kín đáo trên Stage hiển thị trực tiếp: `OPUS 160K · -14.0 LUFS · 120HZ` hoặc `AV1 4K60 HDR · VT HW`. Click vào mở **Signal Chain Popover** (`260px` rộng, `18px` radius) trình bày chuỗi tín hiệu: Nguồn Stream → Bộ Giải Mã → Biquad EQ → EBU R128 Gain (`-2.4 dB`) → Audio Latency (`5.2 ms`) → GPU Frame Time (`3.1 ms`). | Tạo độ tin cậy kỹ thuật cho audiophile & power users theo đúng phong cách Teenage Engineering mà không làm rối giao diện chính. |
| **P4** | **Optical Parallax Hero** | Khung preview `16:9` bên trong Editorial Magazine Hero Card phản hồi vị trí con trỏ và độ cuộn trang bằng dịch chuyển thị sai siêu tiết chế (`translate ±4px`, `scale 1.00 → 1.02`, góc ánh sáng hairline đỉnh thay đổi nhẹ). | Tạo chiều sâu quang học sống động cho Watch Home trên nền giấy tĩnh. Tự động vô hiệu hóa khi bật `Eco Mode` hoặc `prefers-reduced-motion`. |
| **P5** | **Reactive Window Edge Aura** | Khi ở **Audio Studio (Obsidian Cinema)** hoặc bật **Live Mic FFT**, một dải viền quang học siêu mảnh (`1.5px`) chạy dọc mép trong của cửa sổ macOS thở khẽ theo `sub_bass` (`opacity 0.04 → 0.18`), mang tông màu chiết xuất từ Orb. | Đưa cảm giác âm thanh lan tới tận ranh giới phần cứng cửa sổ trong khi giữ toàn bộ nút và chữ hoàn toàn vô sắc. |
| **P6** | **Acoustic Silence Breathing State** | Khi tạm dừng (`Paused`), mọi Visualizer không đông cứng như ảnh chết: năng lượng suy giảm êm trong `600ms` về trạng thái thở chậm (`0.22 Hz`, `rms ≈ 0.08`), sau khi hết pha idle hoặc cửa sổ bị che khuất sẽ chuyển về `Suspended0Fps` (`0% GPU`) để bảo vệ pin laptop. | Cân bằng hoàn hảo giữa cảm giác "nhạc cụ đang thức" và kỷ luật tiêu thụ điện năng. |

---

## 8. Thành Phần Đồng Hành Native OS (Desktop Companions)

### 8.1 macOS Menu Bar Popover (`NSStatusItem` + Popover `320 × 380px`, `18px` radius)

Cho phép kiểm soát hoàn toàn việc nghe nhạc, tua waveform và điều chỉnh Ambient Soundscape mà không cần chuyển cửa sổ làm việc hiện tại.

```text
                                            [ ||||| ]  <- Menu Bar Status Item (14×12px monochrome)
                                                ^
                 +----------------------------------------------+
                 |  [48×48]  Spaces (Live in Berlin)    [↗Stage]| <- Header 68px
                 |  [Thumb]  Nils Frahm · OPUS 160K             |
                 +----------------------------------------------+
                 |  02:14  |||||█||||||||•|||||||||||    04:38  | <- Mini Tactile Waveform (64 bars)
                 |                                              |
                 |        |<       (  ▶  )       >|   [M] [P]   | <- Transport 44px
                 +----------------------------------------------+
                 |  AMBIENT SOUNDSCAPE                [Sleep:Off]|
                 |  Vinyl Crackle   ●━━━━━○──────────────  30%  |
                 |  Warm Rain       ●━━○─────────────────  15%  |
                 |  Brown Noise     ○────────────────────   0%  |
                 +----------------------------------------------+
                 |  UP NEXT                                     |
                 |  01  Chiều Khói Sương (Live)           05:14 |
                 |  02  Island Songs — Ólafur Arnalds     04:52 |
                 +----------------------------------------------+
```

| Thuộc Tính | Thông Số Kỹ Thuật |
|---|---|
| **Menu Bar Icon** | Biểu tượng đơn sắc **`zeflux-mark-mono.svg` (`16 × 16px`)** (khớp pixel nguyên, không tia màu) kết hợp tùy chọn 5 cột micro-spectrum `14 × 12px` dạng template image monochrome (tự thích nghi Light/Dark macOS menu bar); cập nhật nhẹ ở `10Hz` khi đang phát, đứng yên tối giản khi tạm dừng |
| **Popover Geometry** | `width: 320px`, `max-height: 380px`, `radius: 18px`, header đặt `zeflux-mark-mono.svg` (`16px`) + nút `↗Stage`, nền `NSVisualEffectView` hòa sắc với Atmosphere hiện tại (`Eggshell` hoặc `Basalt` glass) |
| **Tương tác nhanh** | Kéo tua trực tiếp trên Mini Tactile Waveform; nút `M` morph ngay nền phát Video↔Audio; nút `↗Stage` đánh thức và đưa cửa sổ chính lên trước |

---

### 8.2 Always-On-Top Floating Mini-Player / Picture-in-Picture (`NSPanel`, `18px` radius)

Cửa sổ nổi `NSPanel` (`NSFloatingWindowLevel`, hiện trên mọi macOS Space) có **2 biến thể tự động theo trạng thái Morph (`M`)**, luôn giữ lại **Tactile Waveform Scrubber** GPU ở mép dưới:

```text
  BIẾN THỂ A: VIDEO PiP (360 × 202px, r:18px)      BIẾN THỂ B: COMPACT AUDIO PiP (320 × 116px, r:18px)
  +----------------------------------------+       +------------------------------------+
  | [M]                               [↗][x]|      | [52×52] Spaces (Live)      [M][↗][x]|
  |                                        |       | [Orb/ ] Nils Frahm                 |
  |        16:9 Live Video Surface         |       | [Thumb] |<   (▶)   >|   [V]        |
  |        (Controls auto-fade on idle)    |       +------------------------------------+
  |                                        |       | |||||█|||||||•|||||||||||||  02:14 | <- 24px GPU Wave
  |   |<  (▶)  >|  ||||█||||•|||||||| 02:14|       +------------------------------------+
  +----------------------------------------+
```

- **Magnetic Corner Snap:** Kéo thả tự do trên màn hình; khi thả gần góc trong vùng `64px`, cửa sổ hít mượt về góc màn hình cách viền `20px` bằng `spring_snappy`.
- **Resizable:** Biến thể Video PiP giữ đúng tỷ lệ `16:9` trong dải chiều rộng `280px .. 560px`; thanh controls và nút `M` / `Expand (↗)` / `Close (x)` chỉ hiện khi con trỏ nằm trong khung PiP (`fade 160ms`).

---

### 8.3 Fullscreen Screensaver Visualizer (`0px` radius, Native macOS Fullscreen Space)

- Kích hoạt bằng phím `F` (hoặc tự động sau thời gian chờ screensaver tùy chọn khi đang phát Audio Studio).
- Toàn bộ viền cửa sổ và bán kính chuyển về `0px`; GPU Shader (`Orb`, `Silk`, `Contour`, `Lyrics`) phủ 100% độ phân giải gốc Retina ở `120Hz` ProMotion.
- **Zero-Distraction HUD:** Con trỏ chuột và toàn bộ thanh điều khiển ẩn hoàn toàn sau **`3.0 giây`** không di chuột. Chỉ giữ lại một nhãn siêu tiết chế góc dưới trái (`padding: 36px`): tiêu đề `24px / 300` + tên nghệ sĩ `13px / 400` ở `opacity 0.55` (có thể ẩn hoàn toàn bằng phím `H`).
- Đổi cảnh Visualizer tức thì trong Fullscreen bằng `V` hoặc phím số `1–4`; đổi Editorial Light ↔ Obsidian Cinema bằng `L`; nhấn `Esc` hoặc `F` để thoát về cửa sổ thường.

---

### 8.4 Tích Hợp Hệ Thống macOS Bổ Sung

- **`MPNowPlayingInfoCenter`:** Đẩy tức thì tiêu đề, nghệ sĩ, bìa album độ phân giải cao, thời lượng và tốc độ phát lên macOS Control Center và màn hình khóa.
- **`MPRemoteCommandCenter`:** Bắt sự kiện phím Media trên bàn phím Mac, nút tai nghe AirPods / Bluetooth (Play/Pause, Next, Prev, Scrubbing).
- **Haptic & Audio Device Handoff:** Tự động tạm dừng (tùy chọn) khi rút tai nghe; kích hoạt `NSHapticFeedbackManager` tại mốc Chapter trên Scrubber và khi đóng/mở giới hạn EQ `0 dB`.

---

## 9. Ma Trận Chuyển Động — Precision Spring + Film Optics Choreography

**Nguyên mẫu chuyển động (Motion Archetype):** *Precision Spring + Film Optics* — lò xo giảm chấn tới hạn (critically damped), **không bao giờ nẩy hoạt hình (zero overshoot bounce)**, giữ trọn sự liền mạch quang học ở tần số quét **120Hz ProMotion**.

### 9.1 Kiến Trúc Ba Tầng Chuyển Động (Three Motion Layers)

1. **Layer 1 — Micro-Tactile Chrome (`spring_snappy`):** Phản hồi vật lý ngay lập tức cho mọi cú bấm, trượt pill indicator, đóng mở menu, snap chapter — tạo cảm giác cơ khí sắc bén dưới đầu ngón tay.
2. **Layer 2 — Architectural Morph & Spatial Continuity (`spring_morph`):** Bảo toàn bản thể vật thể khi thay đổi bối cảnh (Card → Stage, Video ↔ Audio, Inspector đóng/mở, Rail thu/giãn) — người dùng luôn biết phần tử đến từ đâu và đi về đâu.
3. **Layer 3 — Atmospheric Optics & Acoustic Modulation (`optics_atmosphere` + 120Hz Shader):** Biến đổi ánh sáng toàn cục (`Editorial Light ↔ Obsidian Cinema`) và chuyển động hữu cơ theo FFT — mượt, sâu, có tiết độ điện ảnh.

### 9.2 Bảng Thông Số Chuyển Động Chuẩn GPUI/Rust

| Motion Token | Loại Đường Cong | Thông Số (`stiffness`, `damping`, `mass` / Bezier) | Thời Lượng Xấp Xỉ | Ngưỡng Dừng (`ε`) | Phạm Vi Ứng Dụng |
|---|---|---|---|---|---|
| `spring_snappy` | Critically damped spring | `stiffness: 420.0`, `damping: 32.0`, `mass: 1.0` | `~160ms` | `0.001` | Nút bấm (`scale 0.94`), trượt Active Pill Indicator, snap Chapter, hover lift `-2px`, đóng/mở popover |
| `spring_morph` | Architectural spring | `stiffness: 240.0`, `damping: 28.0`, `mass: 1.1` | `~360ms` | `0.0005` | Shared-Element Card → Stage, Video ↔ Audio Studio Morph (`M`), Inspector Push/Overlay, Rail `224 ↔ 64px`, Lyric scroll |
| `optics_atmosphere` | Optical easing curve | `cubic-bezier(0.22, 1.0, 0.36, 1.0)` | `520ms` | exact `0/1` | Chuyển đổi `atmosphere_t` (Editorial Light ↔ Obsidian Cinema), Ambient Cinema Aura bloom, Film Grain fade |
| `stagger_editorial` | Micro cascade delay | `35ms` mỗi thẻ, **trần tối đa `< 280ms`** | `≤ 280ms` tổng | — | Nhập cảnh các thẻ Watch/Listen khi đổi tab hoặc lọc chip |
| `cinema_hud_fade` | Ease-out / Ease-in | `cubic-bezier(0.16, 1.0, 0.3, 1.0)` | Hiện `160ms` / Ẩn `320ms` | — | Tự động ẩn/hiện Stage HUD sau `2.5s` idle trong Cinema Video |

---

### 9.3 Biên Đạo Shared-Element Morph 1 — Card → Unified Stage

*Khi người dùng nhấn `Watch in Cinema` hoặc click vào thẻ video trên Watch Home:*

| Mốc Thời Gian | Thành Phần Biến Đổi | Chi Tiết Chuyển Động |
|---|---|---|
| **`0ms`** | Capture Layout Bounds | Ghi nhận bounding box `(x, y, w, h)` và `radius: 14px` của thumbnail thẻ nguồn; kích hoạt tiền tải luồng VideoToolbox. |
| **`0 – 120ms`** | Editorial Grid Recede | Các thẻ xung quanh hạ `opacity: 1.0 → 0.0` và `scale: 1.0 → 0.985` (tránh cản đường bay). |
| **`0 – 360ms`** | Shared-Element Flight (`spring_morph`) | Bề mặt ảnh/video bay mượt từ bounding box cũ sang vị trí khung Stage `16:9`, đồng thời nội suy `border-radius: 14px → 24px`. |
| **`40 – 520ms`** | Exposure Fade (`optics_atmosphere`) | `atmosphere_t` chạy mượt `0.0 → 1.0`: toàn bộ nền, Rail, Custom App Bar (`52px`) và Floating Capsule chuyển từ `Eggshell` sang `Obsidian` + `Ambient Cinema Aura` bắt đầu tỏa màu từ khung hình video thật. |
| **`180 – 360ms`** | Stage Chrome Arrival | Thanh Stage Top Pill trượt nhẹ từ `-8px` xuống `0px` (`opacity 0 → 1`); dòng tiêu đề `--text-heading-sm` hiện lên ngay dưới khung hình. |

---

### 9.4 Biên Đạo Shared-Element Morph 2 — Cinema Video ↔ Audio Studio (`M`)

*Khi người dùng nhấn phím `M` trong lúc đang xem Cinema Video:*

| Mốc Thời Gian | Cinema Video → Audio Studio | Audio Studio → Cinema Video |
|---|---|---|
| **`0ms`** | Âm thanh `cpal` tiếp tục **0ms gián đoạn**. Nút phân đoạn `M` trượt ngay sang `Audio` bằng `spring_snappy`. | Khởi tạo/đánh thức lại VideoToolbox surface tại đúng `PTS` đồng bộ với audio clock (`±8ms`). |
| **`0 – 180ms`** | Khung `16:9` thu co quang học nhẹ (`scale 1.0 → 0.92`, `opacity 1.0 → 0.0`) hòa vào tâm sân khấu; video decode vào chế độ chờ **grace window `5s`** (chỉ giải phóng hẳn VideoToolbox sau `5s` nếu không quay lại). | Visualizer nền hạ nhẹ độ sáng (`scale 1.0 → 1.04`, `opacity 1.0 → 0.0`) nhường không gian cho khung phim. |
| **`80 – 360ms`** | GPU Visualizer đang chọn (`Orb` / `Silk` / `Contour` / `Lyrics`) nở ra từ tâm theo `spring_morph`, thừa hưởng ngay bảng màu từ khung video cuối cùng. | Khung video `16:9` (`radius: 24px`) xuất hiện bằng `spring_morph` (`scale 0.94 → 1.0`) kèm `Ambient Cinema Aura` bừng sáng xung quanh. |
| **`140 – 360ms`** | Dải Visualizer Scene Pills (`Orb · Silk · Contour · Lyrics`) xuất hiện mượt trên Stage Top Bar; Floating Capsule đứng **bất động 100%** (zero layout shift). | Dải Scene Pills thu gọn mượt; nếu đang ở `Editorial Light`, hệ thống tự chạy `optics_atmosphere` về `Obsidian Cinema`. |

---

### 9.5 Chính Sách Giảm Tải GPU Thông Minh (`EcoRenderPolicy` / `eco_throttle`) & Reduced Motion

| Trạng Thái Hệ Thống (`EcoRenderPolicy`) | Ngân Sách FPS & Shader Backing Scale | Điều Chỉnh Shader & Hiệu Ứng |
|---|---|---|
| **`Full120Fps`** — Focused + Nguồn AC + Nhiệt `Nominal` | **`120 fps`** (`0.75×` Orb/Silk/Contour · `0.50×` Aura) | Toàn bộ 5 Visuals full quality, blue-noise grain `2.5%`, Orb `48` bước raymarch, 6+1 silk strands |
| **`Balanced60Fps`** — Focused + Pin Laptop (`> 20%`) hoặc `Fair` | **`60 fps`** (`0.65×` shader backing res) | Giữ đầy đủ hiệu ứng quang học; Orb `36` bước raymarch (vẫn mượt và mịn trên Retina) |
| **`Eco30Fps`** — Unfocused / Background / Low Power / `Serious` | **`30 fps`** (`0.50×` shader backing res) | Hiện chỉ báo nhỏ `ECO` màu `--text-muted` trên telemetry pill; tắt blue-noise grain & Parallax; Orb `28` bước; tiết kiệm >65% GPU power |
| **`Suspended0Fps`** — Minimized / Occluded / Đổi Space / Paused hết idle | **`0 fps` (Suspended · `0%` GPU)** | Ngừng hẳn render loop của `VisualizerSurfaceBridge` (`Condvar::wait`) và luồng FFT khi không mở Stage/Popover; tiêu thụ GPU về `0%` |
| **macOS `Reduce Motion` Bật** | `60 fps` (tĩnh hóa) | Thay toàn bộ shared-element flight & spring dịch chuyển thành **optical crossfade `180ms`**; tắt Parallax, tắt Contour drift, giữ Waveform Scrubber phản ứng mượt không rung |

> **Kỷ Luật Độ Nét Retina (`1.0×` UI vs Dynamic Shader Backing):** Tỷ lệ `0.50×–0.75×` trong `EcoRenderPolicy` **chỉ áp dụng cho offscreen fragment shader mềm** (Orb, Silk, Aura, Contour) kết hợp nội suy bilinear/FXAA nhằm cắt giảm `> 50%` tải GPU & VRAM mà mắt thường không thể phân biệt trên vùng phát quang/lỏng. Toàn bộ **UI Chrome, chữ Kinetic Lyrics (GPUI CoreText), đường viền hairline và đồ họa vector `gpui::canvas` (Tactile Waveform Scrubber, 10-Band EQ curve) luôn giữ tuyệt đối `1.0×` độ phân giải Retina gốc**.

---

## 10. Ma Trận Phím Tắt & Command Palette (`⌘K`)

### 10.1 Thiết Kế Command Palette (`⌘K` — Raycast / Zed Ergonomics)

Command Palette là cổng điều hướng toàn năng không cần rời tay khỏi bàn phím. Mở nổi ở vị trí **`18vh`** tính từ đỉnh cửa sổ, phủ một màn mờ dịu (`rgba(11, 10, 9, 0.28)` Light / `rgba(0, 0, 0, 0.52)` Cinema).

```text
          +-----------------------------------------------------------------------+
          |  Q  _ Tìm video, bài hát, kênh, dán URL YouTube hoặc gõ lệnh... [ESC] | <- Height 52px
          +-----------------------------------------------------------------------+
          |  ( All )  ( > Commands )  ( @ Channels )  ( # DSP/EQ )  ( / Local )   | <- Scope Chips 36px
          +-----------------------------------------------------------------------+
          |  QUICK ACTIONS                                                        |
          |  [ ◈  Morph Cinema Video <-> Audio Studio                       M  ]  | <- Selected Row (Ink/Chalk)
          |    ◎  Cycle GPU Visualizer (Orb -> Silk -> Contour -> Lyrics)   V     |
          |    ◐  Switch Atmosphere (Editorial Light <-> Obsidian Cinema)   L     |
          |    ≋  Open 10-Band Parametric EQ & LUFS Inspector             ⌥4     |
          +-----------------------------------------------------------------------+
          |  MEDIA & YOUTUBE RESULTS                                              |
          |   [32] Spaces (Live in Berlin) · Nils Frahm              OPUS  09:22  |
          |   [32] The Architecture of Light & Sound · A24           4K60  42:18  |
          +-----------------------------------------------------------------------+
          |  ↑↓ Điều hướng · ↵ Mở ngay · ⇧↵ Thêm vào Queue · ⌘V Dán URL YouTube  | <- Footer 30px
          +-----------------------------------------------------------------------+
           Width: 580px · Max-Height: 460px · Radius: 18px · Backdrop Blur: 24px
```

#### Danh Sách Lệnh Tích Hợp Trong Command Palette

- **Dán URL Trực Tiếp:** Dán bất kỳ liên kết `youtube.com/watch?v=...`, `youtu.be/...`, `music.youtube.com/...`, hoặc link Playlist sẽ lập tức hiển thị hành động cấp 1: `↵ Phát trên Cinema Stage` và `⇧↵ Phát Audio Studio (Chỉ Âm Thanh)`.
- **Tiền Tố Lọc Nhanh:**
  - `>` **Lệnh hệ thống:** Morph Video↔Audio, Chuyển Visualizer (`Orb`, `Silk`, `Contour`, `Lyrics`), Đổi Atmosphere (`Editorial Light` / `Obsidian Cinema`), Bật/tắt Eco Mode, Bật/tắt SponsorBlock Auto-Skip, Bật PiP Mini-Player, Bật Fullscreen Screensaver, Bật Live Mic FFT, Nạp File Âm Thanh Cục Bộ.
  - `@` **Kênh & Nghệ Sĩ:** Nhảy thẳng đến kênh đã đăng ký hoặc hồ sơ nghệ sĩ.
  - `#` **Âm Thanh & DSP:** Áp dụng ngay EQ Preset (`Flat`, `Studio`, `Warm`, `Bass`, `Vocal`, `Cinema`), Bật/tắt LUFS `-14dB`, Đặt Sleep Timer (`15m`, `30m`, `60m`, `Off`), Bật nhanh Vinyl Crackle / Warm Rain / Brown Noise.
  - `/` **Thư Viện Cục Bộ & Offline:** Tìm tức thời trong file FLAC/WAV/MP3 máy tính và bộ nhớ đệm Offline Smart Cache.

---

### 10.2 Ma Trận Phím Tắt Đầy Đủ (Conflict-Free Keyboard Matrix)

> **Quyết Định Giải Quyết Xung Đột Phím Tắt (Deliberate Ergonomic Disambiguation):**  
> Vì Zeflux khóa cứng **`M`** cho thao tác đặc trưng nhất là **Morph Video ↔ Audio Studio** và **`L`** cho **Editorial Light ↔ Obsidian Cinema**, hai phím cũ của trình duyệt web YouTube được phân bổ lại sạch sẽ không chồng lấn: **Mute** chuyển sang **`⇧M`**, còn **Tua nhanh ±10 giây** dùng **`⇧←` / `⇧→`** (hoặc cặp cổ điển **`J` / `K`** kết hợp `←` / `→` cho ±5 giây).

| Nhóm | Phím Tắt (macOS) | Tương Đương Win/Linux | Hành Động |
|---|---|---|---|
| **Command & Tìm Kiếm** | `⌘K` | `Ctrl+K` | Mở / Đóng Unified Command Palette |
| | `/` | `/` | Tập trung nhanh ô tìm kiếm trong trang hiện tại |
| | `Esc` | `Esc` | Đóng Command Palette / Popover / Thoát Fullscreen |
| **Phát Lại & Tua (Playback)** | `Space` | `Space` | Phát / Tạm dừng (Play / Pause) |
| | `←` / `→` | `←` / `→` | Tua lùi / Tua tới `5 giây` |
| | `⇧←` / `⇧→` (hoặc `J` / `K`) | `Shift+←` / `Shift+→` | Tua lùi / Tua tới `10 giây` |
| | `[` / `]` | `[` / `]` | Nhảy về Chapter trước / Chapter kế tiếp |
| | `⌘←` / `⌘→` | `Ctrl+←` / `Ctrl+→` | Bài trước / Bài kế tiếp trong Queue |
| | `↑` / `↓` | `↑` / `↓` | Tăng / Giảm âm lượng `±5%` |
| | `⇧M` | `Shift+M` | Tắt / Mở tiếng (Mute / Unmute) |
| | `0` – `9` *(khi ở Video)* | `0` – `9` | Nhảy tới `0%` – `90%` thời lượng (khi ở Audio Studio dùng `1–4` chọn Visualizer; dùng `⌥0–9` nhảy %) |
| | `Z` | `Z` | Hoàn tác (Undo) cú bỏ qua tự động SponsorBlock vừa xảy ra (trong `4s`) |
| **Stage & Dual-Atmosphere** | **`M`** | **`M`** | **Morph Video ↔ Audio Studio** (`spring_morph 360ms`, 0ms ngắt âm) |
| | **`V`** | **`V`** | **Chuyển vòng 4 cảnh GPU Visualizer** (`Orb → Silk → Contour → Lyrics`) |
| | `1` / `2` / `3` / `4` *(trên Audio Studio)* | `1` / `2` / `3` / `4` | Chọn thẳng: `1` Orb · `2` Silk · `3` Contour · `4` Lyrics |
| | **`L`** | **`L`** | **Chuyển đổi Atmosphere** (`Editorial Light ↔ Obsidian Cinema`, `520ms`) |
| | **`F`** | **`F`** | Bật / Tắt **Fullscreen Screensaver Visualizer** hoặc Cinema Fullscreen |
| | **`P`** | **`P`** | Bật / Tắt **Always-On-Top Floating PiP Mini-Player** |
| | `H` *(trong Fullscreen)* | `H` | Ẩn / Hiện micro-caption góc dưới trái |
| **Điều Hướng Khung (Shell)** | `⌘1` / `⌘2` / `⌘3` / `⌘4` | `Ctrl+1..4` | Nhảy nhanh: `1` Watch · `2` Listen · `3` Stage · `4` Library & Offline |
| | `⌘\` | `Ctrl+\` | Thu gọn / Mở rộng Editorial Rail (`224px ↔ 64px`) |
| | `⌘[` / `⌘]` | `Alt+←` / `Alt+→` | Lùi / Tiến lịch sử trang (Navigation History) |
| **Right Inspector & DSP** | **`I`** | **`I`** | Mở / Đóng Toggleable Right Inspector (`340px`) |
| | `⌥1` – `⌥5` | `Alt+1..5` | Mở thẳng Tab Inspector: `1` Queue · `2` Lyrics · `3` Chapters · `4` DSP/EQ · `5` Ambient |
| | `E` | `E` | Bật / Tắt nhanh **10-Band EQ Bypass** (so sánh A/B tức thì) |
| | `S` | `S` | Bật / Tắt nhanh **Ambient Soundscape Mixer** (giữ nguyên mức trộn đã lưu) |
| | `⌘⇧E` | `Ctrl+Shift+E` | Bật / Tắt thủ công **Eco GPU Mode (`30fps`)** |

---

### 10.3 Khả Năng Tiếp Cận & Điều Hướng Bàn Phím (Accessibility & Focus Grammar)

- **Focus Ring Không Neon:** Khi di chuyển bằng `Tab` / `Shift+Tab` (chỉ hiển thị với `:focus-visible`), mọi phần tử nhận vòng viền **`2px solid #000000`** (Editorial Light) hoặc **`2px solid #f7f5f2`** (Obsidian Cinema) cách mép ngoài `2px` (`outline-offset: 2px`), bo trùng bán kính phần tử (`9999px` cho pill, `20px` cho card).
- **Thứ Tự Landmark Logic:** Custom App Bar (`52px`, `⌘K`) → Editorial Rail → Main Workspace → Floating Playback Capsule → Right Inspector.
- **VoiceOver / Screen Reader:** Mọi thanh trượt EQ (`aria-valuetext: "+3.0 dB at 125 Hz"`), Tactile Waveform Scrubber (`aria-valuetext: "2 minutes 14 seconds of 4 minutes 38 seconds, Chapter 3"`), và nút Morph đều khai báo trạng thái ngữ nghĩa rõ ràng qua GPUI accessibility tree.

---

## 11. Bảng Thông Số Component GPUI & Visual QA Gate

### 11.1 Bảng Tham Chiếu Pixel-Accurate Cho Kỹ Sư GPUI/Rust

| Component | Kích Thước (`w × h`) | Padding / Gap | Radius | Surface (Light / Cinema) | Border / Shadow | GPUI Primitive |
|---|---|---|---|---|---|---|
| **Zeflux Brand Mark / Lockup** | `16–20px` mark · `110×24px` wordmark | Clearspace `0.25×W` | Sharp `45°` (`0px`) | Blades `currentColor` (`#000` / `#f7f5f2`) | Beam `#0447ff→#ff3d8b→#ff4704` (`≥18px`) | `gpui::canvas()` `PathBuilder` (`zeflux_brand_mark`) |
| **Custom Desktop App Bar** | `100% × 52px` | `px: 14–16px`, `gap: 8px` | `0px` | Transparent / Cinema `blur(18px)` `0.72` | Bottom `1px` hairline | `div()` + `WindowDecorations::Client` + `WindowControlArea` |
| **Custom Window Controls** | 3 × `11px` (`22px` hit) | `gap: 8px` | `9999px` | Rest `#dcd8d2` / `#33302c`; Hover tinted | `0.5px` hairline + `×`/`–`/`⤢` | `WindowControlArea::{Close,Minimize,Maximize}` |
| **Command & Live-Signal Pill** | `280–440px × 34px` | `px: 12px`, `gap: 8px` | `9999px` | `#f5f3f1` / `#141311` | `1px` hairline + top specular inset | `div()` interactive + live micro-bars |
| **Telemetry & Atmosphere Pills** | `auto × 28px` | `px: 10px` / `p: 2px` | `9999px` | `#f5f3f1` / `#1e1c19` + sliding thumb | `1px` hairline (`#ebe8e4` / `#2a2723`) | `div()` + `spring_snappy` |
| **Unified Companion Cluster** | `auto × 28px` | `p: 2px`, `gap: 2px` | `9999px` | `#f5f3f1` / `#141311` (active Ink/Chalk) | `1px` hairline unified pill | `div()` segmented icon group |
| **Editorial Rail** | `224px` / `64px` × `100%` | `py: 8px`, `px: 10px` | `0px` | `#f5f3f1` / `#141311` | Right `1px` hairline | `div()` animated width |
| **Nav Pill (Rail)** | `204 × 36px` | `px: 12px`, `gap: 10px` | `9999px` | Active: `#000000` / `#f7f5f2` | None (Hover `#ebe8e4` / `#1e1c19`) | `div()` + `spring_snappy` |
| **Hero Magazine Card** | `100% × ≥312px` | `p: 28px`, `gap: 28px` | `24px` | `#f5f3f1` / `#141311` | `1px` hairline | `div()` + `gpui::surface()` |
| **Filmstrip Card** | `280 × 206px` | `p: 10px`, `gap: 8px` | `20px` (thumb `14px`) | `#fdfcfc` / `#141311` | `1px` hairline | `div()` inside scroll strip |
| **Audio Sphere Card** | `flex-1 × 218px` | `p: 18px`, `gap: 12px` | `20px` | `#f5f3f1` / `#141311` | `1px` hairline | `div()` + mini `gpui::surface()` |
| **Video Stage Frame** | `16:9` (max `calc(100vh - 220px)`) | `0px` | `24px` (`0px` FS) | `#0b0a09` + Aura | Specular `rgba(255,250,244,0.09)` | `gpui::surface()` (VideoToolbox) |
| **Audio Studio Canvas** | `100% × 100%` Stage | `0px` | `0px` | Seamless Canvas | None | `gpui::surface()` (`wgpu` IOSurface) |
| **Floating Capsule** | `max 860px × 68px` | `px: 12px`, `gap: 12px` | `9999px` | Glass `0.84` / `0.72`, blur `20px` | Whisper Shadow + `1px` hairline | `div()` absolute bottom `16px` |
| **Play/Pause Circle** | `38 × 38px` | `0px` | `9999px` | `#000000` / `#f7f5f2` | None | `div()` + SVG icon |
| **Tactile Waveform** | `flex-1 × 36px` (hit `44px`) | Bar `2.5px`, gap `2px` | Bar cap `1.25px` | Unplayed `#dcd8d2` / `#2e2b27` | Spark `#ff4704`, SB `#12a574` | `gpui::canvas()` |
| **Right Inspector** | `340px (280–440) × 100%` | `p: 16px`, `gap: 16px` | `0px` | `#f5f3f1` / `#141311` | Left `1px` hairline | `div()` + `gpui::canvas()` (EQ) |
| **10-Band EQ Graph** | `100% × 148px` | `p: 12px` | `14px` | `#fdfcfc` / `#0b0a09` | `1px` hairline | `gpui::canvas()` spline |
| **Command Palette** | `580 × ≤460px` | Input `52px`, Row `42px` | `18px` | Glass blur `24px` | Whisper Shadow + `1px` hairline | Overlay modal view |
| **Menu Bar Popover** | `320 × ≤380px` | `p: 14px`, `gap: 12px` | `18px` | Native vibrant Light/Cinema | `1px` hairline | `NSStatusItem` + GPUI view |
| **Floating PiP** | `360×202` / `320×116` | `p: 10px` | `18px` | `#0b0a09` / Glass | Whisper Shadow Cinema | `NSPanel` + `gpui::surface()` |

---

### 11.2 Visual & Ergonomic QA Gate (Tiêu Chuẩn Nghiệm Thu Bắt Buộc)

Trước khi bất kỳ cột mốc UI/UX hoặc prototype nào được duyệt hoàn thành, kiểm tra toàn bộ **11 tiêu chí khóa cứng**:

- [ ] **Kỷ Luật Màu Sắc 97%:** Không có bất kỳ nút CTA chuẩn, chữ điều hướng, liên kết, hay đường viền bố cục nào dùng `#0447ff`, `#ff4704`, hay `#ff3d8b`; nền sáng luôn là `#fdfcfc` (không `#ffffff`), nền tối luôn là `#0b0a09` (không `#000000` hay xanh lạnh `#000010`).
- [ ] **Typography Whisper 300 & Dấu Tiếng Việt:** Tiêu đề `≥ 28px` sử dụng đúng trọng lượng `300` với `-0.02em` tracking; mọi dấu chồng tiếng Việt (`ế`, `ộ`, `ử`, `ặ`) hiển thị trọn vẹn không bị cắt đỉnh/đáy; mọi số đo thời gian & tần số dùng `tabular-nums` không giật ngang.
- [ ] **Hình Học Pill & Đồng Tâm:** 100% nút bấm, tab, filter chip, và Floating Playback Capsule bo `9999px`; thumbnail lồng trong thẻ `20px` bo đúng `14px`.
- [ ] **Dual-Atmosphere Optical Morph:** Chuyển đổi Editorial Light ↔ Obsidian Cinema diễn ra mượt `520ms` không chớp trắng/đen, và cả 4 Audio Studio Visualizers hiển thị xuất sắc ở **cả hai** Atmosphere.
- [ ] **Chống Rập Khuôn Lưới 4×4:** Watch Home có rõ Editorial Magazine Hero Card + Continue Watching Filmstrip + Asymmetric Subscriptions; Listen Home có rõ Audio Sphere Quick Picks sống động.
- [ ] **Unified Stage 0ms Audio Continuity:** Nhấn `M` chuyển Cinema Video ↔ Audio Studio diễn ra bằng `spring_morph` mượt mà không ngắt âm thanh hay nhảy vị trí Floating Playback Capsule.
- [ ] **Đủ 5 Signature GPU Visuals:** Orb (Fresnel SDF + beat chromatic dispersion), Silk (6 dải Bark thích nghi Light/Cinema), Tactile Waveform (SponsorBlock `#12a574` + Chapter notches + `#ff4704` spark), Ambient Cinema Aura + `2.5%` Grain, Kinetic Lyrics (`vocal` RMS scale + depth-of-field blur) + Bauhaus Contour Field (`fwidth` AA).
- [ ] **Đủ 5 Tab Inspector & Native Companions:** Queue, Lyrics, Chapters/SponsorBlock, 10-Band EQ/LUFS/Crossfade, Ambient Soundscape/Sleep Timer hoạt động thực; Menu Bar Popover và Floating PiP giữ nguyên mini-waveform.
- [ ] **Không Lỗi Bố Cục & Custom App Bar `52px` Ở `1440×900` & `1280×800`:** Không chữ đè nhau, không cắt chữ, không tràn ngang thanh cuộn; nút điều khiển cửa sổ Monochrome-Until-Hover (`×`/`–`/`⤢`), Command Pill `34px`, Telemetry, Sliding Atmosphere Switch và Companion Cluster nằm gọn thẳng hàng không có nút rời rạc.
- [ ] **Nhận Diện Thương Hiệu & Monogram (`assets/brand/LOGO_SYSTEM.md`):** Biểu trưng *Resonant Aperture "Z"* (`64×64`, mô-đun `12u`, khe `3:6:3`) hiển thị sắc cạnh `45°`; dùng bản đơn sắc `zeflux-mark-mono` ở `16–18px` Menu Bar/Collapsed Rail, bản Optical ở Custom App Bar, Custom Vector Wordmark ở Expanded Rail, và hiển thị đủ 2 biến thể macOS `.icns` (`Obsidian Cinema` & `Editorial Ceramic Light`) trong About Modal.
- [ ] **Eco GPU & Phím Tắt Sạch:** Tự giảm FPS khi nền/pin yếu/tạm dừng; toàn bộ phím tắt (`Space`, `M`, `V`, `L`, `I`, `P`, `F`, `⌘K`) hoạt động chính xác không xung đột.
