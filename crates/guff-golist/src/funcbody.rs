//! `missing function body`: the compile error `go list -export` attaches to a
//! package that declares a function without a body.
//!
//! go/packages runs `go list -export` whenever golangci-lint loads export data
//! (any linter built with `WithLoadForGoAnalysis()`), and `-export` compiles
//! every listed package. `cmd/compile` (`noder/writer.go funcExt`) rejects a
//! body-less function when `cmd/go` passed `-complete` — no assembly, C,
//! `.syso` or cgo file in the package (`work/gc.go`) — unless a
//! `//go:linkname` names it. The failure becomes the package's `Error`:
//!
//! ```text
//! # example.com/m/a [example.com/m/a.test]
//! a/a_test.go:9:6: missing function body
//! ```
//!
//! and golangci-lint reports that as one `typecheck` issue, which deletes every
//! other finding of the run. go/types says nothing about such a function, so
//! guff linted the package as if it compiled.
//!
//! Only the shape whose whole compiler output is these lines is reproduced.
//! Anything that makes the compiler say something else — a type error
//! (`generic function is missing function body`, `func init must have a
//! body`), a `//go:linkname` it refuses, a `//go:` comment after code
//! (`misplaced compiler directive`), a `//line` directive that moves the
//! positions, two errors on one line — leaves the package alone, which is
//! what guff did before. A package that is ill-typed for another reason gets
//! the compiler's type errors upstream; guff, which does not print type
//! errors (`guff_lint::typecheck`), prints this line instead — still a lone
//! `typecheck` issue, with other text.
//!
//! # Order
//!
//! The writer visits package-scope objects in name order (`scope.Names()`),
//! a type's methods with the type, and `base.FlushErrors` sorts by position —
//! where a file's index is the order in which its first error was reported.
//! So within a file the errors are in line order, and the files are in the
//! order of their alphabetically first failing declaration; the tenth error
//! in visit order is also where `too many errors` stops. An object that
//! something visited earlier refers to is written right then, out of name
//! order. That is not modelled: when the order matters (errors in two files,
//! or ten of them) and a failing name or receiver type is mentioned anywhere
//! but its own declarations, or is an alias, the package is left alone.

use std::path::Path;

use guff_build::func_bodies::{self, FileFuncs};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::list::ListError;

/// The compiler stops at the tenth error with `too many errors` at its
/// position (`base.ErrorfAt`, `go build` passes no `-e`).
const MAX_ERRORS: usize = 10;

/// Extensions `go/build` files under `CFiles`, `CXXFiles`, `MFiles`, `FFiles`,
/// `SFiles`, `SysoFiles`, `SwigFiles` and `SwigCXXFiles` — any of them keeps
/// `cmd/go` from passing `-complete`.
const EXT_FILE_EXTENSIONS: &[&str] = &[
    "c", "cc", "cpp", "cxx", "m", "s", "S", "sx", "f", "F", "for", "f90", "syso", "swig",
    "swigcxx",
];

/// The scanned Go files of one directory: taken only for a pattern root or a
/// dependency in a module without a version (`GodebugCheck::checks`), and only
/// when some file may declare a function without a body.
pub(crate) struct PackageScan {
    /// Base name → scan; `None` for a file that did not scan cleanly.
    files: FxHashMap<String, Option<FileFuncs>>,
    /// A non-Go file the compiler is not given (`-complete` is off for the
    /// production package and `P [P.test]`; `P_test` is built without them).
    ext_files: bool,
}

/// `f` of the bytes of `path`, from the stash when the whole file is there.
pub(crate) fn with_source<R>(path: &Path, f: impl Fn(&[u8]) -> R) -> Option<R> {
    guff_build::source_stash::peek(path, &f).or_else(|| std::fs::read(path).ok().map(|b| f(&b)))
}

