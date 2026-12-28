//! `//nolint` directive parsing and issue filtering (golangci `nolint_filter`).
//!
//! Inline and preceding-line directives suppress matching issues. This is the
//! filter half; [`crate::nolintlint`] is the linter half, and the two parse the
//! same comment with different regexes because upstream does. The one finding
//! that needs both — "this directive suppressed nothing" — is settled here,
//! since only the filter knows what matched.

use guff_analysis::golinters::sharp_q;
use std::collections::{HashMap, HashSet};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use guff::commentmap::{node_end, node_pos};
use guff::parser::{
    parse_file, parse_file_keeping_bodies, Mode, COMMENTS_ONLY, PACKAGE_CLAUSE_ONLY,
    SKIP_STAMP_NODE_IDS,
};
use guff::position::FileSet;
use guff::walk::{preorder, NodeRef};
use guff_analysis::Diagnostic;
use guff_runner::{ResolvedEdit, ResolvedFix};
use guff_packages::Package;
use memchr::memmem::Finder;
use rayon::prelude::*;
use regex::Regex;

use crate::config::normalize_linter_name;
use crate::exclude::Issue;
use crate::nolintlint::{self, Directive, NolintlintStyle};
use crate::registry::{analyzers_for_linter, linter_name_for_analyzer};

pub const NOLINTLINT_NAME: &str = "nolintlint";

/// One `//nolint` coverage range (possibly AST-expanded).
#[derive(Debug, Clone)]
struct IgnoredRange {
    /// First line the directive suppresses (the whole enclosing comment group).
    from: i64,
    /// Last line the directive suppresses.
    to: i64,
    /// Line the directive comment itself is on, used when reporting an unused
    /// directive. This is not `from`: a `//nolint` at the end of a godoc block
    /// suppresses the whole block but must still be reported on its own line.
    report_line: i64,
    /// Column of the directive comment, used when reporting it unused.
    report_col: i64,
    /// Column of the enclosing *comment group*, which is what the range
    /// expander compares against a node's start column
    /// (`rangeExpander.Visit`: `nodeStartPos.Column == r.col`). It is the
    /// group's and not the comment's: upstream builds the range from `g.Pos()`.
    col: i64,
    /// Empty = all linters (except nolintlint itself).
    linters: Vec<String>,
    /// Directive text for unused messages.
    comment_text: String,
    /// True when this range is an AST expansion of a preceding-line directive.
    is_expansion: bool,
}

impl IgnoredRange {
    fn does_match(&self, issue: &Issue) -> bool {
        if issue.line < self.from || issue.line > self.to {
            return false;
        }

        // Bare `//nolint` suppresses every linter except nolintlint.
        //
        // Only the *linter* name counts, never the analyzer's: upstream's
        // `doesMatch` tests `slices.Contains(i.linters, issue.FromLinter)`, and
        // the names in the directive have already been resolved through the
        // linter registry, so `//nolint:printf` (a govet analyzer) is an
        // unknown name that matches nothing.
        self.linters.is_empty() && issue.from_linter != NOLINTLINT_NAME
            || self.linters.iter().any(|name| name == &issue.from_linter)
    }
}

/// Per-file nolint index built from source (re-parsed with comments).
#[derive(Default, Clone)]
pub struct NolintIndex {
    /// Keys: absolute path, and basename, both normalized with `/`.
    files: HashMap<String, Vec<IgnoredRange>>,
    /// The same comments as seen by nolintlint's own parser, which disagrees
    /// with the filter's on malformed and mixed-case directives.
    directives: HashMap<String, Vec<Directive>>,
    /// `(file, directive line, directive column)` → the linters whose findings
    /// that directive suppressed. Upstream keeps this map on the range and
    /// copies a pointer to the pre-expansion range so both stay in sync; here
    /// the directive's own position is the identity, which every expansion of
    /// it already carries.
    matched: HashMap<(String, i64, i64), HashSet<String>>,
    /// `Some` when nolintlint is enabled, carrying its optional checks.
    style: Option<NolintlintStyle>,
    unknown_linters: HashSet<String>,
    /// Linters enabled for this run. Unused `//nolint:L` is suppressed when `L`
    /// is absent (golangci `nolint_filter` skips disabled linters).
    /// Empty = do not apply this filter (tests / callers that omit the set).
    enabled_linters: HashSet<String>,
    /// Byte size of each file in [`Self::directives`]: an edit ending past it
    /// is dropped (see [`Self::edit`]).
    sizes: HashMap<String, i64>,
    /// Absolute paths belonging to packages guff marked `ill_typed`. Analyzers
    /// with `run_despite_errors: false` are skipped there, so their `//nolint`
    /// directives cannot be consumed — do not report them as unused.
    ill_typed_files: HashSet<String>,
    /// Original `x.go` files of cgo packages, scanned in place of cmd/cgo's
    /// cooked copies (see [`cgo_original`]).
    cgo_originals: HashSet<String>,
}

impl NolintIndex {
    /// Build an index by re-parsing each compiled Go file with comments.
    pub fn from_packages(packages: &[Arc<Package>]) -> Self {
        Self::build(packages, &HashSet::new(), &HashSet::new(), &HashSet::new(), None, None)
    }

    /// Like [`from_packages`], but when nolintlint is off only files
    /// referenced by `issues` are considered. Reporting on the directives
    /// themselves needs every file, whether or not it produced a finding.
    ///
    /// `not_known_to_parse` holds the ids of packages whose `ill_typed` flag
    /// was never computed (issue-cache hits); their files are scanned as if
    /// they might not parse. `cached_ill_typed` holds the ids among them whose
    /// cache entry records that the package *was* ill-typed when it was linted:
    /// their files count as ill-typed files, exactly as on the cold run that
    /// wrote the entry. An entry that records nothing (`None`, written before
    /// the flag existed) is not in it — guessing "ill-typed" there would hide
    /// a directive that is really unused.
    ///
    /// `without_nolint` holds files whose bytes this run already read and
    /// found without the literal `nolint` (the issue cache hashes every root
    /// file); they hold no directive, so they are not read again.
    pub fn from_packages_for_issues(
        packages: &[Arc<Package>],
        not_known_to_parse: &HashSet<String>,
        cached_ill_typed: &HashSet<String>,
        without_nolint: &HashSet<PathBuf>,
        issues: &[Issue],
        style: Option<&NolintlintStyle>,
    ) -> Self {
        if style.is_some() {
            return Self::build(packages, not_known_to_parse, cached_ill_typed, without_nolint, None, style);
        }
        if issues.is_empty() {
            // Empty issues + nolintlint off → nothing to suppress.
            return Self::default();
        }
        let needed = issue_path_keys(issues);
        Self::build(packages, not_known_to_parse, cached_ill_typed, without_nolint, Some(&needed), None)
    }

