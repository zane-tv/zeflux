#[cfg(not(target_os = "macos"))]
use gpui::Window;

#[cfg(target_os = "macos")]
mod mac {
    use gpui::Window;
    use objc2::rc::Retained;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSApplication, NSHapticFeedbackManager, NSHapticFeedbackPattern,
        NSHapticFeedbackPerformanceTime, NSHapticFeedbackPerformer, NSView, NSWindow,
        NSWindowButton, NSWindowCollectionBehavior,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const FLOATING_WINDOW_LEVEL: isize = 3; // NSFloatingWindowLevel

    fn ns_window_from_gpui(window: &Window) -> Option<Retained<NSWindow>> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        let view_ptr = appkit.ns_view.as_ptr().cast::<NSView>();
        if view_ptr.is_null() {
            return None;
        }
        // SAFETY: GPUI runs on the macOS main thread and `ns_view` is a live `NSView`
        // owned by the active `Window` for the duration of this borrow.
        unsafe {
            let ns_view: &NSView = &*view_ptr;
            ns_view.window()
        }
    }

    /// Hide macOS default traffic light buttons so Zeflux can render its custom
    /// Monochrome-Until-Hover window controls while preserving native shadow,
    /// rounded corners, resize handles, and macOS Fullscreen Space behavior.
    pub fn configure_frameless_macos_window(window: &Window) {
        let Some(ns_window) = ns_window_from_gpui(window) else {
            return;
        };
        for kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(btn) = ns_window.standardWindowButton(kind) {
                btn.setHidden(true);
            }
        }
        ns_window.setTitlebarAppearsTransparent(true);
        ns_window.setMovableByWindowBackground(false);
    }

    /// Configure a secondary GPUI window as an always-on-top macOS Floating PiP window
    /// that floats cleanly over full-screen Spaces without native traffic lights.
    pub fn configure_floating_pip_window(window: &Window) {
        configure_frameless_macos_window(window);
        let Some(ns_window) = ns_window_from_gpui(window) else {
            return;
        };
        ns_window.setLevel(FLOATING_WINDOW_LEVEL);
        let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary;
        ns_window.setCollectionBehavior(behavior);
    }

    /// Begin a native macOS window drag using the current `NSApplication` mouse event.
    pub fn perform_window_drag(window: &Window) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(ns_window) = ns_window_from_gpui(window) else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        if let Some(event) = app.currentEvent() {
            ns_window.performWindowDragWithEvent(&event);
        }
    }

    /// Trigger a subtle Force Touch alignment detent on supported Apple trackpads.
    pub fn trigger_haptic_alignment() {
        let performer = NSHapticFeedbackManager::defaultPerformer();
        performer.performFeedbackPattern_performanceTime(
            NSHapticFeedbackPattern::Alignment,
            NSHapticFeedbackPerformanceTime::Now,
        );
    }
}

#[cfg(target_os = "macos")]
pub use mac::{
    configure_floating_pip_window, configure_frameless_macos_window, perform_window_drag,
    trigger_haptic_alignment,
};

#[cfg(not(target_os = "macos"))]
pub fn configure_frameless_macos_window(_window: &Window) {}

#[cfg(not(target_os = "macos"))]
pub fn configure_floating_pip_window(_window: &Window) {}

#[cfg(not(target_os = "macos"))]
pub fn perform_window_drag(window: &Window) {
    window.start_window_move();
}

#[cfg(not(target_os = "macos"))]
pub fn trigger_haptic_alignment() {}
