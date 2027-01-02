//! The search for a package that nothing imports yet (`addExternalCandidates`
//! of `golang.org/x/tools/internal/imports`, by way of
//! `ProcessEnvSource.ResolveReferences`), where the answer is in the tree.
//!
//! Upstream walks GOROOT, the main module, the directories that `replace`
//! points at, and all of the module cache, and takes for each missing name the
//! nearest package of that name that has the symbols, by `distance` from the
//! file's directory. Only that ordering is ported: a candidate in the tree that
//! is nearer than anything under the module cache or GOROOT can be, and that
//! nothing else in the tree might stand in front of, is the answer whatever
//! the module cache holds. Everything else is left to the system `goimports`.

use std::collections::{BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock};

use guff::ast::{ast_is_exported, Decl, Spec};
use guff::parser::{Mode as ParserMode, PACKAGE_CLAUSE_ONLY, SKIP_OBJECT_RESOLUTION};
use guff::parser_interface;
use guff::FileSet;

use super::absent::{once, Memo};
use super::names::ModuleNames;

/// The import that upstream adds for a missing name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Found {
    pub(super) name: String,
    pub(super) import_path: String,
    pub(super) symbols: BTreeSet<String>,
}

/// The import for each of `wanted` (name → symbols), or `None` when one of
/// them is not certain.
///
/// `filename` is the file being fixed and `file_pkg` its package clause.
/// `all` are all the names that are missing, which upstream searches for at
/// once: a directory whose path suggests any of them is a candidate for each.
pub(super) fn find_in_tree(
    names: &ModuleNames,
    filename: &str,
    file_pkg: &str,
    all: &[&str],
    wanted: &[(String, BTreeSet<String>)],
) -> Option<Vec<Found>> {
    // Upstream measures distances between the paths the go command and
    // `filepath.Abs` give, which are the ones through a symlink when there is
    // one. Without symlinks those are the paths read here.
    let file = guff_build::abs_path(Path::new(filename)).ok()?;
    let src_dir = file.parent()?.to_path_buf();
    if std::fs::canonicalize(&src_dir).ok()? != src_dir || std::fs::canonicalize(&names.root).ok()? != names.root {
        return None;
    }
    if wanted.iter().any(|(name, _)| PREDECLARED.contains(&name.as_str()) || name == "C") {
        return None;
    }
    // Anything below the module cache or GOROOT is at least this far away.
    let cache = module_cache()?;
    let goroot = PathBuf::from(&names.ctx.goroot).join("src");
    let mut beyond = usize::MAX;
    for root in [&cache, &goroot] {
        if !root.is_absolute() || src_dir.starts_with(root) {
            return None;
        }
        beyond = beyond.min(distance(&src_dir, root) + 1);
    }

    let tree = once(&TREES, &names.root, |_| {
        Tree::walk(names).filter(|tree| !tree.locals.iter().any(|path| cache_extends(&cache, path)))
    })?;
    let xtest = file_pkg.ends_with("_test");
    let mut found = Vec::new();
    let candidates: Vec<&TreeDir> = tree
        .dirs
        .iter()
        .filter(|d| all.iter().any(|r| matches_path(r, &d.import_path)) && can_use(&file, &d.dir))
        .collect();
    for (name, symbols) in wanted {
        let mut candidates: Vec<(usize, &TreeDir)> = candidates
            .iter()
            .copied()
            .map(|d| (distance(&src_dir, &d.dir), d))
            .collect();
        candidates.sort_by(|(da, a), (db, b)| {
            da.cmp(db)
                .then(a.import_path.len().cmp(&b.import_path.len()))
                .then(a.import_path.cmp(&b.import_path))
        });
        let mut winner = None;
        for (dist, dir) in candidates {
            if dist >= beyond {
                return None;
            }
            // A directory whose package name upstream may take from elsewhere:
            // a version of its module in the module cache is put in its place
            // by `canonicalize`, or it is in a module that the build list may
            // not have.
            let named = dir.certain && package_dir_to_name(&dir.dir).as_deref() == Some(name.as_str());
            if !named {
                if dir.certain && load_exports(names, &dir.dir, false).is_none_or(|e| !has_all(&e, symbols)) {
                    // Neither way would it give these symbols.
                    continue;
                }
                return None;
            }
            if dir.dir == src_dir && file_pkg == name {
                continue;
            }
            let include_test = xtest && dir.dir == src_dir;
            if load_exports(names, &dir.dir, include_test).is_some_and(|e| has_all(&e, symbols)) {
                winner = Some(dir);
                break;
            }
        }
        let dir = winner?;
        found.push(Found { name: name.clone(), import_path: dir.import_path.clone(), symbols: symbols.clone() });
    }
    Some(found)
}