    fn build(
        packages: &[Arc<Package>],
        not_known_to_parse: &HashSet<String>,
        cached_ill_typed: &HashSet<String>,
        without_nolint: &HashSet<PathBuf>,
        only: Option<&HashSet<String>>,
        style: Option<&NolintlintStyle>,
    ) -> Self {
        let mut index = Self::default();
        index.style = style.cloned();
        // Each file is read and comment-parsed independently, so that part
        // runs in parallel; this pass is on the critical path of every run,
        // warm ones included, where it used to be one thread re-reading every
        // file. A package and its test variant share most files, so each
        // distinct path is scanned once. The merge below still walks the files
        // in the original order, every occurrence included, because the
        // unknown-linter set is order-dependent (`//nolint:x,all` clears it).
        let mut occurrences: Vec<usize> = Vec::new();
        let mut unique: Vec<Cow<'_, Path>> = Vec::new();
        // Whether the file may fail to parse: a syntax error makes its package
        // ill-typed, so a package known not to be is known to parse.
        let mut unique_may_not_parse: Vec<bool> = Vec::new();
        let mut slot_of: HashMap<Cow<'_, Path>, usize> = HashMap::new();
        // A package and its test variant list the same cooked files.
        let mut originals: HashMap<&Path, Option<PathBuf>> = HashMap::new();
        for pkg in packages {
            for compiled in &pkg.compiled_go_files {
                // Upstream's filter parses the file the *issue* names, which
                // for cmd/cgo's cooked copy is the original `x.go` its
                // `//line` points at — see [`cgo_original`].
                let original = if pkg.has_cgo {
                    originals.entry(compiled.as_path()).or_insert_with(|| cgo_original(compiled)).clone()
                } else {
                    None
                };
                let path: Cow<'_, Path> = match original {
                    Some(original) => {
                        index.cgo_originals.insert(original.to_string_lossy().replace('\\', "/"));
                        Cow::Owned(original)
                    }
                    None => Cow::Borrowed(compiled.as_path()),
                };
                if let Some(needed) = only {
                    if !path_is_needed(&path, needed) {
                        continue;
                    }
                }
                // A cache-hit root is the listing's package, whose `ill_typed`
                // is always false; its entry says what the cold run saw.
                if pkg.ill_typed || cached_ill_typed.contains(&pkg.id) {
                    let path_str = path.to_string_lossy().replace('\\', "/");
                    index.ill_typed_files.insert(path_str);
                }
                let slot = match slot_of.get(&path) {
                    Some(&slot) => slot,
                    None => {
                        unique.push(path.clone());
                        unique_may_not_parse.push(false);
                        slot_of.insert(path, unique.len() - 1);
                        unique.len() - 1
                    }
                };
                unique_may_not_parse[slot] |= pkg.ill_typed || not_known_to_parse.contains(&pkg.id);
                occurrences.push(slot);
            }
        }
        let with_directives = index.style.is_some();
        // A file known to have no `nolint` is one `scan_file` would read only
        // to reject (V9-80: on a warm cluster-api run, 868 of 929 root files,
        // 4.5ms of reading).
        let mut scans: Vec<Option<FileScan>> = unique
            .par_iter()
            .zip(&unique_may_not_parse)
            .map(|(path, &may_not_parse)| {
                if without_nolint.contains(path.as_ref()) {
                    return None;
                }
                scan_file(path, with_directives, may_not_parse)
            })
            .collect();
        let unknown_ops: Vec<Vec<UnknownOp>> = scans
            .iter_mut()
            .map(|s| s.as_mut().map(|s| std::mem::take(&mut s.unknown)).unwrap_or_default())
            .collect();
        for slot in occurrences {
            for op in &unknown_ops[slot] {
                match op {
                    UnknownOp::Insert(name) => {
                        index.unknown_linters.insert(name.clone());
                    }
                    UnknownOp::Clear => index.unknown_linters.clear(),
                }
            }
            // A repeated path parses to the same values, which the original
            // per-occurrence insert overwrote in place; the first one stands.
            if let Some(scan) = scans[slot].take() {
                if let Some(directives) = scan.directives {
                    index.sizes.insert(scan.path.clone(), scan.size);
                    index.directives.insert(scan.path.clone(), directives);
                }
                if let Some(ranges) = scan.ranges {
                    index.files.insert(scan.path, ranges);
                }
            }
        }
        if !index.unknown_linters.is_empty() {
            let mut names: Vec<_> = index.unknown_linters.iter().cloned().collect();
            names.sort();
            eprintln!(
                "guff: found unknown linters in //nolint directives: {}",
                names.join(", ")
            );
        }
        index
    }

    /// Restrict unused-directive reporting to these enabled linter names.
    ///
    /// `typecheck` joins them whatever the config says. golangci's pseudo-linter
    /// for compile errors cannot be disabled — `dedupe_normalized` and the v1
    /// migration both strip it out of the *enable* list precisely because it is
    /// not something a user turns on — so a `//nolint:typecheck` over code that
    /// compiles is an unused directive. beats writes one in
    /// `x-pack/metricbeat/module/gcp/carbon/carbon.go:16`, and guff stayed
    /// silent there because `typecheck` was neither known nor enabled.
    pub fn set_enabled_linters<I>(&mut self, names: I)
    where
        I: IntoIterator<Item = String>,
    {
        self.enabled_linters = names.into_iter().collect();
        // An *empty* set means "no restriction" a few lines down, so it must
        // stay empty; a real list gains `typecheck`.
        if !self.enabled_linters.is_empty() {
            self.enabled_linters.insert(TYPECHECK_NAME.to_string());
        }
    }

    /// Record which directives would suppress `issues` without dropping them.
    ///
    /// Used so that findings later removed by exclusion presets still count as
    /// "using" a `//nolint` (golangci analysis-level nolint parity).
    pub fn mark_matches(&mut self, issues: &[Issue]) {
        for issue in issues {
            if issue.from_linter == NOLINTLINT_NAME {
                continue;
            }
            let _ = self.suppress(issue);
        }
    }

    /// Drop issues covered by a nolint directive. Records matched linters.
    ///
    /// When `report_unused`, unused directives become `nolintlint` issues.
    ///
    /// Every nolintlint finding leaves here **behind** every other linter's,
    /// and that ordering is observable: `issues.uniq-by-line` is on by default
    /// and keeps whichever finding on a line arrived first, so a directive that
    /// shares its line with a real finding must lose. Upstream gets the same
    /// answer from `linter.LastLinter` — nolintlint runs last because it reads
    /// the other linters' results — which `combineGoAnalysisLinters` sorts
    /// behind every other linter whatever its name. A plain name sort would put
    /// it ahead of `revive`, `staticcheck` and `unused`.
    /// Gated by `compat/golden/cases/issues-uniq-by-line-order`.
    pub fn filter_issues(&mut self, issues: Vec<Issue>, report_unused: bool) -> Vec<Issue> {
        let mut normal = Vec::new();
        let mut nolintlint_issues = Vec::new();
        for issue in issues {
            if issue.from_linter == NOLINTLINT_NAME {
                nolintlint_issues.push(issue);
            } else {
                normal.push(issue);
            }
        }

        let mut kept = Vec::new();
        for issue in normal {
            if self.suppress(&issue) {
                continue;
            }
            kept.push(issue);
        }

        for issue in nolintlint_issues {
            if self.suppress(&issue) {
                continue;
            }
            kept.push(issue);
        }

        // Upstream's nolintlint walks the directives once and appends, per
        // directive: leading space, malformed, not-specific, then the unused
        // candidates (one per linter), then no-explanation. That order is
        // observable: the default `uniq-by-line` keeps the first finding on a
        // line, and all of a directive's findings share its line — so an
        // unexplained, unused `//nolint:errcheck` must print as *unused*, not
        // as *should provide explanation*. Gated by
        // `compat/golden/cases/nolintlint-emit-interleave`.
        //
        // The two kinds are still produced in two passes because what is
        // unused depends on what the style findings suppressed (a
        // `//nolint:nolintlint` they hit is used); only the emitted order is
        // interleaved, by (directive ordinal, phase), stably.
        let mut ours: Vec<(usize, u8, Issue)> = Vec::new();
        if self.style.is_some() {
            // These are ordinary nolintlint findings, so a `//nolint` that
            // names nolintlint suppresses them like any other issue.
            for (ordinal, after_unused, issue) in self.style_issues() {
                if !self.suppress(&issue) {
                    ours.push((ordinal, if after_unused { 2 } else { 0 }, issue));
                }
            }
        }
        if report_unused {
            for (ordinal, issue) in self.collect_unused() {
                if !self.suppress(&issue) {
                    ours.push((ordinal, 1, issue));
                }
            }
        }
        ours.sort_by_key(|(ordinal, phase, _)| (*ordinal, *phase));
        kept.extend(ours.into_iter().map(|(_, _, issue)| issue));
        kept
    }

    /// A fix replacing a file-local byte range: nolintlint builds its
    /// `TextEdit`s from `token.Position.Offset`, so they are offsets already
    /// and need no `FileSet` — which is what lets a warm run, whose cache hits
    /// parse nothing, still attach them.
    ///
    /// `None` when the range does not fit the file (an end past EOF; see the
    /// caller in [`Self::collect_unused`]).
    fn edit(&self, filename: &str, start: i64, end: i64, new_text: &str) -> Option<ResolvedFix> {
        // Upstream's nolintlint reads the directive in cmd/cgo's cooked copy,
        // so its edit carries an offset into *that* file while the issue
        // names the original: applied there it lands on unrelated bytes, or
        // past the end — golangci-lint 2.16.0's `--fix` then writes nothing to
        // that file ("diff has out-of-bounds edits"). guff reads the original
        // and does not attach one.
        if self.cgo_originals.contains(filename) {
            return None;
        }
        let size = *self.sizes.get(filename)?;
        if start < 0 || end < start || end > size {
            return None;
        }
        Some(ResolvedFix {
            message: String::new(),
            edits: Some(vec![ResolvedEdit {
                filename: filename.to_string(),
                start,
                end,
                new_text: new_text.to_string(),
                // `[]byte(commentMark)` or nil: never a non-nil empty slice.
                empty_non_nil: false,
            }]),
        })
    }

    /// golangci `shouldPassIssue`: the **first** matching range wins and gets
    /// the credit; the rest are not consulted.
    fn suppress(&mut self, issue: &Issue) -> bool {
        let Some(key) = self.resolve_key(&issue.filename) else {
            return false;
        };
        let Some(ranges) = self.files.get(&key) else {
            return false;
        };
        let Some(hit) = ranges.iter().find(|ir| ir.does_match(issue)) else {
            return false;
        };
        let pos = (key, hit.report_line, hit.report_col);
        self.matched
            .entry(pos)
            .or_default()
            .insert(issue.from_linter.clone());
        true
    }

    /// The key `files` / `directives` are stored under.
    ///
    /// The index is keyed by absolute path but issues carry a **module-relative**
    /// one, so this fallback is the common path, not an edge case. It used to
    /// match on the basename alone and take the first key that matched, which is
    /// wrong as soon as two packages hold a file of the same name — and Go trees
    /// are full of `doc.go`, `main.go`, `types.go`. A `//nolint` in one
    /// `bad.go` then suppressed a finding at the same line of a *different*
    /// `bad.go`, silently: the finding simply never appeared.
    ///
    /// Matching the whole relative path as a suffix resolves that case exactly
    /// (`assert/bad.go` matches only one absolute key), and still resolves a
    /// bare basename when it is unique — which is what the fallback was added
    /// for, since formatters report issues by basename. When the suffix is
    /// genuinely ambiguous no key is returned: failing to suppress is visible
    /// to the user and is theirs to fix, while suppressing the wrong file's
    /// finding deletes it with no trace anywhere.
    ///
    /// Found by `compat/fuzz.py` (COMPAT-HARDENING Phase 6) appending a bare
    /// `//nolint` to `defaults/bad.go:9` in `cases/errcheck-asserts`, which made
    /// `assert/bad.go:9` disappear.
    fn resolve_key(&self, filename: &str) -> Option<String> {
        let norm = filename.replace('\\', "/");
        if self.files.contains_key(&norm) {
            return Some(norm);
        }
        // Issues reach the filter with the path the runner handed them, which
        // for a formatter is `./a.go` — the `./` is only stripped later, on the
        // way to output. Matching the raw string as a suffix therefore looks
        // for `/./a.go` and finds nothing, which silently disables *every*
        // suppression on that file. Strip the prefix before matching.
        let mut rel = norm.as_str();
        while let Some(stripped) = rel.strip_prefix("./") {
            rel = stripped;
        }
        if let Some(k) = self.files.get_key_value(rel).map(|(k, _)| k.clone()) {
            return Some(k);
        }
        let suffix = format!("/{rel}");
        let mut hits = self.files.keys().filter(|k| k.ends_with(&suffix));
        let first = hits.next()?;
        if hits.next().is_some() {
            return None; // ambiguous — see above
        }
        Some(first.clone())
    }

    /// The `nolintlint` findings that do not depend on what was suppressed:
    /// a leading space, a malformed directive, and — under their settings —
    /// a missing linter list or a missing explanation.
    ///
    /// Each comes with its directive's ordinal in [`Self::directives_in_upstream_order`]
    /// and whether upstream emits it after the unused candidates.
    fn style_issues(&self) -> Vec<(usize, bool, Issue)> {
        let Some(style) = self.style.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut ordinal = 0;
        for (filename, directives) in self.directives_in_upstream_order() {
            for d in directives {
                for msg in nolintlint::messages(d, style) {
                    let fix = msg.strip_to.and_then(|n| {
                        self.edit(filename, d.offset, d.offset + n as i64, "//")
                    });
                    out.push((
                        ordinal,
                        msg.after_unused,
                        nolintlint_issue(filename, d.line, d.col, msg.text, fix),
                    ));
                }
                ordinal += 1;
            }
        }
        out
    }

    /// `directives` in the order upstream's nolintlint emits them.
    ///
    /// The order decides which findings survive `max-same-issues`: that
    /// processor keeps the first N issues per text and runs *before*
    /// `sort_results`, so with the default of 3 and four `//nolint:errcheck is
    /// unused` findings, the one left out is the last one produced. Walking the
    /// `HashMap` made that a different one on every run (syncthing printed two
    /// different outputs from one binary).
    ///
    /// Upstream appends each package's issues as its pass finishes, so the
    /// order *between* packages is whatever the goroutines make it — measured,
    /// golangci-lint 2.16.0 returns different survivors run to run. Inside one
    /// package it is fixed: `pass.Files` in `CompiledGoFiles` order, which is
    /// the non-test files by name and then the `_test.go` files by name (the
    /// test variant is the one holding both), and each file's comments in
    /// source order. So: directory, then non-test before test, then name. The
    /// per-file vectors are already in comment order.
    fn directives_in_upstream_order(&self) -> Vec<(&String, &Vec<Directive>)> {
        let mut files: Vec<_> = self.directives.iter().collect();
        // A cgo package lists its plain files first and cmd/cgo's outputs
        // after them, in `CgoFiles` order (by name).
        files.sort_by_cached_key(|(name, _)| {
            let (dir, is_test, base) = compiled_go_files_key(name);
            (dir, is_test, self.cgo_originals.contains(name.as_str()), base)
        });
        files
    }

    /// The unused-directive candidates, settled against what each directive
    /// actually suppressed.
    ///
    /// The names come from nolintlint's parse, not the filter's, so they are
    /// spelled as the user wrote them. That is what makes the enabled-linter
    /// test below case-sensitive upstream: `//nolint:ErrCheck` produces a
    /// candidate for a linter called `ErrCheck`, which is not enabled under
    /// that name, so it is dropped rather than reported.
    ///
    /// Each comes with its directive's ordinal, counted exactly as
    /// [`Self::style_issues`] counts it.
    fn collect_unused(&self) -> Vec<(usize, Issue)> {
        let mut out = Vec::new();
        let mut next_ordinal = 0;
        for (filename, directives) in self.directives_in_upstream_order() {
            let first = next_ordinal;
            next_ordinal += directives.len();
            // Absolute paths only (basename aliases are not stored).
            if !filename.contains('/') && !filename.contains('\\') {
                continue;
            }
            for (i, d) in directives.iter().enumerate() {
                let ordinal = first + i;
                // A malformed directive is reported as malformed and nothing
                // else: upstream `continue`s before the unused block.
                if d.malformed {
                    continue;
                }
                // Upstream builds `removeNolintCompletely` — delete the whole
                // comment — but attaches it only when the directive names no
                // linter or exactly one. Its reason, verbatim: "because of
                // issues around commas and the possibility of all linters being
                // removed". Two or more names and the finding is reported with
                // no fix at all; attaching one anyway deletes a directive
                // upstream leaves alone.
                //
                // golangci-lint 2.16.0: a directive at column 1 is not
                // preceded by code, so the edit also takes the newline after
                // it (`effectiveEnd = end.Offset + 1`) and the line goes. At
                // EOF with no trailing newline that end is past the file and
                // upstream's applier drops the fix; `edit` returns `None` for
                // the same end.
                let end = d.offset + d.text.len() as i64 + i64::from(d.col == 1);
                let remove = (d.linters.len() <= 1)
                    .then(|| self.edit(filename, d.offset, end, ""))
                    .flatten();
                if d.linters.is_empty() {
                    if !self.unused_is_cancelled(filename, d.line, None) {
                        out.push((
                            ordinal,
                            unused_issue(filename, d.line, d.col, &d.text, None, remove),
                        ));
                    }
                    continue;
                }
                let matched = self.matched.get(&(filename.clone(), d.line, d.col));
                for lint in &d.linters {
                    // Don't report unused for linters we cannot run yet —
                    // golangci would have consumed these directives.
                    if KNOWN_UNIMPLEMENTED_LINTERS.contains(&lint.as_str()) {
                        continue;
                    }
                    // golangci: don't expect disabled linters to cover their
                    // nolint statements (nolint_filter shouldPassIssue).
                    if !self.enabled_linters.is_empty()
                        && !self.enabled_linters.contains(lint.as_str())
                    {
                        continue;
                    }
                    // guff may mark a package ill_typed while go/types is
                    // clean (e.g. gin). Analyzers that refuse ill_typed
                    // packages never see those files, so their directives
                    // stay unmatched — that is not an unused-nolintlint hit.
                    if self.ill_typed_files.contains(filename)
                        && linter_skipped_on_ill_typed(&self.enabled_linters, lint)
                    {
                        continue;
                    }
                    if matched.is_some_and(|m| m.contains(lint.as_str()))
                        || self.unused_is_cancelled(filename, d.line, Some(lint))
                    {
                        continue;
                    }
                    out.push((
                        ordinal,
                        unused_issue(
                            filename,
                            d.line,
                            d.col,
                            &d.text,
                            Some(lint),
                            remove.clone(),
                        ),
                    ));
                }
            }
        }
        out
    }

    /// `doesMatch`'s third arm, which asks a wider question than it looks like.
    ///
    /// nolintlint does not decide that a directive is unused: it emits a
    /// *candidate* for every directive and the nolint filter cancels the ones
    /// that turn out to be used. Cancelling runs the candidate through the same
    /// range loop as any other issue, so **any** range covering the candidate's
    /// line can cancel it — not only the range the directive itself created:
    ///
    /// ```go
    /// //nolint:errcheck // covers the whole file   <- suppresses line 4
    /// package p
    ///
    /// func A()     { mkerr() }
    /// func B() int { x := 1; x = 2 /*nolint*/; return x }   <- unused, unreported
    /// ```
    ///
    /// The file-level directive's range spans the file and has matched the
    /// errcheck finding, so `len(matchedIssueFromLinter) > 0` holds for it and
    /// the *other* directive's unused candidate is filtered out with it. Take
    /// away the errcheck finding and both directives are reported unused —
    /// which is how this was confirmed rather than assumed.
    ///
    /// Reading it as "did my own directive suppress anything" gives the right
    /// answer whenever there is one directive per range, which is every fixture
    /// anyone writes by hand; a differential fuzzer put a second directive
    /// inside a file-level one and the two readings came apart.
    fn unused_is_cancelled(&self, filename: &str, line: i64, specific: Option<&str>) -> bool {
        let Some(ranges) = self.files.get(filename) else {
            return false;
        };
        ranges.iter().any(|ir| {
            if line < ir.from || line > ir.to {
                return false;
            }
            let matched = self
                .matched
                .get(&(filename.to_string(), ir.report_line, ir.report_col));
            match specific {
                Some(l) => matched.is_some_and(|m| m.contains(l)),
                None => matched.is_some_and(|m| !m.is_empty()),
            }
        })
    }
}

