//! The `typecheck` pseudo linter — golangci-lint's
//! `pkg/goanalysis/pkgerrors` plus the four lines of `InvalidIssue` that make
//! it override everything else.
//!
//! It is not a linter and there is no analyzer behind it: the findings are the
//! *package loader's* errors, rendered as issues. golangci-lint reports them
//! whatever the enabled set is, because a package that does not build makes
//! every other answer unreliable.
//!
//! # Type errors are reported too (issue #332)
//!
//! `packages.Error` carries both what `go list` said about a package and what
//! the type checker said about its source. Until 2026-12-19 this module
//! emitted only the first, on two grounds: a type error carries *guff's*
//! wording, not the compiler's, and a `typecheck` issue deletes every other
//! issue in the run ([`keep_only_typecheck`]), so a wrong one empties the
//! report; and with more than one ill-typed package upstream's own set is a
//! race (below). Both are compatibility arguments, and #332 showed their cost:
//! guff printed `0 issues.` and exited 0 on code that does not compile, the
//! one answer a CI gate must never give.
//!
//! Upstream's text is not go/types' either. With a linter that needs export
//! data, go/packages runs `go list -export`, which compiles each root; a
//! compile failure becomes the root's `go list` error, `# <ID>` and the
//! compiler's lines. guff takes those of a syntax error from the compiler, and
//! rebuilds the others from its own type checker
//! (`TypecheckEnv::compile_errors`, `compile_error` in guff-packages) and it
//! reaches this module as an [`ErrorKind::List`] error like any other. Syntax
//! errors are [`ErrorKind::Parse`] errors as well, one issue each at go/parser's
//! position, as golangci-lint's `loadFromSource` reports them.
//!
//! A run whose linters need no export data (`fast` ones, revive) has no such
//! error, nor the one of a `//go:embed` outside a test file that matches
//! nothing: `go list` resolves those only with `-export`. It resolves the test
//! files' always, and checks `//go:debug` always.
//!
//! What still differs is listed in
//! `crates/guff-packages/tests/testdata/compile_errors/README.md`; each of
//! those still fails the run, with a differently worded issue or one fewer.
//!
//! # There is no set to match once more than one package is ill-typed
//!
//! The section above used to end on why emitting type errors could not close a
//! corpus target like dagger (2026-09-08, 186 ill-typed packages of 481). That
//! remains true; what changed is that guff now fails such a run instead of
//! staying silent. The measurement:
//!
//! `loadingPackage.analyze` runs a package's actions in an `errgroup`, and an
//! ill-typed package makes every one of them fail with `IllTypedError`. On the
//! first such failure it calls the **run-wide** `cancel()`, and every package
//! that has not started yet returns at `case <-ctx.Done()`. So the typecheck
//! issues upstream prints are the ones from whichever ill-typed packages happen
//! to win the race, and nothing else in the run survives `keep_only_typecheck`.
//!
//! Measured 2026-09-10 — twelve packages importing a module that does not
//! exist, plus one clean package with two staticcheck findings, eight
//! consecutive runs of golangci-lint 2.12.2:
//!
//! ```text
//! run1: {bad8}         run3: {bad1 bad11}   run5: {bad6 bad8}   run7: {bad6}
//! run2: {bad1}         run4: {bad2}         run6: {bad4 bad6}   run8: {bad2 bad5 bad6}
//! ```
//!
//! Eight runs, eight different sets, one typecheck issue per package that made
//! it, and the clean package's two findings deleted every time.
//! `--concurrency=1` does not settle it either (four runs: `bad9 bad9 bad7
//! bad10`) — it is the iteration order of the package set, not the parallelism.
//! dagger behaves the same way at scale: four `./...` runs gave 2, 4, 2 and 8
//! issues over file sets with almost nothing in common. **A tool cannot be compatible with a
//! reference that is not a function of the tree**, so the target was excluded
//! (`corpus/README.md`) rather than chased. Emitting type errors here would not
//! close such a target; it would only trade guff's findings for a different
//! coin flip.
//!
//! The line is at *two*: with exactly one ill-typed package the same repro
//! prints the same single issue six times out of six (and still deletes the
//! clean package's findings). That is why harness, ollama, signoz and
//! inspektor-gadget could be excluded on a *stated* "the whole report is one
//! typecheck finding" — each of them collapses at one point. dagger has 186.
//!
//! # History: when this module was inert on a default run (2026-08)
//!
//! Kept for the measurements. Since then the native lister resolves embed
//! patterns and `//go:debug` directives itself, and type errors are emitted
//! (above); the present tense below is that of 2026-08.
//!
//! guff's package lister has been **native** by default since 2026-07-31
//! (`NativeListMode::from_env` answers `On` when `GUFF_NATIVE_LIST` is unset),
//! and `guff-golist` does not look at `//go:embed` at all — the word does not
//! appear in the crate. So the one error class this module emits is never
//! produced under the default lister, and `issues_from_package_errors` returns
//! an empty vector on every corpus target.
//!
//! With `GUFF_NATIVE_LIST=0`, which routes the load back through `go list`, the
//! two tools agree on all eight measured shapes — including the ones where the
//! typecheck issue deletes another linter's finding. That is what pins this
//! code: the emitter and the override are right, and what is missing is one
//! named thing, embed-pattern resolution in the native lister.
//!
//! The exception is an **import cycle**: the native lister cannot phrase it
//! (which package carries the error, and its import stack, follow `cmd/go`'s
//! load order), so it bails with `BailReason::ImportCycle` and the load goes
//! through `go list`, whose error reaches this module with an empty position —
//! see [`anchor_to_first_file`].
//!
//! One detail for whoever writes it: `go list -e -json=<fields>` only *computes*
//! the error when **`EmbedFiles`** is among the requested fields.
//! `EmbedPatterns` alone is not enough — measured with four field lists — and
//! asking for it costs nothing (prometheus `./...`, 0.32s vs 0.21s, inside the
//! noise). guff's own field list already asks for both.
//!
//! # A broken dependency shows on the root that imports it
//!
//! A package that is not itself linted still fails the roots that import it.
//! golangci-lint type-checks each root from source with an importer that
//! returns the dependency's `Errors[0]` (`runner_loadingpackage.go`), and
//! go/types wraps it: `could not import example.com/m/a (-: # example.com/m/a
//! ⏎a/a.go:1:1: invalid //go:debug: …)` at the import's path literal. Through
//! a non-root chain it nests, with the middle package's position absolute:
//! `could not import example.com/m/b (/abs/b/b.go:3:8: could not import
//! example.com/m/a (…))`. [`issues_from_import_failures`] rebuilds that from
//! the dependencies' `go list` errors — an invalid `//go:debug`, an embed
//! pattern with no match, a missing package, an import cycle.
//!
//! When the broken package **is** a root of the run, only its own error
//! shows. Not `stackCrusher` (that dedups within one package's list): the
//! runner analyzes a package after its imports (`analyzeRecursive`), and the
//! broken root's failed actions call the run-wide `cancel()` before the
//! importer is reached. Measured with errcheck, ineffassign, staticcheck,
//! govet and unused alike, and four runs out of four. A linted `a [a.test]`
//! counts for importers of plain `a` too: on alertmanager (`ui`'s embed
//! pattern, `ui/web_test.go` present) upstream printed `ui`'s own line alone
//! three times of three. On a two-package toy the race can go either way.
//!
//! A dependency that lists but does not compile fails the same way when the
//! load uses export data: `go list -export` compiles it, and its `Errors[0]`
//! is the compiler's report (`# P⏎a/a.go:3:23: cannot use …`). guff checks
//! dependencies without function bodies, so `with_dependency_compile_errors`
//! in `lib.rs` compiles the local ones itself and adds that report as their
//! `go list` error (issue #351); a function without a body is found by the
//! lister, for a dependency as for a root. A package whose dependency failed is not
//! built at all, so its own errors never show. A syntax error in such a
//! dependency is worded as go/parser's, not as the compiler's. And when
//! every enabled linter asks the runner for `LoadModeSyntax` (revive alone,
//! say — not the same set as `fast`), upstream never type-checks a root and
//! nothing is reported (`SYNTAX_LOAD_MODE_LINTERS` in `lib.rs`).
//!
//! A package made of test files only lists without an error and fails that build
//! as well (`no non-test Go files in <dir>`): [`imported_without_go_files`].
//!
//! # The importer's own errors
//!
//! go/types does not stop at an import that fails. It binds a fake package, in
//! which nothing is looked up, and checks the rest; `pkg.Errors` gets it all and
//! every entry is an issue. So the root of a failed import is checked once more,
//! with the failing paths marked ([`own_errors_of_importers`]). These are
//! go/types' errors: its positions (`Config.go_types_positions`), no limit of
//! ten, `\tother declaration of x` an issue of its own.
//!
//! `extractErrors` then drops the errors that wrap one cause but for the
//! shortest ([`one_per_cause`]): on k3s' `pkg/etcd` eight imports fail over one
//! package, and two issues are left.
//!
//! # cgo failures
//!
//! cgo runs in every load (`go list -compiled`), so a header that is not there
//! or an unknown `C.name` is the package's `go list` error under any linter. The
//! main listing does not run it: the error comes with the answer to the cgo
//! query (`attach_compiled_errors` in guff-packages). `cmd/go` runs cgo on a
//! package only once its dependencies are built. When one failed, the package
//! has neither an error of its own nor cgo's output, whether or not cgo would
//! have liked it, and go/types meets the raw `import "C"`: `could not import C
//! (cgo preprocessing failed)`, next to the failing dependency's. So it does
//! when the package is made of `.go` arguments, because golangci-lint drops the
//! errors that say `# command-line-arguments`.
//!
//! For the same reason the compiler's report on such a package never shows, and
//! the root is type-checked to the end like an importer's
//! ([`type_errors_of_file_arguments`]). With an external test given as well
//! there are two roots that do not import each other, and whether the second is
//! analyzed before the first cancels the run is a race; guff prints both.
//!
//! Not reported: a failure in a cgo dependency outside the user's modules whose
//! API is free of C, which guff does not ask about (`cgo_api` in guff-packages).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use guff_packages::{ErrorKind, Package};

