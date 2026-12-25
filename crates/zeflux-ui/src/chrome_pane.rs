//! Parts of the main window that GPUI records once and replays while something else moves.
//!
//! A playing scene repaints the window up to 120 times a second through
//! [`ZefluxAppShell::notify_live`], which leaves every [`ChromePane`] recorded. Whatever changes on
//! such a frame has to be drawn outside the panes, or on top of them through a [`LiveSlot`]. Any
//! `cx.notify()` on the shell records all of them again; hovering or scrolling inside a pane
//! records only that one.

use crate::state::ZefluxAppShell;
use crate::{app_bar, capsule, inspector, rail, views, views::stage};
use gpui::{
    canvas, div, prelude::*, AnyElement, AnyView, App, Bounds, ContentMask, Context, Entity, Pixels,
    RenderImage, StyleRefinement, Subscription, WeakEntity, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use zeflux_core::ZefluxPalette;

type BuildPane = fn(&ZefluxAppShell, &ZefluxPalette, &mut Context<ZefluxAppShell>) -> AnyElement;

pub struct ChromePane {
    shell: WeakEntity<ZefluxAppShell>,
    build: BuildPane,
    /// Artwork the recorded scene samples. Holding it keeps the image cache from evicting its tile.
    artwork: Vec<Arc<RenderImage>>,
    _shell_changed: Subscription,
}

impl Render for ChromePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let artwork = std::mem::take(&mut self.artwork);
        let build = self.build;
        let recorded = self.shell.update(cx, |shell, cx| {
            shell.start_holding_artwork(artwork);
            let element = build(shell, &shell.palette(), cx);
            (element, shell.take_held_artwork())
        });
        match recorded {
            Ok((element, artwork)) => {
                self.artwork = artwork;
                element
            }
            Err(_) => div().into_any_element(),
        }
    }
}

/// The recorded parts of the main window.
pub struct ChromePanes {
    pub app_bar: Entity<ChromePane>,
    pub rail: Entity<ChromePane>,
    pub page: Entity<ChromePane>,
    pub inspector: Entity<ChromePane>,
    pub capsule_back: Entity<ChromePane>,
    pub capsule_forward: Entity<ChromePane>,
    pub capsule_tools: Entity<ChromePane>,
    pub stage_mode: Entity<ChromePane>,
    pub stage_scenes: Entity<ChromePane>,
    pub stage_actions: Entity<ChromePane>,
}

impl ChromePanes {
    pub fn new(cx: &mut Context<ZefluxAppShell>) -> Self {
        let shell = cx.entity();
        let mut pane = |build: BuildPane| {
            cx.new(|cx| ChromePane {
                shell: shell.downgrade(),
                build,
                artwork: Vec::new(),
                _shell_changed: cx.observe(&shell, |_, _, cx| cx.notify()),
            })
        };
        Self {
            app_bar: pane(app_bar::render_app_bar_content),
            rail: pane(rail::render_rail_content),
            page: pane(views::render_page),
            inspector: pane(inspector::render_inspector_content),
            capsule_back: pane(capsule::render_transport_back),
            capsule_forward: pane(capsule::render_transport_forward),
            capsule_tools: pane(capsule::render_capsule_tools),
            stage_mode: pane(stage::render_stage_mode_switch),
            stage_scenes: pane(stage::render_stage_scene_switch),
            stage_actions: pane(stage::render_stage_actions),
        }
    }
}

impl ChromePanes {
    /// Let go of the artwork of panes that are not on screen, so the image cache may evict it.
    pub fn release_hidden(&self, page_shown: bool, inspector_shown: bool, cx: &mut App) {
        for (pane, shown) in [(&self.page, page_shown), (&self.inspector, inspector_shown)] {
            if !shown && !pane.read(cx).artwork.is_empty() {
                pane.update(cx, |pane, _| pane.artwork = Vec::new());
            }
        }
    }
}

/// Place a recorded pane. Its content cannot size it, so `style` has to be definite.
pub fn recorded(pane: &Entity<ChromePane>, style: StyleRefinement) -> AnyView {
    AnyView::from(pane.clone()).cached(style)
}

/// Marks the window for a repaint that leaves the panes recorded: notifying this empty view dirties
/// only itself and the root above it.
pub struct LiveAnchor;

impl Render for LiveAnchor {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

/// Bounds of a [`LiveSlot`] and the clip it was laid out under.
type SlotPlace = (Bounds<Pixels>, Bounds<Pixels>);

/// A place inside a recorded pane that an overlay outside of the pane paints anew every frame.
#[derive(Clone, Default)]
pub struct LiveSlot(Rc<Cell<Option<SlotPlace>>>);

impl LiveSlot {
    /// Unstyled element that reserves the place and remembers where layout put it.
    pub fn placeholder(&self) -> gpui::Canvas<()> {
        let slot = Rc::clone(&self.0);
        canvas(
            move |bounds, window, _| slot.set(Some((bounds, window.content_mask().bounds))),
            |_, _, _, _| {},
        )
    }

    /// Run `paint` at the reserved place, clipped the way the pane clips it.
    pub fn paint(&self, window: &mut Window, paint: impl FnOnce(Bounds<Pixels>, &mut Window)) {
        if let Some((bounds, clip)) = self.0.get() {
            let mask = ContentMask { bounds: clip };
            window.with_content_mask(Some(mask), |window| paint(bounds, window));
        }
    }
}

/// The live places of all panes.
#[derive(Default)]
pub struct LiveSlots {
    pub app_bar_brand: LiveSlot,
    pub app_bar_bars: LiveSlot,
    pub rail_brand: LiveSlot,
    pub rail_bars: LiveSlot,
    pub loudness: LiveSlot,
}