/// Whether the module cache may hold a package whose import path is that of
/// `local` with more characters after it, other than a slash
/// (`example.com/mx/y` for `example.com/m`).
///
/// `findPackage` goes by string prefix, so upstream's `canonicalize` puts a
/// directory of `local` in place of such a package, under the other's shorter
/// import path: `example.com/mx/y` is then `/m/x/y`. The package is in a module
/// with such a path itself, or in a directory of one that `local` is below:
/// `sdkgo` of `example.com/repo` for `example.com/repo/sdk`.
fn cache_extends(cache: &Path, local: &str) -> bool {
    let Some(escaped) = guff_golist::escape_path(local) else { return true };
    let (parent, base) = escaped.rsplit_once('/').unwrap_or(("", escaped.as_str()));
    if has_longer_name(&cache.join(parent), base) {
        return true;
    }
    local.match_indices('/').any(|(at, _)| {
        let Some(module) = guff_golist::escape_path(&local[..at]) else { return true };
        // Below the version, the names are not escaped.
        let (inner, base) = local[at + 1..].rsplit_once('/').unwrap_or(("", &local[at + 1..]));
        let (parent, module) = module.rsplit_once('/').unwrap_or(("", module.as_str()));
        let Ok(entries) = std::fs::read_dir(cache.join(parent)) else {
            return false;
        };
        entries.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_prefix(module).is_some_and(|rest| rest.starts_with('@'))
                && has_longer_name(&e.path().join(inner), base)
        })
    })
}

/// Whether `dir` has an entry named `base` and more, other than a version.
fn has_longer_name(dir: &Path, base: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        name.strip_prefix(base).is_some_and(|rest| !rest.is_empty() && !rest.starts_with('@'))
    })
}

/// [`cache_extends`] for a package in the tree: whether `findPackage` would
/// put a directory of one of `locals` in its place by string prefix alone.
fn taken_by_prefix(import_path: &str, locals: &[Local<'_>]) -> bool {
    locals.iter().any(|l| {
        import_path
            .strip_prefix(l.path)
            .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/') && l.dir.join(rest).is_dir())
    })
}

pub(super) fn has_all(exports: &HashSet<String>, symbols: &BTreeSet<String>) -> bool {
    symbols.iter().all(|s| exports.contains(s))
}

/// `$GOMODCACHE` as upstream has it from `go env`.
pub(super) fn module_cache() -> Option<PathBuf> {
    match std::env::var("GOMODCACHE") {
        Ok(v) if !v.is_empty() => Some(PathBuf::from(v)),
        // Only `go env -w` or GOPATH would say where else.
        _ if crate::goimports::go_env_file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|t| t.lines().any(|l| l.starts_with("GOMODCACHE=") || l.starts_with("GOPATH="))) =>
        {
            None
        }
        _ if std::env::var_os("GOPATH").is_some_and(|v| !v.is_empty()) => None,
        _ => Some(guff_golist::default_gomodcache()),
    }
}

/// The names of the universe scope: upstream drops a package of such a name.
const PREDECLARED: &[&str] = &[
    "any", "bool", "byte", "comparable", "complex64", "complex128", "error", "float32", "float64",
    "int", "int8", "int16", "int32", "int64", "rune", "string", "uint", "uint8", "uint16", "uint32",
    "uint64", "uintptr", "true", "false", "iota", "nil", "append", "cap", "clear", "close",
    "complex", "copy", "delete", "imag", "len", "make", "max", "min", "new", "panic", "print",
    "println", "real", "recover",
];

struct TreeDir {
    dir: PathBuf,
    import_path: String,
    /// In a module that the build list certainly has and whose path no other
    /// module of it could take over.
    certain: bool,
}

static TREES: Memo<Tree> = OnceLock::new();

/// To be called with [`super::forget`].
pub(super) fn forget() {
    super::absent::clear(&TREES);
}

struct Tree {
    dirs: Vec<TreeDir>,
    /// The paths of the modules walked.
    locals: Vec<String>,
}

/// A module whose directory is walked: the main module, or a `replace` with a
/// directory.
struct Local<'a> {
    path: &'a str,
    dir: &'a Path,
}

