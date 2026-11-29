//! The ratchet: boundary violations that exist today, each with the plan task
//! that removes it. This list may only shrink. A PR that fixes a violation
//! deletes its row; a PR that adds a violation is rejected. A pure file move
//! re-keys its rows in the same commit and keeps the original task id.

/// (rule id, source file, violation target, fixing task)
pub const KNOWN_VIOLATIONS: &[(&str, &str, &str, &str)] = &[];
