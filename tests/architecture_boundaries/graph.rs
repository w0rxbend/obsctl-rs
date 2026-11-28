//! Module dependency graphs built from scanned references, and their cycles.

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::{canonical_target, is_within};
use crate::scanner::{FileModule, Reference};

pub type Cycle = BTreeSet<String>;

/// Edges between top-level modules (`config -> ipc`). The crate root is skipped.
pub fn top_level_edges(references: &[Reference]) -> BTreeSet<(String, String)> {
    references
        .iter()
        .filter_map(|reference| {
            let from = top_level_module(&reference.from_module)?;
            let target = canonical_target(&reference.to_path);
            let to = top_level_module(&target)?;
            (from != to).then(|| (from.to_owned(), to.to_owned()))
        })
        .collect()
}

/// Edges between source files under `dir` (`src/tui/model.rs -> src/tui/keymap.rs`).
pub fn file_edges(
    references: &[Reference],
    files: &[FileModule],
    dir: &str,
) -> BTreeSet<(String, String)> {
    references
        .iter()
        .filter(|reference| reference.from_file.starts_with(dir))
        .filter_map(|reference| {
            let to = defining_file(files, &reference.to_path)?;
            let is_edge = to.starts_with(dir) && to != reference.from_file;
            is_edge.then(|| (reference.from_file.clone(), to.to_owned()))
        })
        .collect()
}

/// Strongly connected components with more than one node (Tarjan).
pub fn cycles(edges: &BTreeSet<(String, String)>) -> BTreeSet<Cycle> {
    let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (from, to) in edges {
        graph.entry(from).or_default().push(to);
        graph.entry(to).or_default();
    }
    let mut tarjan = Tarjan::default();
    for node in graph.keys() {
        if !tarjan.index.contains_key(node) {
            tarjan.connect(&graph, node);
        }
    }
    tarjan.components
}

fn top_level_module(path: &str) -> Option<&str> {
    path.strip_prefix("crate::")?.split("::").next()
}

/// The file whose module is the longest prefix of `path`.
fn defining_file<'f>(files: &'f [FileModule], path: &str) -> Option<&'f str> {
    files
        .iter()
        .filter(|file| is_within(path, &file.module))
        .max_by_key(|file| file.module.len())
        .map(|file| file.label.as_str())
}

#[derive(Default)]
struct Tarjan<'g> {
    next_index: usize,
    index: BTreeMap<&'g str, usize>,
    low_link: BTreeMap<&'g str, usize>,
    stack: Vec<&'g str>,
    on_stack: BTreeSet<&'g str>,
    components: BTreeSet<Cycle>,
}

impl<'g> Tarjan<'g> {
    fn connect(&mut self, graph: &BTreeMap<&'g str, Vec<&'g str>>, node: &'g str) {
        self.index.insert(node, self.next_index);
        self.low_link.insert(node, self.next_index);
        self.next_index += 1;
        self.stack.push(node);
        self.on_stack.insert(node);

        for &next in &graph[node] {
            if !self.index.contains_key(next) {
                self.connect(graph, next);
                self.lower(node, self.low_link[next]);
            } else if self.on_stack.contains(next) {
                self.lower(node, self.index[next]);
            }
        }

        if self.low_link[node] == self.index[node] {
            self.pop_component(node);
        }
    }

    fn lower(&mut self, node: &'g str, candidate: usize) {
        let low = self.low_link.get_mut(node).expect("visited node");
        *low = (*low).min(candidate);
    }

    fn pop_component(&mut self, root: &'g str) {
        let mut component = Cycle::new();
        while let Some(member) = self.stack.pop() {
            self.on_stack.remove(member);
            component.insert(member.to_owned());
            if member == root {
                break;
            }
        }
        if component.len() > 1 {
            self.components.insert(component);
        }
    }
}
