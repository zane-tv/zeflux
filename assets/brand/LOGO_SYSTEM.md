# Zeflux — Brand Identity & Optical Monogram System (`LOGO_SYSTEM.md`)

> **The Resonant Aperture / Kinetic Flux "Z"** — Hệ thống nhận diện thương hiệu và biểu trưng hình học cho **Zeflux**, nhạc cụ số & rạp chiếu cá nhân native GPUI/Rust trên macOS.  
> Đồng bộ tuyệt đối với [DESIGN.md](../../DESIGN.md) (`Editorial Light` `#fdfcfc` ↔ `Obsidian Cinema` `#0b0a09`, 97% Achromatic Chrome, 3% Chromatic Fresnel Spark).

---

## 1. Triết lý & Ý tưởng Biểu trưng (Concept & Metaphor)

Zeflux từ chối mọi khuôn mẫu cũ kỹ của các ứng dụng media (không dùng nút Play tam giác YouTube, không dùng 3 thanh equalizer dọc, không dùng khối gradient bo tròn vô hồn hay tia chớp/lấp lánh AI).

Thay vào đó, biểu trưng Zeflux được chế tác như một **khí cụ quang – âm học (Acoustic–Optical Instrument)** lấy cảm hứng từ tinh thần thiết kế công nghiệp của Dieter Rams (Braun), ống kính anamorphic Leica và kỷ luật lưới Bauhaus/Thụy Sĩ:

- **Hai lưỡi lăng kính đối xứng tâm `180°` (Opposing Aperture Prisms):** Đại diện cho hai bầu khí quyển đối lập nhưng cân bằng tuyệt đối của Zeflux — **Editorial Light** và **Obsidian Cinema**, đồng thời gợi hình cửa trập ống kính điện ảnh (cinema aperture blades).
- **Khe quang học chéo `45°` (Diagonal Phase Aperture Slit):** Khoảng trống âm bản chạy xuyên tâm chữ **Z** theo trục `x + y = 64` vừa là trục pha sóng âm, vừa là khe khúc xạ ánh sáng.
- **Tia khúc xạ Fresnel (Chromatic Refraction Beam):** Trong phiên bản đầy đủ (Optical Mark & macOS App Icon), dải sắc độ `#0447ff → #ff3d8b → #ff4704` chỉ xuất hiện duy nhất bên trong khe quang học `45°` như một tia sáng khúc xạ qua lăng kính. Trong phiên bản đơn sắc (`16px` Menu Bar & UI Chrome), tia sắc độ rút lui hoàn toàn để nhường chỗ cho khoảng âm bản sắc như dao.

---

## 2. Danh mục Tài sản Thương hiệu (`assets/brand/`)