/// Sort key putting files in the order a package's test variant lists them in
/// `CompiledGoFiles`: by directory, non-test files before `_test.go` files,
/// then by name. See [`NolintIndex::directives_in_upstream_order`].
fn compiled_go_files_key(name: &str) -> (String, bool, String) {
    let norm = name.replace('\\', "/");
    let (dir, base) = match norm.rfind('/') {
        Some(i) => (norm[..i].to_string(), norm[i + 1..].to_string()),
        None => (String::new(), norm.clone()),
    };
    let is_test = base.ends_with("_test.go");
    (dir, is_test, base)
}

/// True when the runner may skip type-sensitive analyzers for `lint` on
/// ill-typed packages.
///
/// Multi-check linters such as staticcheck mix `run_despite_errors` flags. If
/// *any* analyzer refuses ill-typed packages, unmatched `//nolint:<lint>`
/// directives are not unused — the finding they suppress may simply have been
/// skipped (cobra SA1029, restic QF1001, …).
///
/// `unused` is registered with `run_despite_errors` when `nolintlint` is also
/// enabled (see [`crate::registry::resolve_linters_with_settings`]).
fn linter_skipped_on_ill_typed(enabled: &HashSet<String>, lint: &str) -> bool {
    if lint == "unused" && enabled.contains("nolintlint") {
        return false;
    }
    let Some(analyzers) = analyzers_for_linter(lint) else {
        return false;
    };
    !analyzers.is_empty() && analyzers.iter().any(|a| !a.run_despite_errors)
}

