use gpui::{canvas, point, prelude::*, px, quad, size, BorderStyle, Bounds, Corners, Edges, Hsla, PathBuilder, Pixels, Window};

/// Crisp minimal vector icons rendered natively via GPUI `PathBuilder` (1.5px optical stroke).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconKind {
    Radio,
    HeartOutline,
    HeartFilled,
    Download,
    BellOutline,
    BellSubscribed,
    PlaylistAdd,
    Fullscreen,
    Play,
    Music,
    PlayNext,
    QueueAdd,
    WatchLater,
    Search,
    Link,
    Timestamp,
    External,
    Folder,
    Trash,
    Check,
    Grip,
    ChevronLeft,
    ChevronRight,
    Refresh,
    Sun,
    Moon,
    DiamondPrism,
    Prev,
    Next,
    Pause,
    CinemaLens,
    AudioWave,
    VisualizerSpark,
    VolumeMuted,
    VolumeLow,
    VolumeHigh,
    Pip,
    Inspector,
    InspectorFilled,
    SeekBack10,
    SeekForward10,
    Captions,
    AspectFit,
    AspectFill,
    Loop,
    ExitFullscreen,
    InfoCircle,
    QueueList,
    LyricsLines,
    ChaptersList,
    Sliders,
    AmbientWave,
    Pin,
    Send,
    ChevronDown,
    ChevronUp,
    ThumbUp,
    Plus,
    ArrowUp,
    ShieldCheck,
    Shuffle,
    Sort,
    Display,
    More,
}

/// Render a vector icon at exact `icon_size` pixels in `color`.
pub fn render_icon(kind: IconKind, icon_size: Pixels, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            paint_icon(window, bounds, kind, color);
        },
    )
    .w(icon_size)
    .h(icon_size)
    .flex_none()
}