| File | Kích thước / ViewBox | Vai trò & Ngữ cảnh sử dụng |
|---|---|---|
| [`zeflux-mark.svg`](./zeflux-mark.svg) | `0 0 64 64` | **Master Optical Mark** — 2 lưỡi lăng kính dùng `currentColor` (mặc định `#000000`, tự động đổi sang `#f7f5f2` trong Obsidian Cinema khi inline CSS) + tia khúc xạ `#0447ff → #ff3d8b → #ff4704`. Dùng cho App Bar Context Pill (`≥18px`), Sidebar Rail, Splash/About, Stage header. |
| [`zeflux-mark-mono.svg`](./zeflux-mark-mono.svg) | `0 0 64 64` | **Pure Monochrome Glyph** (`fill="currentColor"`) — Không gradient, chỉ gồm 2 lưỡi lăng kính với khe âm bản `12u`. Dùng bắt buộc cho **macOS Menu Bar (`16px–20px`)**, Collapsed Rail, trạng thái tắt âm/tối giản và mọi bề mặt 97% achromatic. |
| [`zeflux-wordmark-light.svg`](./zeflux-wordmark-light.svg) | `0 0 220 48` | **Editorial Light Horizontal Lockup** — Biểu trưng quang học (`34×34`) kết hợp logotype chữ thường `zeflux` vẽ vector thuần (zero font dependency, căn quang học cân bằng trong khung `220×48`) màu Ink `#000000`. |
| [`zeflux-wordmark-dark.svg`](./zeflux-wordmark-dark.svg) | `0 0 220 48` | **Obsidian Cinema Horizontal Lockup** — Phiên bản Chalk `#f7f5f2` cho nền tối Obsidian `#0b0a09` / Basalt `#141311`. |
| [`zeflux-app-icon-dark.svg`](./zeflux-app-icon-dark.svg) | `0 0 512 512` | **Primary macOS Dock App Icon (Obsidian Cinema)** — Khối superellipse chuẩn Apple (`412×412` trong canvas `512×512`), thân nhôm đen anodized Obsidian, buồng thấu kính tròn âm (`r=166`), lõi cầu Fresnel `#0447ff/#ff3d8b/#ff4704` phát sáng từ bên trong, 2 lưỡi Chalk-Titanium nổi 3D cùng tia sáng xuyên khe `45°`. |
| [`zeflux-app-icon-light.svg`](./zeflux-app-icon-light.svg) | `0 0 512 512` | **Alternate macOS Dock App Icon (Editorial Ceramic Light)** — Phiên bản gốm sứ matte Braun/Eggshell (`#fdfcfc → #ede9e3`), lòng đĩa gốm lõm phản xạ ánh sáng Fresnel dịu nhẹ, 2 lưỡi Ink `#0b0a09` nổi cùng tia quang học. |
| [`zeflux-brand-board.png`](./zeflux-brand-board.png) | `3200 × 2400` (`4:3` @2x) | **Brand Identity Presentation Board** — Bảng trình bày `3×3` tổng hợp lockup, lưới dựng hình `64×64`, 2 biến thể macOS Dock Icon, bảng màu Dual-Atmosphere, Typography specimen và ứng dụng macOS Menu Bar / Custom App Bar. |

---

## 3. Lưới Dựng hình Toán học (`64×64` Euclidean Modular Grid)

Toàn bộ biểu trưng được dựng bằng **hình học Euclid thuần túy (`0° / 45° / 90°`, không dùng đường cong Bézier)** trên lưới `64×64` với bước mô-đun cơ sở `4u`:

| Thông số hình học | Giá trị trên lưới `64×64` | Tương đương tại `16px` Menu Bar | Ý nghĩa thiết kế |
|---|---|---|---|
| **Khung lưới tổng (Canvas)** | `64 × 64` | `16 × 16 px` | Tỷ lệ chia hết hoàn toàn cho `4`, khớp pixel nguyên ở `16/32/64/128/256/512/1024px` |
| **Lề an toàn (Inset Margin)** | `8u` mỗi cạnh (`1/8`) | `2.0 px` | Tránh cắt mép trên icon button & Menu Bar |
| **Vùng hoạt động (Active Glyph)** | `48 × 48` (`x,y ∈ [8, 56]`) | `12 × 12 px` | Tỷ lệ `75%` khung — cân bằng thị giác với icon hệ thống macOS |
| **Mô-đun nét cơ sở (Stroke Module)** | `12u` ngang (`8.49u ⊥`) | `3.0 px` (`2.12 px ⊥`) | Nét ngang trên/dưới, nét chéo trên/dưới và khe giữa đều đồng nhất `12u` |
| **Khe quang học âm bản (Aperture Channel)** | `58 < x + y < 70` (`12u` ngang / `8.49u ⊥`) | `2.12 px ⊥` | Luôn tách biệt rõ nét ở `16px` non-Retina và Retina |
| **Tỷ lệ vàng trong khe (`3 : 6 : 3`)** | Khí `3u` · Tia sáng `6u` (`61 ≤ x + y ≤ 67`) · Khí `3u` | `4.24u ⊥` (ẩn ở mono `≤18px`) | Tia sắc độ nằm gọn chính giữa khe mà không dính vào lưỡi lăng kính |
| **Trục đối xứng & Góc quang học** | Trục `x + y = 64` (`45°`), đối xứng tâm `(32, 32)` | — | Đảm bảo độ ổn định thị giác khi xoay, morph hoặc phản ứng theo FFT |

