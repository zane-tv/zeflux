# Zeflux — Đặc tả Thiết kế & Chuyển động Dynamic Island (System-Wide Notch Mini-Hub)

> **Tài liệu Thiết kế & Kiến trúc (Authoritative Feature Specification)**  
> **Đồng bộ tuyệt đối với:** [`DESIGN.md`](../DESIGN.md) & [`docs/ARCHITECTURE.md`](./ARCHITECTURE.md)  
> **Nền tảng mục tiêu:** macOS-First System-Wide Notch Overlay (`gpui` 120Hz ProMotion + `objc2-app-kit` `NSScreen`/`NSWindow`), tự động fallback thành Floating Top Pill trên màn hình ngoài không có notch, Windows và Linux.

---

## 1. Tầm nhìn & Nguyên lý Thiết kế

**Zeflux Dynamic Island** biến phần khuyết tai thỏ vật lý của MacBook (và cạnh trên trung tâm của màn hình ngoài / Windows / Linux) thành một **nhạc cụ điều khiển âm thanh hệ thống sống động (System-Wide Acoustic Instrument)** — hoạt động xuyên suốt mọi ứng dụng và macOS Space ngay cả khi cửa sổ chính của Zeflux đang ẩn dưới nền.

### 1.1 Bốn Nguyên tắc Bất biến (Invariants)
1. **True Hardware Obsidian Fusion:** Nền đảo sử dụng đen phần cứng thuần (`#000000` khi bám notch vật lý, `#080707` khi tách pill nổi) để hòa liền mạch vào viền tai thỏ MacBook — tuyệt đối không dùng nền sáng đứt gãy trên tai thỏ. Chữ dùng thang `Chalk` (`#f7f5f2`) / `Sandstone` (`#b8b2aa`) / `Umber` (`#7a746c`); màu sắc **Visual Sparks** (`#0447ff` Violet, `#ff4704` Ember, `#ff3d8b` Rose) chỉ xuất hiện trên phổ nhạc FFT, waveform playhead và hào quang bìa album.
2. **Phân tách Vai trò Rõ ràng với Floating PiP (`P`):** Dynamic Island phụ trách trạng thái phát nhạc, điều khiển tức thì, lời bài hát đồng bộ, hàng đợi, âm thanh nền / hẹn giờ ngủ, quản lý tải xuống, kéo-thả media và thông báo Live Activity ngay tại notch. Cửa sổ Floating PiP (`PipWindow`, phím `P`) giữ nguyên vai trò cửa sổ xem Video thu nhỏ có thể kéo/resize tự do mọi vị trí trên màn hình.
3. **120Hz Apple Liquid Elastic Motion & Zero-Clip Reflow:** Mọi thay đổi hình thái (Dormant ↔ Compact ↔ Peek ↔ Expanded ↔ DropZone) dùng vật lý lò xo đàn hồi tinh tế (**3–5% controlled overshoot**), vẽ trong một khung cửa sổ GPUI trong suốt cố định (không resize OS window từng frame) nhằm đạt 120Hz tuyệt đối mượt và không giật chữ.
4. **Eco 0 FPS & Non-Intrusive Ergonomics:** Tự động giảm về **0 FPS / 0% FFT CPU** khi ở trạng thái Dormant/Hidden và nhạc tạm dừng; click-through hoàn toàn ở vùng trong suốt xung quanh đảo để không bao giờ cản trở thao tác trên macOS Menu Bar hay ứng dụng bên dưới; tự ẩn khi phát hiện Video Fullscreen.

---

## 2. Hình học Vật lý & Thích ứng Đa màn hình

### 2.1 Hai Hình thái Hình học (Geometry Modes)