/// Scan `pkg`'s Go files, or `None` when none of them can hold a body-less
/// function (the common case, decided by a line scan).
pub(crate) fn scan_package(
    ctxt: &guff_build::Context,
    pkg: &guff_build::Package,
) -> Option<PackageScan> {
    // `//go:wasmimport` functions have no body by design, and only GOARCH
    // wasm honours the directive.
    if ctxt.goarch == "wasm" {
        return None;
    }
    let names: Vec<String> =
        [&pkg.go_files, &pkg.test_go_files, &pkg.xtest_go_files].into_iter().flatten().cloned().collect();
    scan_files(&pkg.dir, &names, || !pkg.cgo_files.is_empty() || has_ext_files(ctxt, &pkg.dir))
}

/// [`scan_package`] for the files called `names` in `dir`; `ext_files` tells
/// [`PackageScan::ext_files`], and is asked only when it matters.
pub(crate) fn scan_files(
    dir: &Path,
    names: &[String],
    ext_files: impl FnOnce() -> bool,
) -> Option<PackageScan> {
    let suspect = |n: &String| with_source(&dir.join(n), func_bodies::may_have_bodyless_func);
    if !names.iter().any(|n| suspect(n).unwrap_or(false)) {
        return None;
    }
    let files = names
        .iter()
        .map(|n| (n.clone(), with_source(&dir.join(n), func_bodies::scan).flatten()))
        .collect();
    Some(PackageScan { files, ext_files: ext_files() })
}

/// Whether `dir` holds a non-Go source file for this GOOS/GOARCH. Build
/// constraints inside the file are not read, so a file they exclude still
/// counts — the package is then left alone.
fn has_ext_files(ctxt: &guff_build::Context, dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    entries.flatten().any(|e| {
        let name = e.file_name();
        let Some(name) = name.to_str() else {
            return false;
        };
        if name.starts_with('_') || name.starts_with('.') {
            return false;
        }
        let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
        EXT_FILE_EXTENSIONS.contains(&ext)
            && e.file_type().is_ok_and(|t| !t.is_dir())
            && ctxt.good_os_arch_file(name, &mut None)
    })
}

/// The names in `dir` with an extension [`has_ext_files`] looks at, sorted,
/// whatever GOOS/GOARCH they are for: what a cached listing compares to know
/// that its answer still holds.
pub fn non_go_sources(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            n.rsplit_once('.').is_some_and(|(_, ext)| EXT_FILE_EXTENSIONS.contains(&ext))
        })
        .collect();
    names.sort();
    names
}

/// Whether every key in `errors` (a function's name, a method's receiver
/// type) is visited at its own place in `scope.Names()`: it is no alias, and
/// the identifier occurs only where it is declared (the function's name, the
/// type's spec, its methods' receivers).
fn visit_order_is_name_order(
    scans: &[(&str, &FileFuncs)],
    errors: &[(&str, usize, usize, usize)],
) -> bool {
    let mut uses: FxHashMap<&str, u32> = FxHashMap::default();
    let mut decls: FxHashMap<&str, u32> = FxHashMap::default();
    for (_, s) in scans {
        if errors.iter().any(|e| s.aliases.iter().any(|a| a == e.0)) {
            return false;
        }
        for (name, n) in &s.idents {
            *uses.entry(name.as_str()).or_insert(0) += n;
        }
        for f in &s.funcs {
            let key = if f.method { &f.recv_type } else { &f.name };
            *decls.entry(key.as_str()).or_insert(0) += 1;
        }
        for t in &s.types {
            *decls.entry(t.as_str()).or_insert(0) += 1;
        }
    }
    errors
        .iter()
        .all(|e| uses.get(e.0).copied().unwrap_or(0) <= decls.get(e.0).copied().unwrap_or(0))
}

/// Which of the three packages `go list -test` builds from a directory.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Variant {
    /// `P` and `P [P.test]`: compiled with the directory's non-Go files.
    Internal,
    /// `P_test [P.test]`: built fresh, with no `SFiles` and the like.
    External,
}

