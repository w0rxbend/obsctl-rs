//! What a key, a click or a palette command asks the TUI to do. Input and
//! mouse handling produce these; `actions` applies them to the model.

use crate::tui::model::{FocusPanel, Pending};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiAction {
    Quit,
    /// `prefix: None` uses the configured `ui.command_palette_prefix`;
    /// `seed` is inserted after it (e.g. `"scene "` for `<leader>fs`).
    OpenPalette {
        prefix: Option<char>,
        seed: &'static str,
    },
    ClosePalette,
    PaletteChar(char),
    PaletteBackspace,
    /// Ctrl-U — wipe everything after the prefix, like vim's command line.
    PaletteClear,
    /// Ctrl-W — delete the word before the cursor.
    PaletteDeleteWord,
    PaletteSubmit,
    ReloadConfig,
    DumpConfig,
    ValidateConfig,
    ObsStatus,
    ServerStatus,
    ToggleStream,
    ToggleRecord,
    /// Reconnect the daemon's OBS WebSocket.
    ReconnectObs,
    /// Reconnect this TUI to the daemon.
    RetryConnect,
    // Panel focus
    FocusScenes,
    FocusAudio,
    FocusProfiles,
    FocusCollections,
    // Cross-panel navigation (Ctrl+arrows / Ctrl+hjkl), spatial across the
    // Scenes/Audio/Profiles/Collections 2x2 grid.
    FocusPaneLeft,
    FocusPaneRight,
    FocusPaneUp,
    FocusPaneDown,
    /// Tab / Shift-Tab — cycle panels in reading order.
    FocusPaneNext,
    FocusPanePrev,
    // Vertical navigation. The `usize` is the typed count prefix (1 by
    // default). What these move depends on the screen that is up — the
    // focused panel's list on the dashboard, the theme cursor in the settings
    // view — and that choice is made once, in `TuiModel::nav_up` and friends.
    NavUp(usize),
    NavDown(usize),
    NavTop,
    NavBottom,
    NavHalfPageUp,
    NavHalfPageDown,
    /// Enter — act on the focused row of the focused panel.
    Activate,
    /// Mouse: focus `panel` and move its cursor to `index`.
    SelectIndex(FocusPanel, usize),
    /// Mouse: [`SelectIndex`](TuiAction::SelectIndex) followed by an activate.
    ActivateIndex(FocusPanel, usize),
    // Audio actions
    ToggleMute,
    VolumeDown(usize),
    VolumeUp(usize),
    // Logs
    LogScrollUp(usize),
    LogScrollDown(usize),
    // Palette completion
    CompleteNext,
    CompletePrev,
    // Settings view
    OpenSettings,
    CloseSettings,
    /// Mouse: move the theme cursor straight to `index` and preview it.
    SettingsSelect(usize),
    ApplySettingsTheme,
    // Appearance toggles (`<leader>ui` / `<leader>ua`)
    ToggleIcons,
    ToggleAdvancedUi,
    // Scene-profile editor (`<leader>P`). A scene profile is a named set of
    // scene-visibility choices — nothing to do with an OBS profile, which is
    // what the Profiles panel and `FocusProfiles` above are about.
    OpenSceneProfiles,
    /// `P` on the dashboard (and `<leader>N`): switch to the next scene
    /// profile the config defines, passing through "no profile at all"
    /// between the last one and the first.
    SceneProfileCycleNext,
    CloseSceneProfiles,
    /// Everything the editor answers while it is open — see
    /// [`SceneProfileAction`].
    SceneProfile(SceneProfileAction),

    // Pending-key (vim sequence) bookkeeping
    SetPending(Pending),
    ClearPending,
    PushCount(u32),
}

/// What the scene-profile editor does with a key or a click. Every one of
/// these is only meaningful while the editor is open — that is, while
/// `TuiModel::scene_profile` is `Some` — which is why opening, closing and
/// cycling profiles stay on [`TuiAction`] itself: those three happen with no
/// editor on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SceneProfileAction {
    NavUp(usize),
    NavDown(usize),
    /// Mouse: move the editor's cursor to the row that was clicked.
    Select(usize),
    /// Enter on the picker: make a new scene profile, or edit the selected one.
    PickerConfirm,
    /// Switch to the selected scene profile and close the editor.
    Activate,
    /// Switch to no scene profile at all and close the editor.
    ClearActive,
    /// `d` on the picker: ask whether the selected profile should go. Sends
    /// nothing on its own — see [`SceneProfileAction::DeleteConfirm`].
    Delete,
    /// `y` (or `Enter`) on that question: send the delete.
    DeleteConfirm,
    /// `n`, `Esc`, or `q` on that question: leave the profile alone.
    DeleteCancel,
    ToggleHidden,
    BeginNaming,
    NameChar(char),
    NameBackspace,
    NameClear,
    NameDeleteWord,
    NameCommit,
    NameCancel,
    Save,
    /// Esc on the scene list: back to the picker, editor still open.
    Back,
}
