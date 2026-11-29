//! Module boundaries for production code under `src/`: the R1-R22 table from
//! `review/2026-11-28-deep-review/00-PLAN.md` section 2.2.
//!
//! Scopes and exemptions are paths under the manifest dir. One ending in `/`
//! covers a directory; any other names exactly one file. Rows for modules
//! that do not exist yet (`platform`, `snapshot`, `error`, `tui/update`, ...)
//! match no file until the module appears; they keep the target written down.

use crate::scanner::Reference;

pub struct Rule {
    pub id: &'static str,
    pub scopes: &'static [&'static str],
    pub exempt: &'static [&'static str],
    /// When set, `crate::` paths outside this list are violations.
    pub allowed: Option<&'static [&'static str]>,
    /// Paths that are violations whatever `allowed` says: crate modules or
    /// dependencies (`tokio`, `std::fs::write`).
    pub denied: &'static [&'static str],
    pub reason: &'static str,
}

impl Rule {
    /// What a violation is filed under in the ratchet: the denied path it hit,
    /// or for an allow-list miss the target cut to `crate::<module>::<child>`.
    pub fn violation_target(&self, reference: &Reference) -> Option<String> {
        if !self.covers(&reference.from_file) {
            return None;
        }
        let target = canonical_target(&reference.to_path);
        if let Some(denied) = self.denied.iter().find(|path| is_within(&target, path)) {
            return Some((*denied).to_owned());
        }
        let allowed = self.allowed?;
        let is_crate_path = is_within(&target, "crate");
        let is_allowed = allowed.iter().any(|path| is_within(&target, path));
        (is_crate_path && !is_allowed).then(|| module_key(&target))
    }

    fn covers(&self, file: &str) -> bool {
        self.scopes.iter().any(|scope| in_scope(file, scope))
            && !self.exempt.iter().any(|scope| in_scope(file, scope))
    }
}

/// `domain::errors` and `domain::result` are the crate's error kernel until
/// T-401 moves them to `crate::error`, so rules treat them as that module.
const ERROR_KERNEL_ALIASES: &[&str] = &["crate::domain::errors", "crate::domain::result"];
const ERROR_KERNEL: &str = "crate::error";

pub fn canonical_target(path: &str) -> String {
    ERROR_KERNEL_ALIASES
        .iter()
        .find_map(|alias| {
            path.strip_prefix(alias)
                .filter(|rest| rest.is_empty() || rest.starts_with("::"))
                .map(|rest| format!("{ERROR_KERNEL}{rest}"))
        })
        .unwrap_or_else(|| path.to_owned())
}

pub fn is_within(path: &str, ancestor: &str) -> bool {
    path.strip_prefix(ancestor)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

pub fn in_scope(file: &str, scope: &str) -> bool {
    if scope.ends_with('/') {
        file.starts_with(scope)
    } else {
        file == scope
    }
}

fn module_key(path: &str) -> String {
    path.split("::").take(3).collect::<Vec<_>>().join("::")
}

pub fn rule(id: &str) -> &'static Rule {
    RULES
        .iter()
        .find(|rule| rule.id == id)
        .unwrap_or_else(|| panic!("no boundary rule `{id}`"))
}

const fn allow_only(
    id: &'static str,
    scopes: &'static [&'static str],
    allowed: &'static [&'static str],
    reason: &'static str,
) -> Rule {
    Rule {
        id,
        scopes,
        exempt: &[],
        allowed: Some(allowed),
        denied: &[],
        reason,
    }
}

const fn deny(
    id: &'static str,
    scopes: &'static [&'static str],
    denied: &'static [&'static str],
    reason: &'static str,
) -> Rule {
    Rule {
        id,
        scopes,
        exempt: &[],
        allowed: None,
        denied,
        reason,
    }
}

const TUI_CONTROL: &[&str] = &[
    "crate::tui::update",
    "crate::tui::actions",
    "crate::tui::app",
    "crate::tui::input",
    "crate::tui::mouse",
    "crate::tui::gateway",
    "crate::tui::daemon",
    "crate::tui::session",
    "crate::tui::hitboxes",
];