impl PackageScan {
    /// The package error for the Go files `files` (base names), if any.
    /// `pos_dir` and `desc` as for `//go:debug` (`GodebugCheck::error`).
    pub(crate) fn error(
        &self,
        files: &[String],
        variant: Variant,
        pos_dir: &str,
        desc: &str,
    ) -> Option<ListError> {
        if variant == Variant::Internal && self.ext_files {
            return None;
        }
        let scans: Vec<(&str, &FileFuncs)> = files
            .iter()
            .map(|f| Some((f.as_str(), self.files.get(f)?.as_ref()?)))
            .collect::<Option<_>>()?;
        if !scans.iter().any(|(_, s)| s.has_bodyless()) {
            return None;
        }
        if scans.iter().any(|(_, s)| s.misplaced_directive) {
            return None;
        }

        // `collectDecls`: a directive the compiler refuses is an error of its
        // own, so the package is left alone.
        let mut scope: FxHashSet<&str> = FxHashSet::default();
        for (_, s) in &scans {
            scope.extend(s.funcs.iter().filter(|f| !f.method).map(|f| f.name.as_str()));
            scope.extend(s.vars.iter().map(String::as_str));
        }
        let mut linked: FxHashSet<&str> = FxHashSet::default();
        for (_, s) in &scans {
            for l in &s.linknames {
                if !matches!(l.fields[0].as_str(), "go:linkname" | "go:linknamestd")
                    || !(2..=3).contains(&l.fields.len())
                    || !s.imports_unsafe
                {
                    return None;
                }
                if l.fields
                    .get(2)
                    .is_some_and(|r| r.contains('[') && r.contains(']'))
                {
                    return None;
                }
                let local = l.fields[1].as_str();
                if !scope.contains(local) || !linked.insert(local) {
                    return None;
                }
            }
        }

        // (visit key, file index, line, column)
        let mut errors: Vec<(&str, usize, usize, usize)> = Vec::new();
        for (i, (_, s)) in scans.iter().enumerate() {
            for f in &s.funcs {
                if f.has_body || f.name == "_" || (!f.method && linked.contains(f.name.as_str())) {
                    continue;
                }
                // Reported by the type checker, which stops the compile first.
                if f.generic || (!f.method && f.name == "init") {
                    return None;
                }
                if s.line_directive {
                    return None;
                }
                let key = if f.method { &f.recv_type } else { &f.name };
                errors.push((key.as_str(), i, f.line, f.column));
            }
        }
        if errors.is_empty() {
            return None;
        }
        // `base.ErrorfAt` drops an equal error on the line of the last one.
        let mut lines: Vec<(usize, usize)> = errors.iter().map(|e| (e.1, e.2)).collect();
        lines.sort_unstable();
        if lines.windows(2).any(|w| w[0] == w[1]) {
            return None;
        }
        // Which errors are printed, and how the files are ordered, follow the
        // visit order. Name order is that order only for an object nothing
        // else names: a reference writes it first.
        let multi_file = errors.iter().any(|e| e.1 != errors[0].1);
        if (multi_file || errors.len() >= MAX_ERRORS) && !visit_order_is_name_order(&scans, &errors) {
            return None;
        }
        // Visit order; the tenth error ends the compile (`base.ErrorfAt`).
        errors.sort();
        let too_many = errors.get(MAX_ERRORS - 1).copied();
        errors.truncate(MAX_ERRORS);
        // A file's rank is its first failing declaration in visit order.
        let mut first: FxHashMap<usize, (&str, usize)> = FxHashMap::default();
        for &(key, i, _, _) in &errors {
            first.entry(i).or_insert((key, i));
        }
        errors.sort_by_key(|&(_, i, line, col)| (first[&i], line, col));
        let pos = |i: usize, line: usize, col: usize| format!("{pos_dir}/{}:{line}:{col}", scans[i].0);
        let mut msg = format!("# {desc}");
        for &(_, i, line, col) in &errors {
            msg.push_str(&format!("\n{}: missing function body", pos(i, line, col)));
        }
        if let Some((_, i, line, col)) = too_many {
            msg.push_str(&format!("\n{}: too many errors", pos(i, line, col)));
        }
        // No position: golangci-lint anchors it to line 1 of the first file.
        Some(ListError {
            pos: String::new(),
            msg,
            from_build: true,
        })
    }
}
