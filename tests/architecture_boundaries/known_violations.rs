//! The ratchet: boundary violations that exist today, each with the plan task
//! that removes it. This list may only shrink. A PR that fixes a violation
//! deletes its row; a PR that adds a violation is rejected. A pure file move
//! re-keys its rows in the same commit and keeps the original task id.

/// (rule id, source file, violation target, fixing task)
pub const KNOWN_VIOLATIONS: &[(&str, &str, &str, &str)] = &[
    ("R6", "src/localization.rs", "crate::config::paths", "T-202"),
    (
        "R7",
        "src/ipc/unix_server.rs",
        "crate::server::client_registry",
        "T-201",
    ),
    (
        "R8",
        "src/obs/connection.rs",
        "crate::config::model",
        "T-205",
    ),
    (
        "R8",
        "src/obs/connection.rs",
        "crate::config::schema",
        "T-205",
    ),
    (
        "R9",
        "src/config/loader.rs",
        "crate::ipc::socket_path",
        "T-203",
    ),
    (
        "R10",
        "src/runtime/reconnect_policy.rs",
        "crate::config::model",
        "T-207",
    ),
    (
        "R13",
        "src/tui/event_applier.rs",
        "crate::obs::state",
        "T-403",
    ),
    ("R13", "src/tui/model.rs", "crate::obs::state", "T-403"),
    (
        "R13",
        "src/tui/widgets/audio.rs",
        "crate::obs::state",
        "T-403",
    ),
    (
        "R13",
        "src/tui/widgets/connection.rs",
        "crate::service::systemd_user_service",
        "T-208",
    ),
    (
        "R13",
        "src/tui/widgets/logs.rs",
        "crate::obs::state",
        "T-403",
    ),
    (
        "R13",
        "src/tui/widgets/scenes.rs",
        "crate::obs::state",
        "T-403",
    ),
    ("R15", "src/tui/model.rs", "crate::tui::input", "T-321"),
    ("R15", "src/tui/model.rs", "crate::tui::keymap", "T-321"),
    ("R15", "src/tui/model.rs", "crate::tui::widgets", "T-321"),
    (
        "R17",
        "src/tui/widgets/chrome.rs",
        "crate::tui::model",
        "T-341",
    ),
    ("R18e", "src/tui/actions.rs", "crate::tui::app", "T-321"),
    (
        "R20",
        "src/server/command_executor.rs",
        "crate::obs::protocol",
        "T-314",
    ),
    (
        "R20",
        "src/server/command_executor.rs",
        "crate::obs::validation",
        "T-314",
    ),
    (
        "R20",
        "src/server/snapshot_refresh.rs",
        "crate::obs::protocol",
        "T-314",
    ),
    (
        "R20",
        "src/server/snapshot_refresh.rs",
        "crate::obs::validation",
        "T-314",
    ),
    (
        "R20b",
        "src/server/command_executor.rs",
        "crate::obs::client",
        "T-311",
    ),
    (
        "R20b",
        "src/server/obs_event_adapter.rs",
        "crate::obs::client",
        "T-312",
    ),
    (
        "R20b",
        "src/server/obs_supervisor.rs",
        "crate::obs::client",
        "T-309",
    ),
    (
        "R20b",
        "src/server/snapshot_refresh.rs",
        "crate::obs::client",
        "T-309",
    ),
    (
        "R20b",
        "src/server/state_store.rs",
        "crate::obs::client",
        "T-312",
    ),
    (
        "R20b",
        "src/server/stats_poller.rs",
        "crate::obs::client",
        "T-309",
    ),
    (
        "R22b",
        "src/runtime/logger.rs",
        "std::fs::OpenOptions",
        "T-353",
    ),
];

/// Cycles among top-level modules. T-209 empties this list.
pub const KNOWN_TOP_LEVEL_CYCLES: &[&[&str]] =
    &[&["config", "ipc", "localization", "obs", "runtime", "server"]];

/// Cycles among files under `src/tui/`. T-321 empties this list.
pub const KNOWN_TUI_FILE_CYCLES: &[&[&str]] = &[
    &["src/tui/actions.rs", "src/tui/app.rs"],
    &[
        "src/tui/completion.rs",
        "src/tui/input.rs",
        "src/tui/keymap.rs",
        "src/tui/model.rs",
        "src/tui/widgets/chrome.rs",
        "src/tui/widgets/logs.rs",
    ],
];