const FS_MUTATION: &[&str] = &[
    "std::fs::write",
    "std::fs::remove_file",
    "std::fs::remove_dir",
    "std::fs::remove_dir_all",
    "std::fs::create_dir",
    "std::fs::create_dir_all",
    "std::fs::set_permissions",
    "std::fs::rename",
    "std::fs::copy",
    "std::fs::hard_link",
    "std::fs::OpenOptions",
    "std::fs::File::create",
];

pub const RULES: &[Rule] = &[
    allow_only(
        "R1",
        &["src/support/"],
        &["crate::support"],
        "support is the generic leaf",
    ),
    allow_only(
        "R2",
        &["src/platform/"],
        &["crate::platform", "crate::support"],
        "platform holds OS location policy and sits just above support",
    ),
    allow_only(
        "R3",
        &["src/error.rs", "src/error/"],
        &["crate::error"],
        "the error kernel imports nothing",
    ),
    Rule {
        denied: &[
            "tokio",
            "ratatui",
            "crossterm",
            "tokio_tungstenite",
            "serde_json",
        ],
        ..allow_only(
            "R4",
            &["src/domain/"],
            &[
                "crate::domain",
                "crate::error",
                "crate::support::validation",
            ],
            "domain logic is pure: no IO, runtime, terminal or wire format",
        )
    },
    allow_only(
        "R5",
        &["src/snapshot/"],
        &["crate::snapshot", "crate::domain"],
        "the published state language depends only on the domain",
    ),
    allow_only(
        "R6",
        &["src/localization.rs", "src/localization/"],
        &["crate::localization", "crate::support", "crate::platform"],
        "localization must not reach into config",
    ),
    allow_only(
        "R7",
        &["src/ipc/"],
        &[
            "crate::ipc",
            "crate::error",
            "crate::domain",
            "crate::support",
            "crate::platform",
            "crate::snapshot",
        ],
        "the public IPC contract must not depend on obs, server, config, tui, cli or service",
    ),
    allow_only(
        "R8",
        &["src/obs/"],
        &[
            "crate::obs",
            "crate::error",
            "crate::domain",
            "crate::support",
            "crate::snapshot::stats",
        ],
        "the OBS anti-corruption layer must not know config, ipc, server or clients",
    ),
    allow_only(
        "R9",
        &["src/config/"],
        &[
            "crate::config",
            "crate::error",
            "crate::domain",
            "crate::support",
            "crate::platform",
            "crate::localization",
        ],
        "config is a shared kernel and must not depend on ipc, server, obs or clients",
    ),
    allow_only(
        "R10",
        &["src/runtime/"],
        &["crate::runtime", "crate::support", "crate::platform"],
        "runtime plumbing must not depend on config",
    ),
    allow_only(
        "R11",
        &["src/service/"],
        &[
            "crate::service",
            "crate::error",
            "crate::support",
            "crate::platform",
        ],
        "service management depends only on kernel modules",
    ),
    deny(
        "R12",
        &["src/server/"],
        &["crate::tui", "crate::cli"],
        "the daemon must not depend on its clients",
    ),
    allow_only(
        "R13",
        &["src/tui/"],
        &[
            "crate::tui",
            "crate::error",
            "crate::domain",
            "crate::snapshot",
            "crate::ipc::protocol",
            "crate::ipc::unix_client",
            "crate::ipc::codec",
            "crate::config",
            "crate::localization",
            "crate::support",
            "crate::platform",
            "crate::service::hints",
        ],
        "the TUI is a thin IPC client: never obs, never server",
    ),
    deny(
        "R14",
        &["src/cli/"],
        &["crate::obs"],
        "only `obsctl server` talks to OBS",
    ),
    Rule {
        exempt: &["src/cli/router.rs", "src/cli/commands/"],
        ..deny(
            "R14b",
            &["src/cli/"],
            &[
                "crate::server",
                "crate::tui::app",
                "crate::service::installer",
            ],
            "only the composition root starts the daemon, the TUI or the installer",
        )
    },
    deny(
        "R15",
        &["src/tui/model.rs", "src/tui/model/"],
        &[
            "crate::tui::widgets",
            "crate::tui::input",
            "crate::tui::keymap",
            "crate::tui::mouse",
            "crate::tui::render",
            "crate::tui::update",
            "crate::tui::actions",
            "crate::tui::app",
            "crate::tui::gateway",
            "crate::tui::daemon",
            "crate::tui::session",
            "crate::tui::hitboxes",
            "crate::ipc::unix_client",
            "tokio",
            "crossterm",
        ],
        "the TUI model is state only: no views, input, IO or runtime",
    ),
    deny(
        "R16",
        &["src/tui/widgets/"],
        TUI_CONTROL,
        "widgets read the model; they do not drive control flow",
    ),
    deny(
        "R17",
        &[
            "src/tui/widgets/chrome.rs",
            "src/tui/widgets/chrome/",
            "src/tui/appearance.rs",
            "src/tui/color.rs",
        ],
        &["crate::tui::model"],
        "the presentation vocabulary stays model-free",
    ),
    deny(
        "R18a",
        &[
            "src/tui/action.rs",
            "src/tui/keymap.rs",
            "src/tui/input.rs",
            "src/tui/input/",
        ],
        &[
            "crate::tui::update",
            "crate::tui::gateway",
            "crate::tui::app",
        ],
        "input mapping produces actions; it does not run them",
    ),
    deny(
        "R18b",
        &["src/tui/update/"],
        &["crossterm", "ratatui::Frame"],
        "update logic is terminal-free",
    ),
    deny(
        "R18c",
        &["src/tui/gateway/"],
        &[
            "crate::tui::widgets",
            "crate::tui::input",
            "crate::tui::update",
            "crate::tui::app",
        ],
        "the daemon gateway does not know views or input",
    ),
    deny(
        "R18d",
        &["src/tui/palette/"],
        &["crate::tui::model"],
        "the palette grammar is pure",
    ),
    Rule {
        exempt: &["src/tui/mod.rs", "src/tui/app.rs", "src/tui/app/"],
        ..deny(
            "R18e",
            &["src/tui/"],
            &["crate::tui::app"],
            "only `tui/mod.rs` reaches the event loop",
        )
    },
    deny(
        "R19",
        &[
            "src/server/state/projection.rs",
            "src/server/state/reducer.rs",
            "src/server/state/refresh_model.rs",
            "src/server/state/metrics.rs",
        ],
        &["tokio", "crate::obs::client"],
        "state reduction is synchronous and transport-free",
    ),
    deny(
        "R20",
        &["src/server/"],
        &[
            "crate::obs::protocol",
            "crate::obs::validation",
            "crate::obs::responses",
        ],
        "obs-websocket keys are decoded inside the OBS adapter",
    ),
    Rule {
        exempt: &[
            "src/server/daemon.rs",
            "src/server/wiring.rs",
            "src/server/supervisor/",
            "src/server/commands/",
            "src/server/shared/obs_link.rs",
        ],
        ..deny(
            "R20b",
            &["src/server/"],
            &["crate::obs::client"],
            "only the supervisor, command handlers, wiring and the shared ObsLink hold the OBS client",
        )
    },
    Rule {
        exempt: &[
            "src/obs/client.rs",
            "src/obs/connection.rs",
            "src/obs/transport.rs",
        ],
        ..deny(
            "R22a",
            &["src/"],
            &["tokio_tungstenite"],
            "the WebSocket transport stays inside the OBS client",
        )
    },
    Rule {
        exempt: &[
            "src/support/fs.rs",
            "src/support/fs/",
            "src/ipc/socket_path.rs",
            "src/ipc/socket_path/",
            "src/config/writer.rs",
            "src/config/store.rs",
            "src/config/backup.rs",
        ],
        ..deny(
            "R22b",
            &["src/"],
            FS_MUTATION,
            "file mutation goes through the hardened helpers (atomic writes, permissions)",
        )
    },
];
