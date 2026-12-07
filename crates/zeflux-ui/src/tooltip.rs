use gpui::{
    div, point, prelude::*, px, rgba, AnyView, App, BoxShadow, Context, FontWeight, SharedString,
    Window,
};
use zeflux_core::ZefluxPalette;

/// Dual-Atmosphere floating tooltip badge (`8px` rounded, hairline border, crisp 12px EN/VI label
/// + optional mono shortcut keycap like `M`, `V`, `L`, `I`, `P`, `F`, `⌘,`, `Space`).
pub struct ZefluxTooltip {
    label: SharedString,
    shortcut: Option<SharedString>,
    palette: ZefluxPalette,
}

impl Render for ZefluxTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = self.palette.canvas.l < 0.3;
        let bg = if is_dark {
            rgba(0x1f1c19f5)
        } else {
            rgba(0xfdfcfcf7)
        };
        let shadow_col = if is_dark {
            rgba(0x00000099)
        } else {
            rgba(0x18141022)
        };

        div()
            .px(px(9.0))
            .py(px(5.0))
            .rounded(px(8.0))
            .bg(bg)
            .border_1()
            .border_color(self.palette.border_strong)
            .shadow(vec![BoxShadow {
                color: shadow_col.into(),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(14.0),
                spread_radius: px(0.0),
            }])
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(self.palette.text_primary)
                    .whitespace_nowrap()
                    .child(self.label.clone()),
            )
            .when_some(self.shortcut.clone(), |row, key| {
                row.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(self.palette.plate)
                        .border_1()
                        .border_color(self.palette.border_hairline)
                        .text_size(px(10.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(self.palette.text_muted)
                        .whitespace_nowrap()
                        .child(key),
                )
            })
    }
}

/// Construct a reusable Dual-Atmosphere GPUI tooltip view for `.tooltip(move |_, cx| ...)`.
pub fn zeflux_tooltip(
    label: impl Into<SharedString>,
    shortcut: Option<&'static str>,
    palette: ZefluxPalette,
    cx: &mut App,
) -> AnyView {
    let label = label.into();
    let shortcut = shortcut.map(SharedString::from);
    cx.new(move |_| ZefluxTooltip {
        label,
        shortcut,
        palette,
    })
    .into()
}