fn unused_issue(
    filename: &str,
    line: i64,
    column: i64,
    comment: &str,
    specific: Option<&str>,
    fix: Option<ResolvedFix>,
) -> Issue {
    let text = match specific {
        Some(l) => format!("directive {} is unused for linter {l:?}", sharp_q(comment)),
        None => format!("directive {} is unused", sharp_q(comment)),
    };
    nolintlint_issue(filename, line, column, text, fix)
}

fn nolintlint_issue(
    filename: &str,
    line: i64,
    column: i64,
    text: String,
    fix: Option<ResolvedFix>,
) -> Issue {
    Issue {
        from_linter: NOLINTLINT_NAME.into(),
        analyzer: NOLINTLINT_NAME.into(),
        text: text.clone(),
        severity: String::new(),
        filename: filename.into(),
        line,
        column,
        source_lines: None,
        line_range: None,
        hunk_pos: 0,
        fixes: fix.into_iter().collect(),
        diagnostic: Diagnostic {
            message: text,
            ..Diagnostic::default()
        },
    }
}

fn issue_path_keys(issues: &[Issue]) -> HashSet<String> {
    let mut keys = HashSet::with_capacity(issues.len() * 2);
    for issue in issues {
        if issue.filename.is_empty() {
            continue;
        }
        let norm = issue.filename.replace('\\', "/");
        if let Some(base) = Path::new(&norm).file_name().and_then(|s| s.to_str()) {
            keys.insert(base.to_string());
        }
        keys.insert(norm);
    }
    keys
}

/// The file a cgo package's compiled file stands for, when it is not itself.
///
/// The pass holds cmd/cgo's cooked copy of each cgo file — in the build cache,
/// under a name that does not end in `.go` — whose `//line` before the package
/// clause names the original `x.go`, so every issue in it is reported against
/// the original. Upstream's nolint filter parses the file the issue names
/// (`nolint_filter.go`, `getOrCreateFileData`), and nolintlint reports each
/// directive where that `//line` puts it: both see the original's comments, at
/// the original's lines and columns. Indexing the cooked file under its own
/// path matched no issue at all, so no `//nolint` in a cgo file suppressed
/// anything, and none was reported unused.
///
/// `None` for a file whose package clause is not moved to another `.go` file
/// (`_cgo_gotypes.go` has no `//line`; a plain file is itself).
///
/// Only the head of the file up to the package clause's line is read: these
/// are build-cache files the warm path otherwise never opens, and
/// `_cgo_gotypes.go` runs to megabytes for a large C header.
fn cgo_original(compiled: &Path) -> Option<PathBuf> {
    use std::io::Read;
    let mut f = std::fs::File::open(compiled).ok()?;
    let mut src = Vec::new();
    let mut chunk = 8 * 1024;
    let head = loop {
        let before = src.len();
        (&mut f).take(chunk as u64).read_to_end(&mut src).ok()?;
        let eof = src.len() - before < chunk;
        let clause_line = guff_runner::package_keyword_offset(&src).and_then(|off| {
            memchr::memchr(b'\n', &src[off..]).map(|nl| off + nl + 1)
        });
        match clause_line {
            Some(end) => break end,
            None if eof => break src.len(),
            None => chunk *= 2,
        }
    };
    let src = &src[..head];
    if !has_line_directive(src) {
        return None;
    }
    let name = compiled.to_string_lossy().replace('\\', "/");
    let fset = FileSet::new();
    let file = parse_file(&fset, &name, src, Mode(PACKAGE_CLAUSE_ONLY.0 | SKIP_STAMP_NODE_IDS.0)).ok()?;
    let adjusted = fset.position(file.package).filename;
    (adjusted.ends_with(".go") && adjusted != name).then(|| PathBuf::from(adjusted))
}

/// What one file contributes to a [`NolintIndex`].
#[cfg_attr(test, derive(Debug))]
struct FileScan {
    /// Absolute path, normalized with `/`.
    path: String,
    /// nolintlint's view of the directives, when it is enabled and there are any.
    directives: Option<Vec<Directive>>,
    /// Inline ranges plus their expansions, when there are any.
    ranges: Option<Vec<IgnoredRange>>,
    /// Edits to the run-wide unknown-linter set, in source order.
    unknown: Vec<UnknownOp>,
    /// The file's length in bytes.
    size: i64,
}

#[cfg_attr(test, derive(Debug))]
enum UnknownOp {
    Insert(String),
    Clear,
}

/// Read and comment-parse one file. `None` when it cannot be read, has no
/// `nolint` substring, or does not parse.
///
/// `may_not_parse` is false only when every package the file belongs to is
/// known to have type checked — which a syntax error anywhere in it would
/// have prevented.
fn scan_file(path: &Path, with_directives: bool, may_not_parse: bool) -> Option<FileScan> {
    let src = std::fs::read(path).ok()?;
    // Cheap reject: real `//nolint` / `/*nolint` directives always contain
    // this literal. Skipping the full comment-aware parse for the common
    // no-directive case is the bulk of `issues+filter` time on large trees.
    // Precomputed `Finder` is SIMD-accelerated vs naive `windows(6)`.
    static NOLINT_FINDER: OnceLock<Finder<'static>> = OnceLock::new();
    let finder = NOLINT_FINDER.get_or_init(|| Finder::new(b"nolint"));
    finder.find(&src)?;
    let path_str = path.to_string_lossy().replace('\\', "/");

    // Most of the tree is never looked at: only the comments that hold a
    // directive, and the nodes on the line below each one. So parse just the
    // function bodies that contain a `nolint` (V9-79) — every comment that can
    // be a directive or feed nolintlint has one — and take the rest of the
    // file only when a skipped body could hold an expansion's node.
    //
    // A skipped body drops its `//line` directives, which would move every
    // position after it, and its syntax errors, which make the full parse
    // fail and the file contribute nothing, as upstream's `parser.ParseFile`
    // failing does. Neither file takes this path, and neither does one with a
    // lone `\r`: the scanner drops every `\r` from a comment's text, so
    // `//no\rlint` is a directive with no `nolint` in the source to keep.
    if !may_not_parse && !has_line_directive(&src) && !has_lone_cr(&src) {
        let keep: Vec<usize> = finder.find_iter(&src).collect();
        let fset = FileSet::new();
        if let Ok((file, skipped)) =
            parse_file_keeping_bodies(&fset, &path_str, &src, SCAN_MODE, keep)
        {
            let scan = scan_parsed(&fset, &file, with_directives);
            if !skipped_bodies_matter(&fset, &skipped, &scan.inline) {
                return Some(scan.finish(&fset, &file, path_str));
            }
        }
    }
    let fset = FileSet::new();
    let file = parse_file(&fset, &path_str, &src, SCAN_MODE).ok()?;
    let scan = scan_parsed(&fset, &file, with_directives);
    Some(scan.finish(&fset, &file, path_str))
}

/// The scan's parse: comments, and no node ids — nothing here type checks.
const SCAN_MODE: Mode = Mode(COMMENTS_ONLY.0 | SKIP_STAMP_NODE_IDS.0);

/// A `//line` or `/*line` directive anywhere in `src`, or something that
/// might be one (it can sit in a string; then the file is parsed in full).
fn has_line_directive(src: &[u8]) -> bool {
    static LINE: OnceLock<[Finder<'static>; 2]> = OnceLock::new();
    let [slash, star] = LINE.get_or_init(|| [Finder::new(b"//line "), Finder::new(b"/*line ")]);
    slash.find(src).is_some() || star.find(src).is_some()
}

/// A `\r` not followed by `\n`.
fn has_lone_cr(src: &[u8]) -> bool {
    memchr::memchr_iter(b'\r', src).any(|i| src.get(i + 1) != Some(&b'\n'))
}

/// What [`scan_file`] reads off the comments before the ranges are expanded.
struct CommentScan {
    directives: Option<Vec<Directive>>,
    inline: Vec<IgnoredRange>,
    unknown: Vec<UnknownOp>,
}

fn scan_parsed(
    fset: &FileSet,
    file: &guff::ast::File,
    with_directives: bool,
) -> CommentScan {
    // Only when nolintlint is enabled: this is a second parse of the same
    // comments, and every finding it feeds — the directive-shape ones and
    // the unused candidates alike — belongs to that linter.
    let directives = if with_directives {
        Some(extract_directives(fset, &file.comments)).filter(|d| !d.is_empty())
    } else {
        None
    };

    let pattern = nolint_pattern();
    let mut unknown = Vec::new();
    let mut inline = Vec::new();
    for g in &file.comments {
        for c in &g.list {
            if let Some(ir) = extract_range(c, g, fset, pattern, &mut unknown) {
                inline.push(ir);
            }
        }
    }
    CommentScan { directives, inline, unknown }
}

impl CommentScan {
    fn finish(self, fset: &FileSet, file: &guff::ast::File, path: String) -> FileScan {
        let CommentScan { directives, inline, unknown } = self;
        let ranges = if inline.is_empty() {
            None
        } else {
            let expanded = expand_ranges(fset, file, &inline);
            let mut all = inline;
            all.extend(expanded);
            // Basename is resolved in lookup_mut — do not store a second clone,
            // or suppress() via basename would mark a duplicate while
            // collect_unused() still sees the absolute entry as unused
            // (formatters often hit basename fallback).
            Some(all)
        };
        let size = fset.files().first().map_or(0, |f| f.size());
        FileScan { path, directives, ranges, unknown, size }
    }
}

/// Whether a node inside one of the `skipped` bodies could be one that
/// [`expand_ranges`] stretches a range over: one starting on the line right
/// below the range, in its column.
///
/// Every node in a body starts after its `{` and no later than its `}`, so
/// only a range ending on a line from the `{` line up to the line before the
/// `}` can reach one — and on the `{` line itself only in a column after the
/// brace. A directive is inside no skipped body (each holds no `nolint`), so
/// this is a directive above a function literal or beside its `{`, such as
/// `foo() //nolint` with `bar(func() {` below.
fn skipped_bodies_matter(
    fset: &FileSet,
    skipped: &[(guff::position::Pos, guff::position::Pos)],
    inline: &[IgnoredRange],
) -> bool {
    if inline.is_empty() {
        return false;
    }
    skipped.iter().any(|&(lbrace, rbrace)| {
        let open = fset.line_for(lbrace, true);
        let close = fset.line_for(rbrace, true);
        inline.iter().any(|r| {
            let next = r.to + 1;
            if next > open && next <= close {
                return true;
            }
            next == open && r.col > fset.position(lbrace).column
        })
    })
}

fn path_is_needed(path: &Path, needed: &HashSet<String>) -> bool {
    let path_str = path.to_string_lossy().replace('\\', "/");
    if needed.contains(path_str.as_str()) {
        return true;
    }
    path.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|base| needed.contains(base))
}

