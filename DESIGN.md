# Zeflux — Dual-Atmosphere Design System

> Warm cream Bauhaus studio meets Obsidian Cinema. Whisper-light typography on eggshell paper while browsing and listening; seamless optical morph into deep obsidian illuminated by real-time video and audio light when watching or immersing in full-stage visuals.

**Brand:** Zeflux — Native GPUI/Rust Desktop YouTube & Music Instrument  
**Theme:** Dual-Atmosphere (`Editorial Light` ↔ `Obsidian Cinema`)  
**Origin:** Evolved from the ElevenLabs Editorial Reference (warm off-white canvas, pure ink hierarchy, 9999px pills, whisper-weight 300 display type, and `#0447ff` / `#ff4704` reserved strictly for acoustic visuals).

---

## 1. Core Aesthetic Philosophy

Zeflux rejects the generic "dark gray grid of thumbnails with neon green bars" template shared by mainstream media players. Instead, Zeflux behaves like a **physical acoustic & optical instrument** (inspired by Dieter Rams' Braun audio hardware, ElevenLabs' Bauhaus print restraint, and film cinema projection rooms):

1. **97% Achromatic Chrome, 100% Chromatic Sound & Film:** Navigation, borders, text, and controls remain strictly warm achromatic (`Eggshell / Taupe / Stone / Ink` in Light; `Obsidian / Basalt / Charcoal / Chalk` in Cinema). Color enters the frame exclusively through **artwork, video frames, and the audio-reactive visuals**.
2. **Dual-Atmosphere Optical Morph:**
   - **Editorial Studio (Light — Default for Watch Browse, Listen Browse, Library, and Light Audio Studio):** Feels like archival cream paper (`#fdfcfc`), crisp black ink (`#000000`), hairline `1px` warm stone dividers (`#ebe8e4`), zero heavy drop shadows.
   - **Obsidian Cinema (Dark — Automatic on Cinema Video Stage, Fullscreen Visualizer, and Cinema Audio Studio):** Morphs via a `520ms` GPU optical exposure/iris transition into warm filmic obsidian (`#0b0a09`) with a real-time perimeter **Ambient Cinema Aura** extracted from the active video/album artwork and subtle blue-noise film grain (`2.5%` opacity).
3. **Whisper Authority:** Display titles (`32–48px`) use ultra-light weight `300` with tight `-0.02em` letter-spacing — confident restraint rather than shouting bold headers.
4. **Native Desktop Tactility (GPUI 120Hz):** Every transition uses critically damped spring physics, hairline sub-pixel borders (`0.5px–1px`), instant keyboard ergonomics (`Cmd+K`, single-key playback/morph), and macOS ProMotion 120fps motion budgets.

---

## 2. Tokens — Colors

### 2.1 Atmosphere A: Editorial Light (Browsing, Library & Light Studio)

| Name | Hex | Token | GPUI `Rgba` | Role |
|---|---|---|---|---|
| **Eggshell** | `#fdfcfc` | `--surface-canvas` | `rgb(0xfdfcfc)` | Base window canvas, outline pill buttons, elevated cards — paper calm without sterile white glare |
| **Warm Taupe** | `#f5f3f1` | `--surface-panel` | `rgb(0xf5f3f1)` | Sidebar rail, feature cards, inspector panel, audio studio cards — quiet step deeper than canvas |
| **Stone** | `#ebe8e4` | `--surface-plate` | `rgb(0xebe8e4)` | Hairline 1px dividers, icon plates, active hover wells, scrubber unplayed track |
| **Pebble** | `#dcd8d2` | `--border-strong` | `rgb(0xdcd8d2)` | Active control strokes, pill button outlines, slider tracks |
| **Ink** | `#000000` | `--text-primary` | `rgb(0x000000)` | Primary display headlines, filled pill CTAs, active nav labels, played waveform peaks |
| **Graphite** | `#44403b` | `--text-secondary` | `rgb(0x44403b)` | Channel names, artist subtitles, inspector section titles |
| **Smoke** | `#777169` | `--text-muted` | `rgb(0x777169)` | Video metadata, descriptions, inactive nav items, secondary timestamps |
| **Ash** | `#a59f97` | `--text-tertiary` | `rgb(0xa59f97)` | Keyboard shortcut hints, codec micro-telemetry, footnote labels |