use crate::exclude::Issue;

/// `parseErrorPosition`: `file:line[:column]`, splitting on `:` from the left.
///
/// `go list` reports the file relative to the directory it ran in, so the
/// result is joined onto `base` to match every other issue, which is absolute
/// at this point in the pipeline.
fn parse_position(pos: &str, base: &Path) -> Option<(String, i64, i64)> {
    // A Windows drive prefix (`C:\...`) carries a colon of its own; keep it
    // with the filename so the field split below sees the position fields.
    // Without this, `parts[1]` is the path tail, the line never parses, and
    // every list error of a Windows package is dropped.
    let (drive, rest) = match pos.as_bytes() {
        [d, b':', sep, ..] if d.is_ascii_alphabetic() && (*sep == b'\\' || *sep == b'/') => {
            (&pos[..2], &pos[2..])
        }
        _ => ("", pos),
    };
    let parts: Vec<&str> = rest.split(':').collect();
    if parts.len() == 1 {
        return None; // "no colons"
    }
    let file = format!("{drive}{}", parts[0]);
    let line: i64 = parts[1].parse().ok()?;
    // Upstream reads a column only when there are exactly three fields; with
    // four or more it keeps the line and leaves the column at 0.
    let column = if parts.len() == 3 {
        parts[2].parse().ok()?
    } else {
        0
    };
    let path = Path::new(&file);
    let filename = if path.is_absolute() {
        file
    } else {
        base.join(path).to_string_lossy().into_owned()
    };
    Some((filename, line, column))
}

/// The tail of `extractErrors`: when the package has Go files, an error whose
/// position does not parse is moved to line 1 of the first one and the old
/// position is kept as a prefix of the message —
/// `Msg = fmt.Sprintf("%s: %s", Pos, Msg)`, `Pos = GoFiles[0] + ":1"`.
///
/// An import cycle is the case that needs it: `go list` gives it an empty
/// `Pos`, so golangci-lint prints `a/a.go:1: : import cycle not allowed: …`,
/// leading `: ` included. Without a Go file the error stays unparseable and is
/// dropped below, as upstream logs and drops it.
fn anchor_to_first_file(pos: &str, msg: &str, pkg: &Package, base: &Path) -> (String, String) {
    match pkg.go_files.first() {
        Some(first) if parse_position(pos, base).is_none() => (
            format!("{}:1", first.to_string_lossy()),
            format!("{pos}: {msg}"),
        ),
        _ => (pos.to_string(), msg.to_string()),
    }
}

/// One issue per package that failed to load, deduplicated on
/// `(file, line, column, text)` the way `BuildIssuesFromIllTypedError` does.
///
/// A `go list` error — including the compiler's report on a root that does not
/// type-check (`TypecheckEnv::compile_errors`) — and each syntax error
/// `go/parser` found while golangci-lint parsed the root
/// (`loadingPackage.loadFromSource` → `convertError`). Such a root shows the
/// compiler's report on the same errors as well, in its own words (`# P⏎a.go:5:1:
/// syntax error: unexpected }, expected expression`).
pub fn issues_from_package_errors(
    packages: &[Arc<Package>],
    base: &Path,
    withdrawn: &WithdrawnErrors,
) -> Vec<Issue> {
    let mut seen: HashSet<(String, i64, i64, String)> = HashSet::new();
    let mut out = Vec::new();
    for pkg in packages {
        if withdrawn.cancelled.contains(&pkg.id) {
            continue;
        }
        let withdrawn = withdrawn.builds.contains(&pkg.id);
        for err in &pkg.errors {
            if !matches!(err.kind, ErrorKind::List | ErrorKind::Parse) {
                continue;
            }
            // Of a root that never got built: see [`withdrawn_build_errors`].
            if withdrawn && is_build_error(pkg, err) {
                continue;
            }
            let (pos, msg) = anchor_to_first_file(&err.pos, &err.msg, pkg, base);
            let Some((filename, line, column)) = parse_position(&pos, base) else {
                // Upstream logs an unparseable position and drops the issue.
                continue;
            };
            let key = (filename.clone(), line, column, msg.clone());
            if !seen.insert(key) {
                continue;
            }
            out.push(typecheck_issue(filename, line, column, msg));
        }
    }
    out
}

fn typecheck_issue(filename: String, line: i64, column: i64, text: String) -> Issue {
    Issue {
        from_linter: "typecheck".into(),
        analyzer: "typecheck".into(),
        text,
        severity: String::new(),
        filename,
        line,
        column,
        source_lines: None,
        line_range: None,
        hunk_pos: 0,
        fixes: Vec::new(),
        diagnostic: guff_analysis::Diagnostic::default(),
    }
}

/// Whether `err` is from the build action: the compiler's report, an invalid
/// `//go:debug`, a missing function body, cgo's.
fn is_build_error(pkg: &Package, err: &guff_packages::Error) -> bool {
    err.kind == ErrorKind::List && err.pos.is_empty() && (pkg.cgo_failed || err.msg.starts_with("# "))
}

/// Errors guff knows of and golangci-lint does not print, by the id of the root.
#[derive(Debug, Clone, Default)]
pub struct WithdrawnErrors {
    /// The errors of the build action only: [`withdrawn_build_errors`].
    pub builds: HashSet<String>,
    /// All of them: [`cancelled_roots`].
    pub cancelled: HashSet<String>,
    /// What the imports of a root that does not parse would say: upstream type-checks no such root.
    pub unparsed: HashSet<String>,
}

/// Roots with an error of their own that upstream never gets to, because they
/// import another failing root: that one is analyzed first and cancels the run
/// (see the module doc, "When the broken package is a root of the run"). It
/// prints alone.
///
/// Measured with a refused import, a program imported and an embed pattern
/// without a match, against five ways for the dependency to fail, imported
/// directly and through a third package: 30 of 30 with 2.16.0, and six runs out
/// of six where repeated. As in [`issues_from_import_failures`] the match is on
/// the package path; for `P [P.test]` it is a race that `P` mostly wins. With
/// linters that load syntax only nothing is ordered and either can show, so
/// this is for a run that type-checks its roots.
pub fn cancelled_roots(packages: &[Arc<Package>], all: &[Arc<Package>]) -> HashSet<String> {
    let has_error = |p: &Package| p.errors.iter().any(|e| matches!(e.kind, ErrorKind::List | ErrorKind::Parse));
    let mut own = packages.iter().filter(|p| has_error(p)).peekable();
    if own.peek().is_none() {
        return HashSet::new();
    }
    let by_id: HashMap<&str, &Arc<Package>> = all.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut failures = Failures { by_id: &by_id, memo: HashMap::new() };
    // One without a Go file cancels as well: its error is logged instead
    // (`logged_package_errors`). With `t` made of tests only, `t [t.test]` may
    // import what imports `t`: a ring by path, where upstream mostly prints the
    // import cycle of the one and the `could not import` of the other.
    let failing = FailingRoots::new(packages.iter().filter(|p| has_error(p) || failures.of(p).is_some()), &[]);
    own.filter(|pkg| failing.imports_one_outside_its_ring(pkg)).map(|pkg| pkg.id.clone()).collect()
}

