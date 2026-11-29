//! Key-sequence state: a pending prefix (`g`, `<leader>`) and its count cap.

/// Upper bound on a typed count prefix (`42j`). Vim has no limit; this one
/// exists so a leaned-on digit key can't grow an unbounded number.
pub const MAX_COUNT: u32 = 999;

/// A partially-typed key sequence. Anything other than [`Pending::None`]
/// makes the which-key overlay visible and routes the next keypress through
/// `keymap::resolve` instead of the normal bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pending {
    #[default]
    None,
    /// `g` typed — waiting for the second key of a `g`-motion.
    G,
    /// `<leader>` typed — the which-key root menu is up.
    Leader,
    /// `<leader><group>` typed — a which-key subgroup is up.
    LeaderGroup(char),
}

impl Pending {
    pub fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }
}