### 2.2 Atmosphere B: Obsidian Cinema (Video Stage & Full Visualizer)

| Name | Hex | Token | GPUI `Rgba` | Role |
|---|---|---|---|---|
| **Obsidian** | `#0b0a09` | `--cinema-canvas` | `rgb(0x0b0a09)` | Deep warm film-black stage canvas — never cold blue-black `#000010` |
| **Basalt** | `#141311` | `--cinema-panel` | `rgb(0x141311)` | Collapsible rail, right inspector drawer, elevated cinema cards |
| **Cinder** | `#1e1c19` | `--cinema-plate` | `rgb(0x1e1c19)` | Hover wells, glass capsule tint base (`rgba(30, 28, 25, 0.72)`), EQ fader tracks |
| **Soot Hairline** | `#2a2723` | `--cinema-border` | `rgb(0x2a2723)` | 1px subtle border & inset highlights (`rgba(255, 252, 245, 0.08)`) |
| **Chalk** | `#f7f5f2` | `--cinema-text-primary` | `rgb(0xf7f5f2)` | Primary titles, active lyrics, filled white pill CTA in cinema mode |
| **Sandstone** | `#b8b2aa` | `--cinema-text-secondary` | `rgb(0xb8b2aa)` | Artist names, secondary metadata, inactive synced lyrics |
| **Umber** | `#7a746c` | `--cinema-text-muted` | `rgb(0x7a746c)` | Timestamps, muted telemetry, disabled controls |

### 2.3 Chromatic Visual Sparks (Strictly Visual & Acoustic Only — NEVER UI Chrome)

| Name | Hex | Token | Role |
|---|---|---|---|
| **Violet Spark** | `#0447ff` | `--spark-violet` | Low end of the spectrum in every visual (sub-bass / core refraction in Orb, bass in Pulse, Ridge and Grille) |
| **Ember Orange** | `#ff4704` | `--spark-ember` | High end of the spectrum and beat onsets (Orb dispersion, treble in Pulse, Ridge and Grille), active waveform spark |
| **Rose Harmonic** | `#ff3d8b` | `--spark-rose` | Mid-harmonic blend bridge inside multi-gradient shader spheres only |
| **Sponsor Skip Mint** | `#12a574` | `--semantic-sponsor` | Subtle 3px segment marker on the Tactile Waveform Scrubber indicating SponsorBlock segments |
| **Live Signal** | `#e53935` | `--semantic-live` | Tiny `6px` dot exclusively on live-stream badges and active recording/mic-tap indicator |

> **Strict Rule:** `#0447ff` and `#ff4704` NEVER color standard buttons, sidebar text, borders, or links. Primary interactive CTAs are always **Ink (`#000000`) on Eggshell** in Editorial Light and **Chalk (`#f7f5f2`) on Obsidian** in Cinema Mode.

---

## 3. Tokens — Typography (Multilingual & Vietnamese-Safe)

Zeflux displays English, Vietnamese (full stacked diacritics), and CJK YouTube titles and synced lyrics. Display typography preserves Waldenburg's whisper-weight `300` architecture with Vietnamese-complete fallbacks.

### 3.1 Font Families

| Role | Primary Stack | Vietnamese / Desktop Bundled Fallback | Weights |
|---|---|---|---|
| **Display (`--font-display`)** | `Waldenburg`, `Söhne Leicht` | `Plus Jakarta Sans` (300) → `Inter` (300) | `300` (Light ONLY) |
| **UI & Body (`--font-sans`)** | `Inter` | `Be Vietnam Pro` / `-apple-system` | `400`, `500` |
| **Technical Mono (`--font-mono`)** | `Geist Mono` | `JetBrains Mono` / `SF Mono` | `400` |

### 3.2 Type Scale

