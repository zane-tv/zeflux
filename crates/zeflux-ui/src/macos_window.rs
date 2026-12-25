#[cfg(not(target_os = "macos"))]
use gpui::Window;
#[cfg(not(target_os = "macos"))]
use zeflux_core::DynamicIslandDisplayMode;

/// Connected monitor summary shown in Settings and the Dynamic Island display switcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectedDisplayInfo {
    pub index: usize,
    /// Stable disambiguated identifier (e.g. `"Color LCD"`, `"IP2407SG"`, `"IP2407SG (2)"`).
    pub id_name: String,
    /// Human-readable label with resolution (e.g. `"IP2407SG · 1920×1080"`).
    pub display_label: String,
    pub width: u32,
    pub height: u32,
    pub has_notch: bool,
    pub is_primary: bool,
}

/// Disambiguate identical monitor localized names deterministically (`"Dell"` -> `"Dell"`, `"Dell (2)"`).
pub fn disambiguate_display_names(raw_names: &[String]) -> Vec<String> {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out = Vec::with_capacity(raw_names.len());
    for raw in raw_names {
        let base = if raw.trim().is_empty() {
            "Display".to_string()
        } else {
            raw.trim().to_string()
        };
        let count = seen.entry(base.clone()).or_insert(0);
        *count += 1;
        if *count == 1 {
            out.push(base);
        } else {
            out.push(format!("{base} ({count})"));
        }
    }
    out
}

/// Measured display and physical notch geometry for positioning and shaping the Dynamic Island.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayNotchGeometry {
    pub screen_x: f64,
    pub screen_y: f64,
    pub screen_width: f64,
    pub screen_height: f64,
    /// `true` when the target display has a physical MacBook hardware notch.
    pub has_notch: bool,
    /// `true` when the island should fuse flush to the top screen edge (`y = 0`) with concave ears
    /// (all macOS displays: physical notch or virtual notch centered in the Menu Bar).
    pub attach_to_top_edge: bool,
    /// Measured notch width in logical points (`~184..204pt` on notched MacBooks, `0.0` otherwise).
    pub notch_width: f32,
    /// Measured notch height in logical points (`~32..37pt` on notched MacBooks, `0.0` otherwise).
    pub notch_height: f32,
    /// Effective top menu bar height in logical points.
    pub menu_bar_height: f32,
    /// `true` when a macOS fullscreen Space is likely active on the target display.
    pub fullscreen_space_likely: bool,
}

impl Default for DisplayNotchGeometry {
    fn default() -> Self {
        Self {
            screen_x: 0.0,
            screen_y: 0.0,
            screen_width: 1440.0,
            screen_height: 900.0,
            has_notch: false,
            attach_to_top_edge: cfg!(target_os = "macos"),
            notch_width: 0.0,
            notch_height: 0.0,
            menu_bar_height: 24.0,
            fullscreen_space_likely: false,
        }
    }
}

/// Snapshot of text/URLs and local file paths read directly from the OS pasteboard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemClipboardSnapshot {
    pub texts: Vec<String>,
    pub file_paths: Vec<std::path::PathBuf>,
}

/// Global pointer state projected into the Dynamic Island window's top-left GPUI coordinates.
#[derive(Clone, Copy, Debug, Default)]
pub struct IslandPointerState {
    pub rel_x: f32,
    pub rel_y: f32,
    pub inside_window: bool,
    pub mouse_buttons_down: bool,
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{
        disambiguate_display_names, ConnectedDisplayInfo, DisplayNotchGeometry, IslandPointerState,
        SystemClipboardSnapshot,
    };
    use gpui::Window;
    use zeflux_core::DynamicIslandDisplayMode;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{ffi, msg_send, sel, MainThreadMarker};
    use objc2_app_kit::{
        NSApplication, NSColor, NSEvent, NSHapticFeedbackManager, NSHapticFeedbackPattern,
        NSHapticFeedbackPerformanceTime, NSHapticFeedbackPerformer, NSMenu, NSPasteboard,
        NSPasteboardTypeFileURL, NSPasteboardTypeString, NSPasteboardTypeURL, NSScreen, NSView,
        NSWindow, NSWindowButton, NSWindowCollectionBehavior, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSUserDefaults, NSURL};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::{c_void, CStr};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::sync::Once;

