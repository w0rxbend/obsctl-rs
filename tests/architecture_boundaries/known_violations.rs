//! The ratchet: boundary violations that exist today, each with the plan task
//! that removes it. This list may only shrink. A PR that fixes a violation
//! deletes its row; a PR that adds a violation is rejected. A pure file move
//! re-keys its rows in the same commit and keeps the original task id.

/// (rule id, source file, violation target, fixing task)
pub const KNOWN_VIOLATIONS: &[(&str, &str, &str, &str)] = &[
    (
        "R13",
        "src/tui/event_applier.rs",
        "crate::obs::state",
        "T-403",
    ),
    (
        "R13",
        "src/tui/model/metrics.rs",
        "crate::obs::state",
        "T-403",
    ),
    ("R13", "src/tui/model/mod.rs", "crate::obs::state", "T-403"),
    (
        "R13",
        "src/tui/model/obs_mirror.rs",
        "crate::obs::state",
        "T-403",
    ),
    (
        "R13",
        "src/tui/model/scene_profile/catalog.rs",
        "crate::obs::state",
        "T-403",
    ),
    (
        "R13",
        "src/tui/model/scene_profile/rows.rs",
        "crate::obs::state",
        "T-403",
    ),
    (
        "R13",
        "src/tui/widgets/audio.rs",
        "crate::obs::state",
        "T-403",
    ),
    (
        "R13",
        "src/tui/model/resource_index.rs",
        "crate::obs::state",
        "T-403",
    ),
    (
        "R13",
        "src/tui/widgets/scenes.rs",
        "crate::obs::state",
        "T-403",
    ),
    (
        "R17",
        "src/tui/widgets/chrome/frame.rs",
        "crate::tui::model",
        "T-341",
    ),
    (
        "R17",
        "src/tui/widgets/chrome/glyph.rs",
        "crate::tui::model",
        "T-341",
    ),
    (
        "R17",
        "src/tui/widgets/chrome/label.rs",
        "crate::tui::model",
        "T-341",
    ),
    (
        "R17",
        "src/tui/widgets/chrome/meter.rs",
        "crate::tui::model",
        "T-341",
    ),
    (
        "R22b",
        "src/runtime/logger.rs",
        "std::fs::OpenOptions",
        "T-353",
    ),
];