impl Tree {
    /// The directories with `.go` files that `gopathwalk` reaches from the
    /// roots in the tree. `None` at a symlink, which it follows.
    fn walk(names: &ModuleNames) -> Option<Self> {
        let modules = names.modules.as_ref()?;
        let mut locals = vec![Local { path: &names.path, dir: &names.root }];
        for dep in names.deps.iter().filter(|d| d.local) {
            if std::fs::canonicalize(&dep.dir).ok()? != dep.dir {
                return None;
            }
            locals.push(Local { path: &dep.path, dir: &dep.dir });
        }
        // Deeper directories first, as `modsByDir`.
        locals.sort_by(|a, b| {
            let depth = |l: &Local<'_>| l.dir.components().count();
            depth(b).cmp(&depth(a)).then_with(|| a.dir.cmp(b.dir))
        });
        // Of two modules in one directory, upstream takes the first that
        // `go list -m` prints.
        if locals.windows(2).any(|w| w[0].dir == w[1].dir) {
            return None;
        }
        // A root that `gopathwalk` does not enter still has its packages put in
        // place of those of the module cache.
        if locals.iter().any(|l| l.dir.file_name().is_none_or(|n| skipped(&n.to_string_lossy()))) {
            return None;
        }
        let mut seen = HashSet::new();
        let mut dirs = Vec::new();
        for root in &locals {
            walk_dir(root.dir, &mut |dir| {
                if seen.insert(dir.to_path_buf()) {
                    dirs.extend(classify(dir, root.dir, &locals, modules, names));
                }
            })?;
        }
        if dirs.iter().any(|d| taken_by_prefix(&d.import_path, &locals)) {
            return None;
        }
        Some(Self { dirs, locals: locals.iter().map(|l| l.path.to_string()).collect() })
    }
}

/// `canonicalize` of upstream's scan for `dir`, found below `root`. `None` where
/// that is an error, and the directory no candidate.
fn classify(dir: &Path, root: &Path, locals: &[Local<'_>], modules: &[String], names: &ModuleNames) -> Option<TreeDir> {
    let below_root = dir.strip_prefix(root).unwrap_or(Path::new(""));
    let unsure = |import_path: String| TreeDir { dir: dir.to_path_buf(), import_path, certain: false };
    // `scanDirForPackage` drops a directory below `vendor` of the root.
    if below_root.components().next().is_some_and(|c| c.as_os_str() == "vendor") {
        return Some(unsure(slash_join(&names.path, below_root)));
    }
    let nearest = guff_build::find_module_root(dir);
    let module = locals.iter().find(|l| dir.starts_with(l.dir) && nearest.as_deref() == Some(l.dir));
    let Some(module) = module else {
        return nested(dir, nearest.as_deref(), locals, modules, names);
    };
    let import_path = slash_join(module.path, dir.strip_prefix(module.dir).unwrap_or(Path::new("")));
    // `findPackage` tries the modules with more path elements first, by
    // string prefix; one in the module cache would put its own directory in.
    let depth = module.path.matches('/').count();
    let other = modules
        .iter()
        .any(|m| m != module.path && import_path.starts_with(m.as_str()) && m.matches('/').count() >= depth);
    Some(TreeDir { dir: dir.to_path_buf(), import_path, certain: !other })
}

/// [`classify`] for a directory of the module at `nearest`, which is nested in
/// one of those walked and not in the build list. Upstream takes it under the
/// path that its place in the main module suggests, if that starts with the
/// path of its own module.
fn nested(
    dir: &Path,
    nearest: Option<&Path>,
    locals: &[Local<'_>],
    modules: &[String],
    names: &ModuleNames,
) -> Option<TreeDir> {
    // The main module is walked first, but for what `gopathwalk` leaves out.
    let below = dir.strip_prefix(&names.root).ok();
    let below = below.filter(|b| !b.components().any(|c| skipped(&c.as_os_str().to_string_lossy())));
    // From elsewhere it is the place alone.
    let places = || locals.iter().filter_map(|l| dir.strip_prefix(l.dir).ok());
    let paths: Vec<String> = match below {
        Some(below) => vec![slash_join(&names.path, below)],
        None => places().map(|below| slash_join("", below).trim_start_matches('/').to_string()).collect(),
    };
    let first = paths.first()?.clone();
    let of = |import_path: &str, certain| {
        Some(TreeDir { dir: dir.to_path_buf(), import_path: import_path.to_string(), certain })
    };
    if below.is_some_and(|b| b.starts_with("vendor")) {
        return of(&first, false);
    }
    let Some(own) = nearest.and_then(|n| guff_build::parse_mod_file(&n.join("go.mod")).ok()) else {
        return of(&first, false);
    };
    if own.module_path.is_empty() || own.module_path.contains(['"', '`']) {
        return of(&first, false);
    }
    let import_path = paths.iter().find(|p| p.starts_with(&own.module_path))?;
    // `findPackage` passes over the main module, which does not have it.
    let other = modules.iter().any(|m| *m != names.path && import_path.starts_with(m.as_str()));
    of(import_path, below.is_some() && !other)
}

fn slash_join(base: &str, rel: &Path) -> String {
    let mut out = base.to_string();
    for c in rel.components() {
        out.push('/');
        out.push_str(&c.as_os_str().to_string_lossy());
    }
    out
}

pub(super) fn skipped(base: &str) -> bool {
    base.is_empty() || base.starts_with('.') || base.starts_with('_') || base == "testdata"
}

/// `gopathwalk.walk` from `path`, calling `add` for each directory that holds
/// a `.go` file.
fn walk_dir(path: &Path, add: &mut dyn FnMut(&Path)) -> Option<()> {
    let base = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if skipped(&base) {
        return Some(());
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return Some(());
    };
    let mut has_go = false;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let name = entry.file_name();
        if kind.is_symlink() {
            return None;
        }
        if kind.is_dir() {
            subdirs.push(entry.path());
        } else if kind.is_file() && name.to_string_lossy().ends_with(".go") {
            has_go = true;
        }
    }
    if has_go {
        add(path);
    }
    for sub in subdirs {
        walk_dir(&sub, add)?;
    }
    Some(())
}

/// `packageDirToName`: the package clause of the first file that is not a
/// test, by name, other than `documentation` and `main`.
pub(super) fn package_dir_to_name(dir: &Path) -> Option<String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| {
            let n = n.to_string_lossy();
            n.ends_with(".go") && !n.ends_with("_test.go")
        }))
        .collect();
    files.sort();
    for path in files {
        let Ok(src) = std::fs::read(&path) else { continue };
        let fset = Arc::new(FileSet::new());
        let mode = ParserMode(PACKAGE_CLAUSE_ONLY.0 | SKIP_OBJECT_RESOLUTION.0);
        // What makes the parser panic is a syntax error to upstream's.
        let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            parser_interface::parse_file(&fset, "", Some(&src), mode)
        }));
        let Ok(Ok(f)) = parsed else { continue };
        if f.name.name == "documentation" || f.name.name == "main" {
            continue;
        }
        return Some(f.name.name);
    }
    None
}