/// Paint a `16×16`-grid normalized vector icon scaled cleanly into `bounds`.
pub fn paint_icon(window: &mut Window, bounds: Bounds<Pixels>, kind: IconKind, color: Hsla) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let s = w.min(h);
    if s <= 2.0 || !window.content_mask().bounds.intersects(&bounds) {
        return;
    }
    let ox = f32::from(bounds.origin.x) + (w - s) * 0.5;
    let oy = f32::from(bounds.origin.y) + (h - s) * 0.5;
    let pt = |nx: f32, ny: f32| point(px(ox + nx * s), px(oy + ny * s));
    let sw = px((s * 0.095).clamp(1.15, 1.85));

    let paint_stroke = |window: &mut Window, builder: PathBuilder| {
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    };

    let paint_dot = |window: &mut Window, nx: f32, ny: f32, nr: f32| {
        let r = (nr * s).max(1.0);
        window.paint_quad(quad(
            Bounds::new(point(px(ox + nx * s - r), px(oy + ny * s - r)), size(px(r * 2.0), px(r * 2.0))),
            Corners::all(px(r)),
            color,
            Edges::all(px(0.0)),
            color,
            BorderStyle::Solid,
        ));
    };

    match kind {
        IconKind::Radio => {
            // Center acoustic emitter dot
            paint_dot(window, 0.50, 0.50, 0.09);
            // Symmetric inner & outer broadcast arcs
            let mut b = PathBuilder::stroke(sw);
            for (r, angle_span) in [(0.24_f32, 0.72_f32), (0.40_f32, 0.80_f32)] {
                // Left arc
                let steps = 10;
                for i in 0..=steps {
                    let a = std::f32::consts::PI - angle_span + (2.0 * angle_span) * (i as f32 / steps as f32);
                    let p = pt(0.5 + a.cos() * r, 0.5 + a.sin() * r);
                    if i == 0 { b.move_to(p); } else { b.line_to(p); }
                }
                // Right arc
                for i in 0..=steps {
                    let a = -angle_span + (2.0 * angle_span) * (i as f32 / steps as f32);
                    let p = pt(0.5 + a.cos() * r, 0.5 + a.sin() * r);
                    if i == 0 { b.move_to(p); } else { b.line_to(p); }
                }
            }
            paint_stroke(window, b);
        }
        IconKind::HeartOutline => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.50, 0.84));
            b.cubic_bezier_to(pt(0.14, 0.44), pt(0.24, 0.68), pt(0.14, 0.56));
            b.cubic_bezier_to(pt(0.50, 0.30), pt(0.14, 0.22), pt(0.38, 0.16));
            b.cubic_bezier_to(pt(0.86, 0.44), pt(0.62, 0.16), pt(0.86, 0.22));
            b.cubic_bezier_to(pt(0.50, 0.84), pt(0.86, 0.56), pt(0.76, 0.68));
            b.close();
            paint_stroke(window, b);
        }
        IconKind::HeartFilled => {
            let mut b = PathBuilder::fill();
            b.move_to(pt(0.50, 0.85));
            b.cubic_bezier_to(pt(0.13, 0.43), pt(0.23, 0.68), pt(0.13, 0.56));
            b.cubic_bezier_to(pt(0.50, 0.29), pt(0.13, 0.21), pt(0.38, 0.15));
            b.cubic_bezier_to(pt(0.87, 0.43), pt(0.62, 0.15), pt(0.87, 0.21));
            b.cubic_bezier_to(pt(0.50, 0.85), pt(0.87, 0.56), pt(0.77, 0.68));
            b.close();
            paint_stroke(window, b);
        }
        IconKind::Download => {
            let mut b = PathBuilder::stroke(sw);
            // Vertical shaft
            b.move_to(pt(0.50, 0.15));
            b.line_to(pt(0.50, 0.64));
            // Arrow head
            b.move_to(pt(0.30, 0.47));
            b.line_to(pt(0.50, 0.67));
            b.line_to(pt(0.70, 0.47));
            // Bottom tray
            b.move_to(pt(0.18, 0.66));
            b.line_to(pt(0.18, 0.82));
            b.line_to(pt(0.82, 0.82));
            b.line_to(pt(0.82, 0.66));
            paint_stroke(window, b);
        }
        IconKind::BellOutline => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.22, 0.70));
            b.line_to(pt(0.28, 0.60));
            b.line_to(pt(0.28, 0.44));
            b.cubic_bezier_to(pt(0.72, 0.44), pt(0.28, 0.18), pt(0.72, 0.18));
            b.line_to(pt(0.72, 0.60));
            b.line_to(pt(0.78, 0.70));
            b.close();
            // Clapper arc
            b.move_to(pt(0.41, 0.77));
            b.cubic_bezier_to(pt(0.59, 0.77), pt(0.45, 0.87), pt(0.55, 0.87));
            paint_stroke(window, b);
        }
        IconKind::BellSubscribed => {
            let mut b = PathBuilder::fill();
            b.move_to(pt(0.21, 0.71));
            b.line_to(pt(0.28, 0.60));
            b.line_to(pt(0.28, 0.44));
            b.cubic_bezier_to(pt(0.72, 0.44), pt(0.28, 0.17), pt(0.72, 0.17));
            b.line_to(pt(0.72, 0.60));
            b.line_to(pt(0.79, 0.71));
            b.close();
            paint_stroke(window, b);
            paint_dot(window, 0.50, 0.81, 0.08);
        }
        IconKind::PlaylistAdd => {
            let mut b = PathBuilder::stroke(sw);
            // Three list bars
            b.move_to(pt(0.16, 0.28));
            b.line_to(pt(0.76, 0.28));
            b.move_to(pt(0.16, 0.50));
            b.line_to(pt(0.62, 0.50));
            b.move_to(pt(0.16, 0.72));
            b.line_to(pt(0.46, 0.72));
            // Crisp plus sign in bottom-right
            b.move_to(pt(0.72, 0.54));
            b.line_to(pt(0.72, 0.84));
            b.move_to(pt(0.57, 0.69));
            b.line_to(pt(0.87, 0.69));
            paint_stroke(window, b);
        }
        IconKind::Fullscreen => {
            let mut b = PathBuilder::stroke(sw);
            // Top-left corner
            b.move_to(pt(0.18, 0.38));
            b.line_to(pt(0.18, 0.18));
            b.line_to(pt(0.38, 0.18));
            // Top-right corner
            b.move_to(pt(0.62, 0.18));
            b.line_to(pt(0.82, 0.18));
            b.line_to(pt(0.82, 0.38));
            // Bottom-right corner
            b.move_to(pt(0.82, 0.62));
            b.line_to(pt(0.82, 0.82));
            b.line_to(pt(0.62, 0.82));
            // Bottom-left corner
            b.move_to(pt(0.38, 0.82));
            b.line_to(pt(0.18, 0.82));
            b.line_to(pt(0.18, 0.62));
            paint_stroke(window, b);
        }
        IconKind::Play => {
            let mut b = PathBuilder::fill();
            b.move_to(pt(0.34, 0.20));
            b.line_to(pt(0.84, 0.50));
            b.line_to(pt(0.34, 0.80));
            b.close();
            paint_stroke(window, b);
        }
        IconKind::Music => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.38, 0.74));
            b.line_to(pt(0.38, 0.26));
            b.line_to(pt(0.78, 0.18));
            b.line_to(pt(0.78, 0.66));
            paint_stroke(window, b);
            paint_dot(window, 0.30, 0.74, 0.10);
            paint_dot(window, 0.70, 0.66, 0.10);
        }
        IconKind::PlayNext => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.16, 0.30));
            b.line_to(pt(0.78, 0.30));
            b.move_to(pt(0.16, 0.54));
            b.line_to(pt(0.56, 0.54));
            b.move_to(pt(0.16, 0.76));
            b.line_to(pt(0.56, 0.76));
            paint_stroke(window, b);
            let mut tri = PathBuilder::fill();
            tri.move_to(pt(0.66, 0.50));
            tri.line_to(pt(0.88, 0.65));
            tri.line_to(pt(0.66, 0.80));
            tri.close();
            paint_stroke(window, tri);
        }
        IconKind::QueueAdd => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.50, 0.20));
            b.line_to(pt(0.50, 0.80));
            b.move_to(pt(0.20, 0.50));
            b.line_to(pt(0.80, 0.50));
            paint_stroke(window, b);
        }
        IconKind::WatchLater => {
            let mut b = PathBuilder::stroke(sw);
            let steps = 20;
            for i in 0..=steps {
                let a = std::f32::consts::TAU * (i as f32 / steps as f32);
                let p = pt(0.5 + a.cos() * 0.34, 0.5 + a.sin() * 0.34);
                if i == 0 { b.move_to(p); } else { b.line_to(p); }
            }
            b.move_to(pt(0.50, 0.30));
            b.line_to(pt(0.50, 0.52));
            b.line_to(pt(0.65, 0.60));
            paint_stroke(window, b);
        }
        IconKind::Search => {
            let mut b = PathBuilder::stroke(sw);
            let steps = 18;
            for i in 0..=steps {
                let a = std::f32::consts::TAU * (i as f32 / steps as f32);
                let p = pt(0.44 + a.cos() * 0.24, 0.44 + a.sin() * 0.24);
                if i == 0 { b.move_to(p); } else { b.line_to(p); }
            }
            b.move_to(pt(0.62, 0.62));
            b.line_to(pt(0.84, 0.84));
            paint_stroke(window, b);
        }
        IconKind::Link => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.40, 0.60));
            b.line_to(pt(0.60, 0.40));
            b.move_to(pt(0.44, 0.28));
            b.line_to(pt(0.60, 0.16));
            b.line_to(pt(0.84, 0.40));
            b.line_to(pt(0.72, 0.56));
            b.move_to(pt(0.56, 0.72));
            b.line_to(pt(0.40, 0.84));
            b.line_to(pt(0.16, 0.60));
            b.line_to(pt(0.28, 0.44));
            paint_stroke(window, b);
        }
        IconKind::Timestamp => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.22, 0.24));
            b.line_to(pt(0.78, 0.24));
            b.line_to(pt(0.78, 0.78));
            b.line_to(pt(0.22, 0.78));
            b.close();
            b.move_to(pt(0.50, 0.36));
            b.line_to(pt(0.50, 0.54));
            b.line_to(pt(0.64, 0.60));
            paint_stroke(window, b);
        }
        IconKind::External => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.56, 0.20));
            b.line_to(pt(0.82, 0.20));
            b.line_to(pt(0.82, 0.46));
            b.move_to(pt(0.46, 0.54));
            b.line_to(pt(0.82, 0.20));
            b.move_to(pt(0.72, 0.62));
            b.line_to(pt(0.72, 0.82));
            b.line_to(pt(0.20, 0.82));
            b.line_to(pt(0.20, 0.30));
            b.line_to(pt(0.40, 0.30));
            paint_stroke(window, b);
        }
        IconKind::Folder => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.16, 0.30));
            b.line_to(pt(0.42, 0.30));
            b.line_to(pt(0.50, 0.40));
            b.line_to(pt(0.84, 0.40));
            b.line_to(pt(0.84, 0.78));
            b.line_to(pt(0.16, 0.78));
            b.close();
            paint_stroke(window, b);
        }
        IconKind::Trash => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.20, 0.28));
            b.line_to(pt(0.80, 0.28));
            b.move_to(pt(0.38, 0.18));
            b.line_to(pt(0.62, 0.18));
            b.move_to(pt(0.28, 0.28));
            b.line_to(pt(0.32, 0.82));
            b.line_to(pt(0.68, 0.82));
            b.line_to(pt(0.72, 0.28));
            paint_stroke(window, b);
        }
        IconKind::Check => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.20, 0.52));
            b.line_to(pt(0.42, 0.74));
            b.line_to(pt(0.82, 0.28));
            paint_stroke(window, b);
        }
        IconKind::Grip => {
            // Subtle 6-dot drag handle (2 columns × 3 rows)
            for cx in [0.34_f32, 0.66_f32] {
                for cy in [0.24_f32, 0.50_f32, 0.76_f32] {
                    paint_dot(window, cx, cy, 0.085);
                }
            }
        }
        IconKind::ChevronLeft => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.64, 0.22));
            b.line_to(pt(0.34, 0.50));
            b.line_to(pt(0.64, 0.78));
            paint_stroke(window, b);
        }
        IconKind::ChevronRight => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.36, 0.22));
            b.line_to(pt(0.66, 0.50));
            b.line_to(pt(0.36, 0.78));
            paint_stroke(window, b);
        }
        IconKind::Refresh => {
            let mut b = PathBuilder::stroke(sw);
            let steps = 18;
            let start_a = -0.55_f32;
            let end_a = 4.65_f32;
            for i in 0..=steps {
                let a = start_a + (end_a - start_a) * (i as f32 / steps as f32);
                let p = pt(0.50 + a.cos() * 0.31, 0.50 + a.sin() * 0.31);
                if i == 0 { b.move_to(p); } else { b.line_to(p); }
            }
            // Crisp arrowhead at start of arc
            b.move_to(pt(0.76, 0.16));
            b.line_to(pt(0.78, 0.35));
            b.line_to(pt(0.60, 0.33));
            paint_stroke(window, b);
        }
        IconKind::Sun => {
            // Crisp architectural sun core + 8 optical rays
            let mut b = PathBuilder::stroke(sw);
            let steps = 20;
            for i in 0..=steps {
                let a = std::f32::consts::TAU * (i as f32 / steps as f32);
                let p = pt(0.5 + a.cos() * 0.21, 0.5 + a.sin() * 0.21);
                if i == 0 { b.move_to(p); } else { b.line_to(p); }
            }
            for i in 0..8 {
                let a = i as f32 * (std::f32::consts::TAU / 8.0);
                b.move_to(pt(0.5 + a.cos() * 0.33, 0.5 + a.sin() * 0.33));
                b.line_to(pt(0.5 + a.cos() * 0.44, 0.5 + a.sin() * 0.44));
            }
            paint_stroke(window, b);
        }
        IconKind::Moon => {
            // Crisp geometric crescent moon (convex outer back on left/bottom, concave bite on upper-right)
            let mut b = PathBuilder::stroke(sw);
            let steps = 24;
            let start_a = -1.22_f32;
            let span = 4.42_f32;
            let r = 0.35_f32;
            for i in 0..=steps {
                let a = start_a - span * (i as f32 / steps as f32);
                let p = pt(0.50 + a.cos() * r, 0.50 + a.sin() * r);
                if i == 0 { b.move_to(p); } else { b.line_to(p); }
            }
            let tip = pt(0.50 + start_a.cos() * r, 0.50 + start_a.sin() * r);
            b.cubic_bezier_to(tip, pt(0.45, 0.68), pt(0.39, 0.36));
            b.close();
            paint_stroke(window, b);
        }
        IconKind::DiamondPrism => {
            // Architectural refractive diamond prism (outer bevel + crisp inner crystal core)
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.50, 0.14));
            b.line_to(pt(0.86, 0.50));
            b.line_to(pt(0.50, 0.86));
            b.line_to(pt(0.14, 0.50));
            b.close();
            paint_stroke(window, b);
            let mut core = PathBuilder::fill();
            core.move_to(pt(0.50, 0.34));
            core.line_to(pt(0.66, 0.50));
            core.line_to(pt(0.50, 0.66));
            core.line_to(pt(0.34, 0.50));
            core.close();
            paint_stroke(window, core);
        }
        IconKind::Prev => {
            // Crisp vertical stop bar + left-facing transport triangle
            let mut bar = PathBuilder::stroke(sw);
            bar.move_to(pt(0.24, 0.24));
            bar.line_to(pt(0.24, 0.76));
            paint_stroke(window, bar);
            let mut tri = PathBuilder::fill();
            tri.move_to(pt(0.76, 0.24));
            tri.line_to(pt(0.34, 0.50));
            tri.line_to(pt(0.76, 0.76));
            tri.close();
            paint_stroke(window, tri);
        }
        IconKind::Next => {
            // Crisp right-facing transport triangle + vertical stop bar
            let mut tri = PathBuilder::fill();
            tri.move_to(pt(0.24, 0.24));
            tri.line_to(pt(0.66, 0.50));
            tri.line_to(pt(0.24, 0.76));
            tri.close();
            paint_stroke(window, tri);
            let mut bar = PathBuilder::stroke(sw);
            bar.move_to(pt(0.76, 0.24));
            bar.line_to(pt(0.76, 0.76));
            paint_stroke(window, bar);
        }
        IconKind::Pause => {
            // Two crisp architectural pause pillars
            for nx in [0.30_f32, 0.58_f32] {
                window.paint_quad(quad(
                    Bounds::new(
                        point(px(ox + nx * s), px(oy + 0.22 * s)),
                        size(px((0.14 * s).max(2.0)), px(0.56 * s)),
                    ),
                    Corners::all(px((0.06 * s).max(1.0))),
                    color,
                    Edges::all(px(0.0)),
                    color,
                    BorderStyle::Solid,
                ));
            }
        }
        IconKind::CinemaLens => {
            // Widescreen cinema frame + inner camera aperture triangle
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.14, 0.26));
            b.line_to(pt(0.86, 0.26));
            b.line_to(pt(0.86, 0.74));
            b.line_to(pt(0.14, 0.74));
            b.close();
            paint_stroke(window, b);
            let mut tri = PathBuilder::fill();
            tri.move_to(pt(0.43, 0.39));
            tri.line_to(pt(0.62, 0.50));
            tri.line_to(pt(0.43, 0.61));
            tri.close();
            paint_stroke(window, tri);
        }
        IconKind::AudioWave => {
            // Five symmetrical acoustic spectrum pillars
            let heights = [0.26_f32, 0.52, 0.72, 0.46, 0.24];
            let xs = [0.18_f32, 0.34, 0.50, 0.66, 0.82];
            let mut b = PathBuilder::stroke(sw);
            for (nx, nh) in xs.into_iter().zip(heights) {
                b.move_to(pt(nx, 0.50 - nh * 0.5));
                b.line_to(pt(nx, 0.50 + nh * 0.5));
            }
            paint_stroke(window, b);
        }
        IconKind::VisualizerSpark => {
            // Prismatic four-point optical spark + subtle concentric ring
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.50, 0.14));
            b.cubic_bezier_to(pt(0.86, 0.50), pt(0.53, 0.44), pt(0.56, 0.47));
            b.cubic_bezier_to(pt(0.50, 0.86), pt(0.56, 0.53), pt(0.53, 0.56));
            b.cubic_bezier_to(pt(0.14, 0.50), pt(0.47, 0.56), pt(0.44, 0.53));
            b.cubic_bezier_to(pt(0.50, 0.14), pt(0.44, 0.47), pt(0.47, 0.44));
            b.close();
            paint_stroke(window, b);
            paint_dot(window, 0.80, 0.22, 0.06);
        }
        IconKind::VolumeMuted | IconKind::VolumeLow | IconKind::VolumeHigh => {
            // Speaker cone body
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.16, 0.40));
            b.line_to(pt(0.32, 0.40));
            b.line_to(pt(0.50, 0.24));
            b.line_to(pt(0.50, 0.76));
            b.line_to(pt(0.32, 0.60));
            b.line_to(pt(0.16, 0.60));
            b.close();
            match kind {
                IconKind::VolumeMuted => {
                    b.move_to(pt(0.64, 0.38));
                    b.line_to(pt(0.86, 0.62));
                    b.move_to(pt(0.86, 0.38));
                    b.line_to(pt(0.64, 0.62));
                }
                IconKind::VolumeLow => {
                    let steps = 8;
                    for i in 0..=steps {
                        let a = -0.68 + 1.36 * (i as f32 / steps as f32);
                        let p = pt(0.52 + a.cos() * 0.18, 0.50 + a.sin() * 0.18);
                        if i == 0 { b.move_to(p); } else { b.line_to(p); }
                    }
                }
                IconKind::VolumeHigh => {
                    for (r, span) in [(0.16_f32, 0.66_f32), (0.31_f32, 0.74_f32)] {
                        let steps = 9;
                        for i in 0..=steps {
                            let a = -span + 2.0 * span * (i as f32 / steps as f32);
                            let p = pt(0.52 + a.cos() * r, 0.50 + a.sin() * r);
                            if i == 0 { b.move_to(p); } else { b.line_to(p); }
                        }
                    }
                }
                _ => {}
            }
            paint_stroke(window, b);
        }
        IconKind::Pip => {
            // Outer window frame + bottom-right floating mini-player inset
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.14, 0.22));
            b.line_to(pt(0.86, 0.22));
            b.line_to(pt(0.86, 0.78));
            b.line_to(pt(0.14, 0.78));
            b.close();
            paint_stroke(window, b);
            window.paint_quad(quad(
                Bounds::new(
                    point(px(ox + 0.48 * s), px(oy + 0.48 * s)),
                    size(px(0.30 * s), px(0.22 * s)),
                ),
                Corners::all(px((0.06 * s).max(1.2))),
                color,
                Edges::all(px(0.0)),
                color,
                BorderStyle::Solid,
            ));
        }
        IconKind::Inspector => {
            // Frame with vertical right-drawer divider
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.15, 0.20));
            b.line_to(pt(0.85, 0.20));
            b.line_to(pt(0.85, 0.80));
            b.line_to(pt(0.15, 0.80));
            b.close();
            b.move_to(pt(0.60, 0.20));
            b.line_to(pt(0.60, 0.80));
            paint_stroke(window, b);
        }
        IconKind::InspectorFilled => {
            // Frame + solid filled right-drawer active panel
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.15, 0.20));
            b.line_to(pt(0.85, 0.20));
            b.line_to(pt(0.85, 0.80));
            b.line_to(pt(0.15, 0.80));
            b.close();
            paint_stroke(window, b);
            window.paint_quad(quad(
                Bounds::new(
                    point(px(ox + 0.58 * s), px(oy + 0.22 * s)),
                    size(px(0.25 * s), px(0.56 * s)),
                ),
                Corners::all(px((0.04 * s).max(1.0))),
                color,
                Edges::all(px(0.0)),
                color,
                BorderStyle::Solid,
            ));
        }
        IconKind::SeekBack10 => {
            // Crisp counterclockwise 270° circular arc + arrow head (Apple TV+ style)
            let mut b = PathBuilder::stroke(sw);
            let steps = 20;
            let start_a = -std::f32::consts::FRAC_PI_2 - 0.12;
            let end_a = start_a + std::f32::consts::TAU * 0.76;
            for i in 0..=steps {
                let a = start_a + (end_a - start_a) * (i as f32 / steps as f32);
                let p = pt(0.50 + a.cos() * 0.34, 0.53 + a.sin() * 0.34);
                if i == 0 {
                    b.move_to(p);
                } else {
                    b.line_to(p);
                }
            }
            // Counterclockwise arrowhead at top
            b.move_to(pt(0.46, 0.08));
            b.line_to(pt(0.30, 0.20));
            b.line_to(pt(0.46, 0.32));
            paint_stroke(window, b);
        }
        IconKind::SeekForward10 => {
            // Crisp clockwise 270° circular arc + arrow head (Apple TV+ style)
            let mut b = PathBuilder::stroke(sw);
            let steps = 20;
            let start_a = -std::f32::consts::FRAC_PI_2 + 0.12;
            let end_a = start_a - std::f32::consts::TAU * 0.76;
            for i in 0..=steps {
                let a = start_a + (end_a - start_a) * (i as f32 / steps as f32);
                let p = pt(0.50 + a.cos() * 0.34, 0.53 + a.sin() * 0.34);
                if i == 0 {
                    b.move_to(p);
                } else {
                    b.line_to(p);
                }
            }
            // Clockwise arrowhead at top
            b.move_to(pt(0.54, 0.08));
            b.line_to(pt(0.70, 0.20));
            b.line_to(pt(0.54, 0.32));
            paint_stroke(window, b);
        }
        IconKind::Captions => {
            // Cinema frame with two crisp subtitle lines inside
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.14, 0.24));
            b.line_to(pt(0.86, 0.24));
            b.line_to(pt(0.86, 0.76));
            b.line_to(pt(0.14, 0.76));
            b.close();
            // Lower subtitle lines
            b.move_to(pt(0.26, 0.52));
            b.line_to(pt(0.54, 0.52));
            b.move_to(pt(0.62, 0.52));
            b.line_to(pt(0.74, 0.52));
            b.move_to(pt(0.26, 0.64));
            b.line_to(pt(0.42, 0.64));
            b.move_to(pt(0.50, 0.64));
            b.line_to(pt(0.74, 0.64));
            paint_stroke(window, b);
        }
        IconKind::AspectFit => {
            // Outer cinema frame + centered 16:9 inset rectangle
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.14, 0.22));
            b.line_to(pt(0.86, 0.22));
            b.line_to(pt(0.86, 0.78));
            b.line_to(pt(0.14, 0.78));
            b.close();
            b.move_to(pt(0.28, 0.36));
            b.line_to(pt(0.72, 0.36));
            b.line_to(pt(0.72, 0.64));
            b.line_to(pt(0.28, 0.64));
            b.close();
            paint_stroke(window, b);
        }
        IconKind::AspectFill => {
            // Outer frame + outward diagonal expand arrows (edge-to-edge fill)
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.14, 0.22));
            b.line_to(pt(0.86, 0.22));
            b.line_to(pt(0.86, 0.78));
            b.line_to(pt(0.14, 0.78));
            b.close();
            // Top-right outward arrow
            b.move_to(pt(0.54, 0.46));
            b.line_to(pt(0.74, 0.32));
            b.move_to(pt(0.60, 0.32));
            b.line_to(pt(0.74, 0.32));
            b.line_to(pt(0.74, 0.44));
            // Bottom-left outward arrow
            b.move_to(pt(0.46, 0.54));
            b.line_to(pt(0.26, 0.68));
            b.move_to(pt(0.40, 0.68));
            b.line_to(pt(0.26, 0.68));
            b.line_to(pt(0.26, 0.56));
            paint_stroke(window, b);
        }
        IconKind::Loop => {
            // Crisp rounded repeat cycle with two precision arrowheads
            let mut b = PathBuilder::stroke(sw);
            // Upper path going right
            b.move_to(pt(0.20, 0.44));
            b.line_to(pt(0.20, 0.32));
            b.line_to(pt(0.78, 0.32));
            // Upper-right arrowhead
            b.move_to(pt(0.66, 0.20));
            b.line_to(pt(0.79, 0.32));
            b.line_to(pt(0.66, 0.44));
            // Lower path going left
            b.move_to(pt(0.80, 0.56));
            b.line_to(pt(0.80, 0.68));
            b.line_to(pt(0.22, 0.68));
            // Lower-left arrowhead
            b.move_to(pt(0.34, 0.56));
            b.line_to(pt(0.21, 0.68));
            b.line_to(pt(0.34, 0.80));
            paint_stroke(window, b);
        }
        IconKind::ExitFullscreen => {
            // Four inward corner brackets (compress out of fullscreen)
            let mut b = PathBuilder::stroke(sw);
            // Top-left inward
            b.move_to(pt(0.18, 0.36));
            b.line_to(pt(0.36, 0.36));
            b.line_to(pt(0.36, 0.18));
            // Top-right inward
            b.move_to(pt(0.64, 0.18));
            b.line_to(pt(0.64, 0.36));
            b.line_to(pt(0.82, 0.36));
            // Bottom-right inward
            b.move_to(pt(0.82, 0.64));
            b.line_to(pt(0.64, 0.64));
            b.line_to(pt(0.64, 0.82));
            // Bottom-left inward
            b.move_to(pt(0.36, 0.82));
            b.line_to(pt(0.36, 0.64));
            b.line_to(pt(0.18, 0.64));
            paint_stroke(window, b);
        }
        IconKind::InfoCircle => {
            // Precision ring + dot + vertical stem (`i`)
            let mut b = PathBuilder::stroke(sw);
            let steps = 24;
            for i in 0..=steps {
                let a = std::f32::consts::TAU * (i as f32 / steps as f32);
                let p = pt(0.50 + a.cos() * 0.37, 0.50 + a.sin() * 0.37);
                if i == 0 {
                    b.move_to(p);
                } else {
                    b.line_to(p);
                }
            }
            b.close();
            b.move_to(pt(0.50, 0.45));
            b.line_to(pt(0.50, 0.71));
            paint_stroke(window, b);
            paint_dot(window, 0.50, 0.31, 0.055);
        }
        IconKind::QueueList => {
            // Three crisp horizontal queue lines + leading play indicator
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.18, 0.28));
            b.line_to(pt(0.82, 0.28));
            b.move_to(pt(0.18, 0.52));
            b.line_to(pt(0.82, 0.52));
            b.move_to(pt(0.42, 0.76));
            b.line_to(pt(0.82, 0.76));
            paint_stroke(window, b);
            // Tiny play triangle at bottom-left
            let mut f = PathBuilder::fill();
            f.move_to(pt(0.18, 0.67));
            f.line_to(pt(0.32, 0.76));
            f.line_to(pt(0.18, 0.85));
            f.close();
            paint_stroke(window, f);
        }
        IconKind::LyricsLines => {
            // Minimal quotation/lyric stanza lines with active vocal bar
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.18, 0.28));
            b.line_to(pt(0.68, 0.28));
            b.move_to(pt(0.18, 0.50));
            b.line_to(pt(0.84, 0.50));
            b.move_to(pt(0.18, 0.72));
            b.line_to(pt(0.56, 0.72));
            paint_stroke(window, b);
            paint_dot(window, 0.79, 0.72, 0.06);
        }
        IconKind::ChaptersList => {
            // Editorial ribbon bookmark (video chapters)
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.28, 0.16));
            b.line_to(pt(0.72, 0.16));
            b.line_to(pt(0.72, 0.84));
            b.line_to(pt(0.50, 0.67));
            b.line_to(pt(0.28, 0.84));
            b.close();
            paint_stroke(window, b);
        }
        IconKind::Sliders => {
            // Three vertical precision EQ faders with staggered slider knobs
            let mut b = PathBuilder::stroke(sw);
            // Left rail (knob low)
            b.move_to(pt(0.24, 0.16));
            b.line_to(pt(0.24, 0.56));
            b.move_to(pt(0.24, 0.72));
            b.line_to(pt(0.24, 0.84));
            b.move_to(pt(0.16, 0.64));
            b.line_to(pt(0.32, 0.64));
            // Center rail (knob high)
            b.move_to(pt(0.50, 0.16));
            b.line_to(pt(0.50, 0.28));
            b.move_to(pt(0.50, 0.44));
            b.line_to(pt(0.50, 0.84));
            b.move_to(pt(0.42, 0.36));
            b.line_to(pt(0.58, 0.36));
            // Right rail (knob mid)
            b.move_to(pt(0.76, 0.16));
            b.line_to(pt(0.76, 0.46));
            b.move_to(pt(0.76, 0.62));
            b.line_to(pt(0.76, 0.84));
            b.move_to(pt(0.68, 0.54));
            b.line_to(pt(0.84, 0.54));
            paint_stroke(window, b);
        }
        IconKind::AmbientWave => {
            // Twin serene soundscape horizon waves
            let mut b = PathBuilder::stroke(sw);
            let steps = 16;
            for (y_base, amp, phase) in [(0.38_f32, 0.10_f32, 0.0_f32), (0.64_f32, 0.09_f32, 1.4_f32)] {
                for i in 0..=steps {
                    let t = i as f32 / steps as f32;
                    let x = 0.14 + t * 0.72;
                    let y = y_base + (t * std::f32::consts::TAU + phase).sin() * amp;
                    if i == 0 {
                        b.move_to(pt(x, y));
                    } else {
                        b.line_to(pt(x, y));
                    }
                }
            }
            paint_stroke(window, b);
        }
        IconKind::Pin => {
            // Minimal upright pin marker (pinned comment)
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.34, 0.20));
            b.line_to(pt(0.66, 0.20));
            b.move_to(pt(0.40, 0.20));
            b.line_to(pt(0.34, 0.52));
            b.line_to(pt(0.66, 0.52));
            b.line_to(pt(0.60, 0.20));
            b.move_to(pt(0.26, 0.52));
            b.line_to(pt(0.74, 0.52));
            b.move_to(pt(0.50, 0.52));
            b.line_to(pt(0.50, 0.84));
            paint_stroke(window, b);
        }
        IconKind::Display => {
            // Minimalist monitor frame + center stand
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.16, 0.22));
            b.line_to(pt(0.84, 0.22));
            b.line_to(pt(0.84, 0.66));
            b.line_to(pt(0.16, 0.66));
            b.close();
            b.move_to(pt(0.50, 0.66));
            b.line_to(pt(0.50, 0.80));
            b.move_to(pt(0.32, 0.80));
            b.line_to(pt(0.68, 0.80));
            paint_stroke(window, b);
        }
        IconKind::Send => {
            // Crisp minimal send arrow
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.16, 0.22));
            b.line_to(pt(0.86, 0.50));
            b.line_to(pt(0.16, 0.78));
            b.line_to(pt(0.28, 0.50));
            b.close();
            b.move_to(pt(0.28, 0.50));
            b.line_to(pt(0.62, 0.50));
            paint_stroke(window, b);
        }
        IconKind::ChevronDown => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.24, 0.38));
            b.line_to(pt(0.50, 0.64));
            b.line_to(pt(0.76, 0.38));
            paint_stroke(window, b);
        }
        IconKind::ChevronUp => {
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.24, 0.62));
            b.line_to(pt(0.50, 0.36));
            b.line_to(pt(0.76, 0.62));
            paint_stroke(window, b);
        }
        IconKind::ThumbUp => {
            // Minimal geometric like thumb
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.22, 0.46));
            b.line_to(pt(0.34, 0.46));
            b.line_to(pt(0.34, 0.82));
            b.line_to(pt(0.22, 0.82));
            b.close();
            b.move_to(pt(0.34, 0.46));
            b.line_to(pt(0.52, 0.20));
            b.line_to(pt(0.60, 0.24));
            b.line_to(pt(0.56, 0.44));
            b.line_to(pt(0.78, 0.44));
            b.line_to(pt(0.72, 0.82));
            b.line_to(pt(0.34, 0.82));
            paint_stroke(window, b);
        }
        IconKind::Plus => {
            // Crisp symmetric `+` stroke (Add to Queue)
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.50, 0.22));
            b.line_to(pt(0.50, 0.78));
            b.move_to(pt(0.22, 0.50));
            b.line_to(pt(0.78, 0.50));
            paint_stroke(window, b);
        }
        IconKind::ArrowUp => {
            // Crisp upward arrow (Update available pill)
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.50, 0.80));
            b.line_to(pt(0.50, 0.22));
            b.move_to(pt(0.28, 0.44));
            b.line_to(pt(0.50, 0.20));
            b.line_to(pt(0.72, 0.44));
            paint_stroke(window, b);
        }
        IconKind::ShieldCheck => {
            // Minimal geometric verification shield + check (SHA-256 verified)
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.50, 0.14));
            b.line_to(pt(0.80, 0.26));
            b.line_to(pt(0.80, 0.52));
            b.cubic_bezier_to(pt(0.50, 0.86), pt(0.80, 0.70), pt(0.65, 0.80));
            b.cubic_bezier_to(pt(0.20, 0.52), pt(0.35, 0.80), pt(0.20, 0.70));
            b.line_to(pt(0.20, 0.26));
            b.close();
            b.move_to(pt(0.36, 0.51));
            b.line_to(pt(0.46, 0.61));
            b.line_to(pt(0.66, 0.39));
            paint_stroke(window, b);
        }
        IconKind::More => {
            // Three horizontal dots (opens the item menu)
            for nx in [0.20_f32, 0.50_f32, 0.80_f32] {
                paint_dot(window, nx, 0.50, 0.085);
            }
        }
        IconKind::Shuffle => {
            // Crisp minimalist crossed-arrows shuffle stroke
            let mut b = PathBuilder::stroke(sw);
            b.move_to(pt(0.16, 0.30));
            b.line_to(pt(0.36, 0.30));
            b.line_to(pt(0.64, 0.70));
            b.line_to(pt(0.84, 0.70));
            b.move_to(pt(0.73, 0.59));
            b.line_to(pt(0.84, 0.70));
            b.line_to(pt(0.73, 0.81));

            b.move_to(pt(0.16, 0.70));
            b.line_to(pt(0.36, 0.70));
            b.line_to(pt(0.64, 0.30));
            b.line_to(pt(0.84, 0.30));
            b.move_to(pt(0.73, 0.19));
            b.line_to(pt(0.84, 0.30));
            b.line_to(pt(0.73, 0.41));
            paint_stroke(window, b);
        }
        IconKind::Sort => {
            // Crisp dual vertical arrows `⇅` (Multi-Screen Hybrid Sorting, #412)
            let mut b = PathBuilder::stroke(sw);
            // Up arrow (left)
            b.move_to(pt(0.32, 0.78));
            b.line_to(pt(0.32, 0.22));
            b.move_to(pt(0.18, 0.36));
            b.line_to(pt(0.32, 0.20));
            b.line_to(pt(0.46, 0.36));
            // Down arrow (right)
            b.move_to(pt(0.68, 0.22));
            b.line_to(pt(0.68, 0.78));
            b.move_to(pt(0.54, 0.64));
            b.line_to(pt(0.68, 0.80));
            b.line_to(pt(0.82, 0.64));
            paint_stroke(window, b);
        }
    }
}
