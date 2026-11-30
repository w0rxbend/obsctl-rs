//! The scanner's own tests. Each case is a blind spot of the text-matching
//! guards this target replaced.

use crate::rules::rule;
use crate::scanner::{ExternRoots, Reference, SourceFile, module_path, scan_sources};

fn source(label: &str, module: &str, text: &str) -> SourceFile {
    SourceFile {
        label: label.to_owned(),
        module: module_path(module),
        text: text.to_owned(),
    }
}

fn scan(sources: impl IntoIterator<Item = SourceFile>) -> Vec<Reference> {
    scan_sources(sources, &ExternRoots::new(["tokio", "serde-json"]))
}

fn scan_one(module: &str, text: &str) -> Vec<Reference> {
    scan([source("src/sample.rs", module, text)])
}

fn targets(module: &str, text: &str) -> Vec<String> {
    scan_one(module, text)
        .into_iter()
        .map(|reference| reference.to_path)
        .collect()
}

fn assert_finds(module: &str, text: &str, expected: &str) {
    let found = targets(module, text);
    assert!(
        found.iter().any(|path| path == expected),
        "expected `{expected}` in {found:?} for:\n{text}"
    );
}

fn assert_finds_nothing(module: &str, text: &str) {
    let found = targets(module, text);
    assert!(
        found.is_empty(),
        "expected no references, got {found:?} for:\n{text}"
    );
}

#[test]
fn grouped_sibling_import() {
    assert_finds(
        "crate::tui::app",
        "use crate::{config::Config, obs::client::ObsClient};",
        "crate::obs::client::ObsClient",
    );
}

#[test]
fn single_item_group() {
    assert_finds(
        "crate::tui::app",
        "use crate::obs::{client::ObsEvent};",
        "crate::obs::client::ObsEvent",
    );
}

#[test]
fn renamed_import_keeps_original_path() {
    assert_finds(
        "crate::tui::app",
        "use crate::obs::client::ObsClient as Client;",
        "crate::obs::client::ObsClient",
    );
}

#[test]
fn path_through_an_alias_resolves_to_the_original() {
    assert_finds(
        "crate::tui::app",
        "use crate::obs::client as c; fn f() { c::ObsClient::connect(); }",
        "crate::obs::client::ObsClient::connect",
    );
}

#[test]
fn path_through_an_imported_module_resolves() {
    assert_finds(
        "crate::tui::app",
        "use crate::obs; fn f() { obs::client::ObsClient::connect(); }",
        "crate::obs::client::ObsClient::connect",
    );
}

#[test]
fn super_super_resolves_against_the_file_module() {
    assert_finds(
        "crate::tui::widgets::audio",
        "use super::super::model::TuiModel;",
        "crate::tui::model::TuiModel",
    );
}

#[test]
fn self_in_a_group_names_the_prefix() {
    assert_finds(
        "crate::tui::app",
        "use crate::obs::client::{self, ObsEvent};",
        "crate::obs::client",
    );
}

#[test]
fn inline_path_in_an_expression() {
    assert_finds(
        "crate::tui::app",
        "fn f() { crate::obs::client::ObsClient::connect(); }",
        "crate::obs::client::ObsClient::connect",
    );
}

#[test]
fn inline_path_in_a_type() {
    assert_finds(
        "crate::tui::app",
        "struct Holder { client: crate::obs::client::ObsClient }",
        "crate::obs::client::ObsClient",
    );
}

#[test]
fn inline_path_inside_a_macro_call() {
    assert_finds(
        "crate::tui::app",
        "fn f() { assert!(crate::obs::client::ready()); }",
        "crate::obs::client::ready",
    );
}

#[test]
fn package_name_is_the_crate() {
    assert_finds(
        "crate::tui::app",
        "use obsctl_rs::obs::client::ObsEvent;",
        "crate::obs::client::ObsEvent",
    );
}

#[test]
fn bare_child_module_path_resolves_in_the_declaring_module() {
    assert_finds(
        "crate",
        "mod obs; use obs::client::ObsEvent;",
        "crate::obs::client::ObsEvent",
    );
}

#[test]
fn import_inside_a_function_body() {
    assert_finds(
        "crate::tui::app",
        "fn f() { use crate::obs::client::ObsClient; }",
        "crate::obs::client::ObsClient",
    );
}

#[test]
fn cfg_test_inline_module_is_ignored() {
    assert_finds_nothing(
        "crate::config::loader",
        "#[cfg(test)] mod loader_tests { use crate::obs::client::ObsClient; }",
    );
}

#[test]
fn cfg_test_function_is_ignored() {
    assert_finds_nothing(
        "crate::tui::app",
        "#[cfg(test)] fn helper() { crate::obs::client::ObsClient::connect(); }",
    );
}

#[test]
fn cfg_test_method_is_ignored() {
    assert_finds_nothing(
        "crate::tui::app",
        "impl App { #[cfg(test)] fn helper() { crate::obs::client::ObsClient::connect(); } }",
    );
}

#[test]
fn cfg_all_test_is_ignored_but_cfg_any_test_is_scanned() {
    assert_finds_nothing(
        "crate::tui::app",
        "#[cfg(all(test, unix))] use crate::obs::client::ObsClient;",
    );
    assert_finds(
        "crate::tui::app",
        r#"#[cfg(any(test, feature = "x"))] use crate::obs::client::ObsClient;"#,
        "crate::obs::client::ObsClient",
    );
}