    const FLOATING_WINDOW_LEVEL: isize = 3; // NSFloatingWindowLevel
    /// Sits cleanly above the macOS Menu Bar & physical notch (`NSStatusWindowLevel = 25`, +2),
    /// while remaining beneath popup menus (101), alerts, and screen lock.
    const DYNAMIC_ISLAND_WINDOW_LEVEL: isize = 27;

    extern "C" {
        static mut _dispatch_main_q: std::ffi::c_void;
        fn dispatch_async_f(
            queue: *mut std::ffi::c_void,
            context: *mut std::ffi::c_void,
            work: extern "C" fn(*mut std::ffi::c_void),
        );
    }

    /// Run a closure on the macOS main GCD queue cleanly OUTSIDE GPUI's `AppCell` `RefCell`
    /// borrow so AppKit `setStyleMask` / `setFrame_display` callbacks (`windowDidResize:` /
    /// `windowDidMove:`) execute without `RefCell already borrowed` re-entrancy.
    fn run_on_main_queue_async<F: FnOnce() + 'static>(f: F) {
        extern "C" fn trampoline<F: FnOnce()>(ctx: *mut std::ffi::c_void) {
            // SAFETY: `ctx` was produced by `Box::into_raw` below and runs once on the main thread.
            let closure = unsafe { Box::from_raw(ctx.cast::<F>()) };
            closure();
        }
        let boxed = Box::into_raw(Box::new(f)).cast::<std::ffi::c_void>();
        // SAFETY: `_dispatch_main_q` is libSystem's static main dispatch queue on macOS.
        unsafe {
            dispatch_async_f(std::ptr::addr_of_mut!(_dispatch_main_q), boxed, trampoline::<F>);
        }
    }

    struct SendableWindowPtr(usize);
    unsafe impl Send for SendableWindowPtr {}

    type WindowDidBecomeKeyFn = unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject);

    static GPUI_DEADLOCK_GUARD_ONCE: Once = Once::new();
    static ORIG_WINDOW_BECOME_KEY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static ORIG_PANEL_BECOME_KEY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    /// Guard wrapper for `GPUIWindow` (`windowDidBecomeKey:`):
    /// Works around upstream `gpui 0.2.2`'s `window_did_change_key_status` self-deadlock where
    /// GPUI holds `window_state.lock()` across `msg_send![native_window, resignKeyWindow]` when
    /// Cocoa sends a spurious `windowDidBecomeKey:` while `isKeyWindow == NO` (e.g. when a
    /// `WindowKind::PopUp` panel like Dynamic Island is open or during Dock deminiaturization).
    unsafe extern "C" fn guarded_window_did_become_key(
        this: *mut AnyObject,
        cmd: Sel,
        notif: *mut AnyObject,
    ) {
        let is_key: bool = unsafe { msg_send![this, isKeyWindow] };
        if !is_key {
            // Execute GPUI's exact intended cleanup WITHOUT holding GPUI's `window_state` mutex!
            let _: () = unsafe { msg_send![this, resignKeyWindow] };
            return;
        }
        let orig = ORIG_WINDOW_BECOME_KEY.load(Ordering::Acquire);
        if !orig.is_null() {
            let f: WindowDidBecomeKeyFn = unsafe { std::mem::transmute(orig) };
            unsafe { f(this, cmd, notif) };
        }
    }

    /// Guard wrapper for `GPUIPanel` (`windowDidBecomeKey:`).
    unsafe extern "C" fn guarded_panel_did_become_key(
        this: *mut AnyObject,
        cmd: Sel,
        notif: *mut AnyObject,
    ) {
        let is_key: bool = unsafe { msg_send![this, isKeyWindow] };
        if !is_key {
            let _: () = unsafe { msg_send![this, resignKeyWindow] };
            return;
        }
        let orig = ORIG_PANEL_BECOME_KEY.load(Ordering::Acquire);
        if !orig.is_null() {
            let f: WindowDidBecomeKeyFn = unsafe { std::mem::transmute(orig) };
            unsafe { f(this, cmd, notif) };
        }
    }

    /// Replace the method `selector` of `cls` and keep the previous implementation in `original`.
    ///
    /// # Safety
    /// `replacement` must have the signature of the method.
    unsafe fn replace_method(
        cls: &AnyClass,
        selector: Sel,
        original: &AtomicPtr<c_void>,
        replacement: Imp,
    ) {
        unsafe {
            let method = ffi::class_getInstanceMethod(cls, selector);
            if method.is_null() {
                return;
            }
            if let Some(previous) = ffi::method_getImplementation(method) {
                original.store(previous as *mut c_void, Ordering::Release);
                let _ = ffi::method_setImplementation(method, replacement);
            }
        }
    }

    fn patch_become_key_on_class(
        class_name: &CStr,
        orig_slot: &AtomicPtr<c_void>,
        replacement: WindowDidBecomeKeyFn,
    ) {
        let Some(cls) = AnyClass::get(class_name) else {
            return;
        };
        // SAFETY: Called once on the macOS main thread after GPUI has registered `GPUIWindow`/`GPUIPanel`.
        unsafe {
            let replacement = std::mem::transmute::<WindowDidBecomeKeyFn, Imp>(replacement);
            replace_method(cls, sel!(windowDidBecomeKey:), orig_slot, replacement);
        }
    }

    #[link(name = "Metal", kind = "framework")]
    extern "C" {
        fn MTLCreateSystemDefaultDevice() -> *mut AnyObject;
    }

    type NewTextureFn =
        unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> *mut AnyObject;

    static MULTISAMPLE_MEMORY_ONCE: Once = Once::new();
    static ORIG_NEW_TEXTURE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    unsafe extern "C" fn new_texture_without_multisample_memory(
        this: *mut AnyObject,
        cmd: Sel,
        descriptor: *mut AnyObject,
    ) -> *mut AnyObject {
        const TYPE_2D_MULTISAMPLE: usize = 4;
        const STORAGE_PRIVATE: usize = 2;
        const STORAGE_MEMORYLESS: usize = 3;
        // SAFETY: Forwards Metal's own arguments to the implementation this one replaced.
        unsafe {
            let kind: usize = msg_send![descriptor, textureType];
            let storage: usize = msg_send![descriptor, storageMode];
            if kind == TYPE_2D_MULTISAMPLE && storage == STORAGE_PRIVATE {
                let _: () = msg_send![descriptor, setStorageMode: STORAGE_MEMORYLESS];
            }
            let original = ORIG_NEW_TEXTURE.load(Ordering::Acquire);
            let original = std::mem::transmute::<*mut c_void, NewTextureFn>(original);
            original(this, cmd, descriptor)
        }
    }

    /// Keep the anti-aliasing copy of every window out of memory. Call before the first one opens.
    ///
    /// `gpui 0.2.2` allocates four samples per pixel of the window for its paths, `79 MB` for
    /// `1440x900` points on a Retina display. It clears and resolves them within one render pass,
    /// so an Apple GPU can hold them in its tile memory, as later versions of GPUI let it do. The
    /// shaders of Zeflux itself are not multisampled.
    pub fn save_multisample_memory() {
        const FAMILY_APPLE_1: isize = 1001;
        MULTISAMPLE_MEMORY_ONCE.call_once(|| {
            // SAFETY: The device is retained for the block, and the replacement has the signature
            // of `newTextureWithDescriptor:`.
            unsafe {
                let Some(device) = Retained::from_raw(MTLCreateSystemDefaultDevice()) else {
                    return;
                };
                let on_apple_gpu: bool = msg_send![&*device, supportsFamily: FAMILY_APPLE_1];
                if on_apple_gpu {
                    let replacement = std::mem::transmute::<NewTextureFn, Imp>(
                        new_texture_without_multisample_memory,
                    );
                    let selector = sel!(newTextureWithDescriptor:);
                    replace_method(device.class(), selector, &ORIG_NEW_TEXTURE, replacement);
                }
            }
        });
    }

    /// Idempotently install the `windowDidBecomeKey:` deadlock guard on GPUI's macOS window classes.
    fn install_gpui_key_status_deadlock_guard() {
        GPUI_DEADLOCK_GUARD_ONCE.call_once(|| {
            patch_become_key_on_class(
                c"GPUIWindow",
                &ORIG_WINDOW_BECOME_KEY,
                guarded_window_did_become_key,
            );
            patch_become_key_on_class(
                c"GPUIPanel",
                &ORIG_PANEL_BECOME_KEY,
                guarded_panel_did_become_key,
            );
        });
    }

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

    fn point_in_rect(pt: NSPoint, rect: NSRect) -> bool {
        pt.x >= rect.origin.x
            && pt.x <= rect.origin.x + rect.size.width
            && pt.y >= rect.origin.y
            && pt.y <= rect.origin.y + rect.size.height
    }

    fn geometry_from_screen(screen: &NSScreen, mtm: MainThreadMarker) -> DisplayNotchGeometry {
        let frame = screen.frame();
        let visible = screen.visibleFrame();
        let insets = screen.safeAreaInsets();
        let aux_left = screen.auxiliaryTopLeftArea();
        let aux_right = screen.auxiliaryTopRightArea();

        let has_notch = insets.top > 0.5
            && aux_left.size.width > 1.0
            && aux_right.size.width > 1.0
            && frame.size.width > aux_left.size.width + aux_right.size.width;

        let notch_width = if has_notch {
            (frame.size.width - aux_left.size.width - aux_right.size.width).clamp(140.0, 260.0)
                as f32
        } else {
            0.0
        };
        let notch_height = if has_notch {
            (insets.top as f32).clamp(26.0, 44.0)
        } else {
            0.0
        };

        let frame_top = frame.origin.y + frame.size.height;
        let visible_top = visible.origin.y + visible.size.height;
        let top_bar_gap = (frame_top - visible_top).max(0.0) as f32;
        let menu_bar_height = if has_notch {
            notch_height.max(top_bar_gap)
        } else {
            top_bar_gap
        };

        // Detect fullscreen Spaces reliably without false positives when users enable
        // macOS "Automatically hide and show the menu bar on Desktop".
        let auto_hide_pref = NSUserDefaults::standardUserDefaults()
            .boolForKey(&NSString::from_str("_HIHideMenuBar"));
        let menu_bar_visible = NSMenu::menuBarVisible(mtm);
        let fullscreen_space_likely = if auto_hide_pref {
            false
        } else {
            !menu_bar_visible && top_bar_gap < 2.0
        };

        DisplayNotchGeometry {
            screen_x: frame.origin.x,
            screen_y: frame.origin.y,
            screen_width: frame.size.width,
            screen_height: frame.size.height,
            has_notch,
            attach_to_top_edge: true,
            notch_width,
            notch_height,
            menu_bar_height,
            fullscreen_space_likely,
        }
    }

    /// Enumerate all connected macOS displays in `NSScreen::screens` order (index 0 = Primary).
    pub fn list_connected_displays() -> Vec<ConnectedDisplayInfo> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Vec::new();
        };
        let screens = NSScreen::screens(mtm);
        let count = screens.count();
        if count == 0 {
            return Vec::new();
        }
        let mut raw_names = Vec::with_capacity(count);
        for i in 0..count {
            let s = screens.objectAtIndex(i);
            raw_names.push(s.localizedName().to_string());
        }
        let ids = disambiguate_display_names(&raw_names);
        let mut out = Vec::with_capacity(count);
        for (i, id_name) in ids.into_iter().enumerate() {
            let s = screens.objectAtIndex(i);
            let geom = geometry_from_screen(&s, mtm);
            let w = geom.screen_width.round().max(0.0) as u32;
            let h = geom.screen_height.round().max(0.0) as u32;
            let display_label = format!("{id_name} ({w}×{h})");
            out.push(ConnectedDisplayInfo {
                index: i,
                id_name,
                display_label,
                width: w,
                height: h,
                has_notch: geom.has_notch,
                is_primary: i == 0,
            });
        }
        out
    }

    /// Detect the target screen and physical notch dimensions on macOS.
    ///
    /// - `FollowCursor`: picks the `NSScreen` containing `NSEvent::mouseLocation()`.
    /// - `Specific`: matches `target_display_name` against disambiguated `NSScreen::localizedName()`,
    ///   falling back cleanly to `Primary` if that external monitor is unplugged.
    /// - `Primary`: picks `screens[0]` (macOS screen with origin `(0, 0)`).
    pub fn detect_display_notch_geometry(
        mode: DynamicIslandDisplayMode,
        target_display_name: Option<&str>,
    ) -> DisplayNotchGeometry {
        let Some(mtm) = MainThreadMarker::new() else {
            return DisplayNotchGeometry::default();
        };
        let screens = NSScreen::screens(mtm);
        let count = screens.count();
        if count == 0 {
            return NSScreen::mainScreen(mtm)
                .map(|s| geometry_from_screen(&s, mtm))
                .unwrap_or_default();
        }

        match mode {
            DynamicIslandDisplayMode::FollowCursor => {
                let cursor = NSEvent::mouseLocation();
                for i in 0..count {
                    let s = screens.objectAtIndex(i);
                    if point_in_rect(cursor, s.frame()) {
                        return geometry_from_screen(&s, mtm);
                    }
                }
            }
            DynamicIslandDisplayMode::Specific => {
                if let Some(target) = target_display_name.map(str::trim).filter(|s| !s.is_empty()) {
                    let mut raw_names = Vec::with_capacity(count);
                    for i in 0..count {
                        raw_names.push(screens.objectAtIndex(i).localizedName().to_string());
                    }
                    let ids = disambiguate_display_names(&raw_names);
                    if let Some(idx) = ids
                        .iter()
                        .position(|id| id == target)
                        .or_else(|| raw_names.iter().position(|n| n.trim() == target))
                    {
                        let chosen = screens.objectAtIndex(idx);
                        return geometry_from_screen(&chosen, mtm);
                    }
                }
            }
            DynamicIslandDisplayMode::Primary => {}
        }

        // Index 0 in `NSScreen::screens` is always the primary display (with origin `(0, 0)`).
        let primary = screens.objectAtIndex(0);
        geometry_from_screen(&primary, mtm)
    }

    /// Hide macOS default traffic light buttons so Zeflux can render its custom
    /// Monochrome-Until-Hover window controls while preserving native shadow,
    /// rounded corners, resize handles, and macOS Fullscreen Space behavior.
    pub fn configure_frameless_macos_window(window: &Window) {
        install_gpui_key_status_deadlock_guard();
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
        ns_window.setHidesOnDeactivate(false);
        ns_window.setCanHide(false);
        ns_window.setLevel(FLOATING_WINDOW_LEVEL);
        let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary;
        ns_window.setCollectionBehavior(behavior);
    }

    /// Configure the system-wide Dynamic Island GPUI window as a true borderless, transparent,
    /// shadow-free, always-on-top non-activating panel fused flush at `y = 0` over the macOS
    /// Menu Bar / hardware notch across all Spaces and active apps.
    pub fn configure_dynamic_island_window(window: &Window) {
        install_gpui_key_status_deadlock_guard();
        let Some(ns_window) = ns_window_from_gpui(window) else {
            return;
        };
        let raw_ptr = SendableWindowPtr(Retained::into_raw(ns_window) as usize);
        run_on_main_queue_async(move || {
            // SAFETY: Reclaims the retained `NSWindow` pointer on the macOS main thread.
            let Some(ns_window) = (unsafe { Retained::from_raw(raw_ptr.0 as *mut NSWindow) }) else {
                return;
            };
            // Strip `Titled` so AppKit's `constrainFrameRect` NEVER pushes the panel down below
            // the Menu Bar (`Y = 30`) and never renders a titled-window frame around the canvas.
            let mask = NSWindowStyleMask::Borderless
                | NSWindowStyleMask::FullSizeContentView
                | NSWindowStyleMask::NonactivatingPanel;
            ns_window.setStyleMask(mask);
            // Critical for `NSPanel`: AppKit defaults `hidesOnDeactivate = YES`, which would freeze
            // GPUI's CVDisplayLink and hide the island whenever the user switches to another app!
            ns_window.setHidesOnDeactivate(false);
            ns_window.setCanHide(false);
            ns_window.setOpaque(false);
            let clear = NSColor::clearColor();
            ns_window.setBackgroundColor(Some(&clear));
            ns_window.setHasShadow(false);
            ns_window.setMovableByWindowBackground(false);
            ns_window.setLevel(DYNAMIC_ISLAND_WINDOW_LEVEL);
            let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle;
            ns_window.setCollectionBehavior(behavior);
            // Start click-through so surrounding Menu Bar items remain 100% responsive until hovered.
            ns_window.setIgnoresMouseEvents(true);
            ns_window.orderFrontRegardless();
        });
    }

    /// Anchor the fixed-size transparent Dynamic Island window horizontally centered and flush
    /// with the top edge of `geom` (only updates `NSWindow::setFrame` when geometry actually changed).
    pub fn position_dynamic_island_window(
        window: &Window,
        geom: DisplayNotchGeometry,
        canvas_w: f64,
        canvas_h: f64,
    ) {
        let Some(ns_window) = ns_window_from_gpui(window) else {
            return;
        };
        let raw_ptr = SendableWindowPtr(Retained::into_raw(ns_window) as usize);
        run_on_main_queue_async(move || {
            // SAFETY: Reclaims the retained `NSWindow` pointer on the macOS main thread.
            let Some(ns_window) = (unsafe { Retained::from_raw(raw_ptr.0 as *mut NSWindow) }) else {
                return;
            };
            let target_x = (geom.screen_x + (geom.screen_width - canvas_w) * 0.5).round();
            // In AppKit bottom-left coordinates, screen top is `screen_y + screen_height`.
            let target_y = (geom.screen_y + geom.screen_height - canvas_h).round();
            let cur = ns_window.frame();
            if (cur.origin.x - target_x).abs() > 0.5
                || (cur.origin.y - target_y).abs() > 0.5
                || (cur.size.width - canvas_w).abs() > 0.5
                || (cur.size.height - canvas_h).abs() > 0.5
            {
                let rect = NSRect::new(
                    NSPoint::new(target_x, target_y),
                    NSSize::new(canvas_w, canvas_h),
                );
                ns_window.setFrame_display(rect, true);
                ns_window.orderFrontRegardless();
            }
        });
    }

    /// Dynamically toggle click-through on the Dynamic Island overlay window so transparent
    /// margins never intercept clicks intended for the macOS Menu Bar or underlying windows.
    pub fn set_window_ignores_mouse_events(window: &Window, ignore: bool) {
        let Some(ns_window) = ns_window_from_gpui(window) else {
            return;
        };
        ns_window.setIgnoresMouseEvents(ignore);
    }

    /// Sample global macOS cursor position and pressed button state projected into the
    /// Dynamic Island window's GPUI top-left coordinate space (`(0, 0)` = top-left of canvas).
    pub fn sample_island_pointer(window: &Window) -> Option<IslandPointerState> {
        let ns_window = ns_window_from_gpui(window)?;
        let win_frame = ns_window.frame();
        if win_frame.size.width <= 1.0 || win_frame.size.height <= 1.0 {
            return None;
        }
        let cursor = NSEvent::mouseLocation();
        let rel_x = (cursor.x - win_frame.origin.x) as f32;
        let rel_y = ((win_frame.origin.y + win_frame.size.height) - cursor.y) as f32;
        let inside_window = rel_x >= 0.0
            && rel_x <= win_frame.size.width as f32
            && rel_y >= 0.0
            && rel_y <= win_frame.size.height as f32;
        let mouse_buttons_down = NSEvent::pressedMouseButtons() != 0;

        Some(IslandPointerState {
            rel_x,
            rel_y,
            inside_window,
            mouse_buttons_down,
        })
    }

    /// Hide the main Zeflux window cleanly into the background without quitting the app,
    /// allowing music playback and the Dynamic Island to continue seamlessly.
    pub fn hide_main_window(window: &Window) {
        let Some(ns_window) = ns_window_from_gpui(window) else {
            return;
        };
        let raw_ptr = SendableWindowPtr(Retained::into_raw(ns_window) as usize);
        run_on_main_queue_async(move || {
            // SAFETY: Reclaims the retained `NSWindow` pointer on the macOS main thread.
            if let Some(ns_window) = unsafe { Retained::from_raw(raw_ptr.0 as *mut NSWindow) } {
                ns_window.orderOut(None);
            }
        });
    }

    /// Restore and bring the main Zeflux window to front cleanly WITHOUT calling
    /// `makeKeyAndOrderFront:` while inactive (which triggers an upstream GPUI 0.2.2
    /// recursive `window_state.lock()` deadlock inside `window_did_change_key_status`).
    pub fn show_main_window(window: &Window) {
        install_gpui_key_status_deadlock_guard();
        let Some(ns_window) = ns_window_from_gpui(window) else {
            return;
        };
        let raw_ptr = SendableWindowPtr(Retained::into_raw(ns_window) as usize);
        run_on_main_queue_async(move || {
            // SAFETY: Reclaims the retained `NSWindow` pointer on the macOS main thread.
            let Some(ns_window) = (unsafe { Retained::from_raw(raw_ptr.0 as *mut NSWindow) }) else {
                return;
            };
            if let Some(mtm) = MainThreadMarker::new() {
                let app = NSApplication::sharedApplication(mtm);
                app.activate();
            }
            if ns_window.isMiniaturized() {
                ns_window.deminiaturize(None);
            }
            ns_window.orderFrontRegardless();
        });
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

    /// Monotonic macOS pasteboard generation counter (`NSPasteboard::changeCount`) so
    /// Dynamic Island DropZone can detect new copies at 0% CPU cost.
    pub fn clipboard_change_count() -> Option<isize> {
        let pb = NSPasteboard::generalPasteboard();
        Some(pb.changeCount())
    }

    /// Read plain text, URLs (`public.url`), and copied Finder file URLs (`public.file-url`)
    /// directly from `NSPasteboard::generalPasteboard()`.
    ///
    /// Upstream `gpui 0.2.2`'s `cx.read_from_clipboard()` only inspects `"public.utf8-plain-text"`,
    /// missing URL-only browser copies and Finder file copies.
    pub fn read_system_clipboard() -> SystemClipboardSnapshot {
        let pb = NSPasteboard::generalPasteboard();
        let mut out = SystemClipboardSnapshot::default();
        // SAFETY: AppKit global pasteboard type constants are immutable static `NSString`s.
        let (ty_url, ty_str, ty_file) = unsafe {
            (
                NSPasteboardTypeURL,
                NSPasteboardTypeString,
                NSPasteboardTypeFileURL,
            )
        };

        let push_text = |texts: &mut Vec<String>, s: String| {
            let trimmed = s.trim();
            if !trimmed.is_empty() && !texts.iter().any(|existing| existing == trimmed) {
                texts.push(trimmed.to_string());
            }
        };
        let push_file = |files: &mut Vec<PathBuf>, raw_url: &NSString| {
            if let Some(url) = NSURL::URLWithString(raw_url) {
                let resolved = url.filePathURL().unwrap_or(url);
                if let Some(path_ns) = resolved.path() {
                    let p = PathBuf::from(path_ns.to_string());
                    if !p.as_os_str().is_empty() && !files.contains(&p) {
                        files.push(p);
                    }
                }
            }
        };

        if let Some(items) = pb.pasteboardItems() {
            let count = items.count();
            for i in 0..count {
                let item = items.objectAtIndex(i);
                if let Some(u) = item.stringForType(ty_url) {
                    push_text(&mut out.texts, u.to_string());
                }
                if let Some(s) = item.stringForType(ty_str) {
                    push_text(&mut out.texts, s.to_string());
                }
                if let Some(f) = item.stringForType(ty_file) {
                    push_file(&mut out.file_paths, &f);
                }
            }
        }

        // Top-level fallbacks for legacy pasteboard writers that don't populate `pasteboardItems`
        if let Some(u) = pb.stringForType(ty_url) {
            push_text(&mut out.texts, u.to_string());
        }
        if let Some(s) = pb.stringForType(ty_str) {
            push_text(&mut out.texts, s.to_string());
        }
        if let Some(f) = pb.stringForType(ty_file) {
            push_file(&mut out.file_paths, &f);
        }

        out
    }
}