/// The failing roots of a run by package path, and which of them import each
/// other.
///
/// With tests on that is legal: `a [a.test]` imports `b` and `b [b.test]`
/// imports `a`, or more of them in a ring. None of a ring comes first, so
/// "silent because an import fails" must not be said of all of it: the run
/// would print nothing and succeed.
struct FailingRoots<'a> {
    /// The ring a root is in, alone in most cases.
    ring: HashMap<&'a str, usize>,
    /// Packages without a Go file that are no root, by id. With `t` made of
    /// tests only, `t [t.test]` is the root and shares none of its files with
    /// the `t` others import: its failure is not theirs.
    without_go_files: HashSet<&'a str>,
}

impl<'a> FailingRoots<'a> {
    fn new(roots: impl Iterator<Item = &'a Arc<Package>>, all: &'a [Arc<Package>]) -> Self {
        let mut without_go_files: HashSet<&str> =
            all.iter().filter(|p| p.go_files.is_empty()).map(|p| p.id.as_str()).collect();
        let mut index: HashMap<&str, usize> = HashMap::new();
        let mut members: Vec<Vec<&Arc<Package>>> = Vec::new();
        for root in roots {
            without_go_files.remove(root.id.as_str());
            let node = *index.entry(id_path(&root.id)).or_insert(members.len());
            if node == members.len() {
                members.push(Vec::new());
            }
            members[node].push(root);
        }
        let mut imports: Vec<Vec<usize>> = vec![Vec::new(); members.len()];
        let mut importers: Vec<Vec<usize>> = vec![Vec::new(); members.len()];
        for (node, roots) in members.iter().enumerate() {
            let deps = roots.iter().flat_map(|r| r.deps.iter()).filter(|d| !without_go_files.contains(&***d));
            for dep in deps.filter_map(|d| index.get(id_path(d))) {
                if *dep != node {
                    imports[node].push(*dep);
                    importers[*dep].push(node);
                }
            }
        }
        // Strongly connected components (Kosaraju).
        let mut finished = Vec::with_capacity(members.len());
        let mut seen = vec![false; members.len()];
        for start in 0..members.len() {
            if std::mem::replace(&mut seen[start], true) {
                continue;
            }
            let mut stack = vec![(start, 0)];
            while let Some((node, next)) = stack.last_mut() {
                if let Some(&dep) = imports[*node].get(*next) {
                    *next += 1;
                    if !std::mem::replace(&mut seen[dep], true) {
                        stack.push((dep, 0));
                    }
                } else {
                    finished.push(*node);
                    stack.pop();
                }
            }
        }
        let mut ring_of = vec![usize::MAX; members.len()];
        for &start in finished.iter().rev() {
            let mut stack = vec![start];
            while let Some(node) = stack.pop() {
                if ring_of[node] == usize::MAX {
                    ring_of[node] = start;
                    stack.extend(&importers[node]);
                }
            }
        }
        Self { ring: index.into_iter().map(|(path, node)| (path, ring_of[node])).collect(), without_go_files }
    }

    fn imports_one_outside_its_ring(&self, pkg: &Package) -> bool {
        let own = self.ring_of(pkg);
        pkg.deps
            .iter()
            .filter(|d| !self.without_go_files.contains(&***d))
            .map(|d| id_path(d))
            .filter(|path| *path != id_path(&pkg.id))
            .any(|path| self.ring.get(path).is_some_and(|ring| Some(*ring) != own))
    }

    fn ring_of(&self, pkg: &Package) -> Option<usize> {
        self.ring.get(id_path(&pkg.id)).copied()
    }
}

/// Roots whose build `cmd/go` never runs, so the compiler's report that
/// guff rebuilt from its type errors (`TypecheckEnv::compile_errors`) is not
/// upstream's to print. `(*Builder).Do` runs an action only when its
/// dependencies succeeded: a dependency that failed to list (`all`), or a root
/// of this run that does not compile, withdraws it. With the latter, upstream
/// also cancels the run before the importer is analyzed and prints the
/// dependency's line alone, matched on the package path as in
/// [`issues_from_import_failures`] (`P [P.test]` is linted, importers reach
/// `P`). Measured: a root importing a package no module provides prints only
/// `could not import` (cli test `cli_run_reports_a_failing_dependency_on_its_importer`).
pub fn withdrawn_build_errors(packages: &[Arc<Package>], all: &[Arc<Package>]) -> HashSet<String> {
    let failed_ids: HashSet<&str> = all
        .iter()
        .filter(|p| p.errors.iter().any(|e| e.kind == ErrorKind::List))
        .map(|p| p.id.as_str())
        .collect();
    let mut failed_roots = packages
        .iter()
        // The compiler's report is a `List` error; a type error alone (a run
        // that compiles nothing) fails no build.
        .filter(|p| p.errors.iter().any(|e| matches!(e.kind, ErrorKind::List | ErrorKind::Parse)))
        .peekable();
    if failed_ids.is_empty() && failed_roots.peek().is_none() {
        return HashSet::new();
    }
    let failed_roots = FailingRoots::new(failed_roots, all);
    packages
        .iter()
        .filter(|pkg| {
            pkg.deps.iter().any(|d| failed_ids.contains(&**d)) || failed_roots.imports_one_outside_its_ring(pkg)
        })
        .map(|pkg| pkg.id.clone())
        .collect()
}

/// The other branch of `BuildIssuesFromIllTypedError`: a `go list` error whose
/// position does not parse is not an issue but a log line,
/// `lintCtx.Log.Errorf("typechecking error: %s", err.Msg)`, once per distinct
/// message (`uniqReportedIssues[err.Msg]`).
///
/// [`anchor_to_first_file`] gives every error of a package with Go files a
/// position, so what lands here is a root `go list` could not find any file
/// for: a path argument that does not exist. `go list -e` prints one entry
/// per such argument with an empty `Pos` — `stat <abs>: directory not found`
/// for `./nodir`, `./x.go` and an in-module import path, `pattern ./nodir/...:
/// lstat ./nodir/: no such file or directory` for a `...` pattern — and
/// golangci-lint 2.15.0 logs it as
/// `level=error msg="[linters_context] typechecking error: …"`. Since logging
/// at error level sets `reportData.Error`, a run that prints no issue exits
/// with `exitcodes.ErrorWasLogged` (7) rather than 0.
///
/// An argument with no Go files at all (`./emptydir`) never gets here:
/// [`package_loader_error`] fails the load on it first (exit 5).
///
/// What upstream does to the *other* roots of the run is a race: the broken
/// root's actions fail and call the run-wide `cancel()`, and whatever has not
/// started yet is dropped. On a cold cache `./p ./nodir` printed `0 issues.`
/// for a `p` that imports `fmt`; with `p`'s issues already cached, or a `q`
/// with no imports, the finding came through (one run of three). guff keeps
/// the other roots' findings — the answer upstream gives whenever the race
/// lets it — so the run still fails, with 1 instead of 7.
pub fn logged_package_errors(packages: &[Arc<Package>], base: &Path) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    for pkg in packages {
        if !pkg.go_files.is_empty() {
            continue;
        }
        for err in &pkg.errors {
            if err.kind != ErrorKind::List
                || parse_position(&err.pos, base).is_some()
                || err.msg.contains("no Go files")
            {
                continue;
            }
            if seen.insert(err.msg.as_str()) {
                out.push(err.msg.clone());
            }
        }
    }
    out
}