| Chế độ | Điều kiện kích hoạt | Đặc điểm hình học |
|---|---|---|
| **Notch-Attached Mode** (`notch_attached = true`) | MacBook có tai thỏ vật lý (`NSScreen.safeAreaInsets.top > 0` và `auxiliaryTopLeftArea` / `auxiliaryTopRightArea` hợp lệ) | Bám sát mép trên màn hình (`y = 0`). Hai góc trên uốn **tai lõm ngược (Concave Ears)** bằng đường cong Cubic Bézier bán kính `ear_r` (`10px` ở Compact → `16px` ở Expanded), hòa liền mạch vào cạnh trên màn hình. Hai góc dưới bo lồi bán kính `bottom_r` (`16px` → `28px`). |
| **Floating Pill Mode** (`notch_attached = false`) | Màn hình ngoài trên macOS không có notch, iMac/Mac Mini, Windows, Linux | Nổi cách mép trên `8px` (hoặc dưới Menu Bar trên màn hình không notch nếu cần), `ear_r = 0`, bo tròn đều cả 4 góc (`18px` ở Compact → `26px` ở Expanded), kèm bóng mềm tinh tế + viền hairline specular `1px rgba(255,252,248,0.11)`. |

### 2.2 Toán học Đường cong Concave Ears (`PathBuilder`)

Với hộp nội dung trung tâm kích thước `(W, H)` đặt chính giữa khung cửa sổ canvas cố định `(CANVAS_W = 540px, CANVAS_H = 320px)`:
- Gọi `x0 = (CANVAS_W - W) / 2`, `x1 = x0 + W`, `y0 = 0` (Notch-Attached), `y1 = H`.
- Bán kính tai lõm `e = ear_r.clamp(0.0, 18.0)`, bán kính góc dưới `r = bottom_r.clamp(8.0, H * 0.5)`.
- Đỉnh hình bao gồm hai tai lõm ở góc trái-trên `(x0 - e, 0)` và góc phải-trên `(x1 + e, 0)`:
  1. Bắt đầu tại `(x0 - e, 0)` (mép trên trái).
  2. **Tai lõm trái (Cubic Bézier):** đi từ `(x0 - e, 0)` với control points `(x0 - e * 0.36, 0)` và `(x0, e * 0.36)` đến `(x0, e)`.
  3. Đường thẳng xuống `(x0, y1 - r)`.
  4. **Góc lồi dưới-trái (Cubic Bézier):** `(x0, y1 - r)` → `(x0, y1 - r * 0.45)`, `(x0 + r * 0.45, y1)` → `(x0 + r, y1)`.
  5. Đường thẳng ngang đáy đến `(x1 - r, y1)`.
  6. **Góc lồi dưới-phải (Cubic Bézier):** `(x1 - r, y1)` → `(x1 - r * 0.45, y1)`, `(x1, y1 - r * 0.45)` → `(x1, y1 - r)`.
  7. Đường thẳng lên `(x1, e)`.
  8. **Tai lõm phải (Cubic Bézier):** `(x1, e)` → `(x1, e * 0.36)`, `(x1 + e * 0.36, 0)` → `(x1 + e, 0)`.
  9. Đóng đường viền về `(x0 - e, 0)`.

> Khi chuyển giữa Notch-Attached và Detached Pill, hoặc khi `W`, `H`, `ear_r`, `bottom_r` biến thiên ở 120Hz, toàn bộ hình học được tô trực tiếp qua `gpui::PathBuilder::fill()` + viền specular `PathBuilder::stroke(px(1.0))` — **không có răng cưa, không hở góc, không tạo allocation dư thừa**.

### 2.3 Bảng Kích thước Chuẩn theo Trạng thái