#[cfg(target_os = "macos")]
pub use mac::{
    clipboard_change_count, configure_dynamic_island_window, configure_floating_pip_window,
    configure_frameless_macos_window, detect_display_notch_geometry, hide_main_window,
    list_connected_displays, perform_window_drag, position_dynamic_island_window,
    read_system_clipboard, sample_island_pointer, save_multisample_memory,
    set_window_ignores_mouse_events, show_main_window, trigger_haptic_alignment,
};

#[cfg(not(target_os = "macos"))]
pub fn save_multisample_memory() {}

#[cfg(not(target_os = "macos"))]
pub fn list_connected_displays() -> Vec<ConnectedDisplayInfo> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
pub fn detect_display_notch_geometry(
    _mode: DynamicIslandDisplayMode,
    _target_display_name: Option<&str>,
) -> DisplayNotchGeometry {
    DisplayNotchGeometry::default()
}

#[cfg(not(target_os = "macos"))]
pub fn configure_frameless_macos_window(_window: &Window) {}

#[cfg(not(target_os = "macos"))]
pub fn configure_floating_pip_window(_window: &Window) {}

#[cfg(not(target_os = "macos"))]
pub fn configure_dynamic_island_window(_window: &Window) {}

#[cfg(not(target_os = "macos"))]
pub fn position_dynamic_island_window(
    _window: &Window,
    _geom: DisplayNotchGeometry,
    _canvas_w: f64,
    _canvas_h: f64,
) {
}

