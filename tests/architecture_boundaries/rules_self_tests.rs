//! Tests for rule matching and cycle detection, on hand-built references.

use std::collections::BTreeSet;

use crate::graph::cycles;
use crate::rules::{RULES, in_scope, rule};
use crate::scanner::{Reference, ReferenceKind};

fn reference(from_file: &str, to_path: &str) -> Reference {
    Reference {
        from_file: from_file.to_owned(),
        from_module: "crate::sample".to_owned(),
        to_path: to_path.to_owned(),
        kind: ReferenceKind::Use,
        line: 1,
    }
}

fn target(rule_id: &str, from_file: &str, to_path: &str) -> Option<String> {
    rule(rule_id).violation_target(&reference(from_file, to_path))
}

#[test]
fn allow_list_accepts_listed_modules_and_their_children() {
    assert_eq!(
        target(
            "R13",
            "src/tui/app.rs",
            "crate::ipc::protocol::ServerMessage"
        ),
        None
    );
    assert_eq!(
        target("R13", "src/tui/app.rs", "crate::tui::model::TuiModel"),
        None
    );
}

#[test]
fn tui_must_not_import_the_config_writers() {
    assert_eq!(
        target(
            "R13b",
            "src/tui/gateway/theme_persistence.rs",
            "crate::config::store::edit_config_file"
        ),
        Some("crate::config::store".to_owned())
    );
    assert_eq!(
        target(
            "R13b",
            "src/tui/gateway/theme_persistence.rs",
            "crate::config::writer::write_atomic"
        ),
        Some("crate::config::writer".to_owned())
    );
    assert_eq!(
        target(
            "R13b",
            "src/tui/theme/mod.rs",
            "crate::config::model::CustomThemeConfig"
        ),
        None
    );
}

#[test]
fn allow_list_miss_is_filed_under_the_module_and_child() {
    assert_eq!(
        target("R13", "src/tui/app.rs", "crate::ipc::session::BroadcastHub"),
        Some("crate::ipc::session".to_owned())
    );
    assert_eq!(
        target("R13", "src/tui/app.rs", "crate::obs::state::ObsSnapshot"),
        Some("crate::obs::state".to_owned())
    );
}

#[test]
fn allow_list_ignores_dependencies() {
    assert_eq!(
        target("R7", "src/ipc/codec.rs", "tokio::io::AsyncReadExt"),
        None
    );
}

#[test]
fn denied_path_is_filed_under_the_denied_entry() {
    assert_eq!(
        target("R4", "src/domain/parser.rs", "tokio::sync::Mutex"),
        Some("tokio".to_owned())
    );
    assert_eq!(
        target("R22b", "src/runtime/logger.rs", "std::fs::OpenOptions::new"),
        Some("std::fs::OpenOptions".to_owned())
    );
}

#[test]
fn denied_prefix_respects_segment_boundaries() {
    assert_eq!(
        target("R22b", "src/runtime/logger.rs", "std::fs::read_to_string"),
        None
    );
    assert_eq!(
        target("R22b", "src/runtime/logger.rs", "std::fs::write_all"),
        None
    );
}

#[test]
fn exempt_files_are_skipped() {
    assert_eq!(
        target("R22b", "src/support/fs/atomic.rs", "std::fs::write"),
        None
    );
    assert_eq!(
        target(
            "R20b",
            "src/server/daemon.rs",
            "crate::obs::client::ObsClient"
        ),
        None
    );
    assert_eq!(
        target("R18e", "src/tui/mod.rs", "crate::tui::app::run"),
        None
    );
}

#[test]
fn file_scope_does_not_match_a_longer_sibling_name() {
    assert!(in_scope("src/tui/app.rs", "src/tui/app.rs"));
    assert!(!in_scope("src/tui/appearance.rs", "src/tui/app.rs"));
    assert!(in_scope("src/tui/app/frame.rs", "src/tui/app/"));
    assert!(!in_scope("src/tui/appearance.rs", "src/tui/app/"));
}

#[test]
fn rule_ids_are_unique() {
    let mut ids = BTreeSet::new();
    for rule in RULES {
        assert!(ids.insert(rule.id), "duplicate rule id {}", rule.id);
    }
}

fn edges(pairs: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    pairs
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

fn cycle(members: &[&str]) -> BTreeSet<String> {
    members.iter().map(|m| (*m).to_owned()).collect()
}

#[test]
fn acyclic_graph_has_no_cycles() {
    assert!(cycles(&edges(&[("a", "b"), ("b", "c"), ("a", "c")])).is_empty());
}

#[test]
fn every_strongly_connected_component_is_reported() {
    let found = cycles(&edges(&[
        ("a", "b"),
        ("b", "a"),
        ("b", "c"),
        ("c", "d"),
        ("d", "e"),
        ("e", "c"),
    ]));
    assert_eq!(
        found,
        BTreeSet::from([cycle(&["a", "b"]), cycle(&["c", "d", "e"])])
    );
}