| Token | Size | Weight | Line Height | Letter Spacing | Usage |
|---|---|---|---|---|---|
| `--text-hero` | `48px` | `300` | `1.08` | `-0.02em` (`-0.96px`) | Editorial Hero title, Full-Stage Track Title |
| `--text-lyric` | `31px` at `1100px` wide, scales with the Stage (`22px` – `44px`) | `700` | `1.24` | `0` | Synced Lyrics on the Stage (every line; distance is shown by dimming and defocus, not size) |
| `--text-heading` | `36px` | `300` | `1.16` | `-0.02em` (`-0.72px`) | Workspace section headings (`Watch`, `Listen`) |
| `--text-heading-sm` | `28px` | `300` | `1.18` | `-0.02em` (`-0.56px`) | Stage video title, Album modal title |
| `--text-subheading` | `18px` | `400` | `1.45` | `0` | Curated row titles, Queue/Inspector headers |
| `--text-body` | `15px` | `400` | `1.50` | `+0.01em` | Card titles, descriptions, comments |
| `--text-ui` | `13px` | `500` | `1.35` | `+0.01em` | Pill buttons, rail navigation, Command Palette items |
| `--text-caption` | `12px` | `400` | `1.40` | `+0.01em` | Channel names, views, album year |
| `--text-mono-micro` | `11px` | `400` | `1.45` | `+0.03em` | Timecodes (`02:14 / 04:38`), `OPUS 160K`, `4K60 HDR`, `LUFS -14.0`, shortcut keycaps (`⌘K`, `M`, `V`) |

> **Tabular Numerals:** All timecodes, FFT telemetry, EQ frequencies (`60Hz`, `1kHz`), and durations MUST enable `font-variant-numeric: tabular-nums` so numbers never jitter horizontally during playback.

---

## 4. Spacing, Radii & Surface Elevation

**Base Grid:** `4px` unit (`4, 8, 12, 16, 20, 24, 32, 40, 48, 64`).

### 4.1 Border Radii (Signature Geometry)

| Element | Radius | Rationale |
|---|---|---|
| **Pill Buttons, Tabs, Filter Chips, Floating Capsule** | `9999px` | Non-negotiable ElevenLabs signature silhouette |
| **Hero Feature Card & Video Stage Frame** | `24px` | Cinema frame softness; `0px` in native macOS Fullscreen |
| **Standard Media Cards & Inspector Panels** | `20px` | Warm architectural softness |
| **Command Palette & Popovers (Menu Bar / PiP)** | `18px` | Crisp desktop floating glass |
| **Media Thumbnails (nested inside cards)** | `14px` | Concentric inner radius (`outer 20px - padding 6px`) |
| **Text Inputs & Keycap Badges** | `6px` | Clean utilitarian contrast against circular pills |

### 4.2 Elevation & Hairline Borders

Zeflux avoids heavy muddy drop shadows. Depth is communicated via **surface stepping + 1px hairline borders + optical translucency**:

- **Editorial Light Hairline:** `1px solid #ebe8e4` (or `0.5px` Retina hairline in GPUI).
- **Obsidian Cinema Hairline:** `1px solid rgba(255, 250, 244, 0.09)` with top specular edge `rgba(255, 255, 255, 0.06)`.
- **Whisper Shadow (Floating Capsule / Command Palette only):**
  - Light: `0 0 0 1px rgba(0,0,0,0.06), 0 8px 28px rgba(24,20,16,0.08)`
  - Cinema: `0 0 0 1px rgba(255,250,244,0.10), 0 16px 48px rgba(0,0,0,0.55)`

---

## 5. Desktop Component Grammar

### 5.1 Window Chrome & Unified Titlebar (`48px`)
- Native macOS frameless window (`TitlebarOptions { appears_transparent: true }`).
- Left: `78px` safe inset for native Traffic Lights + Rail Collapse toggle icon button.
- Center: **Unified Command Pill** (`max-width: 420px`, `height: 32px`, `radius: 9999px`) showing search/URL paste prompt + `⌘K` mono badge; clicking or pressing `⌘K` opens the floating Command Palette.
- Right: Atmosphere Indicator pill (`Editorial` / `Cinema`), Inspector toggle (`I`), Ambient Soundscape indicator dot, Offline/Sync status pill.

### 5.2 Collapsible Editorial Rail (`224px` expanded / `64px` collapsed)
- Sits on `--surface-panel` (`#f5f3f1` Light / `#141311` Cinema) separated by a `1px` hairline.
- Top wordmark: **`zeflux`** in lowercase Inter Medium (`16px`, tight tracking `-0.03em`) with a live `8px` chromatic audio-reactive dot that pulses subtly only while audio plays.
- Primary Navigation Pills: `Watch`, `Listen`, `Stage` (shows active media indicator), `Library`, `Downloads / Local`.
- Secondary Collapsible Lists: `Subscriptions` (with circular 22px channel avatars + subtle unread dot) and `Playlists`.