#[cfg(not(target_os = "macos"))]
pub fn set_window_ignores_mouse_events(_window: &Window, _ignore: bool) {}

#[cfg(not(target_os = "macos"))]
pub fn sample_island_pointer(_window: &Window) -> Option<IslandPointerState> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn hide_main_window(window: &Window) {
    window.minimize_window();
}

#[cfg(not(target_os = "macos"))]
pub fn show_main_window(window: &Window) {
    window.activate_window();
}

#[cfg(not(target_os = "macos"))]
pub fn perform_window_drag(window: &Window) {
    window.start_window_move();
}

#[cfg(not(target_os = "macos"))]
pub fn trigger_haptic_alignment() {}

#[cfg(not(target_os = "macos"))]
pub fn clipboard_change_count() -> Option<isize> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn read_system_clipboard() -> SystemClipboardSnapshot {
    SystemClipboardSnapshot::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disambiguates_duplicate_and_blank_display_names() {
        let names = vec![
            "Color LCD".to_string(),
            "IP2407SG".to_string(),
            "IP2407SG".to_string(),
            "  ".to_string(),
        ];
        assert_eq!(
            disambiguate_display_names(&names),
            vec![
                "Color LCD".to_string(),
                "IP2407SG".to_string(),
                "IP2407SG (2)".to_string(),
                "Display".to_string(),
            ]
        );
    }
}
