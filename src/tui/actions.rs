//! Compatibility path: action handling lives in [`crate::tui::update`].

pub(super) use crate::tui::update::{ActionCtx, ActionOutcome, handle_action};
