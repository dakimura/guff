//! The errors of `cmd/go`'s build action for a listing `go list` answered.
//!
//! golangci-lint has `go list` build what it lists (`-compiled`, and `-export`
//! for a linter that needs types). guff's own `go list` does not, since that
//! is what makes it slow, so the errors only a build shows are missing from
//! its answer. [`crate::list_packages`] works them out as it lists; this is the
//! same for the packages of a request it left to `go list` (a `go.mod` before
//! go 1.17, a build flag, an import cycle elsewhere in the tree, …).
//!
//! What a package consists of is taken from the answer. Only the files named
//! there are read, so no build constraint is evaluated a second time.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use guff_build::func_bodies::may_have_bodyless_func;
use guff_build::go_source::{debug_directives, DebugDirective};
use guff_build::Directive;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::funcbody::{self, Variant};
use crate::godebug::GodebugTable;
use crate::list::{short_path, ListError};
use crate::modmeta;

/// A package of the answer that `cmd/go` would build.
pub struct BuiltPackage<'a> {
    /// `ImportPath`, with the ` [P.test]` of a test variant.
    pub id: &'a str,
    pub dir: &'a Path,
    /// `GoFiles` and `CgoFiles`, absolute.
    pub go_files: &'a [PathBuf],
    /// There is a `CgoFiles`, `CFiles`, `SFiles`, `SysoFiles`, … entry, which
    /// keeps `cmd/go` from passing `-complete` to the compiler.
    pub has_non_go: bool,
    /// Whether to look for functions without a body. An error the compiler has
    /// for a dependency is not told (see [`crate::list_packages`]).
    pub check_bodies: bool,
}

/// What the build of each of `packages` fails with, in their order. Whether the
/// build of a package is reached at all is [`unreached`]'s to say.
///
/// `src_dir` is the directory `go list` ran in, and `goroot` tells the one of
/// the toolchain that ran. It is asked once a `//go:debug` turns up: the table
/// of settings changes from release to release.
pub fn build_errors(
    packages: &[BuiltPackage<'_>],
    src_dir: &Path,
    goroot: &(dyn Fn() -> Option<PathBuf> + Sync),
) -> Vec<Option<String>> {
    // `P` and `P [P.test]` share most of their files: each is read once.
    let bodies: FxHashSet<&Path> = packages
        .iter()
        .filter(|p| p.looks_for_bodies())
        .flat_map(|p| p.go_files.iter().map(PathBuf::as_path))
        .collect();
    let paths: FxHashSet<&Path> = packages.iter().flat_map(|p| p.go_files.iter().map(PathBuf::as_path)).collect();
    let facts: FxHashMap<&Path, FileFacts> = paths
        .into_par_iter()
        .filter_map(|path| {
            let facts = funcbody::with_source(path, |src| FileFacts {
                directives: debug_directives(src),
                may_lack_body: bodies.contains(path) && may_have_bodyless_func(src),
            })?;
            (!facts.directives.is_empty() || facts.may_lack_body).then_some((path, facts))
        })
        .collect();
    if facts.is_empty() {
        return vec![None; packages.len()];
    }

    let table: OnceLock<Option<GodebugTable>> = OnceLock::new();
    packages
        .par_iter()
        .map(|p| {
            if !p.go_files.iter().any(|f| facts.contains_key(f.as_path())) {
                return None;
            }
            let pos_dir = short_path(p.dir, src_dir);
            let directives = package_directives(p, &facts);
            let debug = (!directives.is_empty())
                .then(|| {
                    table
                        .get_or_init(|| {
                            let goroot = goroot()?;
                            GodebugTable::load(&goroot, &modmeta::goroot_version(&goroot))
                        })
                        .as_ref()?
                        .check_directives(&directives, &pos_dir, p.id)
                })
                .flatten();
            debug.or_else(|| body_error(p, &facts, &pos_dir).map(|e| e.msg))
        })
        .collect()
}

/// What a file has that may fail a build.
struct FileFacts {
    directives: Vec<DebugDirective>,
    may_lack_body: bool,
}

impl BuiltPackage<'_> {
    fn looks_for_bodies(&self) -> bool {
        self.check_bodies && !self.has_non_go
    }
}

/// `ptest.Internal.Build.Directives` is the production list followed by
/// `TestDirectives`, each in the order of the file names.
fn package_directives(p: &BuiltPackage<'_>, facts: &FxHashMap<&Path, FileFacts>) -> Vec<Directive> {
    let mut files: Vec<(&str, &FileFacts)> = p
        .go_files
        .iter()
        .filter_map(|f| Some((f.file_name()?.to_str()?, facts.get(f.as_path())?)))
        .collect();
    files.sort_by_key(|(name, _)| (name.ends_with("_test.go"), *name));
    files
        .into_iter()
        .flat_map(|(name, facts)| {
            facts.directives.iter().map(|d| Directive {
                text: d.text.clone(),
                file: name.to_string(),
                line: d.line,
                column: d.column,
            })
        })
        .collect()
}

fn body_error(p: &BuiltPackage<'_>, facts: &FxHashMap<&Path, FileFacts>, pos_dir: &str) -> Option<ListError> {
    let suspect = |f: &PathBuf| facts.get(f.as_path()).is_some_and(|f| f.may_lack_body);
    if !p.looks_for_bodies() || !p.go_files.iter().any(suspect) {
        return None;
    }
    let names: Vec<String> = base_names(p.go_files).map(str::to_string).collect();
    funcbody::scan_files(p.dir, &names, || false)?.error(&names, Variant::Internal, pos_dir, p.id)
}

fn base_names(files: &[PathBuf]) -> impl Iterator<Item = &str> {
    files.iter().filter_map(|f| f.file_name()?.to_str())
}

/// Whether a package of these `deps` is not built because one of them is in
/// `failed`.
///
/// `(*Builder).Do` runs an action only when none of its dependencies failed
/// (`a.Failed == nil`), and a failure propagates to every action it triggers.
/// So a package whose (transitive) import has an error never reaches
/// `checkDirectives`: its own invalid `//go:debug` goes unreported. `deps`
/// includes the test variants an xtest imports, so a failing `P` or
/// `P [P.test]` also silences `P_test [P.test]`.
pub fn unreached<'a>(deps: impl IntoIterator<Item = &'a str>, failed: &FxHashSet<String>) -> bool {
    deps.into_iter().any(|d| failed.contains(d))
}