| Trạng thái | Rộng `W` (Notch / Pill) | Cao `H` | `ear_r` (Notch) | `bottom_r` | Ghi chú |
|---|---|---|---|---|---|
| **Hidden** | `0` (opacity `0`) | `0` | `0` | `0` | Tắt trong Settings hoặc đang xem Fullscreen Video |
| **Dormant (Idle)** | `notch_w` (~`188px`) / `136px` | `notch_h` (~`32px`) / `28px` | `8px` / `0` | `12px` / `14px` | Hòa kín vào notch vật lý khi dừng nhạc; rê chuột vào vẫn kích hoạt hover dwell |
| **Compact (Playing)** | `notch_w + 104px` (~`292px`) / `236px` | `36px` | `10px` / `0` | `16px` / `18px` | Cánh trái: Bìa album / đĩa Vinyl `22×22px`; Cánh phải: Phổ nhạc 5 cột FFT `26×16px` |
| **Peek (Live Activity)** | `364px` – `396px` | `54px` – `64px` | `12px` / `0` | `20px` / `22px` | Tự nhô ra ~2.5–3.8s khi có sự kiện rồi đàn hồi thu về Compact/Dormant |
| **Expanded (Mini-Hub)** | `472px` | `248px` (Now Playing: `218px`, Tabs danh sách: `264px`) | `16px` / `0` | `28px` / `26px` | Full Zeflux Mini-Hub 5 tab với chiều cao động mượt theo từng tab |
| **DropZone (Drag Over)** | `448px` | `164px` | `15px` / `0` | `26px` / `24px` | Tự bung khi kéo link YouTube hoặc file nhạc tới gần notch (2 vùng thả: Phát ngay / Hàng đợi) |

---

## 3. Máy Trạng thái & Vòng đời (State Machine)

```mermaid
stateDiagram-v2
    [*] --> Hidden: Disabled or Fullscreen
    [*] --> Dormant: Enabled & Idle

    Hidden --> Dormant: Exit Fullscreen / Enabled
    Dormant --> Hidden: Enter Fullscreen / Disabled
    Compact --> Hidden: Enter Fullscreen / Disabled
    Peek --> Hidden: Enter Fullscreen / Disabled
    Expanded --> Hidden: Enter Fullscreen / Disabled

    Dormant --> Compact: Audio Starts Playing
    Compact --> Dormant: Paused > 4s (No Active Activity)

    Dormant --> Peek: Live Activity Trigger
    Compact --> Peek: Live Activity Trigger
    Peek --> Compact: Timer Expires (Playing)
    Peek --> Dormant: Timer Expires (Idle)

    Dormant --> Expanded: Hover Dwell (200ms) / Click / Shortcut
    Compact --> Expanded: Hover Dwell (200ms) / Click / Shortcut
    Peek --> Expanded: Hover Dwell / Click

    Expanded --> Compact: Leave Hysteresis (350ms, Unpinned, Playing) / Esc
    Expanded --> Dormant: Leave Hysteresis (350ms, Unpinned, Idle) / Esc

    Dormant --> DropZone: External File / URL Drag Over
    Compact --> DropZone: External File / URL Drag Over
    Expanded --> DropZone: External File / URL Drag Over
    DropZone --> Expanded: Drop Accepted (Feedback)
    DropZone --> Compact: Drag Leave (Playing)
    DropZone --> Dormant: Drag Leave (Idle)
```

### 3.1 Quy tắc Hiển thị Đa màn hình & Fullscreen
- **Chọn màn hình (`DynamicIslandDisplayMode`):**
  - `Primary` *(mặc định)*: Bám màn hình chính (`NSScreen.mainScreen` / built-in notch display nếu có).
  - `FollowCursor`: Theo dõi màn hình chứa con trỏ chuột (kiểm tra với tần suất nhẹ ~4Hz khi di chuột qua mép màn hình, đổi màn hình êm không giật).
- **Tự ẩn khi Fullscreen:**
  - Nếu cửa sổ Zeflux đang ở `video_fullscreen` (`is_video_fullscreen_active()`) hoặc màn hình đích trên macOS đang ở chế độ Fullscreen (Menu Bar bị ẩn hoàn toàn `visibleFrame.height == frame.height` trên màn hình không notch, hoặc cửa sổ active chiếm toàn màn hình), Dynamic Island chuyển mượt sang `Hidden` (`opacity -> 0`, click-through = `true`).
- **Đóng cửa sổ chính xuống nền (`close_to_background`):**
  - Khi Dynamic Island đang bật và `dynamic_island_close_to_background = true` *(mặc định)*: bấm nút đỏ `×` ở App Bar sẽ **ẩn cửa sổ chính Zeflux xuống nền** (`orderOut` trên macOS / minimize trên Windows/Linux) thay vì gọi `cx.quit()`. Nhạc, DSP và Dynamic Island tiếp tục chạy bình thường; bấm nút **Mở Zeflux** trên Dynamic Island hoặc click icon Dock sẽ gọi lại cửa sổ chính. Bấm `⌘Q` luôn thoát hẳn ứng dụng.

