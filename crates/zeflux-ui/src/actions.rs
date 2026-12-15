use gpui::{actions, App, KeyBinding};

pub const SHELL_KEY_CONTEXT: &str = "ZefluxShell";
pub const SEARCH_KEY_CONTEXT: &str = "ZefluxSearch";

actions!(
    zeflux,
    [
        TogglePlayPause,
        MorphPlaybackMode,
        CycleVisualizer,
        ToggleAtmosphere,
        ToggleInspector,
        TogglePip,
        ToggleDynamicIsland,
        ToggleCommandPalette,
        OpenSettings,
        FocusSearch,
        ToggleRail,
        ToggleFullscreen,
        SeekBackward,
        SeekForward,
        VolumeUp,
        VolumeDown,
        ToggleMute,
        CycleRepeatMode,
        ToggleShuffle,
        DismissModal,
        UndoSponsorSkip,
        NavWatch,
        NavListen,
        NavStage,
        NavLibrary,
        VizOrb,
        VizSilk,
        VizAurora,
        VizPulse,
        VizLyrics,
        QuitApp,
    ]
);

/// Register global Zeflux keyboard shortcuts on the GPUI `App`.
pub fn register_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", QuitApp, None),
        KeyBinding::new("cmd-k", ToggleCommandPalette, None),
        KeyBinding::new("cmd-shift-i", ToggleDynamicIsland, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("escape", DismissModal, None),
        KeyBinding::new("/", FocusSearch, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("space", TogglePlayPause, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("m", MorphPlaybackMode, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("v", CycleVisualizer, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("l", ToggleAtmosphere, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("i", ToggleInspector, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("p", TogglePip, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("f", ToggleFullscreen, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("z", UndoSponsorSkip, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("left", SeekBackward, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("right", SeekForward, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("up", VolumeUp, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("down", VolumeDown, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("shift-m", ToggleMute, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("r", CycleRepeatMode, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("s", ToggleShuffle, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-\\", ToggleRail, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-1", NavWatch, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-2", NavListen, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-3", NavStage, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("cmd-4", NavLibrary, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("1", VizOrb, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("2", VizSilk, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("3", VizAurora, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("4", VizPulse, Some(SHELL_KEY_CONTEXT)),
        KeyBinding::new("5", VizLyrics, Some(SHELL_KEY_CONTEXT)),
    ]);
}
