//! Architecture guard: scans `src/`, checks every reference against the rule
//! table in `rules.rs`, and compares the result with the ratchet in
//! `known_violations.rs`. New violations fail; so do listed ones that are gone.

mod graph;
mod known_violations;
mod rules;
mod rules_self_tests;
mod scanner;
mod scanner_self_tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use graph::{Cycle, cycles, file_edges, top_level_edges};
use known_violations::{KNOWN_TOP_LEVEL_CYCLES, KNOWN_TUI_FILE_CYCLES, KNOWN_VIOLATIONS};
use rules::{RULES, rule};
use scanner::{CrateScan, Reference, ReferenceKind, scan_crate};

/// (rule id, source file, target): the key a violation is listed under.
type ViolationKey = (String, String, String);

fn production_scan() -> CrateScan {
    scan_crate(Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// Every violation, with the first reference that caused it.
fn violations(references: &[Reference]) -> BTreeMap<ViolationKey, &Reference> {
    let mut found = BTreeMap::new();
    for rule in RULES {
        for reference in references {
            if let Some(target) = rule.violation_target(reference) {
                let key = (rule.id.to_owned(), reference.from_file.clone(), target);
                found.entry(key).or_insert(reference);
            }
        }
    }
    found
}

#[test]
fn boundary_violations_match_the_ratchet() {
    let scan = production_scan();
    let found = violations(&scan.references);
    let known: BTreeSet<ViolationKey> = KNOWN_VIOLATIONS
        .iter()
        .map(|(id, file, target, _)| ((*id).to_owned(), (*file).to_owned(), (*target).to_owned()))
        .collect();

    let new: Vec<String> = found
        .iter()
        .filter(|(key, _)| !known.contains(*key))
        .map(|(key, reference)| describe_new(key, reference))
        .collect();
    let stale: Vec<String> = known
        .iter()
        .filter(|key| !found.contains_key(*key))
        .map(|(id, file, target)| format!("  (\"{id}\", \"{file}\", \"{target}\", ..)"))
        .collect();

    assert!(
        new.is_empty() && stale.is_empty(),
        "new boundary violations (fix them; do not list them):\n{}\n\
         listed violations that no longer occur (delete their rows in known_violations.rs):\n{}",
        new.join("\n"),
        stale.join("\n")
    );
}

#[test]
fn known_violations_are_unique_and_name_a_fixing_task() {
    let mut seen = BTreeSet::new();
    for (id, file, target, task) in KNOWN_VIOLATIONS {
        assert!(
            seen.insert((id, file, target)),
            "duplicate row: {id} {file} {target}"
        );
        assert!(
            task.starts_with("T-"),
            "row {id} {file} {target} names no task"
        );
        rule(id); // panics when the row names a rule that does not exist
    }
}

#[test]
fn top_level_cycles_match_the_ratchet() {
    let scan = production_scan();
    assert_eq!(
        cycles(&top_level_edges(&scan.references)),
        recorded(KNOWN_TOP_LEVEL_CYCLES),
        "top-level module cycles changed; a cycle may only shrink (update KNOWN_TOP_LEVEL_CYCLES)"
    );
}

#[test]
fn tui_file_cycles_match_the_ratchet() {
    let scan = production_scan();
    assert_eq!(
        cycles(&file_edges(&scan.references, &scan.files, "src/tui/")),
        recorded(KNOWN_TUI_FILE_CYCLES),
        "file cycles under src/tui changed; a cycle may only shrink (update KNOWN_TUI_FILE_CYCLES)"
    );
}

/// Guards the guard: a scanner pointed at the wrong root, or one that stops
/// resolving paths, would find nothing and pass every rule.
#[test]
fn scanner_sees_known_production_edges() {
    let scan = production_scan();
    let has_edge = |file: &str, path: &str, kind: ReferenceKind| {
        scan.references
            .iter()
            .any(|r| r.from_file == file && r.targets(path) && r.kind == kind)
    };

    assert!(has_edge(
        "src/lib.rs",
        "crate::cli::router::run",
        ReferenceKind::Inline
    ));
    assert!(has_edge("src/tui/app.rs", "crate::ipc", ReferenceKind::Use));
    assert!(has_edge("src/tui/app.rs", "crossterm", ReferenceKind::Use));
}

fn recorded(cycles: &[&[&str]]) -> BTreeSet<Cycle> {
    cycles
        .iter()
        .map(|members| members.iter().map(|m| (*m).to_owned()).collect())
        .collect()
}

fn describe_new((id, file, target): &ViolationKey, reference: &Reference) -> String {
    format!(
        "  [{id}] {file}:{} (module {}) references `{}` via {:?} -> target `{target}`: {}",
        reference.line,
        reference.from_module,
        reference.to_path,
        reference.kind,
        rule(id).reason
    )
}