---

## 4. Kiến trúc Nội dung (Compact · 5-Tab Mini-Hub · 5 Live Activities)

### 4.1 Trạng thái Compact (Thu gọn 2 cánh tai thỏ)
- **Cánh trái (Left Wing):** Đĩa Vinyl tròn / bìa album `22×22px` xoay mượt theo `vinyl_angle_rad` khi nhạc phát (có vòng sáng `paint_vinyl_halo` siêu mảnh khi vocal/beat lên cao); nếu đang tải mà không phát nhạc sẽ hiện vòng tròn tiến độ tải.
- **Khe giữa (Notch Core):** Phần đen liền mạch che khớp tai thỏ vật lý (hoặc chỉ báo nhỏ Zeflux aperture mark nếu trên pill không notch).
- **Cánh phải (Right Wing):** Phổ nhạc **5 cột FFT audio-reactive** (`paint_dynamic_island_spectrum`) lấy dữ liệu thật từ `AudioMetrics` (`sub_bass`, `bass`, `mid`, `vocal`, `treble`), phối màu mượt giữa màu chủ đạo bìa album (`aura_rgb`) và Zeflux sparks (`#0447ff` → `#ff3d8b` → `#ff4704`) khi beat bùng nổ. Nếu đang chạy **Sleep Timer** hoặc **Download active**, hiển thị chấm/vòng tiến độ micro bổ trợ tinh tế.

### 4.2 Trạng thái Expanded — Full Zeflux Mini-Hub (5 Tab)

Thanh header trên cùng (`36px`) đặt hai bên khe tai thỏ (nếu Notch-Attached) hoặc gọn trên đỉnh (nếu Pill Mode):
- **Bên trái:** 5 nút Tab Icon/Pill với **thanh trượt lò xo (Spring Sliding Pill)**:
  1. **Now Playing** (`AudioWave` / `Music`):
     - Bìa album / đĩa Vinyl lớn `64×64px` (morph trực tiếp kích thước từ `22px` Compact → `64px` Expanded!) + hào quang ambient nhẹ theo màu bìa.
     - Tên bài hát (Marquee mượt khi dài), tên nghệ sĩ / kênh, badge chất lượng (`OPUS`, `LOCAL`, `OFFLINE`, `4K60`) + thanh phổ FFT nhỏ cạnh tiêu đề.
     - **Tactile Waveform Scrubber** kéo tua trực tiếp (`paint_waveform_scrubber_with_duration`), hiển thị thời gian `tabular-nums` (`01:42 / 04:15`) và dấu SponsorBlock mint.
     - Hàng điều khiển dưới: `Prev`, nút tròn `Play/Pause` `34px` nảy theo nhịp beat, `Next`, thanh kéo **Volume / Mute** gọn, nút **Morph Video ↔ Audio (`M`)**, nút **PiP (`P`)** và nút **Mở Stage (`↗`)**.
  2. **Lyrics** (`LyricsLines`):
     - Hiển thị 5 dòng lời bài hát đồng bộ LRCLIB quanh dòng hiện tại (`active - 1`, **`active`** sáng Chalk `14px` hơi phóng nhẹ `1.03x`, `active + 1..+3` mờ dần theo chiều sâu quang học).
     - Click bất kỳ dòng lời nào để **seek ngay tới câu đó**; có nút chỉnh nhanh độ trễ `-0.5s / +0.5s` khi cần.
  3. **Queue** (`QueueList`):
     - Danh sách `Up Next` tối đa 6 bài kế tiếp (cuộn mượt được bằng wheel), hiện bìa tròn `28px`, tên bài, nghệ sĩ và thời lượng `tabular-nums`.
     - Click 1 chạm để phát ngay bài trong hàng đợi; nút bật/tắt **Shuffle** và **Repeat** ngay đầu tab.
  4. **Ambient & Timer** (`AmbientWave`):
     - 3 thanh trộn Procedural Ambient Soundscape (**Vinyl Crackle**, **Warm Rain**, **Brown Noise**) dạng pill slider cảm ứng mượt, điều khiển trực tiếp `MediaEngine::set_ambient`.
     - Cụm pill chọn **Sleep Timer** (`Off`, `15m`, `30m`, `45m`, `60m`) + đồng hồ đếm ngược live `MM:SS` với chấm pulse màu dịu.
  5. **Downloads** (`Download`):
     - Danh sách các tác vụ đang tải (thanh tiến độ, `%`, tốc độ, ETA) và các bản tải hoàn tất gần nhất.
     - Nút **Phát ngay** hoặc **Mở thư mục (Reveal)** cho file đã tải xong; nút hủy tác vụ đang tải.