#[test]
fn cfg_test_child_file_is_ignored() {
    let references = scan([
        source("src/sample.rs", "crate::sample", "#[cfg(test)] mod tests;"),
        source(
            "src/sample/tests.rs",
            "crate::sample::tests",
            "use crate::obs::client::ObsClient;",
        ),
    ]);
    assert!(references.is_empty(), "got {references:?}");
}

#[test]
fn import_text_inside_a_string_literal_is_ignored() {
    assert_finds_nothing(
        "crate::tui::app",
        r#"const SAMPLE: &str = "use crate::obs::client::ObsClient;";"#,
    );
}

#[test]
fn dependency_paths_resolve_to_the_dependency() {
    assert_finds(
        "crate::tui::app",
        "use tokio::sync::Mutex;",
        "tokio::sync::Mutex",
    );
    assert_finds(
        "crate::tui::app",
        "fn f() { serde_json::to_string(&1); }",
        "serde_json::to_string",
    );
}

#[test]
fn path_through_an_imported_std_module_resolves() {
    assert_finds(
        "crate::config::writer",
        "use std::fs; fn f() { fs::write(\"a\", \"b\"); }",
        "std::fs::write",
    );
}

#[test]
fn self_binding_of_a_dependency_resolves() {
    assert_finds(
        "crate::tui::app",
        "use tokio; fn f() { tokio::spawn(work()); }",
        "tokio::spawn",
    );
}

#[test]
fn local_names_and_unknown_crates_are_dropped() {
    assert_finds_nothing(
        "crate::tui::app",
        "use unlisted::Thing; fn f() { Self::new(); Mode::Normal; }",
    );
}

#[test]
fn manifest_dependencies_become_extern_roots() {
    let manifest = "[package]\nname = \"x\"\n\n[dependencies]\ntokio-tungstenite = \"0.24\"\n# note = 1\nserde = { version = \"1\" }\n\n[dev-dependencies]\ntempfile = \"3\"\n";
    let roots = ExternRoots::from_manifest(manifest);
    let references = scan_sources(
        [source(
            "src/sample.rs",
            "crate::sample",
            "use tokio_tungstenite::connect; use serde::Serialize; use tempfile::TempDir; use std::fs;",
        )],
        &roots,
    );
    let found: Vec<&str> = references.iter().map(|r| r.to_path.as_str()).collect();
    assert_eq!(
        found,
        ["tokio_tungstenite::connect", "serde::Serialize", "std::fs"]
    );
}

#[test]
fn reference_records_file_module_kind_and_line() {
    let references = scan_one("crate::tui::app", "\n\nuse crate::obs::state::ObsSnapshot;");
    let [reference] = references.as_slice() else {
        panic!("expected one reference, got {references:?}");
    };
    assert_eq!(reference.from_file, "src/sample.rs");
    assert_eq!(reference.from_module, "crate::tui::app");
    assert_eq!(reference.line, 3);
    assert_eq!(reference.kind, crate::scanner::ReferenceKind::Use);
}

/// Ported from the text-matching guard: every spelling must trip the rule.
/// Bare `obs::...` spellings resolve because the crate root declares `mod obs`.
#[test]
fn thin_client_guard_catches_grouped_obs_client_imports() {
    let imports = [
        "use crate::obs::client::ObsClient;",
        "use crate::obs::{client::ObsEvent};",
        "use crate::{config::Config, obs::client::ObsClient};",
        "use obsctl_rs::obs::client::ObsEvent;",
        "use obsctl_rs::{ipc::protocol::ServerMessage, obs::{client::ObsClient}};",
        "use obs::client::ObsEvent;",
        "use obs::{client::ObsEvent};",
    ];
    for import in imports {
        assert_rule_trips("R13", "src/tui/sample.rs", import);
    }
}

#[test]
fn import_matchers_catch_direct_and_grouped_boundary_violations() {
    let obs_imports = [
        "use crate::obs::client::ObsEvent;",
        "use crate::obs::{client::ObsEvent};",
        "use crate::{config::Config, obs::client::ObsEvent};",
        "use obsctl_rs::obs::client::ObsClient;",
        "use obsctl_rs::{config::Config, obs::{client::ObsEvent}};",
        "use obs::client::ObsEvent;",
        "use obs::{client::ObsEvent};",
    ];
    for import in obs_imports {
        assert_rule_trips("R7", "src/ipc/sample.rs", import);
    }

    let ipc_imports = [
        "use crate::ipc::protocol::ObsEventPayload;",
        "use crate::ipc::{protocol::ObsEventPayload};",
        "use crate::{domain::result::Result, ipc::protocol::ServerMessage};",
        "use obsctl_rs::ipc::protocol::ObsEventPayload;",
        "use obsctl_rs::{domain::result::Result, ipc::{protocol::ServerMessage}};",
        "use ipc::protocol::ObsEventPayload;",
        "use ipc::{protocol::ServerMessage};",
    ];
    for import in ipc_imports {
        assert_rule_trips("R4", "src/domain/sample.rs", import);
    }
    assert_rule_trips(
        "R4",
        "src/domain/sample.rs",
        "use crate::error::ObsctlError;",
    );
    assert_rule_trips("R7", "src/ipc/sample.rs", "use crate::error::ObsctlError;");
    assert_rule_trips("R8", "src/obs/sample.rs", "use crate::error::ObsctlError;");
}

fn assert_rule_trips(rule_id: &str, label: &str, import: &str) {
    let text = format!("mod obs; mod ipc; {import}");
    let references = scan([source(label, "crate", &text)]);
    assert!(
        references
            .iter()
            .any(|r| rule(rule_id).violation_target(r).is_some()),
        "rule `{rule_id}` should catch: {import}"
    );
}