### 5.3 Floating Playback Capsule (`height: 68px`, `radius: 9999px`)
- Floats `16px` above the bottom edge of the workspace (`max-width: 860px`, centered over main content) with subtle backdrop blur.
- **Left:** `44px` artwork/video mini-preview (clicking morphs smoothly into Full Stage) + Title & Artist + format badge (`OPUS` / `4K60`).
- **Center:** Transport cluster (Prev, Play/Pause `38px` Ink/Chalk circle, Next) + **Inline Tactile Waveform Scrubber** (live pre-analyzed bar silhouette + played glow + chapter notches + hover timecode bubble).
- **Right:** **Video ↔ Audio Morph Pill (`M`)**, **Visualizer Cycle (`V`)**, Volume micro-slider, PiP/Mini-Player launch (`P`), Inspector Drawer toggle (`I`).

### 5.4 Toggleable Right Inspector (`340px` resizable `280–440px`)
- Slide-over / push drawer with top pill tab switcher:
  1. **Queue** (`Up Next`, drag-reorder, Auto-mix/Crossfade toggle)
  2. **Lyrics** (Synced LRCLIB timeline, click any line to seek)
  3. **Chapters & Info** (Smart Chapters, SponsorBlock skip log, Comments toggle)
  4. **DSP / EQ** (10-Band Parametric EQ curve drawn on `gpui::canvas`, LUFS Normalization `-14dB` toggle, Spatial Width slider, Crossfade `0–12s`)
  5. **Ambient** (Sleep Timer with smooth volume fade-out curve, Background Soundscape mixer: *Vinyl Crackle*, *Warm Rain*, *Brown Noise*)

---

## 6. Signature Audio Visual Systems

| # | Visual Name | Where Used | Acoustic Mapping (Real-Time FFT) | Dual-Atmosphere Adaptation |
|---|---|---|---|---|
| **1** | **Resonant Chromatic Orb** | Audio Studio, `Orb` scene (shader) | `Sub-bass (20–80Hz)` warps liquid SDF radius; `Mid/Vocal` drives internal curl swirl; `Beat Onset` triggers RGB Fresnel chromatic dispersion | Light: Luminous ink-refraction & `#0447ff`/`#ff4704` glass sphere floating on `#fdfcfc` paper. Cinema: Glowing radiant nebula orb casting soft bloom on `#0b0a09` |
| **2** | **Polar Aurora** | Audio Studio, `Aurora` scene (shader) | 64 Bark bands set curtain brightness across the sky; `RMS` and `Vocal` lift the overall glow; `Sub-bass` ripples the mirror lake; beat onsets flare ember along the lower folds | Light: Translucent prism curtains over a misty horizon. Cinema: Raymarched curtains above a dark lake with a micro-starfield |
| **3** | **Pulse** | Audio Studio, `Pulse` scene (vector) | 64 Bark bands form a radial needle crown with falling peak caps around the album disc; beats launch shockwaves; the bezel arc shows track progress | Light: Ink, cobalt and ember print of a precision dial. Cinema: Jewel-lit instrument. Glass: floats on the wallpaper |
| **4** | **Ridge** | Audio Studio, `Ridge` scene (vector) | Recent spectrum history recedes as stacked ridgelines, newest in front; bass at the centre, treble at the edges; beats travel back through the rows | Light: Printed terrain on eggshell. Cinema: Luminous contour lines on obsidian. Glass: lines only, no slab |
| **5** | **Grille** | Audio Studio, `Grille` scene (vector) | Loudspeaker perforations swell as sound travels outward from the centre: radius is time since the sound, angle is frequency | Light: Ink dots on paper. Cinema: Lit perforations. Glass: dots only |
| **6** | **Tactile Waveform Scrubber** | Always-on in Floating Capsule, Stage Bar & Menu Bar | Full-track amplitude envelope + live playhead energy halo + beat pulse on active bar + SponsorBlock mint segments + chapter magnetic detents | Light: Stone `#dcd8d2` unplayed, Ink `#000000` played, Ember `#ff4704` live cursor spark. Cinema: `#2e2b27` unplayed, Chalk `#f7f5f2` played, glowing spark tip |
| **7** | **Ambient Cinema Aura & Reactive Grain** | Cinema Video Stage | Downsampled 16×9 perimeter frame color extraction (temporally smoothed) + subtle `Sub-bass` breathing expansion (`±3%`) + blue-noise film grain | Activates automatically in Obsidian Cinema; smoothly fades to `0%` opacity when morphing back to Editorial Light |
| **8** | **Synced Lyrics** | Audio Studio, `Lyrics` scene | Follows the track clock, not the spectrum: the active line fills from left to right as it is sung, later lines dim and defocus with distance | Same in every atmosphere: large square cover and white text on a dark wash taken from the artwork |