- **Bên phải Header:** Nút **Ghim (`Pin`)**, nút **Mở cửa sổ chính Zeflux (`↗`)** và chấm trạng thái **Sleep Timer / Ambient** (khi đang hoạt động).

### 4.3 Năm Sự kiện Live Activity / Peek (Ưu tiên & Thời lượng)

Mỗi Live Activity có độ ưu tiên (`priority`) để không đè lên nhau hỗn loạn:

| Độ ưu tiên | Loại Live Activity | Kích hoạt khi | Giao diện Peek | Thời lượng tự thu |
|---|---|---|---|---|
| **P1 (Cao nhất)** | **SponsorBlock Auto-Skip** | `sponsor_toast` xuất hiện khi tự bỏ qua đoạn quảng cáo | Icon khiên mint `#12a574` + *"Đã bỏ qua Sponsor (-42s)"* + nút pill **Hoàn tác (Undo)** bấm 1 chạm ngay trên notch | `4.0s` |
| **P2** | **Control HUD (Volume / Mute / Morph / EQ)** | Chỉnh âm lượng (scroll / phím / nút), bật tắt Mute, chuyển Video↔Audio `M`, đổi EQ preset | Icon động + tên thông số + thanh tiến độ lò xo mượt (ví dụ Volume `72%`, `Audio Studio`, `EQ: Warm`) | `1.6s` (reset mỗi lần thao tác) |
| **P3** | **Download Progress & Done** | Bắt đầu tải / cập nhật tiến độ quan trọng / hoàn tất tải xuống | Vòng tròn tiến độ SVG/Canvas `paint_download_ring` + tên bài + `%` hoặc dấu tick hoàn tất kèm nút **Phát** | `2.8s` (khi hoàn tất) / giữ badge nhẹ ở cánh phải khi đang tải |
| **P4** | **Track Change Peek** | Đổi sang bài hát mới (tự chuyển bài hoặc bấm Next/Prev) | Bìa album `34×34px` + tiêu đề & nghệ sĩ trượt lên nhẹ + sóng âm mini | `2.6s` |
| **P5** | **Sleep Timer & Ambient Badge** | Khi bật/đổi hẹn giờ ngủ hoặc soundscape, và mốc cảnh báo `1 phút cuối` | Icon sóng âm dịu + đếm ngược `MM:SS` hoặc tên soundscape đang trộn | `2.4s` (sau đó giữ dot nhỏ ở Compact) |

### 4.4 Kéo-Thả (Drag-and-Drop Drop Zone)
- Khi người dùng kéo **file âm thanh/video cục bộ** (`.mp3`, `.flac`, `.wav`, `.m4a`, `.aac`, `.ogg`, `.mp4`, `.mkv`, `.mov`) hoặc **đường dẫn YouTube** lại gần Dynamic Island (hoặc dùng nút **Dán Link URL** nhanh từ clipboard ngay trong vùng thả):
  - Đảo lập tức bung mượt sang trạng thái **DropZone** (`448×164px`) với viền nét đứt ánh sáng chạy vòng (animated marching rim) sắc tím/cam nhẹ.
  - Hiển thị **2 vùng thả trực quan cạnh nhau**:
    1. **Phát ngay (Play Now)** — giải mã/phát lập tức & mở Compact/Expanded.
    2. **Thêm vào Hàng đợi (Add to Queue)** — đẩy vào cuối Queue mà không ngắt bài đang nghe.
  - Khi thả thành công: kích hoạt Force Touch haptic detent + flash viền xác nhận mượt rồi chuyển về Compact/Expanded.