/// Every `//nolint` comment as nolintlint sees it, in source order.
fn extract_directives(fset: &FileSet, comments: &[guff::ast::CommentGroup]) -> Vec<Directive> {
    let mut out = Vec::new();
    for g in comments {
        for c in &g.list {
            let pos = fset.position(c.pos());
            if let Some(d) = nolintlint::parse(&c.text, pos.line, pos.column, pos.offset) {
                out.push(d);
            }
        }
    }
    out
}

fn nolint_pattern() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^nolint( |:|$)").expect("nolint regex"))
}

fn extract_range(
    comment: &guff::ast::Comment,
    group: &guff::ast::CommentGroup,
    fset: &FileSet,
    pattern: &Regex,
    unknown: &mut Vec<UnknownOp>,
) -> Option<IgnoredRange> {
    // `strings.TrimLeft(text, "/ ")`: any run of slashes and *spaces*, in any
    // order. Not `trim_start()` — a tab after `//` is not trimmed upstream, so
    // `//\tnolint` is not a directive.
    let text = comment.text.trim_start_matches(['/', ' ']);
    if !pattern.is_match(text) {
        return None;
    }

    // golangci `extractInlineRangeFromComment` builds the suppression range
    // from the enclosing CommentGroup, so a `//nolint` on the last line of a
    // godoc block covers the whole block — e.g. package docs that spell
    // "cancelled" to match a proto enum silence misspell this way.
    // The directive's own position is kept separately for unused reporting.
    let pos = fset.position(comment.pos());
    let group_pos = fset.position(group.pos());
    let group_end = fset.position(group.end());
    let build = |linters: Vec<String>| IgnoredRange {
        from: group_pos.line,
        to: group_end.line,
        report_line: pos.line,
        report_col: pos.column,
        col: group_pos.column,
        linters,
        comment_text: comment.text.clone(),
        is_expansion: false,
    };

    if text.starts_with("nolint:all") || !text.starts_with("nolint:") {
        return Some(build(Vec::new()));
    }

    // Specific linters: strip trailing `// explanation`.
    let body = text.split("//").next().unwrap_or(text);
    let list = body.strip_prefix("nolint:").unwrap_or("");
    let mut linters = Vec::new();
    for item in list.split(',') {
        let name = item.trim().to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        if name == "all" {
            unknown.push(UnknownOp::Clear);
            return Some(build(Vec::new()));
        }
        // A module plugin may be named like an old alias (`vet`).
        let is_plugin = guff_plugin::instantiated_load_mode(&name).is_some();
        let canonical =
            if is_plugin { name } else { normalize_linter_name(&name).to_string() };
        if !is_known_nolint_target(&canonical) {
            unknown.push(UnknownOp::Insert(canonical.clone()));
        }
        linters.push(canonical);
    }
    Some(build(linters))
}

/// golangci's pseudo-linter for compile errors. It is always on and never
/// appears in the registry, so every list has to name it explicitly.
const TYPECHECK_NAME: &str = "typecheck";

fn is_known_nolint_target(name: &str) -> bool {
    name == NOLINTLINT_NAME
        || name == TYPECHECK_NAME
        || analyzers_for_linter(name).is_some()
        // Formatters are not analysis linters but are valid //nolint targets
        // (golangci treats gofumpt/gofmt/… the same as linters for nolint).
        || matches!(
            name,
            "gofmt" | "gofumpt" | "goimports" | "gci" | "golines" | "swaggo"
        )
        // Enabled-in-config but not-yet-implemented linters (e.g. contextcheck)
        // still appear in //nolint; treat them as known so we don't warn.
        || KNOWN_UNIMPLEMENTED_LINTERS.contains(&name)
        || linter_name_for_analyzer(name) != name
}

/// Linters documented as not yet implemented in guff. `//nolint:<name>` must
/// not be reported as unknown; unused-nolintlint also skips them (golangci
/// would have matched real findings we cannot emit yet).
const KNOWN_UNIMPLEMENTED_LINTERS: &[&str] = &[];