/// golangci-lint's verdicts on the loaded roots before anything is linted,
/// `PackageLoader.loadPackages` → `parseLoadedPackagesErrors` and then
/// `ContextBuilder.Build` (2.15.0):
///
/// - the first root error (in `go list` order, errors in order) that says
///   `no Go files` — `./emptydir`, `.` in a module with no `.go` file — ends
///   the run with `package <PkgPath>: no go files to analyze` (exit 5);
/// - one that says `cannot find package` ends it with that text (exit 3);
/// - errors mentioning `# command-line-arguments` are skipped, like upstream's
///   go1.20 workaround;
/// - with no root left at all (`./...` in a module with no package) the run
///   ends with `no go files to analyze` (exit 5).
///
/// Neither `no non-test Go files` (a test-only directory) nor `build
/// constraints exclude all Go files` contains `no Go files`, so those go on
/// to be linted / logged (see [`logged_package_errors`]). The check comes
/// before the `typechecking error` log: `./nodir ./emptydir` prints only the
/// exit-5 line.
///
/// `<PkgPath>` is `go list`'s `ImportPath`. For an absolute-path argument
/// with no package that is the path itself, which the driver renames to the
/// package path like go/packages (golang.org/issue/33157), so
/// `/abs/m/emptydir` is named `example.com/m/emptydir`.
pub fn package_loader_error(roots: &[Arc<Package>]) -> Option<guff_packages::LoadError> {
    for pkg in roots {
        for err in &pkg.errors {
            if err.msg.contains("# command-line-arguments") {
                continue;
            }
            if err.msg.contains("no Go files") {
                return Some(guff_packages::LoadError::NoGoFiles(Some(pkg.pkg_path.clone())));
            }
            if err.msg.contains("cannot find package") {
                return Some(guff_packages::LoadError::CannotFindPackage(err.msg.clone()));
            }
        }
    }
    roots
        .is_empty()
        .then_some(guff_packages::LoadError::NoGoFiles(None))
}

/// The deduplication of `extractErrors` (`pkgerrors/extract.go`). An error that
/// wraps another (`could not import P (p.go:3:8: …)`) is only kept when the
/// inner one is not in the list itself, and then once for each inner one, the
/// shortest: imports that all fail for the same reason show as one.
///
/// Upstream appends the kept ones in map order; here they are in source order.
fn one_per_cause<T>(errors: Vec<T>, text: impl Fn(&T) -> String) -> Vec<T> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut wrapping: HashMap<String, (usize, usize)> = HashMap::new();
    let mut keep: Vec<bool> = vec![false; errors.len()];
    for (i, err) in errors.iter().enumerate() {
        let full = text(err);
        let cause = stack_crusher(&full);
        if seen.contains(cause) {
            continue;
        }
        if cause != full {
            let shortest = wrapping.entry(cause.to_string()).or_insert((i, full.len()));
            if full.len() < shortest.1 {
                *shortest = (i, full.len());
            }
            continue;
        }
        wrapping.remove(cause);
        seen.insert(full);
        keep[i] = true;
    }
    for (i, _) in wrapping.into_values() {
        keep[i] = true;
    }
    errors.into_iter().zip(keep).filter_map(|(err, keep)| keep.then_some(err)).collect()
}

/// `stackCrusher`: what the outermost parentheses hold, as long as they end the
/// message and hold another error with its position.
fn stack_crusher(msg: &str) -> &str {
    // Where a dot is no newline.
    static POSITION: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^.+\.go:[0-9]+:[0-9]+: .+").expect("valid pattern"));
    let mut msg = msg;
    while let (Some(open), Some(inner)) = (msg.find('('), msg.strip_suffix(')')) {
        match inner.get(open + 1..) {
            Some(frag) if POSITION.is_match(frag) => msg = frag,
            _ => break,
        }
    }
    msg
}

/// A root that some imports fail on, found by [`issues_from_import_failures`].
#[derive(Debug)]
pub struct FailedImporter {
    pub root: Arc<Package>,
    /// The import paths that fail.
    pub paths: Vec<String>,
    /// The `could not import` issues.
    direct: Vec<Issue>,
    /// Those of them whose reason is an error with a position, such as a failed
    /// import in the dependency.
    chained: Vec<Issue>,
}

/// The issues of `importers`, with `own` the other errors of each root by its
/// id. Root by root, each in the order of `extractErrors`: it appends the errors
/// that wrap another one last. An import and the `\tother declaration of x` of
/// its name share a line, and `uniq-by-line` keeps the first.
pub fn issues_of_importers(importers: Vec<FailedImporter>, mut own: HashMap<String, Vec<Issue>>) -> Vec<Issue> {
    let mut out = Vec::new();
    for importer in importers {
        out.extend(importer.direct);
        out.extend(own.remove(&importer.root.id).unwrap_or_default());
        out.extend(importer.chained);
    }
    out
}

/// `could not import P (…)` on the roots whose dependencies failed to list —
/// see the module doc. `roots` are the run's roots, `all` the whole listed
/// graph (each package's `imports` are resolved through it by id).
///
/// A root gets one issue per failing import path, at the first import spec
/// that names it, in file order (go/types' `importPackage` caches the fake
/// package per path, so later specs are silent). A root none of whose
/// dependencies failed — the common case — costs a hash lookup; files are
/// read only once some package in the graph has a `go list` error.
///
/// A root whose only error is withdrawn with its build has none to show in
/// place of its imports', unless it is cancelled: then it shows neither.
pub fn issues_from_import_failures(
    roots: &[Arc<Package>],
    all: &[Arc<Package>],
    withdrawn: &WithdrawnErrors,
) -> Vec<FailedImporter> {
    let mut out = Vec::new();
    if !all
        .iter()
        .chain(roots)
        .any(|p| p.cgo_failed || p.errors.iter().any(|e| e.kind == ErrorKind::List))
    {
        return out;
    }
    let by_id: HashMap<&str, &Arc<Package>> = all.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut failures = Failures {
        by_id: &by_id,
        memo: HashMap::new(),
    };
    let shows_own_error = |failures: &mut Failures, root: &Arc<Package>| {
        failures.own_error(root).is_some()
            && !(withdrawn.builds.contains(&root.id)
                && root.errors.iter().filter(|e| e.kind == ErrorKind::List).all(|e| is_build_error(root, e)))
    };
    let failing: Vec<&Arc<Package>> = roots.iter().filter(|r| failures.of(r).is_some()).collect();
    let failing_roots = FailingRoots::new(failing.iter().copied(), all);
    // Rings one of whose roots has an error of its own to print.
    let own_error_rings: HashSet<usize> = failing
        .iter()
        .filter(|r| shows_own_error(&mut failures, r))
        .filter_map(|r| failing_roots.ring_of(r))
        .collect();

    let mut seen: HashSet<(String, i64, i64, String)> = HashSet::new();
    for root in roots {
        // `loadFromSource` returns before type-checking a package whose
        // `Errors` are already non-empty: a root with its own `go list` error
        // shows that error alone (`issues_from_package_errors`), never an
        // import's. (A root whose invalid `//go:debug` was withdrawn because
        // a dependency failed has none, and does get `could not import`. The
        // same goes for cgo's error.)
        // It does not type-check what does not parse either.
        if shows_own_error(&mut failures, root)
            || withdrawn.unparsed.contains(&root.id)
            || (withdrawn.cancelled.contains(&root.id) && failures.own_error(root).is_some())
        {
            continue;
        }
        // A dependency that is itself linted and fails cancels the run before
        // this root is analyzed: only its own issue prints. Matched on the
        // package path, not the id: with tests on, the linted variant is
        // `P [P.test]` while importers reach plain `P`, and upstream still
        // prints `P`'s line alone (alertmanager's `ui`, 3 runs of 3).
        // In a ring of roots that import each other, one with its own error
        // stands for all.
        let cancelled = failing_roots.imports_one_outside_its_ring(root)
            || failing_roots.ring_of(root).is_some_and(|ring| own_error_rings.contains(&ring));
        if cancelled {
            continue;
        }
        let failing = failures.failing_imports(root);
        if failing.is_empty() {
            continue;
        }
        let paths = failing.iter().map(|f| f.path.clone()).collect();
        let (mut direct, mut chained) = (Vec::new(), Vec::new());
        let full = |f: &FailedImport| format!("{}:{}:{}: {}", f.file, f.line, f.column, f.text);
        for spec in one_per_cause(failing, full) {
            let key = (spec.file.clone(), spec.line, spec.column, spec.text.clone());
            if !seen.insert(key) {
                continue;
            }
            let full = full(&spec);
            let to = if stack_crusher(&full) == full { &mut direct } else { &mut chained };
            to.push(typecheck_issue(spec.file, spec.line, spec.column, spec.text));
        }
        out.push(FailedImporter { root: Arc::clone(root), paths, direct, chained });
    }
    out
}