---

## 5. Motion Choreography & Vật lý 120Hz (Apple Liquid Elastic)

Đây là linh hồn của trải nghiệm Dynamic Island. Toàn bộ chuyển động chạy ở **120Hz ProMotion** (tự hạ `60Hz`/`30Hz` theo `EcoRenderPolicy`, và **0 FPS** khi nghỉ hoàn toàn).

### 5.1 Bộ Hằng số Lò xo (Spring Presets — `zeflux_core::theme`)

| Token | `stiffness` | `damping` | `mass` | Tỷ số giảm chấn $\zeta$ | Overshoot | Công dụng |
|---|---|---|---|---|---|---|
| `SPRING_ISLAND_ELASTIC` | `360.0` | `25.5` | `1.0` | `0.67` *(underdamped nhẹ)* | `~4.5%` | Bung vỏ Dynamic Island (`Compact → Expanded`, `→ Peek`, `→ DropZone`) — giãn nở lỏng mượt có độ nảy cực tinh tế |
| `SPRING_ISLAND_COLLAPSE` | `420.0` | `33.0` | `1.0` | `0.80` | `~1.5%` | Thu vỏ về `Compact` / `Dormant` — nhanh gọn, ôm khít tai thỏ không rung lắc |
| `SPRING_ISLAND_PEEK` | `460.0` | `28.0` | `0.95` | `0.67` | `~4.8%` | Nhô nhanh cho Live Activity / Control HUD / Track Change |
| `SPRING_ISLAND_TAB` | `480.0` | `32.0` | `1.0` | `0.73` | `~2.8%` | Thanh trượt pill chuyển giữa 5 tab Mini-Hub & thanh Volume HUD |
| `SPRING_ISLAND_CONTENT` | `340.0` | `34.0` | `1.0` | `0.92` *(gần tới hạn)* | `0%` | Opacity & micro-scale nội dung bên trong (không bao giờ nhấp nháy) |

> **Chế độ Reduced Motion:** Khi bật giảm chuyển động, mọi spring tự chuyển sang hội tụ nhanh không overshoot (`stiffness: 600, damping: 50`) và tắt ánh sáng lướt rim / xoay vinyl.

### 5.2 Biên đạo Chuyển động Lệch pha (Staggered Choreography Timeline)

```mermaid
sequenceDiagram
    participant U as User (Hover 200ms / Click)
    participant S as Shell Geometry (W, H, ear_r, r)
    participant A as Shared Artwork (22px -> 64px)
    participant C as Inner Content (Opacity + Y + Scale)
    participant R as Specular Rim & Haptic

    Note over U,R: T = 0ms (Trigger Expand)
    U->>R: Trigger macOS Force Touch Haptic Detent
    U->>S: Set targets (W=472, H=218..264, ear_r=16, r=28) [SPRING_ISLAND_ELASTIC]
    U->>A: Morph artwork size & position continuously
    Note over S: T = 0..55ms — Compact wings cross-fade out quickly (opacity 1 -> 0)
    Note over C: T = 40ms (Phase Offset) — Expanded content fades in (0 -> 1), rises (+8px -> 0px)
    Note over R: T = 60..320ms — Specular catch-light sweeps once along bottom bevel
    Note over S: T = ~280ms — Shell settles smoothly after ~4.5% liquid overshoot
```

- **Quy tắc chống cắt/nhảy chữ (Zero-Clip Reflow):**
  - Nội dung bên trong trạng thái `Expanded` luôn được layout ở chiều rộng mục tiêu cố định (`472px`) bên trong container `overflow_hidden` theo kích thước `W × H` đang nội suy; chỉ hiển thị khi vỏ đạt `>= 58%` tiến độ mở rộng (`content_reveal_t = smoothstep(0.45, 0.92, expand_progress)`). Nhờ đó văn bản không bao giờ bị co bóp xuống dòng loạn xạ trong lúc đảo đang nở ra!
