//! Parses `src/` with `syn` and lists every path a module references, either
//! inside the crate (`crate::...`) or in a dependency (`tokio::...`,
//! `std::fs::write`): `use` trees and inline paths, including paths inside
//! macro calls. Test-only code (`#[cfg(test)]` items and the files they
//! declare) is skipped.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Spacing, Span, TokenStream, TokenTree};
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, ImplItem, Item, ItemMod, ItemUse, Macro, Meta, MetaList, Token, UseTree};

const CRATE: &str = "crate";
const PACKAGE: &str = "obsctl_rs";
/// Bounds alias chains (`use a as b; use b as c;`) so a cycle cannot recurse forever.
const MAX_ALIAS_DEPTH: usize = 8;

type ModulePath = Vec<String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceKind {
    Use,
    Inline,
}

#[derive(Debug, Clone)]
pub struct Reference {
    pub from_file: String,
    pub from_module: String,
    pub to_path: String,
    pub kind: ReferenceKind,
    pub line: usize,
}

impl Reference {
    /// True when this reference names `path` itself or anything inside it.
    pub fn targets(&self, path: &str) -> bool {
        self.to_path
            .strip_prefix(path)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    }
}

pub struct SourceFile {
    pub label: String,
    pub module: ModulePath,
    pub text: String,
}

/// Which source file defines a module, e.g. `src/tui/model.rs` -> `crate::tui::model`.
pub struct FileModule {
    pub label: String,
    pub module: String,
}

pub struct CrateScan {
    pub references: Vec<Reference>,
    pub files: Vec<FileModule>,
}

/// Names a path may start with to leave the crate: the standard library plus
/// the `[dependencies]` of the manifest, with `-` spelled `_`.
pub struct ExternRoots(HashSet<String>);

impl ExternRoots {
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let standard = ["std", "core", "alloc"];
        let all = standard.into_iter().chain(names);
        Self(all.map(|name| name.replace('-', "_")).collect())
    }

    pub fn from_manifest(manifest: &str) -> Self {
        let dependencies = manifest
            .lines()
            .skip_while(|line| line.trim() != "[dependencies]")
            .skip(1)
            .take_while(|line| !line.trim_start().starts_with('['))
            .filter_map(|line| line.split_once('=').map(|(name, _)| name.trim()))
            .filter(|name| !name.is_empty() && !name.starts_with('#'));
        Self::new(dependencies)
    }

    fn contains(&self, name: &str) -> bool {
        self.0.contains(name)
    }
}

pub fn scan_crate(manifest_dir: &Path) -> CrateScan {
    let src = manifest_dir.join("src");
    let manifest = read(&manifest_dir.join("Cargo.toml"));
    let sources: Vec<SourceFile> = rust_files(&src)
        .into_iter()
        .map(|path| SourceFile {
            label: path
                .strip_prefix(manifest_dir)
                .unwrap()
                .display()
                .to_string(),
            module: module_path_for(path.strip_prefix(&src).unwrap()),
            text: read(&path),
        })
        .collect();
    let files = sources
        .iter()
        .map(|source| FileModule {
            label: source.label.clone(),
            module: source.module.join("::"),
        })
        .collect();
    let references = scan_sources(sources, &ExternRoots::from_manifest(&manifest));
    CrateScan { references, files }
}

pub fn scan_sources(
    sources: impl IntoIterator<Item = SourceFile>,
    extern_roots: &ExternRoots,
) -> Vec<Reference> {
    let mut references = Vec::new();
    let mut test_only_modules = Vec::new();
    for source in sources {
        let scan = scan_source(&source, extern_roots);
        references.extend(scan.references);
        test_only_modules.extend(scan.test_only_modules);
    }
    references.retain(|reference| {
        !test_only_modules
            .iter()
            .any(|module| is_within(&reference.from_module, module))
    });
    references
}

pub fn module_path(path: &str) -> ModulePath {
    path.split("::").map(str::to_owned).collect()
}

struct FileScan {
    references: Vec<Reference>,
    test_only_modules: Vec<String>,
}

fn scan_source(source: &SourceFile, extern_roots: &ExternRoots) -> FileScan {
    let file = syn::parse_file(&source.text)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", source.label));
    let mut visitor = FileVisitor::new(source.module.clone(), extern_roots);
    visitor.visit_file(&file);
    visitor.finish(&source.label)
}

fn read(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_rust_files(dir, &mut files);
    files.sort();
    files
}

fn collect_rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|error| panic!("cannot list {}: {error}", dir.display()));
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_rust_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

/// `tui/model/mod.rs` -> `crate::tui::model`, `lib.rs` -> `crate`.
fn module_path_for(relative_to_src: &Path) -> ModulePath {
    let components: Vec<String> = relative_to_src
        .with_extension("")
        .iter()
        .map(|component| component.to_string_lossy().into_owned())
        .collect();
    let (file, dirs) = components.split_last().expect("a file path");
    let is_crate_root = dirs.is_empty() && (file == "lib" || file == "main");

    let mut module = vec![CRATE.to_owned()];
    module.extend(dirs.iter().cloned());
    if !is_crate_root && file != "mod" {
        module.push(file.clone());
    }
    module
}