/// What the type checker says of each root in `importers` besides the imports
/// that fail: `loadFromSource` checks such a root to the end, with a fake
/// package for each of those, and prints every error (`pkg.Errors`).
///
/// These are go/types' errors, not the compiler's report: one issue each, no
/// limit of ten, and `\tother declaration of x` is an error of its own. guff's
/// type checker has the compiler's positions, which are not go/types' for a few
/// expressions (see `crates/guff-packages/tests/testdata/compile_errors/README.md`).
///
/// A root is checked once more for this, whatever the issue cache or the first
/// check had: which imports fail is known only after both.
pub fn own_errors_of_importers(
    importers: &[FailedImporter],
    all: &[Arc<Package>],
    env: &guff_packages::TypecheckEnv,
    base: &Path,
) -> HashMap<String, Vec<Issue>> {
    if importers.is_empty() {
        return HashMap::new();
    }
    let mut env = env.clone();
    env.compile_errors = false;
    env.syntax_only_run = false;
    env.broken_imports =
        Arc::new(importers.iter().map(|i| (i.root.id.clone(), i.paths.clone())).collect());
    let ids: Vec<String> = importers.iter().map(|i| i.root.id.clone()).collect();
    // `cmd/go` does not run cgo on a root with a failed import, whether or not
    // guff's own query did: the files are the user's.
    let uncooked: HashMap<&str, Arc<Package>> = importers
        .iter()
        .map(|i| &i.root)
        .filter(|root| root.has_cgo || !root.cgo_files.is_empty())
        .map(|root| {
            let mut raw = Package::clone(root);
            raw.compiled_go_files = raw.go_files.clone();
            (root.id.as_str(), Arc::new(raw))
        })
        .collect();
    let with_uncooked: Vec<Arc<Package>>;
    let all = if uncooked.is_empty() {
        all
    } else {
        with_uncooked = all.iter().map(|p| uncooked.get(p.id.as_str()).unwrap_or(p).clone()).collect();
        &with_uncooked
    };
    let mut seen: HashSet<(String, i64, i64, String)> = HashSet::new();
    let mut out: HashMap<String, Vec<Issue>> = HashMap::new();
    for pkg in guff_packages::typecheck_roots(all, &ids, guff_packages::LoadMode::NEED_TYPES, &env) {
        out.entry(pkg.id.clone()).or_default().extend(type_error_issues(&pkg, base, &mut seen));
    }
    out
}

/// The type errors of the roots made of `.go` arguments.
///
/// Any other root that does not compile has the compiler's report, a `go list`
/// error, and golangci-lint stops there. It throws that of
/// `command-line-arguments` away ([`guff_packages::is_given_as_files`]), goes on
/// to type-check the root and prints every error of go/types: one issue each,
/// without the limit of ten. What only the compiler refuses is not reported.
/// guff's type checker misses or words a few of them differently, for any
/// package: see `crates/guff-packages/tests/testdata/compile_errors/README.md`.
///
/// `checked` are the roots with the errors of their type check. One with another
/// error is not type-checked upstream; one with an import that fails is among
/// `importers`, and [`own_errors_of_importers`] has its errors.
pub fn type_errors_of_file_arguments(
    checked: &[Arc<Package>],
    importers: &[FailedImporter],
    base: &Path,
) -> Vec<Issue> {
    let mut seen: HashSet<(String, i64, i64, String)> = HashSet::new();
    checked
        .iter()
        .filter(|p| guff_packages::is_given_as_files(p))
        .filter(|p| p.errors.iter().all(|e| e.kind == ErrorKind::Type))
        .filter(|p| importers.iter().all(|i| i.root.id != p.id))
        .flat_map(|p| type_error_issues(p, base, &mut seen))
        .collect()
}

/// An issue for each type error of `pkg`, after the deduplication of
/// `extractErrors` and, through `seen`, that of `BuildIssuesFromIllTypedError`.
fn type_error_issues(
    pkg: &Package,
    base: &Path,
    seen: &mut HashSet<(String, i64, i64, String)>,
) -> Vec<Issue> {
    let errors = pkg.errors.iter().filter(|e| e.kind == ErrorKind::Type).collect();
    let mut out = Vec::new();
    for err in one_per_cause(errors, |e: &&guff_packages::Error| e.to_string()) {
        let (pos, msg) = anchor_to_first_file(&err.pos, &err.msg, pkg, base);
        let Some((filename, line, column)) = parse_position(&pos, base) else {
            continue;
        };
        if seen.insert((filename.clone(), line, column, msg.clone())) {
            out.push(typecheck_issue(filename, line, column, msg));
        }
    }
    out
}

/// Each package that is imported and has no Go file but tests, with the error
/// its build ends in, by id.
///
/// Such a package lists without an error, `go vet` and `go test` having a use
/// for it. Only building it fails (`(*Builder).build`: `NoGoError`), and that
/// `go list -export` does for every package of the graph. Of a package given as
/// a root and imported by none it builds the test variant alone, so nothing is
/// said of it then.
///
/// Looked for among the imports, not in `all`: with its tests linted the plain
/// package is dropped from there (`filter_duplicate_packages`).
pub fn imported_without_go_files(all: &[Arc<Package>]) -> HashMap<String, Arc<Package>> {
    let mut out = HashMap::new();
    for pkg in all.iter().flat_map(|p| p.imports.values()) {
        if !pkg.go_files.is_empty()
            || !pkg.compiled_go_files.is_empty()
            || !pkg.errors.is_empty()
            // SWIG writes the Go files (`UsesSwig` in `(*Builder).build`).
            || pkg.uses_swig
            || pkg.id == "unsafe"
            || pkg.dir.as_os_str().is_empty()
            || out.contains_key(&pkg.id)
        {
            continue;
        }
        // `(*NoGoError).Error`, in its order.
        let ignored = pkg.ignored_files.iter().any(|f| f.extension().is_some_and(|e| e == "go"));
        let what = if ignored { "build constraints exclude all Go files" } else { "no non-test Go files" };
        out.insert(pkg.id.clone(), with_list_error(pkg, format!("{what} in {}", pkg.dir.display())));
    }
    out
}

/// `pkg` with one more error of `go list`, without a position.
pub fn with_list_error(pkg: &Package, msg: String) -> Arc<Package> {
    let mut failed = pkg.clone();
    failed.errors.push(guff_packages::Error { pos: String::new(), msg, kind: ErrorKind::List });
    Arc::new(failed)
}

/// The import path of a package id: `P` for `P [P.test]`.
fn id_path(id: &str) -> &str {
    id.split_once(" [").map_or(id, |(path, _)| path)
}

/// One `could not import` a package's type check would report.
struct FailedImport {
    /// As the import spec names it.
    path: String,
    file: String,
    line: i64,
    column: i64,
    text: String,
}

/// `Errors[0]` of each package as the importer would see it, memoized by id.
struct Failures<'a> {
    by_id: &'a HashMap<&'a str, &'a Arc<Package>>,
    /// `None` while a package is being computed, so an import cycle (which
    /// `go list` reports as an error anyway) cannot recurse forever.
    memo: HashMap<String, Option<String>>,
}

