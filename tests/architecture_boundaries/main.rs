//! Architecture guard: scans `src/` and fails on references that cross a
//! forbidden module boundary. Rules live in `rules.rs`.

mod rules;
mod scanner;
mod scanner_self_tests;

use std::path::Path;

use rules::{RULES, Rule};
use scanner::{Reference, ReferenceKind, scan_crate};

fn production_references() -> Vec<Reference> {
    scan_crate(Path::new(env!("CARGO_MANIFEST_DIR")))
}

#[test]
fn production_code_respects_boundary_rules() {
    let references = production_references();
    let violations: Vec<String> = RULES
        .iter()
        .flat_map(|rule| {
            references
                .iter()
                .filter(|reference| rule.is_violated_by(reference))
                .map(|reference| describe_violation(rule, reference))
        })
        .collect();

    assert!(
        violations.is_empty(),
        "boundary rule violations:\n{}",
        violations.join("\n")
    );
}

/// Guards the guard: a scanner pointed at the wrong root, or one that stops
/// resolving paths, would find nothing and pass every rule.
#[test]
fn scanner_sees_known_production_edges() {
    let references = production_references();
    let has_edge = |file: &str, path: &str, kind: ReferenceKind| {
        references
            .iter()
            .any(|r| r.from_file == file && r.targets(path) && r.kind == kind)
    };

    assert!(has_edge(
        "src/lib.rs",
        "crate::cli::router::run",
        ReferenceKind::Inline
    ));
    assert!(has_edge("src/tui/app.rs", "crate::ipc", ReferenceKind::Use));
}

fn describe_violation(rule: &Rule, reference: &Reference) -> String {
    format!(
        "[{}] {}:{} (module {}) references `{}` via {:?}: {}",
        rule.id,
        reference.from_file,
        reference.line,
        reference.from_module,
        reference.to_path,
        reference.kind,
        rule.reason
    )
}
