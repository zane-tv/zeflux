//! The action pill in the corner of a card picture, visible only while its card is hovered.

use crate::icons::{render_icon, IconKind};
use crate::state::ZefluxAppShell;
use crate::tooltip::zeflux_tooltip;
use crate::views::lists::MediaRef;
use gpui::{
    canvas, div, point, prelude::*, px, rgba, Bounds, Context, Edges, IntoElement, SharedString,
};
use zeflux_core::MediaItem;

const GAP: f32 = 2.0;
const RIM: f32 = 1.0;

/// Metrics and tints of the pill for one kind of card.
pub struct PillLook {
    pub button: f32,
    pub icon: f32,
    pub pad: f32,
    /// Distance to the top right corner of the picture.
    pub inset: f32,
    pub fill: u32,
    pub rim: u32,
    pub hover: u32,
}

pub struct PillButton {
    pub id: &'static str,
    pub icon: IconKind,
    pub tip: &'static str,
    pub run: fn(&mut ZefluxAppShell, &MediaItem, &mut Context<ZefluxAppShell>),
}

/// Lay out the pill of the card that carries `group`, but build its buttons only while the pointer
/// is close: otherwise nobody can see or press them. `card` says how far the card reaches from the
/// top right corner of its picture and may be generous, since `group` decides what is shown.
pub fn render_action_pill<const N: usize>(
    look: &'static PillLook,
    group: SharedString,
    card: Edges<f32>,
    item: &MediaRef,
    buttons: [PillButton; N],
    cx: &Context<ZefluxAppShell>,
) -> impl IntoElement {
    let width = N as f32 * (look.button + GAP) - GAP + 2.0 * (look.pad + RIM);
    let height = look.button + 2.0 * (look.pad + RIM);
    let item = item.clone();
    let shell = cx.weak_entity();
    canvas(
        move |bounds, window, cx| {
            let corner = bounds.top_right() + point(px(look.inset), px(-look.inset));
            let reach = Bounds::from_corners(
                corner - point(px(card.left), px(card.top)),
                corner + point(px(card.right), px(card.bottom)),
            );
            if !reach.contains(&window.mouse_position()) {
                return None;
            }
            let pal = shell.upgrade()?.read(cx).palette();
            let mut pill = div()
                .size_full()
                .p(px(look.pad))
                .rounded_full()
                .bg(rgba(look.fill))
                .border(px(RIM))
                .border_color(rgba(look.rim))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(GAP))
                .opacity(0.0)
                .group_hover(group, |st| st.opacity(1.0))
                .children(buttons.map(|button| {
                    let (shell, item) = (shell.clone(), item.clone());
                    div()
                        .id(button.id)
                        .w(px(look.button))
                        .h(px(look.button))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|st| st.bg(rgba(look.hover)))
                        .tooltip(move |_, cx| zeflux_tooltip(button.tip, None, pal, cx))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = shell.update(cx, |shell, cx| (button.run)(shell, &item, cx));
                        })
                        .child(render_icon(button.icon, px(look.icon), rgba(0xfdfcfcff).into()))
                }))
                .into_any_element();
            pill.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            Some(pill)
        },
        |_, pill, window, cx| {
            if let Some(mut pill) = pill {
                pill.paint(window, cx);
            }
        },
    )
    .absolute()
    .top(px(look.inset))
    .right(px(look.inset))
    .w(px(width))
    .h(px(height))
}