impl Failures<'_> {
    /// The text of the first error golangci-lint's importer would return for
    /// `pkg`: its first `go list` error, else the first import that fails.
    fn of(&mut self, pkg: &Arc<Package>) -> Option<String> {
        if let Some(known) = self.memo.get(&pkg.id) {
            return known.clone();
        }
        self.memo.insert(pkg.id.clone(), None);
        let pkg = self.by_id.get(pkg.id.as_str()).copied().unwrap_or(pkg).clone();
        let failure = match self.own_error(&pkg) {
            Some(err) => Some(err),
            // Not built, so without the compiler's report; but a file that does
            // not parse comes before the imports.
            None => self.failing_imports(&pkg).into_iter().next().map(|f| {
                first_syntax_error(&pkg)
                    .unwrap_or_else(|| format!("{}:{}:{}: {}", f.file, f.line, f.column, f.text))
            }),
        };
        self.memo.insert(pkg.id.clone(), failure.clone());
        failure
    }

    /// The `go list` error of `pkg`, unless it is cgo's and a dependency
    /// failed: cgo never ran then.
    fn own_error(&mut self, pkg: &Package) -> Option<String> {
        let err = pkg.errors.iter().find(|e| e.kind == ErrorKind::List)?;
        if pkg.cgo_failed && pkg.imports.values().any(|imp| self.of(imp).is_some()) {
            return None;
        }
        Some(err.to_string())
    }

    /// Every import path of `pkg` whose package fails, at its first spec, and
    /// `C` with them: see the module doc.
    fn failing_imports(&mut self, pkg: &Arc<Package>) -> Vec<FailedImport> {
        let mut out = Vec::new();
        if !pkg.cgo_failed && !pkg.imports.values().any(|imp| self.of(imp).is_some()) {
            return out;
        }
        let files = if pkg.has_cgo || !pkg.cgo_files.is_empty() { &pkg.go_files } else { &pkg.compiled_go_files };
        let mut done: HashSet<String> = HashSet::new();
        for path in files {
            for (path_lit, line, column) in import_specs(path) {
                if !done.insert(path_lit.clone()) {
                    continue;
                }
                if path_lit == "C" {
                    out.push(FailedImport {
                        file: path.to_string_lossy().into_owned(),
                        line,
                        column,
                        path: path_lit,
                        text: "could not import C (cgo preprocessing failed)".into(),
                    });
                    continue;
                }
                let Some(imp) = pkg.imports.get(&path_lit) else {
                    continue;
                };
                if let Some(inner) = self.of(imp) {
                    out.push(FailedImport {
                        file: path.to_string_lossy().into_owned(),
                        line,
                        column,
                        text: format!("could not import {path_lit} ({inner})"),
                        path: path_lit,
                    });
                }
            }
        }
        out
    }
}

/// The first error of go/parser in the files of `pkg`, with its position.
fn first_syntax_error(pkg: &Package) -> Option<String> {
    pkg.go_files.iter().find_map(|path| {
        let src = std::fs::read(path).ok()?;
        let fset = guff::position::FileSet::new();
        let errs = guff::parser::parse_file(
            &fset,
            &path.to_string_lossy(),
            &src,
            guff::parser::SKIP_OBJECT_RESOLUTION,
        )
        .err()?;
        let first = errs.iter().next()?;
        Some(format!("{}: {}", first.pos, first.msg))
    })
}

/// `(import path, line, column)` of each import spec's path literal, in
/// source order. A file that does not read or parse gives none.
fn import_specs(path: &Path) -> Vec<(String, i64, i64)> {
    let Ok(src) = std::fs::read(path) else {
        return Vec::new();
    };
    let fset = guff::position::FileSet::new();
    let name = path.to_string_lossy();
    let Ok(file) = guff::parser::parse_file(
        &fset,
        &name,
        &src,
        guff::parser::IMPORTS_ONLY | guff::parser::SKIP_OBJECT_RESOLUTION,
    ) else {
        return Vec::new();
    };
    file.imports
        .iter()
        .filter_map(|spec| {
            let lit = &spec.path.value;
            let unquoted = lit.get(1..lit.len().checked_sub(1)?)?;
            let pos = fset.position(spec.path.value_pos);
            Some((unquoted.to_string(), pos.line as i64, pos.column as i64))
        })
        .collect()
}

