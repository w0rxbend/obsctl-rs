//! Which panel has focus, which view is showing, and the cursor in each panel.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusPanel {
    #[default]
    Scenes,
    Audio,
    Profiles,
    Collections,
}

impl FocusPanel {
    pub const ALL: [Self; 4] = [Self::Scenes, Self::Audio, Self::Profiles, Self::Collections];

    /// Panels are arranged as a 2x2 grid:
    /// ```text
    /// Scenes    Audio
    /// Profiles  Collections
    /// ```
    /// These map Ctrl+arrow / Ctrl+hjkl navigation across that grid; moving
    /// past an edge is a no-op (stays on the current panel).
    pub fn left(self) -> Self {
        match self {
            Self::Audio => Self::Scenes,
            Self::Collections => Self::Profiles,
            other => other,
        }
    }

    pub fn right(self) -> Self {
        match self {
            Self::Scenes => Self::Audio,
            Self::Profiles => Self::Collections,
            other => other,
        }
    }

    pub fn up(self) -> Self {
        match self {
            Self::Profiles => Self::Scenes,
            Self::Collections => Self::Audio,
            other => other,
        }
    }

    pub fn down(self) -> Self {
        match self {
            Self::Scenes => Self::Profiles,
            Self::Audio => Self::Collections,
            other => other,
        }
    }

    /// Reading order of the 2x2 grid, used by Tab / Shift-Tab. Unlike the
    /// spatial moves above this one wraps, so repeated Tab visits every
    /// panel and comes back around.
    pub const CYCLE: [Self; 4] = Self::ALL;

    pub(super) fn cycle_index(self) -> usize {
        Self::CYCLE.iter().position(|p| *p == self).unwrap_or(0)
    }

    pub fn next(self) -> Self {
        Self::CYCLE[(self.cycle_index() + 1) % Self::CYCLE.len()]
    }

    pub fn prev(self) -> Self {
        Self::CYCLE[(self.cycle_index() + Self::CYCLE.len() - 1) % Self::CYCLE.len()]
    }
}

/// Top-level screen the TUI is showing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Main,
    Settings,
}

/// One cursor per panel, addressed by [`FocusPanel`] so the four indices
/// cannot drift apart or be matched against the wrong panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelCursors([usize; 4]);

impl std::ops::Index<FocusPanel> for PanelCursors {
    type Output = usize;

    fn index(&self, panel: FocusPanel) -> &usize {
        &self.0[panel as usize]
    }
}

impl std::ops::IndexMut<FocusPanel> for PanelCursors {
    fn index_mut(&mut self, panel: FocusPanel) -> &mut usize {
        &mut self.0[panel as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_panel_grid_navigation_moves_across_rows_and_columns() {
        assert_eq!(FocusPanel::Scenes.right(), FocusPanel::Audio);
        assert_eq!(FocusPanel::Audio.left(), FocusPanel::Scenes);
        assert_eq!(FocusPanel::Profiles.right(), FocusPanel::Collections);
        assert_eq!(FocusPanel::Collections.left(), FocusPanel::Profiles);
        assert_eq!(FocusPanel::Scenes.down(), FocusPanel::Profiles);
        assert_eq!(FocusPanel::Profiles.up(), FocusPanel::Scenes);
        assert_eq!(FocusPanel::Audio.down(), FocusPanel::Collections);
        assert_eq!(FocusPanel::Collections.up(), FocusPanel::Audio);
    }

    #[test]
    fn focus_panel_cycling_wraps_in_both_directions() {
        assert_eq!(FocusPanel::Scenes.next(), FocusPanel::Audio);
        assert_eq!(FocusPanel::Collections.next(), FocusPanel::Scenes);
        assert_eq!(FocusPanel::Scenes.prev(), FocusPanel::Collections);
        assert_eq!(FocusPanel::Audio.prev(), FocusPanel::Scenes);
        // Four Tabs from anywhere return to where they started.
        let mut panel = FocusPanel::Profiles;
        for _ in 0..FocusPanel::CYCLE.len() {
            panel = panel.next();
        }
        assert_eq!(panel, FocusPanel::Profiles);
    }

    #[test]
    fn focus_panel_grid_navigation_is_a_no_op_past_an_edge() {
        assert_eq!(FocusPanel::Scenes.left(), FocusPanel::Scenes);
        assert_eq!(FocusPanel::Scenes.up(), FocusPanel::Scenes);
        assert_eq!(FocusPanel::Audio.right(), FocusPanel::Audio);
        assert_eq!(FocusPanel::Audio.up(), FocusPanel::Audio);
        assert_eq!(FocusPanel::Profiles.left(), FocusPanel::Profiles);
        assert_eq!(FocusPanel::Profiles.down(), FocusPanel::Profiles);
        assert_eq!(FocusPanel::Collections.right(), FocusPanel::Collections);
        assert_eq!(FocusPanel::Collections.down(), FocusPanel::Collections);
    }
}