- **Hiệu ứng Vi mô theo Âm thanh (Acoustic Micro-Motion):**
  - Nút tròn Play/Pause mở rộng nhẹ `+1.8px` theo `metrics.beat_pulse`.
  - Ánh sáng nền (Ambient Album Glow) hắt nhẹ phía trên bìa album và dọc viền dưới với cường độ `0.08 + 0.14 * rms + 0.10 * beat_pulse` sử dụng `SpringRgb` mượt khi đổi bài.
  - Khi rê chuột trên Compact hoặc chỉnh âm lượng bằng con lăn chuột, pill hơi phồng nhẹ `+6px` chiều rộng như phản hồi xúc giác (tactile swell).

---

## 6. Kiến trúc Kỹ thuật Rust / GPUI & macOS AppKit

### 6.1 Thiết kế Cửa sổ Trong suốt Cố định & Click-Through (`macos_window.rs`)

Thay vì gọi `NSWindow::setFrame` 120 lần mỗi giây (gây tốn WindowServer compositing và giật khung hình trên macOS), Dynamic Island sử dụng **một cửa sổ GPUI trong suốt có khung bao tối đa cố định (`540 × 320px`)** neo cố định ở tâm cạnh trên màn hình:

1. **Khởi tạo GPUI Window (`WindowOptions`):**
   - `window_background: WindowBackgroundAppearance::Transparent`
   - `titlebar: None`, `window_decorations: Some(WindowDecorations::Client)`
   - `kind: WindowKind::PopUp`, `focus: false`, `is_movable: false`, `is_resizable: false`, `is_minimizable: false`
2. **Cấu hình Native macOS (`configure_dynamic_island_window`):**
   - `setOpaque(false)`, `setBackgroundColor(NSColor::clearColor())`, `setHasShadow(false)` (bóng được GPUI vẽ chuẩn xác theo đúng hình dạng đang biến hình!).
   - `setLevel(25)` (`NSStatusWindowLevel` = 25, hoặc `27` để phủ sạch lên vùng tai thỏ trên Menu Bar mà vẫn dưới màn hình khóa/system alert).
   - `setCollectionBehavior(CanJoinAllSpaces | Stationary | FullScreenAuxiliary | IgnoresCycle)`.
   - Ẩn toàn bộ traffic light buttons.
3. **Dynamic Click-Through & Global Hover Polling (~60Hz nhẹ / ~15Hz khi idle):**
   - Lấy vị trí con trỏ toàn cục qua `NSEvent::mouseLocation()` + hình học màn hình qua `NSScreen`.
   - Tính toán hit-rect thực tế của hình đảo hiện tại `(current_x, current_y, current_w, current_h)` (cộng thêm padding `8px` để dễ rê chuột và hỗ trợ vùng kích hoạt tai thỏ khi Dormant).
   - Nếu con trỏ nằm **ngoài** hit-rect (và không đang drag/pin): gọi `ns_window.setIgnoresMouseEvents(true)` → mọi click trên macOS Menu Bar và ứng dụng bên dưới đi xuyên hoàn toàn không bị chặn!
   - Nếu con trỏ đi **vào** hit-rect (hoặc đang kéo file/URL tới vùng trên cùng màn hình): gọi `ns_window.setIgnoresMouseEvents(false)` → GPUI nhận đầy đủ sự kiện hover, click, scroll wheel, drag-and-drop và phím `Esc`.

### 6.2 Cầu nối Dữ liệu Hai chiều (`SharedPlaybackState` & `IslandCommand`)

