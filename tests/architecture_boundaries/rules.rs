//! Module boundaries that production code under `src/` must respect.

use crate::scanner::Reference;

pub struct Rule {
    pub id: &'static str,
    /// Source files the rule covers, as path prefixes under the manifest dir.
    pub scopes: &'static [&'static str],
    /// Module paths those files must not reference, including anything inside them.
    pub denied: &'static [&'static str],
    pub reason: &'static str,
}

impl Rule {
    pub fn is_violated_by(&self, reference: &Reference) -> bool {
        self.scopes
            .iter()
            .any(|scope| reference.from_file.starts_with(scope))
            && self.denied.iter().any(|path| reference.targets(path))
    }
}

pub const RULES: &[Rule] = &[
    Rule {
        id: "thin-clients",
        scopes: &["src/cli/", "src/tui/"],
        denied: &["crate::obs::client"],
        reason: "the CLI and TUI are IPC clients; only `obsctl server` talks to OBS",
    },
    Rule {
        id: "ipc-contract",
        scopes: &["src/ipc/"],
        denied: &["crate::obs"],
        reason: "the public IPC contract must not depend on OBS modules",
    },
    Rule {
        id: "pure-domain",
        scopes: &["src/domain/"],
        denied: &["crate::ipc::protocol", "crate::obs::client"],
        reason: "domain logic must not depend on IPC wire types or the OBS client",
    },
];

pub fn rule(id: &str) -> &'static Rule {
    RULES
        .iter()
        .find(|rule| rule.id == id)
        .unwrap_or_else(|| panic!("no boundary rule `{id}`"))
}
