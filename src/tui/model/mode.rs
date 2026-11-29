//! Which part of the TUI owns the keyboard, and which screen is drawn.
//!
//! Both answers come from the same five fields (`view`, the scene-profile
//! editor, the palette, the pending key sequence, the daemon link) and agree
//! on what is visible: keys go only to something that is on screen. In
//! particular the disconnected page draws neither the palette nor the
//! which-key popup, so neither takes keys there (L01-17).

/// Who answers the next key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyMode {
    Palette,
    /// The scene-profile editor. It comes before the key sequence: its naming
    /// stage has to swallow `Space`, which is the leader key, so a pending
    /// machine in front would turn a name with a space into a leader sequence.
    SceneProfile,
    /// A half-typed `g…` or `<leader>…` sequence, resolved before the
    /// per-screen bindings so every screen shares one pending machine.
    KeySequence,
    Settings,
    /// The "daemon not reachable" page: retry and quit only.
    Disconnected,
    Dashboard,
}

/// Which page is drawn. The scene-profile editor, the palette and the
/// which-key popup are overlays on top of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Settings,
    Disconnected,
    Dashboard,
}

/// The fields both precedences read, copied out of the model.
#[derive(Debug, Clone, Copy)]
pub struct ModeInputs {
    pub palette_open: bool,
    pub editor_open: bool,
    pub sequence_pending: bool,
    /// The settings view (theme picker) is up.
    pub settings_open: bool,
    pub daemon_connected: bool,
}

impl KeyMode {
    /// Keyboard precedence: palette > editor > disconnected page > key
    /// sequence > settings > dashboard, where the palette and the key
    /// sequence count only on a page that draws them.
    pub fn of(inputs: ModeInputs) -> Self {
        let disconnected_page = Screen::of(inputs) == Screen::Disconnected;
        if inputs.palette_open && !disconnected_page {
            Self::Palette
        } else if inputs.editor_open {
            // Drawn over every page, the disconnected one included.
            Self::SceneProfile
        } else if disconnected_page {
            Self::Disconnected
        } else if inputs.sequence_pending {
            Self::KeySequence
        } else if inputs.settings_open {
            Self::Settings
        } else {
            Self::Dashboard
        }
    }
}

impl Screen {
    /// Render precedence: settings > disconnected > dashboard.
    pub fn of(inputs: ModeInputs) -> Self {
        if inputs.settings_open {
            Self::Settings
        } else if !inputs.daemon_connected {
            Self::Disconnected
        } else {
            Self::Dashboard
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::model::{Pending, TuiModel, View};

    fn connected() -> TuiModel {
        let mut model = TuiModel::default();
        model.daemon_link.mark_connected();
        model
    }

    #[test]
    fn keys_follow_palette_then_editor_then_sequence_then_settings() {
        let mut model = connected();
        assert_eq!(model.key_mode(), KeyMode::Dashboard);
        model.view = View::Settings;
        assert_eq!(model.key_mode(), KeyMode::Settings);
        model.pending = Pending::Leader;
        assert_eq!(model.key_mode(), KeyMode::KeySequence);
        model.open_scene_profiles();
        assert_eq!(model.key_mode(), KeyMode::SceneProfile);
        model.command_palette.active = true;
        assert_eq!(model.key_mode(), KeyMode::Palette);
    }

    #[test]
    fn the_screen_is_settings_then_disconnected_then_dashboard() {
        let mut model = connected();
        assert_eq!(model.screen(), Screen::Dashboard);
        model.daemon_link.mark_disconnected();
        assert_eq!(model.screen(), Screen::Disconnected);
        model.view = View::Settings;
        assert_eq!(model.screen(), Screen::Settings);
    }

    /// With the daemon gone, the disconnected page owns the keyboard even
    /// when a palette or leader sequence was left open (L01-17).
    #[test]
    fn the_disconnected_page_takes_keys_over_a_hidden_palette_or_sequence() {
        let mut model = TuiModel::default();
        assert_eq!(model.screen(), Screen::Disconnected);
        assert_eq!(model.key_mode(), KeyMode::Disconnected);

        model.command_palette.active = true;
        assert_eq!(model.key_mode(), KeyMode::Disconnected);

        model.command_palette.active = false;
        model.pending = Pending::Leader;
        assert_eq!(model.key_mode(), KeyMode::Disconnected);
    }
}