Mở rộng `SharedPlaybackState` trong `zeflux-ui/src/state.rs` với chi phí zero-copy (`Arc` / snapshot nhẹ):
- **Shell → Island (đọc mỗi nhịp tick):**
  - `current_item`, `peaks`, `chapters`, `sponsors`, `lyrics`, `lyrics_offset_sec`, `queue`, `queue_index`, `downloads`, `ambient`, `dsp`, `repeat_mode`, `shuffle_enabled`, `aura_rgb`, `vinyl_angle_rad`, `app_language`, `reduced_motion`, `video_fullscreen_active`, `island_settings`, và hàng đợi sự kiện `LiveActivityEvent` (track changed, sponsor skip + undo info, volume/mute/morph/EQ change, download progress/done, sleep timer change).
- **Island → Shell (gửi lệnh qua `VecDeque<IslandCommand>`):**
  - `TogglePlayPause`, `Prev`, `Next`, `Seek(f64)`, `SetVolume(f32)`, `ToggleMute`, `MorphPlaybackMode`, `TogglePip`, `FocusMainWindow(Option<ActiveRoute>)`, `PlayQueueIndex(usize)`, `ToggleShuffle`, `CycleRepeat`, `SetAmbient(AmbientSettings)`, `SetSleepTimer(Option<u32>)`, `UndoSponsorSkip`, `CancelDownload(String)`, `PlayDownloadedFile(String)`, `RevealDownload(String)`, `PlayExternalPaths { paths, enqueue_only }`, `PlayUrl { url, enqueue_only }`, `SyncFftGate(bool)`.

### 6.3 Phân bổ Thay đổi theo Crate

| Crate | File thêm / sửa | Trách nhiệm |
|---|---|---|
| `zeflux-core` | `src/model.rs`, `src/theme.rs`, `src/lib.rs` | Thêm `DynamicIslandDisplayMode`, các trường cài đặt Dynamic Island vào `AppSettings`, hằng số lò xo `SPRING_ISLAND_*` |
| `zeflux-gpu` | `src/canvas.rs`, `src/lib.rs` | Thêm `paint_dynamic_island_shell` (concave ears + detached pill + ambient glow + specular sweep), `paint_dynamic_island_spectrum` (5-bar FFT), `paint_download_ring` (circular arc), `paint_drop_zone_rim` (animated dashed rim) |
| `zeflux-ui` | `Cargo.toml`, `src/macos_window.rs` | Bật feature `NSScreen` cho `objc2-app-kit`; thêm `DisplayNotchGeometry`, phát hiện tai thỏ & fullscreen, `configure_dynamic_island_window`, `set_window_ignores_mouse_events`, `position_dynamic_island_window`, `global_cursor_pos`, `hide_main_window` / `show_main_window` |
| `zeflux-ui` | `src/dynamic_island.rs` *(mới)* | Toàn bộ `DynamicIslandWindow`, state machine, 120Hz Liquid Elastic spring animator, 5-tab Mini-Hub, 5 Live Activities, DropZone, hover dwell & leave hysteresis, scroll volume, unit tests |
| `zeflux-ui` | `src/state.rs`, `src/app_bar.rs`, `src/actions.rs`, `src/settings_modal.rs`, `src/i18n.rs`, `src/lib.rs` | Quản lý vòng đời `dynamic_island_window`, mở rộng `SharedPlaybackState`, tích hợp nút bật/tắt App Bar + phím tắt `⌘⇧I`, tab cài đặt Dynamic Island, i18n EN/VI, và hành vi đóng xuống nền |

---

## 7. Cài đặt Người dùng & Phím tắt

- **Phím tắt toàn app:** `⌘⇧I` (`ToggleDynamicIsland`) bật/tắt nhanh Dynamic Island; trong App Bar có pill toggle gọn cạnh nút `PiP`.
- **Cài đặt trong Settings → Appearance (`Dynamic Island` section):**
  1. **Bật Dynamic Island** (`dynamic_island_enabled`, mặc định `true`)
  2. **Màn hình hiển thị** (`Primary` / `Follow Cursor`)
  3. **Độ trễ Hover mở rộng** (`120ms` / `200ms` / `320ms` / `Chỉ Click`)
  4. **Thông báo Live Activities** (bật/tắt Peek tự động)
  5. **Ẩn cửa sổ xuống nền khi bấm Đóng (`×`)** (`dynamic_island_close_to_background`, mặc định `true`)