/// `loadExportsFromFiles`: the exported names of the file scopes of the
/// buildable files. `None` when there are none.
pub(super) fn load_exports(names: &ModuleNames, dir: &Path, include_test: bool) -> Option<HashSet<String>> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".go") || (!include_test && name.ends_with("_test.go")) {
            continue;
        }
        let Ok(src) = std::fs::read(entry.path()) else { continue };
        if names.ctx.match_file(&name, &src).unwrap_or(false) {
            files.push((name, src));
        }
    }
    if files.is_empty() {
        return None;
    }
    let mut exports = HashSet::new();
    for (name, src) in files {
        let fset = Arc::new(FileSet::new());
        let mode = ParserMode(SKIP_OBJECT_RESOLUTION.0);
        let path = dir.join(&name);
        let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            parser_interface::parse_file(&fset, &path.to_string_lossy(), Some(&src), mode)
        }));
        let Ok(Ok(f)) = parsed else { continue };
        if f.name.name == "documentation" || (include_test && f.name.name.ends_with("_test")) {
            continue;
        }
        for decl in &f.decls {
            match decl {
                Decl::FuncDecl(func) if func.recv.is_none() => {
                    exports.insert(func.name.name.clone());
                }
                Decl::GenDecl(gen) => {
                    for spec in &gen.specs {
                        match spec {
                            Spec::ValueSpec(v) => exports.extend(v.names.iter().map(|n| n.name.clone())),
                            Spec::TypeSpec(t) => {
                                exports.insert(t.name.name.clone());
                            }
                            Spec::ImportSpec(_) => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
    exports.retain(|n| ast_is_exported(n));
    Some(exports)
}

/// `distance`: the number of elements of the relative path.
fn distance(base: &Path, target: &Path) -> usize {
    let base: Vec<Component<'_>> = base.components().collect();
    let target: Vec<Component<'_>> = target.components().collect();
    let common = base.iter().zip(&target).take_while(|(a, b)| a == b).count();
    (base.len() - common) + (target.len() - common)
}

/// `CanUse`: the `internal` and `vendor` rules, from the file to `dir`.
fn can_use(file: &Path, dir: &Path) -> bool {
    let bad = |s: &str| s.contains("/vendor/") || s.contains("/internal/") || s.ends_with("/internal");
    if !bad(&dir.to_string_lossy().replace('\\', "/")) {
        return true;
    }
    // filepath.Rel(file, dir), from its last "../" on.
    let base: Vec<Component<'_>> = file.components().collect();
    let target: Vec<Component<'_>> = dir.components().collect();
    let common = base.iter().zip(&target).take_while(|(a, b)| a == b).count();
    let rest: Vec<String> = target[common..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let rel = if rest.is_empty() { "..".to_string() } else { rest.join("/") };
    !bad(&rel)
}

/// `matchesPath`.
pub(super) fn matches_path(ident: &str, path: &str) -> bool {
    let ident = ident.as_bytes();
    let path = path.as_bytes();
    let lower = |b: u8| b.to_ascii_lowercase();
    let matches = |start: usize, end: usize| -> bool {
        let mut ii = ident.len() as isize - 1;
        let mut pi = end as isize - 1;
        while pi >= start as isize && ii >= 0 {
            let pb = path[pi as usize];
            if pb == b'-' || pb == b'.' {
                pi -= 1;
                continue;
            }
            if lower(pb) != lower(ident[ii as usize]) {
                return false;
            }
            ii -= 1;
            pi -= 1;
        }
        ii < 0 && pi < start as isize
    };
    let mut segment_end = path.len();
    let mut subsegment_end = path.len();
    let mut nslash = 0;
    for i in (0..path.len()).rev() {
        match path[i] {
            b'/' | b'\\' => {
                if matches(i + 1, segment_end) || matches(i + 1, subsegment_end) {
                    return true;
                }
                nslash += 1;
                if nslash == 2 {
                    return false;
                }
                segment_end = i;
                subsegment_end = i;
            }
            b'-' | b'.' => {
                if matches(i + 1, subsegment_end) {
                    return true;
                }
                subsegment_end = i;
            }
            _ => {}
        }
    }
    matches(0, segment_end) || matches(0, subsegment_end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module with a local `replace`, a nested module, and packages that
    /// suggest the missing names. What upstream adds was measured with
    /// `imports.Process` of x/tools v0.53.0 (golangci-lint 2.16.0) over the
    /// developer's module cache.
    struct Tree(PathBuf, #[allow(dead_code)] tempfile::TempDir);

    impl Tree {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            // Upstream measures through the path it is given; a symlinked
            // temporary directory (macOS /var) is left to the system goimports.
            let root = std::fs::canonicalize(tmp.path()).unwrap().join("m");
            let tree = Self(root, tmp);
            for (name, text) in [
                ("go.mod", "module example.com/m\n\ngo 1.22\n\nrequire example.com/lib v0.0.0\n\nreplace example.com/lib => ./lib\n"),
                ("lib/go.mod", "module example.com/lib\n\ngo 1.22\n"),
                ("lib/dag/dag.go", "package dag\n\nfunc New() int { return 0 }\n"),
                ("util/u.go", "package util\n\nfunc One() {}\n"),
                ("x/util/u.go", "package util\n\nfunc Two() {}\n"),
                ("go-ext/e.go", "package ext\n\nfunc New() {}\n"),
                ("nested/go.mod", "module example.com/m/nested\n\ngo 1.22\n"),
                ("nested/inner/i.go", "package inner\n\nfunc F() {}\n"),
                ("a/internal/secret/s.go", "package secret\n\nfunc F() {}\n"),
                ("zz/deep/secret/s.go", "package secret\n\nfunc F() {}\n"),
                ("p7/p7.go", "package p7\n\nfunc F() {}\n"),
                ("aa/k/k.go", "package k\n\nfunc F() {}\n"),
                ("bbb/k/k.go", "package k\n\nfunc F() {}\n"),
                ("p11/lg/l.go", "package logx\n\nfunc F() {}\n"),
                ("zz/lg/l.go", "package lg\n\nfunc F() {}\n"),
                ("testdata/t/t.go", "package t\n\nfunc F() {}\n"),
                ("_hidden/h/h.go", "package h\n\nfunc F() {}\n"),
                ("excluded/x.go", "//go:build never\n\npackage excluded\n\nfunc F() {}\n"),
                ("p1/a.go", "package p1\n\nvar _ = dag.New()\n"),
                ("p2/a.go", "package p2\n\nfunc f() { util.Two() }\n"),
                ("p3/a.go", "package p3\n\nfunc f() { ext.New() }\n"),
                ("p4/a.go", "package p4\n\nfunc f() { inner.F() }\n"),
                ("nested/x/a.go", "package x\n\nfunc f() { inner.F() }\n"),
                ("p5/a.go", "package p5\n\nimport \"tool/gen\"\n\nvar _ = gen.X\nvar _ = dag.New()\n"),
                ("p6/a.go", "package p6\n\nfunc f() { secret.F() }\n"),
                ("p7/a_test.go", "package p7_test\n\nvar _ = p7.F\n"),
                ("p8/a.go", "package p8\n\nfunc f() { nowhere.F() }\n"),
                ("p9/a.go", "package p9\n\nfunc f() { k.F() }\n"),
                ("p11/a.go", "package p11\n\nfunc f() { lg.F() }\n"),
            ] {
                tree.write(name, text);
            }
            tree
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        /// What is added for `name.symbol` in `file` (of package `pkg`).
        fn find(&self, file: &str, pkg: &str, name: &str, symbol: &str) -> Option<String> {
            let path = self.0.join(file);
            // The tests write to a tree they have searched.
            forget();
            let names = ModuleNames::of(&self.0, true).unwrap();
            let wanted = vec![(name.to_string(), BTreeSet::from([symbol.to_string()]))];
            let found = find_in_tree(&names, path.to_str().unwrap(), pkg, &[name], &wanted)?;
            assert_eq!(found.len(), 1);
            Some(found[0].import_path.clone())
        }
    }

    #[test]
    fn nearest_package_with_the_symbols() {
        let tree = Tree::new();
        for (file, name, symbol, want) in [
            // The directory that a `replace` points at.
            ("p1/a.go", "dag", "New", "example.com/lib/dag"),
            // The nearer `util` lacks `Two`.
            ("p2/a.go", "util", "Two", "example.com/m/x/util"),
            ("p2/a.go", "util", "One", "example.com/m/util"),
            // `go-ext` is a name for package `ext`.
            ("p3/a.go", "ext", "New", "example.com/m/go-ext"),
            // `a/internal` is not for p6.
            ("p6/a.go", "secret", "F", "example.com/m/zz/deep/secret"),
            // As far either way: the shorter path.
            ("p9/a.go", "k", "F", "example.com/m/aa/k"),
            // A module nested in the tree that the build list does not have,
            // under the path that its place suggests.
            ("p4/a.go", "inner", "F", "example.com/m/nested/inner"),
            ("nested/x/a.go", "inner", "F", "example.com/m/nested/inner"),
        ] {
            assert_eq!(tree.find(file, file.split('/').next().unwrap(), name, symbol).as_deref(), Some(want), "{file} {name}.{symbol}");
        }
        // The package under test, from its external test.
        assert_eq!(tree.find("p7/a_test.go", "p7_test", "p7", "F").as_deref(), Some("example.com/m/p7"));
        // But not a package from itself.
        assert_eq!(tree.find("p7/b.go", "p7", "p7", "F"), None);
    }

    #[test]
    fn what_the_module_cache_may_decide_is_left_alone() {
        let tree = Tree::new();
        for (file, name, symbol) in [
            // Nothing in the tree: the module cache may have it.
            ("p8/a.go", "nowhere", "F"),
            ("p8/a.go", "util", "Three"),
            // Upstream adds example.com/m/zz/lg, but a version of the module in
            // the cache could make p11/lg a package `lg`.
            ("p11/a.go", "lg", "F"),
            // Not walked: only the module cache could have them.
            ("p8/a.go", "t", "F"),
            ("p8/a.go", "h", "F"),
            ("p8/a.go", "excluded", "F"),
            // Predeclared: upstream drops such a package.
            ("p8/a.go", "len", "F"),
        ] {
            assert_eq!(tree.find(file, file.split('/').next().unwrap(), name, symbol), None, "{file} {name}.{symbol}");
        }
    }

    /// Upstream adds the path in the comment, which is not that of the
    /// directory it takes.
    #[test]
    fn modules_that_stand_in_for_each_other_are_left_alone() {
        let dag = ("lib/dag/dag.go", "package dag\n\nfunc New() int { return 0 }\n");
        let require = |path: &str, dir: &str| format!("\nrequire {path} v0.0.0\n\nreplace {path} => {dir}\n");
        let find = |go_mod: String, files: &[(&str, &str)], file: &str, name: &str| {
            let tmp = tempfile::tempdir().unwrap();
            let tree = Tree(std::fs::canonicalize(tmp.path()).unwrap().join("m"), tmp);
            tree.write("go.mod", &go_mod);
            for (name, text) in files {
                tree.write(name, text);
            }
            tree.write(file, "package p\n");
            tree.find(file, "p", name, "New")
        };
        // Two modules in one directory.
        let one = format!("module example.com/m\n{}", require("example.com/lib", "./lib"));
        let lib = ("lib/go.mod", "module example.com/lib\n");
        assert_eq!(find(one.clone(), &[lib, dag], "p/a.go", "dag").as_deref(), Some("example.com/lib/dag"));
        // example.com/aib/dag
        let two = one.clone() + &require("example.com/aib", "./lib");
        assert_eq!(find(two, &[lib, dag], "p/a.go", "dag"), None);
        // example.com/a/b/lib/dag
        let two = one + &require("example.com/a/b/lib", "./lib");
        assert_eq!(find(two, &[lib, dag], "p/a.go", "dag"), None);

        // example.com/mx/q/r/z, which is x/q/r/z.
        let z = "package z\n\nfunc New() int { return 0 }\n";
        let go_mod = format!("module example.com/m\n{}", require("example.com/mx", "./y"));
        let mx = ("y/go.mod", "module example.com/mx\n");
        let near = ("x/q/r/z/z.go", z);
        assert_eq!(find(go_mod.clone(), &[mx, near, ("y/q/r/z/z.go", z)], "x/q/a.go", "z"), None);
        assert_eq!(find(go_mod, &[mx, near, ("y/z/z.go", z)], "x/q/a.go", "z").as_deref(), Some("example.com/m/x/q/r/z"));

        // example.com/repo/sdkgo/z, which is p/q/sdk/go/z.
        let go_mod = format!("module example.com/repo\n{}", require("example.com/repo/sdk", "./p/q/sdk"));
        let sdk = ("p/q/sdk/go.mod", "module example.com/repo/sdk\n");
        let near = ("p/q/sdk/go/z/z.go", z);
        assert_eq!(find(go_mod.clone(), &[sdk, near, ("sdkgo/z/z.go", z)], "p/q/a.go", "z"), None);
        assert_eq!(find(go_mod, &[sdk, near], "p/q/a.go", "z").as_deref(), Some("example.com/repo/sdk/go/z"));
    }

    #[test]
    fn a_symlink_in_the_tree_leaves_it_to_upstream() {
        let tree = Tree::new();
        assert!(tree.find("p1/a.go", "p1", "dag", "New").is_some());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tree.0.join("util"), tree.0.join("link")).unwrap();
            assert_eq!(tree.find("p1/a.go", "p1", "dag", "New"), None);
        }
    }

    #[test]
    fn a_path_that_no_module_holds() {
        let tree = Tree::new();
        let names = ModuleNames::of(&tree.0.join("p5"), true).unwrap();
        assert!(names.no_module_provides("tool/gen"));
        assert!(names.no_module_provides("dagger/my-module/internal/dagger"));
        // No module path is a prefix of it, as a string.
        assert!(names.no_module_provides("example/x"));
        assert!(names.no_module_provides("example.com/elsewhere"));
        // A module nested in the main one that the build list does not have.
        assert!(names.no_module_provides("example.com/m/nested/inner"));
        assert!(names.no_module_provides("example.com/m/none"));
        assert!(!names.no_module_provides("example.com/m/util"));
        assert!(!names.no_module_provides("example.com/lib/dag"));
        // One in the module cache: go.mod does not tell what is in it.
        tree.write("go.sum", "example.org/dep v1.0.0 h1:x=\n");
        let names = ModuleNames::of(&tree.0.join("p5"), true).unwrap();
        assert!(!names.no_module_provides("example.org/dep/k"));
        // A module without a dot that go.mod brings in by `replace`.
        tree.write("go.mod", "module example.com/m\n\ngo 1.22\n\nrequire tool v0.0.0\n\nreplace tool => ./lib\n");
        let names = ModuleNames::of(&tree.0.join("p5"), true).unwrap();
        assert!(!names.no_module_provides("tool/dag"));
        assert!(!names.no_module_provides("tooldag"), "a string prefix, as findPackage has it");
        assert!(names.no_module_provides("tool/gen"));
        // A main module without a dot.
        tree.write("go.mod", "module tool\n\ngo 1.22\n");
        let names = ModuleNames::of(&tree.0.join("p5"), true).unwrap();
        assert!(!names.no_module_provides("tool/util"));
        assert!(names.no_module_provides("tool/gen"));
        // The vendor directory: its packages are found by any path.
        tree.write("go.mod", "module example.com/m\n\ngo 1.22\n");
        tree.write("vendor/modules.txt", "");
        tree.write("vendor/tool/gen/g.go", "package gen\n");
        let names = ModuleNames::of(&tree.0.join("p5"), true).unwrap();
        assert!(!names.no_module_provides("tool/gen"));
        assert!(names.no_module_provides("tool/other"));
        assert!(names.no_module_provides("example.com/m/nested/inner"));
        assert!(!names.no_module_provides("example.com/m/util"));
    }

    /// The file is in a module nested in the main one, which has no say.
    #[test]
    fn packages_of_nested_modules() {
        let sum = std::cell::Cell::new("example.com/m/nest v1.0.0 h1:x=\n");
        let find = |own: &str, extra: &str, symbol: &str| {
            let tree = Tree::new();
            tree.write("go.mod", &format!("module example.com/m\n\ngo 1.22\n{extra}"));
            tree.write("nest/go.mod", own);
            if !extra.is_empty() {
                tree.write("go.sum", sum.get());
            }
            tree.write("nest/dag/a.go", "package dag\n\nfunc New() int { return 0 }\n");
            tree.write("nest/file/p.go", "package file\n");
            tree.find("nest/file/p.go", "file", "dag", symbol)
        };
        let added = Some("example.com/m/nest/dag");
        assert_eq!(find("module example.com/m/nest\n", "", "New").as_deref(), added);
        assert_eq!(find("module example.com/m/ne\n", "", "New").as_deref(), added);
        // "is not valid without a replace statement"
        assert_eq!(find("module example.com/z\n", "", "New"), None);
        // Upstream has the package of the module cache in its place, with what
        // that one exports.
        let required = "\nrequire example.com/m/nest v1.0.0\n";
        assert_eq!(find("module example.com/m/nest\n", required, "New"), None);
        // But not without a sum of its contents.
        sum.set("");
        assert_eq!(find("module example.com/m/nest\n", required, "New").as_deref(), added);
        // Upstream reads these otherwise than guff does.
        for own in ["", "frob\n", "module \"example.com/m/nest\"\n"] {
            assert_eq!(find(own, "", "New"), None, "{own}");
        }
    }

    #[test]
    fn matches_path_as_upstream() {
        for (ident, path, want) in [
            ("dag", "dagger.io/dagger/dag", true),
            ("ext", "example.com/go-ext", true),
            ("goext", "example.com/go-ext", true),
            ("yaml", "gopkg.in/yaml.v3", true),
            ("cloudbilling", "google.golang.org/api/cloudbilling/v1", true),
            ("foo", "a/foo/b/c", false),
            ("Foo", "a/foo", true),
            ("oo", "a/foo", false),
        ] {
            assert_eq!(matches_path(ident, path), want, "{ident} {path}");
        }
    }

    #[test]
    fn can_use_as_upstream() {
        let file = Path::new("/m/p/a.go");
        for (dir, want) in [
            ("/m/x/internal/y", false),
            ("/m/internal/y", true),
            ("/m/p/internal", true),
            ("/m/p/q/internal", false),
            ("/m/vendor/x", true),
            ("/m/x/vendor", true),
            ("/m/x/vendor/y", false),
            ("/m/x/internal", false),
        ] {
            assert_eq!(can_use(file, Path::new(dir)), want, "{dir}");
        }
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn a_cached_module_whose_path_extends_a_local_one() {
        let cache = tempfile::tempdir().unwrap();
        for dir in ["example.com/m@v1.0.0", "example.com/m/sub@v1.0.0", "example.com/other@v1.0.0", "example.com/!big@v1.0.0"] {
            std::fs::create_dir_all(cache.path().join(dir)).unwrap();
        }
        // Versions of the module itself and modules below it keep its paths.
        assert!(!cache_extends(cache.path(), "example.com/m"));
        assert!(!cache_extends(cache.path(), "example.org/m"));
        std::fs::create_dir_all(cache.path().join("example.com/mx@v1.0.0")).unwrap();
        assert!(cache_extends(cache.path(), "example.com/m"));
        // Escaped as the module cache has it.
        assert!(!cache_extends(cache.path(), "example.com/Big"));
        std::fs::create_dir_all(cache.path().join("example.com/!bigger@v1.0.0")).unwrap();
        assert!(cache_extends(cache.path(), "example.com/Big"));
    }

    #[test]
    fn a_directory_of_a_cached_module_extends_a_local_one_below_it() {
        let cache = tempfile::tempdir().unwrap();
        for dir in ["example.com/!org/repo@v1.0.0/sdk/go", "example.com/!org/repo@v1.1.0/a/Sdk", "example.com/!org/repo2@v1.0.0/sdkgo"] {
            std::fs::create_dir_all(cache.path().join(dir)).unwrap();
        }
        assert!(!cache_extends(cache.path(), "example.com/Org/repo/sdk"));
        assert!(!cache_extends(cache.path(), "example.com/Org/repo/a/Sdk"));
        // In any version of it.
        std::fs::create_dir_all(cache.path().join("example.com/!org/repo@v1.1.0/sdkgo/client")).unwrap();
        assert!(cache_extends(cache.path(), "example.com/Org/repo/sdk"));
        assert!(!cache_extends(cache.path(), "example.com/Org/repo/a/Sdk"));
        std::fs::create_dir_all(cache.path().join("example.com/!org/repo@v1.0.0/a/Sdkgo")).unwrap();
        assert!(cache_extends(cache.path(), "example.com/Org/repo/a/Sdk"));
    }
}