/// `InvalidIssue`, whose first four lines are the whole rule:
///
/// ```go
/// tcIssues := filterIssuesUnsafe(issues, func(i *result.Issue) bool {
///     return i.FromLinter == typeCheckName
/// })
/// if len(tcIssues) > 0 { return tcIssues, nil }
/// ```
///
/// One package that does not build silences **every** linter finding in the
/// run, including findings in packages that build fine and were never near it.
/// Measured: linting `./b/... ./c/...` where only `b` has a bad `//go:embed`
/// prints `b`'s typecheck error and drops `c`'s errorlint finding entirely.
///
/// It sits fourth in upstream's processor list — after `Cgo`, before every
/// exclusion — so the decision is made on the raw issue list and an
/// `exclude-rules` entry cannot bring the other findings back.
pub fn keep_only_typecheck(issues: &mut Vec<Issue>) {
    if issues.iter().any(|i| i.from_linter == "typecheck") {
        issues.retain(|i| i.from_linter == "typecheck");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn import_issues(roots: &[Arc<Package>], all: &[Arc<Package>], withdrawn: &WithdrawnErrors) -> Vec<Issue> {
        issues_of_importers(issues_from_import_failures(roots, all, withdrawn), HashMap::new())
    }

    #[test]
    fn importers_report_one_after_the_other() {
        let issue = |text: &str| typecheck_issue("r.go".into(), 1, 1, text.into());
        let importer = |id: &str| FailedImporter {
            root: Arc::new(Package { id: id.into(), ..Package::default() }),
            paths: Vec::new(),
            direct: vec![issue(&format!("{id} direct"))],
            chained: vec![issue(&format!("{id} chained"))],
        };
        let own = ["y", "x"].map(|id| (id.to_string(), vec![issue(&format!("{id} own"))]));
        let issues = issues_of_importers(vec![importer("x"), importer("y")], HashMap::from(own));
        let texts: Vec<&str> = issues.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["x direct", "x own", "x chained", "y direct", "y own", "y chained"]);
    }

    #[test]
    fn errors_with_one_cause_show_once() {
        fn kept<'a>(errors: &[&'a str]) -> Vec<&'a str> {
            one_per_cause(errors.to_vec(), |e| (*e).to_string())
        }
        let tip = "/m/c/c.go:3:8: could not import m/a (-: # m/a\n./a.go:1:2: undefined: x)";
        let c = format!("/m/r.go:3:2: could not import m/c ({tip})");
        let d = format!("/m/r.go:4:2: could not import m/longer ({tip})");
        let e = format!("/m/r.go:5:2: could not import m/e (/m/e/e.go:3:8: could not import m/c ({tip}))");
        // The compiler's report has no position of its own in front.
        assert_eq!(stack_crusher(tip), tip);
        assert_eq!(stack_crusher(&e), tip);
        assert_eq!(kept(&[&e, &d, &c, "/m/r.go:9:1: undefined: y"]), [c.as_str(), "/m/r.go:9:1: undefined: y"]);
        // The cause itself wins, before and after.
        assert_eq!(kept(&[&c, tip, &d]), [tip]);
        // An equal error twice is one.
        assert_eq!(kept(&[tip, tip]), [tip]);
        assert_eq!(stack_crusher("a.go:1:2: f (b.go:3: x)"), "a.go:1:2: f (b.go:3: x)");
        assert_eq!(stack_crusher(")("), ")(");
    }

    #[test]
    fn parse_position_takes_two_or_three_fields() {
        let base = Path::new("/m");
        // `base.join` renders with the platform separator; compare slashed.
        let slashed = |p: Option<(String, i64, i64)>| {
            p.map(|(f, l, c)| (f.replace('\\', "/"), l, c))
        };
        assert_eq!(
            slashed(parse_position("ui/web.go:31:12", base)),
            Some(("/m/ui/web.go".into(), 31, 12))
        );
        // A position with no column is upstream's `len(parts) == 2` case.
        assert_eq!(
            slashed(parse_position("ui/web.go:31", base)),
            Some(("/m/ui/web.go".into(), 31, 0))
        );
        // An absolute path is left alone.
        assert_eq!(
            parse_position("/abs/x.go:1:2", base),
            Some(("/abs/x.go".into(), 1, 2))
        );
        // "no colons", an unparseable line or column are dropped.
        assert_eq!(parse_position("ui/web.go", base), None);
        assert_eq!(parse_position("", base), None);
        assert_eq!(parse_position("ui/web.go:x", base), None);
        assert_eq!(parse_position("ui/web.go:1:x", base), None);
        // A fourth field is not an error upstream: the column is just not read.
        assert_eq!(
            slashed(parse_position("ui/web.go:1:2:3", base)),
            Some(("/m/ui/web.go".into(), 1, 0))
        );
        // A Windows drive prefix keeps its colon with the filename.
        let parsed = parse_position("C:\\m\\a.go:1:2", base).expect("drive position parses");
        assert_eq!((parsed.1, parsed.2), (1, 2));
        assert!(parsed.0.ends_with("a.go"), "{}", parsed.0);
    }

    #[test]
    fn package_loader_error_follows_parse_loaded_packages_errors() {
        use guff_packages::LoadError;
        let pkg = |path: &str, msgs: &[&str]| {
            Arc::new(Package {
                id: path.into(),
                pkg_path: path.into(),
                errors: msgs
                    .iter()
                    .map(|m| guff_packages::Error {
                        pos: String::new(),
                        msg: (*m).into(),
                        kind: ErrorKind::List,
                    })
                    .collect(),
                ..Package::default()
            })
        };
        let found = |roots: &[Arc<Package>]| match package_loader_error(roots) {
            None => "none".to_string(),
            Some(LoadError::NoGoFiles(p)) => format!("5 {p:?}"),
            Some(LoadError::CannotFindPackage(m)) => format!("3 {m}"),
            Some(other) => format!("? {other}"),
        };
        assert_eq!(found(&[]), "5 None");
        assert_eq!(found(&[pkg("example.com/m/ok", &[])]), "none");
        // Neither says `no Go files`.
        assert_eq!(
            found(&[
                pkg("./t", &["no non-test Go files in /m/t"]),
                pkg("./i", &["build constraints exclude all Go files in /m/i"]),
                pkg("./nodir", &["stat /m/nodir: directory not found"]),
            ]),
            "none"
        );
        // The first root in order, past roots with other errors.
        assert_eq!(
            found(&[
                pkg("./nodir", &["stat /m/nodir: directory not found"]),
                pkg("./b", &["no Go files in /m/b"]),
                pkg("./a", &["no Go files in /m/a"]),
            ]),
            "5 Some(\"./b\")"
        );
        assert_eq!(
            found(&[pkg("x", &["cannot find package \"x\" in any of: …"])]),
            "3 cannot find package \"x\" in any of: …"
        );
        // `# command-line-arguments` errors are skipped, whatever they say.
        assert_eq!(
            found(&[pkg("command-line-arguments", &["# command-line-arguments\nno Go files"])]),
            "none"
        );
    }

    #[test]
    fn an_error_with_no_position_and_no_file_is_logged_once() {
        let pkg = |id: &str, go_files: Vec<&str>, pos: &str, msg: &str| {
            Arc::new(Package {
                id: id.into(),
                go_files: go_files.into_iter().map(Into::into).collect(),
                errors: vec![guff_packages::Error {
                    pos: pos.into(),
                    msg: msg.into(),
                    kind: ErrorKind::List,
                }],
                ..Package::default()
            })
        };
        let base = Path::new("/m");
        let missing = "stat /m/nodir: directory not found";
        let logged = logged_package_errors(
            &[
                pkg("./nodir", vec![], "", missing),
                // The same argument twice: one line (`uniqReportedIssues`).
                pkg("./nodir", vec![], "", missing),
                // Anchored to its first file: an issue, not a log line.
                pkg("ex/a", vec!["/m/a/a.go"], "", "import cycle not allowed"),
                // Has a position: an issue.
                pkg("ex/b", vec![], "b/x.go:3:4", "pattern x: no matching files found"),
                // Upstream fails the load on it before analysis (exit 5).
                pkg("./empty", vec![], "", "no Go files in /m/empty"),
            ],
            base,
        );
        assert_eq!(logged, vec![missing.to_string()]);
        assert!(issues_from_package_errors(&[pkg("./nodir", vec![], "", missing)], base, &WithdrawnErrors::default()).is_empty());
    }

    #[test]
    fn an_unparseable_position_moves_to_line_one_of_the_first_go_file() {
        let pkg = |go_files: Vec<&str>, pos: &str| {
            Arc::new(Package {
                id: "ex/a".into(),
                go_files: go_files.into_iter().map(Into::into).collect(),
                errors: vec![guff_packages::Error {
                    pos: pos.into(),
                    msg: "import cycle not allowed: import stack: [ex/a ex/b ex/a]".into(),
                    kind: ErrorKind::List,
                }],
                ..Package::default()
            })
        };
        let base = Path::new("/m");
        // `go list` gives an import cycle an empty `Pos`: upstream prints
        // `a/a.go:1: : import cycle not allowed: …`.
        let issues = issues_from_package_errors(&[pkg(vec!["/m/a/a.go", "/m/a/b.go"], "")], base, &WithdrawnErrors::default());
        assert_eq!(issues.len(), 1);
        assert_eq!(
            (issues[0].filename.as_str(), issues[0].line, issues[0].column),
            ("/m/a/a.go", 1, 0)
        );
        assert_eq!(
            issues[0].text,
            ": import cycle not allowed: import stack: [ex/a ex/b ex/a]"
        );
        // Without a Go file there is nowhere to anchor it: dropped.
        assert!(issues_from_package_errors(&[pkg(vec![], "")], base, &WithdrawnErrors::default()).is_empty());
        // A position that parses is left alone.
        let issues = issues_from_package_errors(&[pkg(vec!["/m/a/a.go"], "a/x.go:3:4")], base, &WithdrawnErrors::default());
        let filename = issues[0].filename.replace('\\', "/");
        assert_eq!(
            (filename.as_str(), issues[0].line, issues[0].column),
            ("/m/a/x.go", 3, 4)
        );
        assert!(!issues[0].text.starts_with(':'));
    }

    #[test]
    fn a_failing_dependency_is_reported_where_the_root_imports_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, src: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, src).unwrap();
            path
        };
        let r_go = file("r.go", "package r\n\nimport (\n\t\"x/c\"\n\t_ \"x/b\"\n)\n");
        let r2_go = file("r2.go", "package r\n\nimport \"x/b\"\n");
        let b_go = file("b.go", "package b\n\nimport \"x/a\"\n");
        let a_go = file("a.go", "package a\n");
        let pkg = |id: &str, files: Vec<std::path::PathBuf>, imports: Vec<Arc<Package>>, list_err: Option<&str>| {
            Arc::new(Package {
                id: id.into(),
                pkg_path: id.into(),
                compiled_go_files: files.clone(),
                go_files: files,
                deps: imports.iter().flat_map(|p| p.deps.iter().cloned().chain([p.id.as_str().into()])).collect(),
                imports: imports.into_iter().map(|p| (p.id.clone(), p)).collect(),
                errors: list_err
                    .map(|m| guff_packages::Error { pos: String::new(), msg: m.into(), kind: ErrorKind::List })
                    .into_iter()
                    .collect(),
                ..Package::default()
            })
        };
        let a = pkg("x/a", vec![a_go.clone()], vec![], Some("# x/a\nbad"));
        let b = pkg("x/b", vec![b_go.clone()], vec![a.clone()], None);
        let c = pkg("x/c", vec![], vec![], None);
        let r = pkg("x/r", vec![r_go.clone(), r2_go], vec![b.clone(), c.clone()], None);
        let all = vec![a.clone(), b.clone(), c, r.clone()];

        let issues = import_issues(&[r.clone()], &all, &WithdrawnErrors::default());
        // One issue per path, at its first spec; the middle position is absolute.
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!((issues[0].filename.as_str(), issues[0].line, issues[0].column),
                   (r_go.to_str().unwrap(), 5, 4));
        assert_eq!(
            issues[0].text,
            format!("could not import x/b ({}:3:8: could not import x/a (-: # x/a\nbad))", b_go.display())
        );
        // `b` a root too: it reports, and cancels `r`.
        let issues = import_issues(&[r.clone(), b.clone()], &all, &WithdrawnErrors::default());
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!(issues[0].filename, b_go.to_str().unwrap());
        // `a` a root: neither reports here (its own error is `issues_from_package_errors`'s).
        assert!(import_issues(&[r.clone(), b, a.clone()], &all, &WithdrawnErrors::default()).is_empty());
        // With tests on, the linted variant is `x/a [x/a.test]` and `r`'s
        // chain reaches plain `x/a`: it is still cancelled (matched by path).
        let a_test = pkg("x/a [x/a.test]", vec![a_go], vec![], Some("# x/a [x/a.test]\nbad"));
        let mut all_t = all.clone();
        all_t.push(a_test.clone());
        assert!(import_issues(&[r.clone(), a_test], &all_t, &WithdrawnErrors::default()).is_empty());
        assert_eq!(id_path("x/a [x/a.test]"), "x/a");
        assert_eq!(id_path("x/a_test [x/a.test]"), "x/a_test");
        // Its own error is the build's, which never ran: the import's shows.
        let r_debug = Arc::new(Package {
            errors: vec![guff_packages::Error { pos: String::new(), msg: "# x/r\nbad".into(), kind: ErrorKind::List }],
            ..(*r).clone()
        });
        let roots = [r_debug];
        let builds = withdrawn_build_errors(&roots, &all);
        let mut withdrawn = WithdrawnErrors { builds, ..Default::default() };
        assert_eq!(import_issues(&roots, &all, &withdrawn).len(), 1);
        assert!(issues_from_package_errors(&roots, Path::new("/m"), &withdrawn).is_empty());
        // Not when another root failed first.
        withdrawn.cancelled.insert("x/r".into());
        assert!(import_issues(&roots, &all, &withdrawn).is_empty());
        // A root with its own `go list` error is never type-checked.
        let r_own = Arc::new(Package {
            errors: vec![guff_packages::Error { pos: "r.go:1:1".into(), msg: "own".into(), kind: ErrorKind::List }],
            ..(*r).clone()
        });
        assert!(import_issues(&[r_own], &all, &WithdrawnErrors::default()).is_empty());
    }

    #[test]
    fn a_failing_import_silences_a_root_with_its_own_error() {
        let pkg = |id: &str, deps: &[&str], failed: bool| {
            Arc::new(Package {
                id: id.into(),
                go_files: vec!["/m/x.go".into()],
                deps: deps.iter().map(|d| (*d).into()).collect(),
                errors: failed
                    .then(|| guff_packages::Error { pos: "x.go:1:1".into(), msg: "bad".into(), kind: ErrorKind::List })
                    .into_iter()
                    .collect(),
                ..Package::default()
            })
        };
        let cancelled = |packages: &[Arc<Package>]| {
            let mut ids: Vec<String> = cancelled_roots(packages, packages).into_iter().collect();
            ids.sort();
            ids
        };
        let r = pkg("m/r", &["m/b", "m/mid"], true);
        assert_eq!(cancelled(&[r.clone(), pkg("m/b", &[], true)]), ["m/r"]);
        assert_eq!(cancelled(&[r.clone(), pkg("m/b [m/b.test]", &[], true)]), ["m/r"]);
        assert!(cancelled(&[r.clone(), pkg("m/b", &[], false)]).is_empty());
        assert!(cancelled(&[r.clone(), pkg("m/unrelated", &[], true)]).is_empty());
        // Without a file it is a log line, and cancels all the same (2.16.0: exit 7, five of five).
        let no_files = Arc::new(Package { go_files: vec![], ..(*pkg("m/b", &[], true)).clone() });
        assert_eq!(cancelled(&[r.clone(), no_files]), ["m/r"]);
        // A ring keeps its errors, of two or more; what imports one of it, or
        // what it imports, is as before.
        assert!(cancelled(&[r.clone(), pkg("m/b", &["m/r"], true)]).is_empty());
        let ring = [
            pkg("m/a [m/a.test]", &["m/b"], true),
            pkg("m/b [m/b.test]", &["m/c"], true),
            pkg("m/c [m/c.test]", &["m/a"], true),
        ];
        assert!(cancelled(&ring).is_empty());
        assert_eq!(cancelled(&[&ring[..], &[r]].concat()), ["m/r"]);
        let with_leaf = [&ring[..2], &[pkg("m/c [m/c.test]", &["m/a", "m/d"], true), pkg("m/d", &[], true)]].concat();
        assert_eq!(cancelled(&with_leaf), ["m/c [m/c.test]"]);
        // The compiler's report (the id is not in the graph `go list` printed).
        assert!(withdrawn_build_errors(&ring, &[]).is_empty());

        let withdrawn = WithdrawnErrors { cancelled: ["m/r".to_string()].into(), ..Default::default() };
        let issues = issues_from_package_errors(&[pkg("m/r", &[], true), pkg("m/b", &[], true)], Path::new("/m"), &withdrawn);
        assert_eq!(issues.len(), 1, "{issues:?}");
    }

    /// A root cgo failed on: its own error, unless a dependency failed too.
    #[test]
    fn a_cgo_error_gives_way_to_a_failed_dependency() {
        let dir = tempfile::tempdir().unwrap();
        let r_go = dir.path().join("r.go");
        std::fs::write(&r_go, "package r\n\nimport \"C\"\n\nimport \"x/a\"\n").unwrap();
        let err = |m: &str| vec![guff_packages::Error { pos: String::new(), msg: m.into(), kind: ErrorKind::List }];
        let run = |a_errors: Vec<guff_packages::Error>, r_errors: Vec<guff_packages::Error>| {
            let a = Arc::new(Package { id: "x/a".into(), pkg_path: "x/a".into(), errors: a_errors, ..Package::default() });
            let r = Arc::new(Package {
                id: "x/r".into(),
                pkg_path: "x/r".into(),
                go_files: vec![r_go.clone()],
                has_cgo: true,
                cgo_failed: !r_errors.is_empty(),
                errors: r_errors,
                deps: vec!["x/a".into()],
                imports: [("x/a".to_string(), a.clone())].into_iter().collect(),
                ..Package::default()
            });
            let (roots, all) = ([r.clone()], [a, r]);
            let withdrawn = WithdrawnErrors { builds: withdrawn_build_errors(&roots, &all), ..Default::default() };
            let mut issues = issues_from_package_errors(&roots, dir.path(), &withdrawn);
            issues.extend(import_issues(&roots, &all, &withdrawn));
            issues.into_iter().map(|i| (i.line, i.text)).collect::<Vec<_>>()
        };
        // No `# x/r` line: cmd/go refuses the flag itself.
        let own = "invalid flag in #cgo CFLAGS: -fplugin=zz.so";
        assert_eq!(run(vec![], err(own)), [(1, format!(": {own}"))]);
        let both = [
            (3, "could not import C (cgo preprocessing failed)".to_string()),
            (5, "could not import x/a (-: bad)".to_string()),
        ];
        assert_eq!(run(err("bad"), err(own)), both);
        // Nothing wrong with its own cgo code: never run either.
        assert_eq!(run(err("bad"), vec![]), both);
        assert!(run(vec![], vec![]).is_empty());
        // No cgo output and no error to explain it: `.go` arguments.
        let r = Arc::new(Package {
            id: "command-line-arguments".into(),
            cgo_files: vec![r_go.clone()],
            go_files: vec![r_go.clone()],
            cgo_failed: true,
            ..Package::default()
        });
        let issues = import_issues(&[r.clone()], &[r], &WithdrawnErrors::default());
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!((issues[0].line, &issues[0].text), (3, &both[0].1));
    }

    #[test]
    fn one_typecheck_issue_deletes_the_rest_of_the_run() {
        let mk = |linter: &str| Issue {
            from_linter: linter.into(),
            analyzer: linter.into(),
            text: "x".into(),
            severity: String::new(),
            filename: "a.go".into(),
            line: 1,
            column: 1,
            source_lines: None,
            line_range: None,
            hunk_pos: 0,
            fixes: Vec::new(),
            diagnostic: guff_analysis::Diagnostic::default(),
        };

        let mut only_linters = vec![mk("errcheck"), mk("govet")];
        keep_only_typecheck(&mut only_linters);
        assert_eq!(only_linters.len(), 2, "nothing to override");

        let mut mixed = vec![mk("errcheck"), mk("typecheck"), mk("govet")];
        keep_only_typecheck(&mut mixed);
        assert_eq!(
            mixed.iter().map(|i| i.from_linter.as_str()).collect::<Vec<_>>(),
            vec!["typecheck"],
        );
    }
}