```text
  0   8                  32              50 53 56  64
  +---+-------------------+---------------+--+--+---+ 0
  |   .                   .               .  .  .   |
  |   +===================================+  +--+   | 8   <- Top blade (y=8..20, 12u)
  |   |     UPPER APERTURE PRISM         /  /  /|   |        Beam tip: (53,8)-(56,8)-(56,11)
  |   +=============+                   /  /  / |   | 20
  |                 /                  /  /  /  |   |
  |                /      12u SLIT    /  /  /+--+   | 26  <- Lower prism diagonal cap (y=26)
  |               /     (3:6:3)      /  /  / /  |   |
  |              /                  /  /  / /   |   |
  |   +---------+                  /  /  / /    |   | 38  <- Upper prism diagonal foot (y=38)
  |   |                           /  /  / /     |   |
  |   |  +-----------------------+  /  / +======+   | 44  <- Bottom blade (y=44..56, 12u)
  |   | /  /   LOWER APERTURE PRISM             |   |
  |   +--+  +===================================+   | 56  <- Beam foot: (8,53)-(8,56)-(11,56)
  +---+--+--+-----------------------------------+---+ 64
```

---

## 4. Vùng An toàn, Kích thước Tối thiểu & Quy tắc Ứng dụng

### 4.1 Vùng an toàn (Clearspace)
- **Standalone Mark (`64×64`):** Khoảng trống tối thiểu xung quanh vùng hoạt động (`48×48`) là **`0.25 × W`** (`12u` tương ứng `1/4` chiều rộng glyph).
- **Wordmark Lockup (`220×48`):** Khoảng trống tối thiểu xung quanh lockup bằng chiều cao chữ `x` (`22u` trong hệ `220×48`).

### 4.2 Thang kích thước chuẩn (Scale Matrix)

| Kích thước hiển thị | Biến thể bắt buộc | Ngữ cảnh sử dụng |
|---|---|---|
| **`16px – 18px`** | `zeflux-mark-mono.svg` (Đơn sắc) | **macOS Menu Bar (`NSStatusItem`)**, Favicon `16×16`, nút điều hướng siêu nhỏ. *Không dùng bản có tia màu dưới `18px` để tránh nhiễu pixel.* |
| **`18px – 28px`** | `zeflux-mark.svg` hoặc `zeflux-mark-mono.svg` | **Custom 52px App Bar (`#zeflux-appbar-logo`)**, Collapsed Editorial Rail (`64px`), Popover Header. |
| **`32px – 64px`** | `zeflux-mark.svg` / `zeflux-wordmark-*.svg` | Expanded Editorial Rail (`224px`), Empty States, Command Palette footer, About / Brand Sheet. |
| **`64px – 1024px`** | `zeflux-app-icon-dark.svg` / `zeflux-app-icon-light.svg` | **macOS Dock, Finder, Spotlight, DMG Installer, About Zeflux modal**. |

### 4.3 Quy tắc Đúng / Sai (Do's & Don'ts)
- **NÊN (Do):**
  - Dùng `currentColor` để 2 lưỡi lăng kính luôn chuyển mượt giữa Pure Ink `#000000` (Editorial Light) và Chalk `#f7f5f2` (Obsidian Cinema).
  - Trong GPUI hoặc Web prototype, có thể cho tia khúc xạ trung tâm **nhịp nhẹ theo biên độ âm thanh (FFT `rms` / `beatPulse`)** khi đang phát nhạc, còn 2 lưỡi lăng kính giữ bất động sắc nét.