fn is_within(module: &str, ancestor: &str) -> bool {
    module
        .strip_prefix(ancestor)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

struct RawReference {
    module: ModulePath,
    segments: Vec<String>,
    kind: ReferenceKind,
    line: usize,
}

/// Collects raw paths while walking one file, then resolves them once the
/// whole file is known, because a `use` or `mod` may follow the code using it.
struct FileVisitor<'a> {
    extern_roots: &'a ExternRoots,
    module: ModulePath,
    raw: Vec<RawReference>,
    bindings: HashMap<ModulePath, HashMap<String, Vec<String>>>,
    children: HashMap<ModulePath, HashSet<String>>,
    test_only_modules: Vec<ModulePath>,
}

impl<'a> FileVisitor<'a> {
    fn new(module: ModulePath, extern_roots: &'a ExternRoots) -> Self {
        Self {
            extern_roots,
            module,
            raw: Vec::new(),
            bindings: HashMap::new(),
            children: HashMap::new(),
            test_only_modules: Vec::new(),
        }
    }

    fn finish(self, label: &str) -> FileScan {
        let references = self
            .raw
            .iter()
            .filter_map(|raw| {
                let target = self.resolve(&raw.module, &raw.segments, MAX_ALIAS_DEPTH)?;
                Some(Reference {
                    from_file: label.to_owned(),
                    from_module: raw.module.join("::"),
                    to_path: target.join("::"),
                    kind: raw.kind,
                    line: raw.line,
                })
            })
            .collect();
        FileScan {
            references,
            test_only_modules: self
                .test_only_modules
                .iter()
                .map(|m| m.join("::"))
                .collect(),
        }
    }

    /// Turns a path written in `module` into an absolute path: `crate::...`
    /// inside the crate, `<dependency>::...` outside it. Returns `None` for
    /// names local to the file (`Self::new`, a local enum).
    fn resolve(&self, module: &[String], segments: &[String], depth: usize) -> Option<ModulePath> {
        let (first, rest) = segments.split_first()?;
        match first.as_str() {
            CRATE | PACKAGE => Some(prefixed(&[CRATE.to_owned()], rest)),
            "self" => Some(prefixed(module, rest)),
            "super" => resolve_super(module, segments),
            name if self.declares_child(module, name) => Some(prefixed(module, segments)),
            name => match self.binding(module, name) {
                Some(aliased) => {
                    let base = self.resolve(module, aliased, depth.checked_sub(1)?)?;
                    Some(prefixed(&base, rest))
                }
                None if self.extern_roots.contains(name) => Some(segments.to_vec()),
                None => None,
            },
        }
    }

    /// A `use tokio;` binding names the dependency itself, so it is skipped
    /// rather than followed back to itself.
    fn binding(&self, module: &[String], name: &str) -> Option<&Vec<String>> {
        let aliased = self.bindings.get(module)?.get(name)?;
        let names_itself = matches!(aliased.as_slice(), [only] if only == name);
        (!names_itself).then_some(aliased)
    }

    fn declares_child(&self, module: &[String], name: &str) -> bool {
        self.children
            .get(module)
            .is_some_and(|children| children.contains(name))
    }

    fn record(&mut self, segments: Vec<String>, kind: ReferenceKind, span: Span) {
        self.raw.push(RawReference {
            module: self.module.clone(),
            segments,
            kind,
            line: span.start().line,
        });
    }

    fn bind(&mut self, name: String, segments: Vec<String>) {
        self.bindings
            .entry(self.module.clone())
            .or_default()
            .insert(name, segments);
    }

    fn collect_use(&mut self, tree: &UseTree, prefix: &mut Vec<String>) {
        match tree {
            UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.collect_use(&path.tree, prefix);
                prefix.pop();
            }
            UseTree::Name(name) if name.ident == "self" => {
                if let Some(last) = prefix.last().cloned() {
                    self.bind(last, prefix.clone());
                }
                self.record(prefix.clone(), ReferenceKind::Use, name.ident.span());
            }
            UseTree::Name(name) => {
                let segments = with_segment(prefix, name.ident.to_string());
                self.bind(name.ident.to_string(), segments.clone());
                self.record(segments, ReferenceKind::Use, name.ident.span());
            }
            UseTree::Rename(rename) => {
                let segments = with_segment(prefix, rename.ident.to_string());
                if rename.rename != "_" {
                    self.bind(rename.rename.to_string(), segments.clone());
                }
                self.record(segments, ReferenceKind::Use, rename.ident.span());
            }
            UseTree::Glob(glob) => {
                self.record(prefix.clone(), ReferenceKind::Use, glob.star_token.spans[0]);
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.collect_use(item, prefix);
                }
            }
        }
    }

    /// Macro arguments are opaque tokens to `syn`, so paths such as
    /// `assert!(crate::x::ready())` are found by scanning `a :: b` sequences.
    fn collect_token_paths(&mut self, tokens: TokenStream) {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        let mut index = 0;
        while index < trees.len() {
            match &trees[index] {
                TokenTree::Group(group) => {
                    self.collect_token_paths(group.stream());
                    index += 1;
                }
                TokenTree::Ident(ident) => {
                    let (segments, next) = token_path_at(&trees, index);
                    if segments.len() > 1 {
                        self.record(segments, ReferenceKind::Inline, ident.span());
                    }
                    index = next;
                }
                _ => index += 1,
            }
        }
    }
}