---

## 7. Motion Identity & Spring Constants (GPUI 120Hz)

**Archetype:** *Precision Spring + Film Optics* (Critically damped, zero cartoonish bounce, optical continuity).

| Motion Token | Physics / Curve | Duration / Params | Usage |
|---|---|---|---|
| `spring_snappy` | Critically damped spring | `stiffness: 420, damping: 32, mass: 1.0` (~160ms) | Button press, pill active indicator slide, chapter snap, hover lift |
| `spring_morph` | Smooth architectural spring | `stiffness: 240, damping: 28, mass: 1.1` (~360ms) | Card → Stage shared-element morph, Video ↔ Audio Studio morph, Inspector open/close |
| `optics_atmosphere` | `cubic-bezier(0.22, 1, 0.36, 1)` | `520ms` | Editorial Light ↔ Obsidian Cinema exposure fade + Ambient Aura bloom |
| `stagger_editorial` | Micro cascade | `35ms` per card (capped `< 280ms` total) | Watch/Listen row entrance |
| `eco_throttle` | Adaptive frame budget | `120fps` focused → `30fps` background/battery → `0fps` minimized/paused | Automatic GPU power discipline |

---

## 8. GPUI Rust Theme Struct Mapping

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Atmosphere {
    EditorialLight,
    ObsidianCinema,
}

#[derive(Clone, Debug)]
pub struct ZefluxPalette {
    pub canvas: Hsla,
    pub panel: Hsla,
    pub plate: Hsla,
    pub border_hairline: Hsla,
    pub border_strong: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_tertiary: Hsla,
    pub cta_fill: Hsla,
    pub cta_text: Hsla,
    // Strictly for GPU visuals — never passed to standard chrome widgets
    pub spark_violet: Hsla, // #0447ff
    pub spark_ember: Hsla,  // #ff4704
    pub spark_rose: Hsla,   // #ff3d8b
}

/// Interpolated continuously along `atmosphere_t: f32` (0.0 = Editorial Light, 1.0 = Obsidian Cinema)
/// inside GPUI animation frames so the entire window shifts organically like film exposure.
pub fn lerp_palette(light: &ZefluxPalette, cinema: &ZefluxPalette, t: f32) -> ZefluxPalette { ... }
```

---

## 9. Do's and Don'ts

### Do
- Keep UI chrome 97% warm achromatic in both atmospheres; let video frames, album art, and the audio-reactive visuals carry all chromatic richness.
- Use `300` light weight with `-0.02em` tracking for all display titles (`≥28px`), and `Inter 400/500` for UI copy.
- Keep all buttons, tabs, filter chips, and the Floating Playback Capsule strictly `9999px` pill-shaped.
- Apply `tabular-nums` on every timecode, frequency label, bitrate badge, and queue duration.
- Respect GPU Eco throttling automatically when minimized, paused, or running on low battery.

### Don't
- Never put `#0447ff` violet or `#ff4704` orange onto standard navigation text, primary CTA buttons, or structural borders.
- Never render a uniform 4×4 grid of identical YouTube cards on the home screen — preserve editorial hierarchy (Hero Feature Card + rhythmic filmstrips + asymmetric breathing room).
- Never use harsh cold black (`#000000`) or clinical pure white (`#ffffff`) as full-screen surfaces — always use Warm Obsidian (`#0b0a09`) and Eggshell (`#fdfcfc`).
- Never animate spatial elements linearly or exceed `520ms` for interactive desktop transitions.