- **KHÔNG NÊN (Don't):**
  - Không đổi màu 2 lưỡi lăng kính thành màu tím `#0447ff` hay cam `#ff4704` (vi phạm nguyên tắc 97% Achromatic Chrome).
  - Không bo tròn các góc cắt `45°` bên trong khe quang học — độ sắc cạnh là linh hồn nhận diện của Zeflux.
  - Không thêm chữ `Zeflux` bằng font hệ thống mặc định thay cho custom vector wordmark trên bề mặt thương hiệu chính.
  - Không co kéo sai tỷ lệ `1:1` của mark hoặc đặt mark màu trên nền ảnh nhiễu mà thiếu bề mặt Eggshell/Obsidian.

---

## 5. Quy chuẩn macOS Dock App Icon (`.icns`)

Cả hai file [`zeflux-app-icon-dark.svg`](./zeflux-app-icon-dark.svg) (mặc định hệ thống) và [`zeflux-app-icon-light.svg`](./zeflux-app-icon-light.svg) (tùy chọn Light Ceramic trong Settings / About) đều tuân thủ chính xác lưới icon macOS Big Sur / Sequoia:
- **Canvas:** `512 × 512` (xuất raster tối đa `1024 × 1024` @2x).
- **Superellipse Squircle:** `412 × 412` (`x, y ∈ [50, 462]`, biên bóng đổ an toàn `50px` mỗi cạnh tương đương `100px` ở `1024px`).
- **Đường bao Superellipse chuẩn Apple (G2 continuous):**
  `M160 50 H352 C426 50 462 86 462 160 V352 C462 426 426 462 352 462 H160 C86 462 50 426 50 352 V160 C50 86 86 50 160 50 Z`
- **Tạo `.icns` từ SVG trên macOS:** Render `zeflux-app-icon-dark.svg` sang `icon_512x512@2x.png` (`1024×1024`), sinh đủ các cỡ `16, 32, 128, 256, 512` (`1x` & `2x`) vào thư mục `Zeflux.iconset/`, sau đó chạy `iconutil -c icns Zeflux.iconset -o Zeflux.icns`.

---

## 6. Inline SVG Snippets sẵn sàng cho Prototype (`@proto-shell`)

> **Lưu ý ID Gradient khi inline nhiều lần trong cùng một trang HTML:** Khi dán `zeflux-mark.svg` vào nhiều vị trí (App Bar, Rail, About Modal), hãy đặt **ID gradient duy nhất** (ví dụ `zf-grad-appbar`, `zf-grad-rail`, `zf-grad-about`) để tránh xung đột `url(#...)` khi một vùng bị ẩn (`display: none`).

### 6.1 Monochrome Glyph (`16px–20px` — Menu Bar Popover, Collapsed Rail, Compact Chrome)
```html
<svg class="zeflux-mark-mono" width="16" height="16" viewBox="0 0 64 64" fill="currentColor" aria-hidden="true">
  <path d="M8 8H50L20 38H8L26 20H8V8Z"/>
  <path d="M56 56H14L44 26H56L38 44H56V56Z"/>
</svg>
```

### 6.2 Dual-Tone Optical Mark (`18px–48px` — Custom App Bar `#zeflux-appbar-logo`, Rail, Stage)
```html
<svg class="zeflux-mark-optical" width="20" height="20" viewBox="0 0 64 64" fill="none" aria-hidden="true">
  <defs>
    <linearGradient id="zf-grad-appbar" x1="56" y1="8" x2="8" y2="56" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#0447ff"/>
      <stop offset="50%" stop-color="#ff3d8b"/>
      <stop offset="100%" stop-color="#ff4704"/>
    </linearGradient>
  </defs>
  <path d="M8 8H50L20 38H8L26 20H8V8Z" fill="currentColor"/>
  <path d="M56 56H14L44 26H56L38 44H56V56Z" fill="currentColor"/>
  <path class="zeflux-mark-beam" d="M53 8H56V11L11 56H8V53L53 8Z" fill="url(#zf-grad-appbar)"/>
</svg>
```
*(Gợi ý CSS cho trạng thái phát nhạc: `.is-playing .zeflux-mark-beam { filter: drop-shadow(0 0 4px rgba(255, 61, 139, 0.55)); }` — giữ 2 lưỡi lăng kính hoàn toàn tĩnh và sắc nét.)*

### 6.3 Horizontal Wordmark Lockup cho Editorial Rail (tự đổi màu Light ↔ Cinema theo `currentColor`)
```html
<svg class="zeflux-wordmark" width="110" height="24" viewBox="0 0 220 48" fill="none" role="img" aria-label="Zeflux">
  <defs>
    <linearGradient id="zf-grad-rail-wm" x1="56" y1="8" x2="8" y2="56" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#0447ff"/>
      <stop offset="50%" stop-color="#ff3d8b"/>
      <stop offset="100%" stop-color="#ff4704"/>
    </linearGradient>
  </defs>
  <g transform="translate(8.3333, 1.3333) scale(0.708333)">
    <path d="M8 8H50L20 38H8L26 20H8V8Z" fill="currentColor"/>
    <path d="M56 56H14L44 26H56L38 44H56V56Z" fill="currentColor"/>
    <path class="zeflux-mark-beam" d="M53 8H56V11L11 56H8V53L53 8Z" fill="url(#zf-grad-rail-wm)"/>
  </g>
  <g fill="currentColor" transform="translate(8, 0)">
    <path d="M58.5 16.5H79.2V19.9L63.5 35.1H79.6V38.5H58V35.2L73.7 19.9H58.5V16.5Z"/>
    <path fill-rule="evenodd" clip-rule="evenodd" d="M97.4 16C104.5 16 109.2 20.8 109.2 27.6V29H89.5C89.9 33.2 93.0 35.7 97.7 35.7C101.0 35.7 103.5 34.4 105.0 32.3L108.1 34.3C106.0 37.3 102.4 39.1 97.5 39.1C90.0 39.1 85.3 34.2 85.3 27.5C85.3 20.8 90.0 16 97.4 16ZM104.9 25.8C104.6 21.8 101.7 19.3 97.4 19.3C93.2 19.3 90.1 21.9 89.6 25.8H104.9Z"/>
    <path d="M118.2 19.9H113.8V16.5H118.2V14.2C118.2 9.1 121.3 6.5 126.3 6.5C127.9 6.5 129.2 6.7 130.1 7.0V10.4C129.2 10.1 128.3 9.9 127.1 9.9C123.8 9.9 122.3 11.4 122.3 14.5V16.5H129.1V19.9H122.3V38.5H118.2V19.9Z"/>
    <path d="M135.2 7.0H139.3V38.5H135.2V7.0Z"/>
    <path d="M168.0 38.5H164.0V34.9C162.3 37.5 159.4 39.1 155.6 39.1C149.9 39.1 146.1 35.5 146.1 29.4V16.5H150.2V28.7C150.2 33.1 152.5 35.5 156.6 35.5C160.9 35.5 163.9 32.5 163.9 27.8V16.5H168.0V38.5Z"/>
    <path d="M174.5 16.5H179.4L185.9 24.9L192.4 16.5H197.2L188.3 27.3L197.7 38.5H192.8L185.8 29.8L178.9 38.5H174.0L183.3 27.3L174.5 16.5Z"/>
  </g>
</svg>
```

### 6.4 macOS App Icon Preview (About Modal / Stage Identity Card)
```html
<img src="../assets/brand/zeflux-app-icon-dark.svg" width="96" height="96" alt="Zeflux Obsidian macOS App Icon">
<img src="../assets/brand/zeflux-app-icon-light.svg" width="96" height="96" alt="Zeflux Ceramic Light macOS App Icon">
```

---

## 7. Tọa độ Đỉnh Chuẩn hóa `0.0..1.0` cho GPUI Rust (`PathBuilder`)

Mọi tọa độ trên lưới `64×64` đều là **phân số nhị phân chính xác (`k / 64`)**, cho phép lưu trong Rust `f32` với **0 sai số làm tròn** và render trực tiếp lên GPU bằng `gpui::canvas` + `gpui::PathBuilder` ở 120Hz mà không cần parse SVG lúc runtime!

### 7.1 Bảng Đỉnh Chuẩn hóa (`u = x / 64.0`, `v = y / 64.0`)

| Hình khối (Polygon) | Thứ tự đỉnh `(x, y)` trên `64×64` | Tọa độ chuẩn hóa `(u, v)` (`f32` chính xác) |
|---|---|---|
| **`UPPER_BLADE`** (6 đỉnh) | `(8, 8)` → `(50, 8)` → `(20, 38)` → `(8, 38)` → `(26, 20)` → `(8, 20)` | `(0.125, 0.125)`, `(0.78125, 0.125)`, `(0.3125, 0.59375)`, `(0.125, 0.59375)`, `(0.40625, 0.3125)`, `(0.125, 0.3125)` |
| **`LOWER_BLADE`** (6 đỉnh) | `(56, 56)` → `(14, 56)` → `(44, 26)` → `(56, 26)` → `(38, 44)` → `(56, 44)` | `(0.875, 0.875)`, `(0.21875, 0.875)`, `(0.6875, 0.40625)`, `(0.875, 0.40625)`, `(0.59375, 0.6875)`, `(0.875, 0.6875)` |
| **`OPTICAL_BEAM`** (6 đỉnh) | `(53, 8)` → `(56, 8)` → `(56, 11)` → `(11, 56)` → `(8, 56)` → `(8, 53)` | `(0.828125, 0.125)`, `(0.875, 0.125)`, `(0.875, 0.171875)`, `(0.171875, 0.875)`, `(0.125, 0.875)`, `(0.125, 0.828125)` |

### 7.2 Mã nguồn GPUI Rust Native Vector Renderer (`zeflux-ui/src/brand_mark.rs`)

```rust
use gpui::{
    canvas, linear_color_stop, linear_gradient, point, px, Bounds, Hsla, IntoElement, PathBuilder,
    Pixels, Point, Styled, Window,
};

/// Exact dyadic normalized vertices (0.0..1.0) on the 64x64 Zeflux Euclidean Grid.
pub const UPPER_BLADE: [(f32, f32); 6] = [
    (0.125, 0.125),
    (0.78125, 0.125),
    (0.3125, 0.59375),
    (0.125, 0.59375),
    (0.40625, 0.3125),
    (0.125, 0.3125),
];

pub const LOWER_BLADE: [(f32, f32); 6] = [
    (0.875, 0.875),
    (0.21875, 0.875),
    (0.6875, 0.40625),
    (0.875, 0.40625),
    (0.59375, 0.6875),
    (0.875, 0.6875),
];

pub const OPTICAL_BEAM: [(f32, f32); 6] = [
    (0.828125, 0.125),
    (0.875, 0.125),
    (0.875, 0.171875),
    (0.171875, 0.875),
    (0.125, 0.875),
    (0.125, 0.828125),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrandMarkVariant {
    /// Pure monochrome 16px-safe glyph (macOS Menu Bar, ultra-minimal chrome)
    Monochrome,
    /// Architectural blades + 45deg chromatic Fresnel refraction beam
    Optical,
}

fn build_poly(bounds: Bounds<Pixels>, verts: &[(f32, f32)]) -> Option<gpui::Path<Pixels>> {
    let origin = bounds.origin;
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let mut builder = PathBuilder::fill();
    let (u0, v0) = verts[0];
    builder.move_to(Point::new(origin.x + px(u0 * w), origin.y + px(v0 * h)));
    for &(u, v) in &verts[1..] {
        builder.line_to(Point::new(origin.x + px(u * w), origin.y + px(v * h)));
    }
    builder.close();
    builder.build().ok()
}

/// Renders the Zeflux Resonant Aperture Monogram directly on the GPU via `gpui::canvas`.
/// `blade_color` follows the active Dual-Atmosphere token (`Ink` #000000 <-> `Chalk` #f7f5f2).
/// `beam_energy` (0.0..1.0) subtly modulates chromatic beam opacity/spark during live playback.
pub fn zeflux_brand_mark(
    size: Pixels,
    blade_color: Hsla,
    variant: BrandMarkVariant,
    beam_energy: f32,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window: &mut Window, _| {
            if let Some(upper) = build_poly(bounds, &UPPER_BLADE) {
                window.paint_path(upper, blade_color);
            }
            if let Some(lower) = build_poly(bounds, &LOWER_BLADE) {
                window.paint_path(lower, blade_color);
            }
            // Omit chromatic beam at <= 17px (macOS Menu Bar silhouette discipline)
            if variant == BrandMarkVariant::Optical && f32::from(size) >= 18.0 {
                if let Some(beam) = build_poly(bounds, &OPTICAL_BEAM) {
                    let alpha = (0.86 + 0.14 * beam_energy.clamp(0.0, 1.0)).min(1.0);
                    let grad = linear_gradient(
                        225.0, // top-right (#0447ff) -> bottom-left (#ff4704)
                        linear_color_stop(gpui::rgba(0x0447ff00 | ((alpha * 255.0) as u32)), 0.0),
                        linear_color_stop(gpui::rgba(0xff470400 | ((alpha * 255.0) as u32)), 1.0),
                    );
                    window.paint_path(beam, grad);
                }
            }
        },
    )
    .size(size)
}
```