impl<'ast> Visit<'ast> for FileVisitor<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_test_only(item_attrs(item)) {
            visit::visit_item(self, item);
        } else if let Item::Mod(test_module) = item {
            let path = with_segment(&self.module, test_module.ident.to_string());
            self.test_only_modules.push(path);
        }
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if !is_test_only(impl_item_attrs(item)) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        let name = item.ident.to_string();
        self.children
            .entry(self.module.clone())
            .or_default()
            .insert(name.clone());
        if let Some((_, items)) = &item.content {
            self.module.push(name);
            for nested in items {
                self.visit_item(nested);
            }
            self.module.pop();
        }
    }

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        self.collect_use(&item.tree, &mut Vec::new());
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path.segments.len() > 1 {
            let segments = path.segments.iter().map(|s| s.ident.to_string()).collect();
            let span = path.segments[0].ident.span();
            self.record(segments, ReferenceKind::Inline, span);
        }
        visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.collect_token_paths(mac.tokens.clone());
        visit::visit_macro(self, mac);
    }
}

fn resolve_super(module: &[String], segments: &[String]) -> Option<ModulePath> {
    let levels = segments.iter().take_while(|s| *s == "super").count();
    let kept = module.len().checked_sub(levels).filter(|kept| *kept > 0)?;
    Some(prefixed(&module[..kept], &segments[levels..]))
}

fn prefixed(base: &[String], rest: &[String]) -> ModulePath {
    base.iter().chain(rest).cloned().collect()
}

fn with_segment(base: &[String], segment: String) -> ModulePath {
    let mut path = base.to_vec();
    path.push(segment);
    path
}

fn token_path_at(trees: &[TokenTree], start: usize) -> (Vec<String>, usize) {
    let mut segments = vec![trees[start].to_string()];
    let mut index = start + 1;
    while is_path_separator(trees, index) {
        let Some(TokenTree::Ident(next)) = trees.get(index + 2) else {
            break;
        };
        segments.push(next.to_string());
        index += 3;
    }
    (segments, index)
}

fn is_path_separator(trees: &[TokenTree], index: usize) -> bool {
    matches!(
        (trees.get(index), trees.get(index + 1)),
        (Some(TokenTree::Punct(first)), Some(TokenTree::Punct(second)))
            if first.as_char() == ':' && first.spacing() == Spacing::Joint && second.as_char() == ':'
    )
}

fn is_test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<Meta>()
                .is_ok_and(|meta| cfg_requires_test(&meta))
    })
}

/// `test` and `all(test, ..)` require a test build; `any(test, x)` does not.
fn cfg_requires_test(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("test"),
        Meta::List(list) if list.path.is_ident("all") => {
            nested_cfgs(list).iter().any(cfg_requires_test)
        }
        Meta::List(list) if list.path.is_ident("any") => {
            let options = nested_cfgs(list);
            !options.is_empty() && options.iter().all(cfg_requires_test)
        }
        _ => false,
    }
}

/// A predicate that does not parse counts as "not test-only", so its code is
/// still scanned: the guard errs toward checking more code, never less.
fn nested_cfgs(list: &MetaList) -> Vec<Meta> {
    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        .map(|nested| nested.into_iter().collect())
        .unwrap_or_default()
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(item) => &item.attrs,
        Item::Enum(item) => &item.attrs,
        Item::ExternCrate(item) => &item.attrs,
        Item::Fn(item) => &item.attrs,
        Item::ForeignMod(item) => &item.attrs,
        Item::Impl(item) => &item.attrs,
        Item::Macro(item) => &item.attrs,
        Item::Mod(item) => &item.attrs,
        Item::Static(item) => &item.attrs,
        Item::Struct(item) => &item.attrs,
        Item::Trait(item) => &item.attrs,
        Item::TraitAlias(item) => &item.attrs,
        Item::Type(item) => &item.attrs,
        Item::Union(item) => &item.attrs,
        Item::Use(item) => &item.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(item) => &item.attrs,
        ImplItem::Fn(item) => &item.attrs,
        ImplItem::Type(item) => &item.attrs,
        ImplItem::Macro(item) => &item.attrs,
        _ => &[],
    }
}