/// golangci `rangeExpander.Visit`: a directive on its own line stretches over
/// the node that starts on the next line **in the directive's own column**.
///
/// There is no separate file-level rule. `ast.Walk` visits the `*ast.File`
/// first, and its `Pos()` is the `package` keyword, so a directive on the line
/// directly above `package` at column 1 expands to the end of the file exactly
/// like any other node — and one separated from it by a blank line does not.
fn expand_ranges(
    fset: &FileSet,
    file: &guff::ast::File,
    inline: &[IgnoredRange],
) -> Vec<IgnoredRange> {
    let mut expanded = Vec::new();
    // Every node of the file is visited, and only the few that start right
    // below a directive need their end. `FileSet::position` clones the file
    // name into each `Position` it returns — two heap allocations per node,
    // which made this walk as costly as parsing the file (V9-77) — so read
    // the start line and column borrowed, and the end line only on a match.
    // preorder visits nodes in roughly source order, which is what the
    // hinted line search is for; any hint gives the same answer.
    let hint = std::cell::Cell::new(0usize);
    preorder(NodeRef::File(file), |node| {
        let npos = node_pos(node);
        if npos.0 == 0 {
            return true;
        }
        let (line, column) =
            fset.with_position_hinted(npos, true, &hint, |_, _, line, column| (line, column));
        for r in inline {
            if r.to != line - 1 || r.col != column {
                continue;
            }
            let end_line = fset.line_for(node_end(node), true);
            let mut er = r.clone();
            er.is_expansion = true;
            if er.to < end_line {
                er.to = end_line;
            }
            expanded.push(er);
            break;
        }
        true
    });
    expanded
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::Diagnostic;

    /// An index with nolintlint enabled, which is what `filter_issues(_, true)`
    /// means: the unused candidates come from that linter's parse.
    fn nolintlint_index(packages: &[Arc<Package>]) -> NolintIndex {
        NolintIndex::from_packages_for_issues(
            packages,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &[],
            Some(&NolintlintStyle {
                report_unused: true,
                ..NolintlintStyle::default()
            }),
        )
    }

    fn issue(linter: &str, file: &str, line: i64, text: &str) -> Issue {
        Issue {
            from_linter: linter.into(),
            analyzer: linter.into(),
            text: text.into(),
            severity: String::new(),
            filename: file.into(),
            line,
            column: 1,
            source_lines: None,
            line_range: None,
            hunk_pos: 0,
            fixes: Vec::new(),
            diagnostic: Diagnostic {
                message: text.into(),
                ..Diagnostic::default()
            },
        }
    }

    #[test]
    fn package_level_nolint_covers_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(
            &path,
            "// nolint\npackage p\n\nfunc f() error { return nil }\n\nfunc g() {\n\tf()\n}\n",
        )
        .unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        };
        let mut index = NolintIndex::from_packages(&[Arc::new(pkg)]);
        let issues = vec![issue("gosec", path.to_str().unwrap(), 7, "G104")];
        let kept = index.filter_issues(issues, false);
        assert!(kept.is_empty(), "{kept:?}");
    }

    /// The index is built from files scanned in parallel, but the
    /// unknown-linter set it reports still follows file order: `nolint:x,all`
    /// clears every name collected so far, so only the names *after* it in
    /// package order survive. A file listed again (a package and its test
    /// variant) replays its names at its second position too, and its ranges
    /// still suppress.
    #[test]
    fn parallel_scan_keeps_file_order_for_unknown_linters() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.go");
        let b = dir.path().join("b.go");
        let c = dir.path().join("c.go");
        std::fs::write(&a, "package p\n\nvar x = 1 //nolint:errcheck,bogusa\n").unwrap();
        std::fs::write(&b, "package p\n\nvar y = 1 //nolint:bogusb,all\n").unwrap();
        std::fs::write(&c, "package p\n\nvar z = 1\n").unwrap();
        let unknown_of = |files: &[&std::path::PathBuf]| -> Vec<String> {
            let pkg = Package {
                compiled_go_files: files.iter().map(|p| (*p).clone()).collect(),
                ..Package::default()
            };
            let index = NolintIndex::from_packages(&[Arc::new(pkg)]);
            let mut names: Vec<String> = index.unknown_linters.iter().cloned().collect();
            names.sort();
            names
        };
        assert_eq!(unknown_of(&[&a, &b]), Vec::<String>::new());
        assert_eq!(unknown_of(&[&b, &a]), vec!["bogusa".to_string()]);
        assert_eq!(unknown_of(&[&a, &b, &c, &a]), vec!["bogusa".to_string()]);

        // Same file in two packages: one entry, still suppressing.
        let pkgs = [
            Arc::new(Package { compiled_go_files: vec![a.clone(), c.clone()], ..Package::default() }),
            Arc::new(Package { compiled_go_files: vec![c.clone(), a.clone()], ..Package::default() }),
        ];
        let mut index = NolintIndex::from_packages(&pkgs);
        assert_eq!(index.files.len(), 1);
        let issues = vec![
            issue("errcheck", a.to_str().unwrap(), 3, "x"),
            issue("errcheck", c.to_str().unwrap(), 3, "z"),
        ];
        let kept = index.filter_issues(issues, false);
        let files: Vec<&str> = kept.iter().map(|i| i.filename.as_str()).collect();
        assert_eq!(files, vec![c.to_str().unwrap()], "kept: {files:?}");
    }

    /// A `//nolint` must not reach a same-numbered line in a *different* file.
    ///
    /// The index is keyed by absolute path, issues arrive with a
    /// module-relative one, and the fallback used to take the first key with a
    /// matching basename. Two packages each holding a `bad.go` is ordinary Go,
    /// so the directive in one silently deleted the other's finding.
    /// Found by compat/fuzz.py — COMPAT-HARDENING.md, 13th session.
    #[test]
    fn nolint_does_not_leak_to_a_same_named_file_in_another_dir() {
        let dir = tempfile::tempdir().unwrap();
        let a_dir = dir.path().join("suppressed");
        let b_dir = dir.path().join("reported");
        std::fs::create_dir_all(&a_dir).unwrap();
        std::fs::create_dir_all(&b_dir).unwrap();
        let a = a_dir.join("bad.go");
        let b = b_dir.join("bad.go");
        let body = "package p\n\nfunc f() error { return nil }\n\nfunc g() {\n\tf()";
        std::fs::write(&a, format!("{body} //nolint\n}}\n")).unwrap();
        std::fs::write(&b, format!("{body}\n}}\n")).unwrap();

        let pkg = Package {
            compiled_go_files: vec![a.clone(), b.clone()],
            ..Package::default()
        };
        let mut index = NolintIndex::from_packages(&[Arc::new(pkg)]);
        // Both issues sit on line 6, and both files are named bad.go.
        let issues = vec![
            issue("errcheck", "suppressed/bad.go", 6, "unchecked"),
            issue("errcheck", "reported/bad.go", 6, "unchecked"),
        ];
        let kept = index.filter_issues(issues, false);
        let files: Vec<&str> = kept.iter().map(|i| i.filename.as_str()).collect();
        assert_eq!(files, vec!["reported/bad.go"], "kept: {files:?}");
    }

    /// Formatters hand the filter a `./`-prefixed path (the prefix is stripped
    /// on the way to output, not before filtering), so the lookup has to
    /// normalize it. Missing this disabled every suppression on the file —
    /// gin's `//nolint:gofumpt` stopped working, which the OSS tier caught.
    #[test]
    fn dot_slash_prefixed_issue_path_still_resolves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(
            &path,
            "package p\n\nfunc f() error { return nil }\n\nfunc g() {\n\tf() //nolint:errcheck\n}\n",
        )
        .unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        };
        let mut index = NolintIndex::from_packages(&[Arc::new(pkg)]);
        let kept = index.filter_issues(vec![issue("errcheck", "./f.go", 6, "unchecked")], false);
        assert!(kept.is_empty(), "{kept:?}");
    }

    #[test]
    fn same_line_nolint_suppresses() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(
            &path,
            "package p\n\nfunc f() error { return nil }\n\nfunc g() {\n\tf() //nolint:errcheck\n}\n",
        )
        .unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        };
        let mut index = NolintIndex::from_packages(&[Arc::new(pkg)]);
        let issues = vec![issue("errcheck", path.to_str().unwrap(), 6, "unchecked")];
        let kept = index.filter_issues(issues, false);
        assert!(kept.is_empty(), "{kept:?}");
    }

    #[test]
    fn preceding_nolint_expands_to_func() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(
            &path,
            "package p\n\n//nolint:errcheck\nfunc g() {\n\tf()\n}\n\nfunc f() error { return nil }\n",
        )
        .unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        };
        let mut index = NolintIndex::from_packages(&[Arc::new(pkg)]);
        let issues = vec![issue("errcheck", path.to_str().unwrap(), 5, "unchecked")];
        let kept = index.filter_issues(issues, false);
        assert!(kept.is_empty(), "{kept:?}");
    }

    #[test]
    fn nolint_covers_the_whole_enclosing_comment_group() {
        // golangci builds the suppression range from the CommentGroup, so a
        // `//nolint` on the last line of a doc comment also covers the prose
        // above it (a real-world case: silencing misspell on package docs
        // that spell "cancelled" to match a proto enum).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(
            &path,
            "// Package p documents the cancelled status.\n             // Another line mentioning cancelled again.\n             //\n             //nolint:misspell // matches the proto enum.\n             package p\n",
        )
        .unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        };
        let mut index = NolintIndex::from_packages(&[Arc::new(pkg)]);
        let file = path.to_str().unwrap();
        let issues = vec![
            issue("misspell", file, 1, "`cancelled` is a misspelling"),
            issue("misspell", file, 2, "`cancelled` is a misspelling"),
        ];
        let kept = index.filter_issues(issues, false);
        assert!(kept.is_empty(), "{kept:?}");
    }

    #[test]
    fn unused_directive_is_reported_on_its_own_line_not_the_group_start() {
        // The suppression range starts at the comment group, but an unused
        // directive must still be reported where the user wrote it.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(
            &path,
            "package p\n\n             // Doc line one.\n             // Doc line two.\n             //nolint:errcheck // nothing to suppress here.\n             var x int\n",
        )
        .unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        };
        let mut index = nolintlint_index(&[Arc::new(pkg)]);
        let kept = index.filter_issues(Vec::new(), true);
        let unused: Vec<&Issue> = kept
            .iter()
            .filter(|i| i.from_linter == NOLINTLINT_NAME)
            .collect();
        assert_eq!(unused.len(), 1, "{kept:?}");
        assert_eq!(unused[0].line, 5, "should report the directive line: {kept:?}");
    }

    #[test]
    fn unused_findings_come_out_in_compiled_go_files_order() {
        // `max-same-issues` keeps the first N findings of one text, so the
        // order they are born in decides which are printed. Iterating the
        // directive map gave a different order on every run; this asks for
        // upstream's: non-test files by name, then `_test.go` files, each in
        // comment order. Repeated so that a map-order walk cannot pass by luck.
        let dir = tempfile::tempdir().unwrap();
        let src = "package p\n\nvar x int //nolint:errcheck\n\nvar y int //nolint:errcheck\n";
        let names = ["m.go", "a_test.go", "b.go", "a.go", "z_test.go", "c.go"];
        let mut files = Vec::new();
        for n in names {
            let path = dir.path().join(n);
            std::fs::write(&path, src).unwrap();
            files.push(path);
        }
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let sub_file = sub.join("a.go");
        std::fs::write(&sub_file, src).unwrap();
        let pkgs = [
            Arc::new(Package { compiled_go_files: files, ..Package::default() }),
            Arc::new(Package { compiled_go_files: vec![sub_file], ..Package::default() }),
        ];
        let want: Vec<(String, i64)> = ["a.go", "b.go", "c.go", "m.go", "a_test.go", "z_test.go"]
            .iter()
            .map(|n| dir.path().join(n))
            .chain([sub.join("a.go")])
            .flat_map(|p| {
                // Directive paths are slash-normalized (see `build`).
                let p = p.to_string_lossy().replace('\\', "/");
                [(p.clone(), 3), (p, 5)]
            })
            .collect();
        for _ in 0..8 {
            let mut index = nolintlint_index(&pkgs);
            let got: Vec<(String, i64)> = index
                .filter_issues(Vec::new(), true)
                .into_iter()
                .map(|i| (i.filename, i.line))
                .collect();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn nolintlint_findings_interleave_per_directive() {
        // Upstream appends, per directive: leading space, malformed,
        // not-specific, the unused candidates, no-explanation — and only then
        // moves to the next directive. uniq-by-line keeps the first finding on
        // a line, so emitting every style finding before any unused one kept
        // "should provide explanation" where upstream keeps "is unused".
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(
            &path,
            "package p\n\nvar x int //nolint:errcheck,govet\n\nvar y int //nolint\n",
        )
        .unwrap();
        let pkg = Arc::new(Package {
            compiled_go_files: vec![path],
            ..Package::default()
        });
        let mut index = NolintIndex::from_packages_for_issues(
            &[pkg],
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &[],
            Some(&NolintlintStyle {
                require_explanation: true,
                require_specific: true,
                report_unused: true,
                ..NolintlintStyle::default()
            }),
        );
        let got: Vec<(i64, String)> = index
            .filter_issues(Vec::new(), true)
            .into_iter()
            .map(|i| {
                let kind = ["leading space", "specific", "unused", "explanation"]
                    .into_iter()
                    .find(|k| i.text.contains(k))
                    .unwrap_or("?");
                let linter = ["\"errcheck\"", "\"govet\""]
                    .into_iter()
                    .find(|l| i.text.contains(l))
                    .unwrap_or("");
                (i.line, format!("{kind}{linter}"))
            })
            .collect();
        let want: Vec<(i64, String)> = [
            (3, "unused\"errcheck\""),
            (3, "unused\"govet\""),
            (3, "explanation"),
            (5, "specific"),
            (5, "unused"),
            (5, "explanation"),
        ]
        .into_iter()
        .map(|(l, k)| (l, k.to_string()))
        .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn unused_nolint_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(&path, "package p\n\nvar x int //nolint:errcheck\n").unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        };
        let mut index = nolintlint_index(&[Arc::new(pkg)]);
        let kept = index.filter_issues(Vec::new(), true);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].from_linter, NOLINTLINT_NAME);
        assert!(kept[0].text.contains("unused"), "{}", kept[0].text);
    }

    #[test]
    fn other_linter_not_suppressed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(
            &path,
            "package p\n\nfunc g() {\n\tf() //nolint:errcheck\n}\n\nfunc f() error { return nil }\n",
        )
        .unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        };
        let mut index = NolintIndex::from_packages(&[Arc::new(pkg)]);
        let issues = vec![issue("staticcheck", path.to_str().unwrap(), 4, "SA")];
        let kept = index.filter_issues(issues, false);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn unused_skipped_for_disabled_linter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(&path, "package p\n\nvar x int //nolint:errcheck\n").unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        };
        let mut index = nolintlint_index(&[Arc::new(pkg)]);
        index.set_enabled_linters(["nolintlint".into(), "gosec".into()]);
        let kept = index.filter_issues(Vec::new(), true);
        assert!(
            kept.is_empty(),
            "expected no unused for disabled errcheck, got {kept:?}"
        );
    }

    #[test]
    fn unused_skipped_for_ill_typed_type_sensitive_linter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(&path, "package p\n\nvar x int //nolint:ineffassign\n").unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ill_typed: true,
            ..Package::default()
        };
        let mut index = nolintlint_index(&[Arc::new(pkg)]);
        index.set_enabled_linters(["nolintlint".into(), "ineffassign".into()]);
        let kept = index.filter_issues(Vec::new(), true);
        assert!(
            kept.is_empty(),
            "expected no unused for skipped-on-ill_typed ineffassign, got {kept:?}"
        );
    }

    #[test]
    fn unused_skipped_for_ill_typed_staticcheck_despite_mixed_flags() {
        // staticcheck mixes run_despite_errors; unmatched //nolint:staticcheck on
        // ill-typed packages must not be reported as unused (cobra SA1029).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(
            &path,
            "package p\n\nfunc F() {\n\t_ = 1 //nolint:staticcheck\n}\n",
        )
        .unwrap();

        let pkg = Package {
            compiled_go_files: vec![path.clone()],
            ill_typed: true,
            ..Package::default()
        };
        let mut index = nolintlint_index(&[Arc::new(pkg)]);
        index.set_enabled_linters(["nolintlint".into(), "staticcheck".into()]);
        let kept = index.filter_issues(Vec::new(), true);
        assert!(
            kept.is_empty(),
            "expected no unused for staticcheck on ill_typed, got {kept:?}"
        );
    }

    /// `expand_ranges` reads positions borrowed and the end line lazily
    /// (V9-77). Same answer as the walk it replaced, which called
    /// `FileSet::position` for each node's start and end — checked on nested
    /// nodes, a directive matching no node, one in a non-first column, and a
    /// `//line` directive that shifts the adjusted lines of what follows it.
    #[test]
    fn expand_ranges_matches_position_reference() {
        fn reference(
            fset: &FileSet,
            file: &guff::ast::File,
            inline: &[IgnoredRange],
        ) -> Vec<(i64, i64, i64)> {
            let mut out = Vec::new();
            preorder(NodeRef::File(file), |node| {
                let npos = node_pos(node);
                if npos.0 == 0 {
                    return true;
                }
                let start = fset.position(npos);
                let end = fset.position(node_end(node));
                for r in inline {
                    if r.to != start.line - 1 || r.col != start.column {
                        continue;
                    }
                    out.push((r.from, r.to.max(end.line), r.col));
                    break;
                }
                true
            });
            out
        }
        let src = "//nolint:all\npackage p\n\n//nolint:errcheck\nfunc f() error {\n\t//nolint:gosec\n\tif true {\n\t\treturn nil\n\t}\n\t//nolint:unused\n\n\treturn nil\n}\n\n//line other.go:100\n//nolint:revive\nfunc g() {\n\tx := 1 //nolint:ineffassign\n\t_ = x\n}\n\nvar (\n\t//nolint:gochecknoglobals\n\ta = struct{\n\t\tb int\n\t}{}\n)\n";
        let fset = FileSet::new();
        let file = parse_file(&fset, "/x/f.go", src.as_bytes(), COMMENTS_ONLY).unwrap();
        let pattern = nolint_pattern();
        let mut unknown = Vec::new();
        let mut inline = Vec::new();
        for g in &file.comments {
            for c in &g.list {
                if let Some(ir) = extract_range(c, g, &fset, pattern, &mut unknown) {
                    inline.push(ir);
                }
            }
        }
        assert!(inline.len() >= 7, "fixture lost directives: {inline:?}");
        let got: Vec<_> = expand_ranges(&fset, &file, &inline)
            .into_iter()
            .map(|r| {
                assert!(r.is_expansion);
                (r.from, r.to, r.col)
            })
            .collect();
        let want = reference(&fset, &file, &inline);
        assert!(want.len() >= 5, "fixture expands too little: {want:?}");
        // The `//line` directive must actually move the expanded range.
        assert!(want.iter().any(|&(_, to, _)| to >= 100), "{want:?}");
        assert_eq!(got, want);
    }

    /// The whole-file parse `scan_file` used before V9-79, kept as the
    /// reference the body-skipping parse has to agree with.
    fn scan_file_full_parse(path: &Path, with_directives: bool) -> Option<FileScan> {
        let src = std::fs::read(path).ok()?;
        Finder::new(b"nolint").find(&src)?;
        let path_str = path.to_string_lossy().replace('\\', "/");
        let fset = FileSet::new();
        let file = parse_file(&fset, &path_str, &src, COMMENTS_ONLY).ok()?;
        let scan = scan_parsed(&fset, &file, with_directives);
        Some(scan.finish(&fset, &file, path_str))
    }

    /// Whether the body-skipping parse of `src` alone (no whole-file retry)
    /// misses something: a skipped body could hold an expansion's node.
    fn skipped_bodies_matter_in(src: &str) -> bool {
        let fset = FileSet::new();
        let keep: Vec<usize> = Finder::new(b"nolint").find_iter(src.as_bytes()).collect();
        let (file, skipped) =
            parse_file_keeping_bodies(&fset, "/x/f.go", src.as_bytes(), SCAN_MODE, keep).unwrap();
        let scan = scan_parsed(&fset, &file, false);
        skipped_bodies_matter(&fset, &skipped, &scan.inline)
    }

    /// V9-79: `scan_file` parses only the function bodies holding a `nolint`.
    /// Each shape below has to give exactly what the whole-file parse gives,
    /// with nolintlint on and off.
    #[test]
    fn scan_file_matches_full_parse() {
        let cases: &[(&str, &str)] = &[
            (
                "directives in bodies, at top level, and in nested literals",
                "//nolint:all\npackage p\n\nimport \"fmt\"\n\n// F does things.\n//\n//nolint:revive // doc group\nfunc F() error {\n\t//nolint:gosec\n\tif true {\n\t\treturn nil\n\t}\n\tgo func() {\n\t\tfmt.Println() //nolint:errcheck,unknownlinter\n\t}()\n\treturn nil\n}\n\nfunc cold() {\n\tdefer func() {\n\t\t_ = recover()\n\t}()\n\tif x := 1; x > 0 {\n\t\tfor {\n\t\t\tbreak\n\t\t}\n\t}\n}\n\n//nolint:unused\nfunc g() {\n\tx := 1\n\t_ = x\n}\n\nvar (\n\t//nolint:gochecknoglobals\n\ta = func() int {\n\t\treturn 1\n\t}()\n\tb = func() int {\n\t\treturn 2 //nolint:mnd\n\t}()\n)\n",
            ),
            (
                "shapes that are not directives, and nolint outside comments",
                "package p\n\nfunc f() string {\n\t// nolint\n\t//\tnolint:errcheck\n\t/*nolint*/\n\t// see nolint below\n\ts := \"//nolint:all\"\n\treturn s\n}\n\nfunc h() {\n\t//nolint:all\n\t//nolint:errcheck // because\n\t//nolint:a,b\n\tprintln()\n}\n\nfunc cold() int { return 1 }\n",
            ),
            (
                // The directive is in f's body, which is parsed; the literal's
                // body is skipped, yet `y()` starts on the next line in the
                // directive's column, so the whole file has to be parsed.
                "a skipped literal's node right below a directive",
                "package p\n\nfunc g(func()) {}\nfunc y()      {}\n\nfunc f() {\n\tg(nil)              //nolint:errcheck\n\tg(func() {          y()\n\t})\n}\n",
            ),
            (
                // Skipped bodies do not register `//line`.
                "a //line directive in a cold body",
                "package p\n\nfunc cold() {\n//line other.go:100\n\tprintln()\n}\n\n//nolint:unused\nfunc f() {\n}\n",
            ),
            (
                // The scanner strips `\r` from comment text.
                "a directive spelled with a lone carriage return",
                "package p\n\n// see nolint below\nfunc f() {\n\tprintln() //no\rlint:errcheck\n}\n",
            ),
            (
                "nothing but a directive above package",
                "//nolint\npackage p\n\nfunc f() {\n\tprintln()\n}\n",
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (name, src) in cases {
            let path = dir.path().join("f.go");
            std::fs::write(&path, src).unwrap();
            for with_directives in [false, true] {
                let want = format!("{:?}", scan_file_full_parse(&path, with_directives));
                let got = format!("{:?}", scan_file(&path, with_directives, false));
                assert_eq!(got, want, "{name} (nolintlint: {with_directives})");
                assert!(want.contains("ranges: Some"), "{name}: fixture has no ranges");
            }
        }
        assert!(skipped_bodies_matter_in(cases[2].1), "fixture no longer needs the retry");
        assert!(!skipped_bodies_matter_in(cases[0].1));
    }

    /// A package served from the issue cache was not type checked this run,
    /// so its `ill_typed` is the listing's `false` whatever the source holds.
    /// Unless the cache entry vouches for it, its files are read as if they
    /// might not parse: here the whole-file parse fails, so the file
    /// contributes nothing, cold or warm alike.
    #[test]
    fn packages_not_known_to_parse_are_scanned_in_full() {
        let src = "package p\n\n//nolint:unused\nfunc f() {\n}\n\nfunc cold() {\n\tx := \n}\n";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(&path, src).unwrap();
        let pkg = Arc::new(Package {
            id: "example.com/p".into(),
            compiled_go_files: vec![path],
            ..Package::default()
        });
        let style = NolintlintStyle {
            report_unused: true,
            ..NolintlintStyle::default()
        };
        let unknown: HashSet<String> = ["example.com/p".to_string()].into();
        let index = NolintIndex::from_packages_for_issues(&[Arc::clone(&pkg)], &unknown, &HashSet::new(), &HashSet::new(), &[], Some(&style));
        assert!(index.files.is_empty() && index.directives.is_empty());
        // The set is what decides: a package known to type check is trusted
        // to parse, so its cold body is skipped and the directive is read.
        let index = NolintIndex::from_packages_for_issues(&[pkg], &HashSet::new(), &HashSet::new(), &HashSet::new(), &[], Some(&style));
        assert_eq!(index.directives.len(), 1);
    }

    /// A cache-hit root is the listing's package, so `ill_typed` is false
    /// even when the run that wrote its entry found it ill-typed. The entry's
    /// `Some(true)` is what keeps a `//nolint:<linter skipped on ill-typed
    /// packages>` from turning into "unused" on the warm run only (syncthing
    /// `lib/api`, `//nolint:sloglint`). `Some(false)` and `None` entries do
    /// not put the package in the set, so the directive is reported.
    #[test]
    fn cached_ill_typed_roots_count_as_ill_typed_files() {
        let src = "package p\n\nfunc f() {\n\tx := 1 //nolint:ineffassign\n\t_ = x\n}\n";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(&path, src).unwrap();
        let pkg = Arc::new(Package {
            id: "example.com/p".into(),
            compiled_go_files: vec![path],
            ..Package::default()
        });
        let style = NolintlintStyle {
            report_unused: true,
            ..NolintlintStyle::default()
        };
        let id: HashSet<String> = ["example.com/p".to_string()].into();
        let none = HashSet::new();
        let unused = |cached_ill_typed: &HashSet<String>| {
            let mut index = NolintIndex::from_packages_for_issues(
                &[Arc::clone(&pkg)],
                &id,
                cached_ill_typed,
                &HashSet::new(),
                &[],
                Some(&style),
            );
            index.set_enabled_linters(["nolintlint".into(), "ineffassign".into()]);
            index.filter_issues(Vec::new(), true)
        };
        // Entry records ill-typed: same as the cold run, nothing reported.
        let kept = unused(&id);
        assert!(kept.is_empty(), "cached ill-typed root reported unused: {kept:?}");
        // Entry records well-typed, or nothing at all: the directive is unused.
        let kept = unused(&none);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert!(kept[0].text.contains("is unused"), "{kept:?}");
    }

    /// A file the issue cache vouched for as free of `nolint` is not read:
    /// here it does hold a directive, and the index does not see it. Without
    /// the vouch the same file is read and the directive found.
    #[test]
    fn files_without_nolint_are_not_read() {
        let src = "package p\n\nfunc f() {} //nolint:unused\n";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(&path, src).unwrap();
        let pkg = Arc::new(Package {
            id: "example.com/p".into(),
            compiled_go_files: vec![path.clone()],
            ..Package::default()
        });
        let style = NolintlintStyle {
            report_unused: true,
            ..NolintlintStyle::default()
        };
        let vouched: HashSet<PathBuf> = [path.clone()].into();
        let none = HashSet::new();
        let index = NolintIndex::from_packages_for_issues(&[Arc::clone(&pkg)], &none, &none, &vouched, &[], Some(&style));
        assert!(index.files.is_empty() && index.directives.is_empty());
        let index = NolintIndex::from_packages_for_issues(&[Arc::clone(&pkg)], &none, &none, &HashSet::new(), &[], Some(&style));
        assert_eq!(index.directives.len(), 1);
        assert_eq!(index.files.len(), 1);

        // nolintlint off: the issue-driven path skips the same way.
        let issue = nolintlint_issue(&path.to_string_lossy(), 3, 13, String::new(), None);
        let index = NolintIndex::from_packages_for_issues(&[Arc::clone(&pkg)], &none, &none, &vouched, std::slice::from_ref(&issue), None);
        assert!(index.files.is_empty());
        let index = NolintIndex::from_packages_for_issues(&[pkg], &none, &none, &HashSet::new(), std::slice::from_ref(&issue), None);
        assert_eq!(index.files.len(), 1);
    }

    /// A syntax error in a body the scan would skip: the whole-file parse
    /// fails and the file contributes nothing. The package is ill-typed, which
    /// is what tells `scan_file` not to skip.
    #[test]
    fn scan_file_parses_ill_typed_files_in_full() {
        let src = "package p\n\n//nolint:unused\nfunc f() {\n}\n\nfunc cold() {\n\tx := \n}\n";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.go");
        std::fs::write(&path, src).unwrap();
        assert!(scan_file_full_parse(&path, false).is_none());
        assert!(scan_file(&path, false, true).is_none());
    }

    /// A cgo package's compiled file is cmd/cgo's cooked copy, whose `//line`
    /// before the package clause names the original: the index reads and keys
    /// the original, so an issue reported there is suppressed, an unused
    /// directive there is reported at the original's line, without a fix
    /// (upstream's would be an offset into the cooked copy), and the cooked
    /// copy itself is not indexed. A file whose package clause is not moved
    /// (`_cgo_gotypes.go`), or a package without cgo, is indexed as itself.
    // Unix only: the `//line` names an absolute path, and a drive letter's
    // colon is not what this test is about.
    #[cfg(unix)]
    #[test]
    fn cgo_cooked_files_are_indexed_as_their_originals() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("x.go");
        std::fs::write(
            &original,
            "package p\n\nimport \"C\"\n\nfunc A() {} //nolint:lll\n\nfunc B() {} //nolint:lll\n",
        )
        .unwrap();
        // The cooked copy holds the same comments two lines lower.
        let cooked = dir.path().join("cooked-d");
        let orig = original.to_str().unwrap().replace('\\', "/");
        std::fs::write(
            &cooked,
            format!("// Code generated by cmd/cgo; DO NOT EDIT.\n\n//line {orig}:1:1\npackage p\n\nimport _ \"unsafe\"\n\nfunc A() {{}} //nolint:lll\n\nfunc B() {{}} //nolint:lll\n"),
        )
        .unwrap();
        let gotypes = dir.path().join("gotypes-d");
        std::fs::write(&gotypes, "package p\n\nvar _ = 1 //nolint:lll\n").unwrap();
        assert_eq!(cgo_original(&cooked), Some(PathBuf::from(&orig)));
        assert_eq!(cgo_original(&gotypes), None);
        assert_eq!(cgo_original(&original), None);
        // A head longer than the first read (a long license header).
        let long_head = dir.path().join("long-d");
        let license = "// license text, long enough to span several reads\n".repeat(1000);
        std::fs::write(&long_head, format!("//line {orig}:1:1\n{license}package p\n")).unwrap();
        assert_eq!(cgo_original(&long_head), Some(PathBuf::from(&orig)));
        std::fs::write(&long_head, format!("{license}//line {orig}:1:1\npackage p")).unwrap();
        assert_eq!(cgo_original(&long_head), Some(PathBuf::from(&orig)));

        let pkg = Arc::new(Package {
            compiled_go_files: vec![gotypes.clone(), cooked.clone()],
            has_cgo: true,
            ..Package::default()
        });
        let mut index = nolintlint_index(&[Arc::clone(&pkg)]);
        let cooked_key = cooked.to_str().unwrap().replace('\\', "/");
        assert!(index.files.contains_key(&orig) && !index.files.contains_key(&cooked_key));
        let kept = index.filter_issues(vec![issue("lll", "x.go", 5, "long")], true);
        let got: Vec<_> = kept.iter().map(|i| (i.filename.as_str(), i.line, i.column, i.fixes.len())).collect();
        let gotypes_key = gotypes.to_str().unwrap().replace('\\', "/");
        assert_eq!(got, vec![(gotypes_key.as_str(), 3, 11, 1), (orig.as_str(), 7, 13, 0)]);

        // Without cgo the same file is not looked through.
        let plain = Arc::new(Package { compiled_go_files: vec![cooked.clone()], ..Package::default() });
        let index = nolintlint_index(&[plain]);
        assert!(index.files.contains_key(&cooked_key) && !index.files.contains_key(&orig));
    }
}
