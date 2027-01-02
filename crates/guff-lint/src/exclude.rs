//! Post-processing filters for lint issues (golangci `result/processors`).
//!
//! Pipeline order (subset of golangci-lint):
//! GOCACHE/cgo → typecheck-overrides-everything → path (dirs/files) → text exclude →
//! exclude-rules (+ default excludes) →
//! nolint → generated → diff (new-from-*) → uniq-by-line → max-per-linter → max-same →
//! severity (+ unused nolintlint).
//!
//! A run with a typecheck issue skips everything from there up to `diff`: those
//! filters never drop one.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use guff::position::FileSet;
use guff_analysis::Diagnostic;
use guff_packages::Package;
use guff_runner::{default_go_cache_dir, is_under_go_cache, unadjusted_position};
#[cfg(test)]
use guff_runner::package_keyword_offset;
use regex::Regex;

use guff_analysis::regex_cache::cached_go_regex;

use crate::config::{go_regexp_error, ExcludeRule, IssuesConfig, LinterExclusions, SeverityConfig};
use crate::diff::{build_diff_state, DiffFilterSpec};
use crate::nolint::NolintIndex;
use crate::registry::linter_name_for_analyzer;

/// Default directory patterns used when `exclude-dirs-use-default` is true
/// (golangci `StdExcludeDirRegexps`).
pub const DEFAULT_EXCLUDE_DIRS: &[&str] = &[
    r"(^|[/\\])vendor([/\\]|$)",
    r"(^|[/\\])third_party([/\\]|$)",
    r"(^|[/\\])testdata([/\\]|$)",
    r"(^|[/\\])examples([/\\]|$)",
    r"(^|[/\\])Godeps([/\\]|$)",
    r"(^|[/\\])builtin([/\\]|$)",
];

/// One of golangci's built-in default exclude patterns (`EXC0001`…`EXC0015`).
#[derive(Debug, Clone, Copy)]
pub struct DefaultExcludePattern {
    pub id: &'static str,
    pub pattern: &'static str,
    pub linter: &'static str,
}

/// golangci-lint default exclude patterns for `exclude-use-default: true`.
pub fn default_exclude_patterns() -> &'static [DefaultExcludePattern] {
    static PATTERNS: &[DefaultExcludePattern] = &[
        DefaultExcludePattern {
            id: "EXC0001",
            pattern: r"Error return value of .((os\.)?std(out|err)\..*|.*Close|.*Flush|os\.Remove(All)?|.*print(f|ln)?|os\.(Un)?Setenv). is not checked",
            linter: "errcheck",
        },
        DefaultExcludePattern {
            id: "EXC0002",
            pattern: r"(comment on exported (method|function|type|const)|should have( a package)? comment|comment should be of the form)",
            linter: "golint",
        },
        DefaultExcludePattern {
            id: "EXC0003",
            pattern: r"func name will be used as test\.Test.* by other packages, and that stutters; consider calling this",
            linter: "golint",
        },
        DefaultExcludePattern {
            id: "EXC0004",
            pattern: r"(possible misuse of unsafe.Pointer|should have signature)",
            linter: "govet",
        },
        DefaultExcludePattern {
            id: "EXC0005",
            pattern: "SA4011",
            linter: "staticcheck",
        },
        DefaultExcludePattern {
            id: "EXC0006",
            pattern: "G103: Use of unsafe calls should be audited",
            linter: "gosec",
        },
        DefaultExcludePattern {
            id: "EXC0007",
            pattern: "G204: Subprocess launched with variable",
            linter: "gosec",
        },
        DefaultExcludePattern {
            id: "EXC0008",
            pattern: "G104",
            linter: "gosec",
        },
        DefaultExcludePattern {
            id: "EXC0009",
            pattern: r"(G301|G302|G307): Expect (directory permissions to be 0750|file permissions to be 0600) or less",
            linter: "gosec",
        },
        DefaultExcludePattern {
            id: "EXC0010",
            pattern: "G304: Potential file inclusion via variable",
            linter: "gosec",
        },
        DefaultExcludePattern {
            id: "EXC0011",
            pattern: r"(ST1000|ST1020|ST1021|ST1022)",
            linter: "stylecheck",
        },
        DefaultExcludePattern {
            id: "EXC0012",
            pattern: r"exported (.+) should have comment( \(or a comment on this block\))? or be unexported",
            linter: "revive",
        },
        DefaultExcludePattern {
            id: "EXC0013",
            pattern: r#"package comment should be of the form "(.+)...""#,
            linter: "revive",
        },
        DefaultExcludePattern {
            id: "EXC0014",
            pattern: r#"comment on exported (.+) should be of the form "(.+)...""#,
            linter: "revive",
        },
        DefaultExcludePattern {
            id: "EXC0015",
            pattern: "should have a package comment",
            linter: "revive",
        },
    ];
    PATTERNS
}


/// A normalized issue for filtering and output.
#[derive(Debug, Clone)]
pub struct Issue {
    /// golangci linter name (`errcheck`, `staticcheck`, `govet`, …).
    pub from_linter: String,
    /// Analyzer pass name used in text output (`errcheck`, `SA1004`, `printf`, …).
    pub analyzer: String,
    pub text: String,
    pub severity: String,
    pub filename: String,
    pub line: i64,
    pub column: i64,
    /// `SourceLines`: the lines of [`Self::line_range`] (or the issue's own
    /// line without one), read once the issues are filtered. `None` until
    /// then, and when a line cannot be read — golangci's `SourceCode` keeps
    /// the issue without any lines if one of the range fails.
    pub source_lines: Option<Vec<String>>,
    /// `LineRange` ([`Diagnostic::line_range`]). Its own field, not read
    /// from [`Self::diagnostic`], because a cache hit rebuilds the issue
    /// without a whole diagnostic.
    pub line_range: Option<guff_analysis::LineRange>,
    /// `HunkPos`: the line's position in the patch the `new*` options select,
    /// from its file's first `@@`; 0 without one.
    pub hunk_pos: i64,
    pub diagnostic: Diagnostic,
    /// `Issue.SuggestedFixes`: the diagnostic's fixes resolved to byte
    /// offsets in a file, as `goanalysis.buildIssues` leaves them. This, not
    /// `diagnostic.suggested_fixes`, is what `--fix` applies and the json
    /// printer shows — it is also the only form a cache hit can restore.
    pub fixes: Vec<guff_runner::ResolvedFix>,
}

impl Issue {
    /// `result.Issue.GetLineRange`: [`Self::line_range`], or the issue's own
    /// line when it has none or its `From` is 0.
    pub fn get_line_range(&self) -> guff_analysis::LineRange {
        match self.line_range {
            Some(r) if r.from != 0 => r,
            _ => guff_analysis::LineRange { from: self.line, to: self.line },
        }
    }

    /// The source line at [`Self::line`], when [`Self::source_lines`] already
    /// holds it — the first of them, unless the range starts elsewhere.
    pub fn source_line_at_pos(&self) -> Option<&str> {
        if self.get_line_range().from != self.line {
            return None;
        }
        self.source_lines.as_ref()?.first().map(String::as_str)
    }
}

/// Compiled issue filter built from `issues` + `severity` config.
#[derive(Debug, Default, Clone)]
pub struct IssueFilter {
    exclude_dir_res: Vec<Regex>,
    exclude_file_res: Vec<Regex>,
    /// When non-empty (v2 `linters.exclusions.paths-except`), only matching
    /// paths are kept.
    paths_except_res: Vec<Regex>,
    exclude_text_res: Vec<Regex>,
    exclude_rules: Vec<CompiledRule>,
    /// Ids of packages whose `ill_typed` this run does not know — roots served
    /// from the issue cache by an entry that does not record it. The nolint
    /// index reads their files as if they might not parse.
    packages_not_known_to_parse: HashSet<String>,
    /// The subset of [`Self::packages_not_known_to_parse`] whose cache entry
    /// records that the package was ill-typed. The nolint index treats their
    /// files as ill-typed, as the cold run did.
    packages_cached_ill_typed: HashSet<String>,
    /// Root files whose bytes the issue cache hashed this run and found
    /// without the literal `nolint` ([`guff_runner::IssueCache::read_without_nolint`]).
    /// The nolint index does not read them again.
    files_without_nolint: HashSet<PathBuf>,
    pub(crate) max_issues_per_linter: i32,
    pub(crate) max_same_issues: i32,
    uniq_by_line: bool,
    default_severity: Option<String>,
    severity_rules: Vec<(CompiledRule, String)>,
    /// `Some` when nolintlint is enabled at all, carrying its settings.
    ///
    /// One field and not a `report_unused` bool beside it: the directive-shape
    /// findings (leading space, malformed, and the two `require-*` settings)
    /// are not optional — upstream forces `NeedsMachineOnly` on whenever the
    /// linter runs — so "nolintlint is on" and "report unused directives" are
    /// different questions and used to be settable inconsistently.
    pub nolintlint: Option<crate::nolintlint::NolintlintStyle>,
    /// Linters enabled for this run (for unused-nolintlint parity with golangci).
    pub enabled_linters: HashSet<String>,
    /// Go build cache directory; issues under it are dropped (cgo artifacts).
    go_cache_dir: Option<PathBuf>,
    /// Diff-based "new issues only" filter (golangci Diff processor).
    diff_spec: Option<DiffFilterSpec>,
    /// `linters.exclusions.generated` mode (`None` → do not filter).
    generated: Option<guff_fmt::GeneratedMode>,
    /// Base directory for path-pattern matching (golangci `relative-path-mode`,
    /// default ≈ config-file dir). Absolute issue paths are relativized against
    /// this before `exclusions.paths` / rule `path` regexes run — otherwise a
    /// pattern like `.github` matches `/github.com/` in the absolute path.
    path_base: Option<PathBuf>,
    /// `output.sort-order`, applied by `LintResult::filter_issues_fixing`
    /// once paths are in their printed form.
    sort_order: Vec<String>,
}

#[derive(Debug, Clone)]
struct CompiledRule {
    /// Linter names as written in the config, compared verbatim.
    linters: Vec<String>,
    path: Option<Regex>,
    path_except: Option<Regex>,
    text: Option<Regex>,
    source: Option<Regex>,
}

/// What `apply_with_fixer` needs to write a fix: the meta formatter golangci
/// runs over every file it touched. (The edits themselves are file offsets on
/// each issue — [`Issue::fixes`].)
pub struct FixerCtx<'a> {
    pub formatter: Option<&'a guff_fmt::MetaFormatter>,
}

impl IssueFilter {
    /// Build a filter from config. Invalid regexes are skipped (logged to stderr).
    pub fn from_config(issues: &IssuesConfig, severity: &SeverityConfig) -> Self {
        let case_prefix = if issues.exclude_case_sensitive {
            ""
        } else {
            "(?i)"
        };

        let mut filter = Self {
            max_issues_per_linter: issues.max_issues_per_linter,
            max_same_issues: issues.max_same_issues,
            uniq_by_line: issues.uniq_by_line.unwrap_or(true),
            default_severity: severity.default_severity.clone(),
            go_cache_dir: default_go_cache_dir().ok(),
            ..Self::default()
        };

        let use_default_dirs = issues.exclude_dirs_use_default.unwrap_or(true);
        if use_default_dirs {
            for p in DEFAULT_EXCLUDE_DIRS {
                push_re(&mut filter.exclude_dir_res, p, "exclude-dirs-use-default");
            }
        }
        for p in &issues.exclude_dirs {
            push_re(&mut filter.exclude_dir_res, p, "exclude-dirs");
        }
        for p in &issues.exclude_files {
            push_re(&mut filter.exclude_file_res, p, "exclude-files");
        }
        for p in &issues.paths_except {
            push_re(
                &mut filter.paths_except_res,
                p,
                "paths-except",
            );
        }
        for p in &issues.exclude {
            let pat = format!("{case_prefix}{p}");
            push_re(&mut filter.exclude_text_res, &pat, "exclude");
        }

        let mut rules = issues.exclude_rules.clone();
        if issues.exclude_use_default {
            let include: std::collections::HashSet<&str> =
                issues.include.iter().map(|s| s.as_str()).collect();
            for pat in default_exclude_patterns() {
                if include.contains(pat.id) {
                    continue;
                }
                rules.push(ExcludeRule {
                    linters: vec![pat.linter.to_string()],
                    text: Some(pat.pattern.to_string()),
                    ..ExcludeRule::default()
                });
            }
        }

        for rule in &rules {
            match compile_rule(rule, case_prefix) {
                Ok(c) => filter.exclude_rules.push(c),
                Err(e) => eprintln!("guff: skipping exclude-rule: {e}"),
            }
        }

        let sev_prefix = if severity.case_sensitive {
            ""
        } else {
            "(?i)"
        };
        for rule in &severity.rules {
            let base = ExcludeRule {
                linters: rule.linters.clone(),
                path: rule.path.clone(),
                path_except: rule.path_except.clone(),
                text: rule.text.clone(),
                source: rule.source.clone(),
            };
            match compile_rule(&base, sev_prefix) {
                Ok(c) => filter.severity_rules.push((c, rule.severity.clone())),
                Err(e) => eprintln!("guff: skipping severity rule: {e}"),
            }
        }

        let diff_spec = DiffFilterSpec {
            new: issues.new,
            new_from_rev: issues.new_from_rev.clone().unwrap_or_default(),
            new_from_merge_base: issues.new_from_merge_base.clone().unwrap_or_default(),
            new_from_patch: issues.new_from_patch.clone().unwrap_or_default(),
            whole_files: issues.whole_files,
            patch: DiffFilterSpec::patch_from_env(),
        };
        if diff_spec.enabled() {
            filter.diff_spec = Some(diff_spec);
        }

        // v2 default for linters.exclusions.generated is lax when the key is
        // present; when absent (None) we leave filtering off so v1 configs and
        // tests without the key keep prior behavior. Callers that fold v2
        // exclusions should set `issues.generated` explicitly (including
        // `Some("lax")` when the YAML key is present).
        if let Some(ref mode) = issues.generated {
            filter.generated = Some(guff_fmt::GeneratedMode::parse(Some(mode.as_str())));
        }

        filter
    }

    /// Set the directory used to relativize absolute issue paths before
    /// matching `exclusions.paths` / rule `path` patterns (golangci cfg/gomod).
    /// The `relative-path-mode` base, if one was set.
    pub fn path_base(&self) -> Option<&Path> {
        self.path_base.as_deref()
    }

    pub fn with_path_base(mut self, base: impl Into<PathBuf>) -> Self {
        self.path_base = Some(base.into());
        self
    }

    /// golangci `output.sort-order` (empty: `[linter, file]`).
    pub fn with_sort_order(mut self, order: Vec<String>) -> Self {
        self.sort_order = order;
        self
    }

    pub fn sort_order(&self) -> &[String] {
        &self.sort_order
    }

    /// Convert runner diagnostics into [`Issue`]s (before filtering).
    pub fn collect_issues(
        fset: &FileSet,
        diagnostics: &[(String, Diagnostic)],
    ) -> Vec<Issue> {
        let mut out = Vec::with_capacity(diagnostics.len());
        let mut package_clause_names: HashMap<String, Option<String>> = HashMap::new();
        for (action_id, diag) in diagnostics {
            let analyzer = action_id
                .split('@')
                .next()
                .unwrap_or(action_id)
                .to_string();
            let from_linter = linter_name_for_analyzer(&analyzer).to_string();
            let (filename, line, column) = if diag.pos != 0 {
                let pos = unadjusted_position(fset, guff::Pos(diag.pos as i64), &mut package_clause_names);
                (pos.filename, pos.line, pos.column)
            } else {
                (String::new(), 0, 0)
            };
            let column = diag.column.map_or(column, i64::from);
            // Match golangci: when the pass/check name differs from the linter
            // name, prefix Text (`inline: …`, `SA1004: …`, category for suites).
            let text = format_issue_text(&from_linter, &analyzer, &diag.category, &diag.message);
            out.push(Issue {
                from_linter: from_linter.clone(),
                analyzer: analyzer.clone(),
                text,
                severity: diag.severity.clone(),
                filename: filename.clone(),
                line,
                column,
                source_lines: None, // filled lazily in apply / for printing
                line_range: diag.line_range,
                hunk_pos: 0,
                fixes: guff_runner::resolve_fixes(fset, diag),
                diagnostic: diag.clone(),
            });
            // `analysis.Diagnostic.Related` becomes one **extra issue** per
            // entry, not a decoration on the first one
            // (`goanalysis.buildIssues`):
            //
            //     Text: fmt.Sprintf("%s(related information): %s",
            //                       diag.Analyzer.Name, info.Message)
            //
            // The name in front is the *analyzer's* (`ST1019`), not the
            // linter's, and the issue carries no suggested fixes. guff built
            // `RelatedInformation` in ST1019, SA4031 and SA5011 and then never
            // emitted any of it: on ory/hydra that was 3 findings golangci
            // reports and guff does not, with guff-only at 0.
            for info in &diag.related {
                let (rel_file, rel_line, rel_col) = if info.pos != 0 {
                    let pos = fset.position(guff::Pos(info.pos as i64));
                    (pos.filename, pos.line, pos.column)
                } else {
                    (String::new(), 0, 0)
                };
                // "if relatedPos.Filename != diag.Position.Filename { relatedPos
                // = diag.Position }" — a related node in another file is
                // reported at the primary's position, not at its own.
                let (rel_file, rel_line, rel_col) = if rel_file == filename {
                    (rel_file, rel_line, rel_col)
                } else {
                    (filename.clone(), line, column)
                };
                out.push(Issue {
                    from_linter: from_linter.clone(),
                    analyzer: analyzer.clone(),
                    text: format!("{analyzer}(related information): {}", info.message),
                    severity: diag.severity.clone(),
                    filename: rel_file,
                    line: rel_line,
                    column: rel_col,
                    source_lines: None,
                    line_range: None,
                    hunk_pos: 0,
                    // No fixes: upstream builds this issue with only
                    // FromLinter/Text/Pos/Pkg. Cloning the primary's
                    // `suggested_fixes` here would hand `--fix` the same edits
                    // a second time.
                    fixes: Vec::new(),
                    diagnostic: Diagnostic {
                        pos: info.pos,
                        end: info.end,
                        message: info.message.clone(),
                        suggested_fixes: Vec::new(),
                        related: Vec::new(),
                        ..diag.clone()
                    },
                });
            }
        }
        out
    }

    /// Apply the post-processing pipeline. Returns filtered issues (possibly
    /// with severity assigned).
    ///
    /// `packages` supplies source paths for `//nolint` indexing.
    /// Where `--fix` writes, when it is on.
    ///
    /// golangci runs the Fixer as a *processor*, between `Diff` and
    /// `UniqByLine` (`pkg/lint/runner.go:110`). That placement is observable:
    /// `Fixer.Process` returns `notFixableIssues`, so an issue it fixed leaves
    /// the stream before dedup and before every cap — it can lose its place in
    /// the report and still have edited the file.
    ///
    /// guff used to apply fixes *after* the whole pipeline, on the survivors,
    /// which silently left unfixed anything `uniq-by-line`,
    /// `max-issues-per-linter` or `max-same-issues` dropped. The
    /// `issues-uniq-by-line-order` case is built to make dedup decide
    /// something, and it is where that showed: three `//nolint` directives
    /// upstream deletes, whose nolintlint findings all lose their line to
    /// revive, `unused` and errcheck (COMPAT-HARDENING 続き 78).
    pub(crate) fn set_packages_not_known_to_parse(&mut self, ids: HashSet<String>) {
        self.packages_not_known_to_parse = ids;
    }

    pub(crate) fn set_packages_cached_ill_typed(&mut self, ids: HashSet<String>) {
        self.packages_cached_ill_typed = ids;
    }

    pub(crate) fn set_files_without_nolint(&mut self, paths: HashSet<PathBuf>) {
        self.files_without_nolint = paths;
    }

    pub fn apply(&self, issues: Vec<Issue>, packages: &[Arc<Package>]) -> Vec<Issue> {
        self.apply_with_fixer(issues, packages, None).0
    }

    /// [`apply`], with `--fix` applied at golangci's Fixer position.
    ///
    /// Returns the issues that remain — the ones no fix consumed — and how many
    /// were fixed, which is the same contract as upstream's `notFixableIssues`.
    pub fn apply_with_fixer(
        &self,
        mut issues: Vec<Issue>,
        packages: &[Arc<Package>],
        fixer: Option<FixerCtx<'_>>,
    ) -> (Vec<Issue>, usize) {
        let had_issues = !issues.is_empty();

        // golangci runs linters in name order (`GetOptimizedLinters` sorts, and
        // `Runner.Run` appends each linter's issues in turn), so by the time the
        // processors see the slice it is grouped by linter name. That order is
        // observable: `uniq-by-line` keeps the *first* issue on a line whatever
        // linter produced it, and `max-same-issues` keeps the first N. guff
        // produces diagnostics in analyzer×package graph order instead, so sort
        // here — stably, to leave each linter's own order alone.
        //
        // Name order is the whole rule for everything that reaches this point.
        // Upstream's two exceptions do not apply: `DoesChangeTypes` (which
        // would move `unused` to the end) only orders the *top-level* linter
        // list, and in golangci-lint 2.12.2 every linter is inside the one
        // metalinter, whose own sort is by name; and `linter.LastLinter`
        // (nolintlint) is handled where nolintlint's findings are born, which
        // is after this sort — see `NolintIndex::filter_issues`.
        //
        // Name order *within two groups*, though. The goanalysis runner returns
        // `slices.Concat(retIssues, buildIssues(diags, …))`: the issues of the
        // linters that report through golangci's issue reporter
        // (`WithIssuesReporter`) first, each in turn, and only then the
        // `analysis.Diagnostic`s of the rest. On one line, revive's
        // range-val-in-closure therefore survives `uniq-by-line` over govet's
        // loopclosure, though `govet` < `revive`.
        issues.sort_by(|a, b| {
            let group = |l: &str| u8::from(!reports_through_issue_reporter(l));
            (group(&a.from_linter), &a.from_linter).cmp(&(group(&b.from_linter), &b.from_linter))
        });

        // golangci `InvalidIssue`, fourth in its processor list: a run with any
        // typecheck issue reports *only* those, nolintlint's own findings
        // included (they are born in `filter_issues`, so that is not reached).
        //
        // And no filter up to `Diff` drops a typecheck issue: `filterIssues` and
        // `filterIssuesErr`, which `Cgo`, `ExclusionPaths`, the generated-file
        // filter, `ExclusionRules` and `NolintFilter` all go through, keep it
        // without asking ("users expect to see why the project isn't
        // compiling"). `Diff` has the same exemption of its own. So once there
        // is one, there is nothing left for those filters to do; the caps,
        // `uniq-by-line` and severity below do apply.
        if issues.iter().any(|i| i.from_linter == "typecheck") {
            crate::typecheck::keep_only_typecheck(&mut issues);
        } else {
            self.apply_exclusions(&mut issues, packages);
        }

        // Diff processor: keep only issues in the new/changed region.
        // Runs after excludes/nolint and before max-* (golangci Diff order).
        // Upstream runs no processor when no linter reported anything. An
        // issue that is here without one before is nolintlint's, a linter there.
        let had_issues = had_issues || !issues.is_empty();
        if let Some(spec) = self.diff_spec.as_ref().filter(|_| had_issues) {
            match build_diff_state(spec) {
                Ok(state) => {
                    // `WorkingDirectoryRelativePath`, from `fsutils.Getwd`: the
                    // physical directory (see `shortener_wd`).
                    let wd = std::env::current_dir().ok();
                    issues.retain_mut(|issue| {
                        let path = wd.as_deref().and_then(|wd| {
                            rel_from_base(wd, &absolutize(&normalize_slashes(&issue.filename))?)
                        });
                        state.keep(issue, path.as_deref())
                    });
                }
                Err(e) => eprintln!(
                    "level=warning msg={}",
                    guff_gostd::strconv::quote(&format!(
                        "[runner] Can't process results by diff processor: {e}"
                    ))
                ),
            }
        }

        // The Fixer sits here, between `Diff` and `UniqByLine`
        // (golangci `pkg/lint/runner.go:107..113`). Everything below this line
        // therefore sees only what no fix consumed — dedup and the caps count
        // the *unfixed* remainder, as upstream's do.
        let mut fixes_applied = 0;
        let fixing = fixer.is_some();
        if let Some(ctx) = fixer {
            match crate::fix::apply_fixes(&issues, ctx.formatter) {
                Ok((remaining, n)) => {
                    issues = remaining;
                    fixes_applied = n;
                }
                Err(e) => eprintln!("guff: --fix failed: {e}"),
            }
        }

        if self.uniq_by_line {
            // golangci's `UniqByLine` counts per (file, line) only — not per
            // linter, and not per column. One line yields at most one issue in
            // the whole run, and the survivor is whichever arrived first (see
            // the sort at the top of `apply`). Keying on the linter as well used
            // to let, say, errcheck and staticcheck's SA4017 both report the
            // same ignored call.
            //
            // One key per file, whichever separator names it: nolintlint's
            // issues use `/` and every other linter's the native one, which
            // differ on Windows.
            let mut seen = std::collections::HashSet::new();
            issues.retain(|issue| {
                seen.insert((normalize_slashes(&issue.filename).into_owned(), issue.line))
            });
        }

        // `MaxPerFileFromLinter`: a formatter reports every change of a file
        // and one is kept. After `UniqByLine`, so a later change still takes
        // its line from the linters that sort behind the formatter, even though
        // it is dropped here. Upstream does not limit a `--fix` run.
        if !fixing {
            let mut seen: HashSet<(String, String)> = HashSet::new();
            issues.retain(|issue| {
                !guff_fmt::is_formatter(&issue.from_linter)
                    || seen.insert((issue.filename.clone(), issue.from_linter.clone()))
            });
        }

        // Order matters when both limits are set, and it is `MaxSameIssues`
        // then `MaxFromLinter` (golangci `Runner.Processors`). The per-linter
        // counter only ever sees what survived the per-text cut, so a linter
        // that reported the same text N times spends one slot on it, not N.
        // Reversed — as this was — `max-issues-per-linter: 3` with
        // `max-same-issues: 1` fills the linter's budget with three copies of
        // one text and then drops two of them, losing the findings that would
        // have come after.
        if self.max_same_issues > 0 {
            let mut counts: HashMap<String, i32> = HashMap::new();
            issues.retain(|issue| {
                let n = counts.entry(issue.text.clone()).or_insert(0);
                *n += 1;
                *n <= self.max_same_issues
            });
        }
        if self.max_issues_per_linter > 0 {
            let mut counts: HashMap<String, i32> = HashMap::new();
            issues.retain(|issue| {
                let n = counts.entry(issue.from_linter.clone()).or_insert(0);
                *n += 1;
                *n <= self.max_issues_per_linter
            });
        }

        // `PathShortener`, between `SourceCode` and `Severity`: the working
        // directory is cut out of every issue's *text*, so a severity rule
        // matching on text sees the short form.
        if let Some(wd) = shortener_wd() {
            for issue in &mut issues {
                shorten_paths_in_text(&mut issue.text, &wd);
            }
        }

        for issue in &mut issues {
            self.assign_severity(issue);
        }

        // Source lines are only needed for printing / JSON SourceLines — load
        // after filtering so we don't read ~10k files that exclude-rules drop.
        preload_source_files(
            issues
                .iter()
                .filter(|i| i.source_lines.is_none() && i.line > 0)
                .map(|i| i.filename.as_str()),
        );
        for issue in &mut issues {
            if issue.source_lines.is_none() {
                issue.source_lines = read_source_lines(&issue.filename, issue.get_line_range());
            }
        }

        (issues, fixes_applied)
    }

    /// The processors that drop findings before `Diff`: cgo, exclusions,
    /// `//nolint` and generated files. Not for a run with a typecheck issue
    /// (see [`Self::apply_with_fixer`]).
    fn apply_exclusions(&self, issues: &mut Vec<Issue>, packages: &[Arc<Package>]) {
        // golangci Cgo processor: drop issues under GOCACHE / _cgo_gotypes.go.
        let go_cache = self.go_cache_dir.as_deref();
        issues.retain(|issue| {
            !is_under_go_cache(Path::new(&issue.filename), go_cache)
        });

        issues.retain(|issue| !self.is_excluded_by_path(issue));
        issues.retain(|issue| {
            !self
                .exclude_text_res
                .iter()
                .any(|re| re.is_match(&issue.text))
        });

        // Every exclusion runs *before* the nolint processor upstream —
        // `exclude` (the presets and `exclude` patterns) and `exclude_rules`
        // both sit ahead of it in `Runner.Run`'s processor list — so a finding
        // an exclusion removes never reaches a `//nolint` directive, and the
        // directive is left unused.
        //
        // This used to mark matches *first*, with a comment claiming that a
        // directive covering a preset-excluded finding still counts as used.
        // It does not, measured both ways: with `exclusions.rules` matching
        // `source: Rollback` (syncthing, five directives) and with the
        // `std-error-handling` preset's EXC0001 covering `defer f.Close()`,
        // upstream reports `directive … is unused` and guff said nothing.
        if self.nolintlint.is_some() && !packages.is_empty() {
            self.drop_excluded_by_rules(issues);
            let mut idx =
                NolintIndex::from_packages_for_issues(
                packages,
                &self.packages_not_known_to_parse,
                &self.packages_cached_ill_typed,
                &self.files_without_nolint,
                issues,
                self.nolintlint.as_ref(),
            );
            idx.set_enabled_linters(self.enabled_linters.iter().cloned());
            idx.mark_matches(issues);
            let report_unused = self
                .nolintlint
                .as_ref()
                .is_some_and(|s| s.report_unused);
            *issues = idx.filter_issues(std::mem::take(issues), report_unused);

            // `filter_issues` is where nolintlint's own findings are born, and
            // that is *after* the three exclusion filters above already ran —
            // so until now nothing could exclude them. Upstream has no such
            // hole: nolintlint is an ordinary linter there, its issues exist
            // before any processor runs, and `ExclusionPaths` / exclude-text /
            // `ExclusionRules` all see them. Re-run the three; they are
            // idempotent for the issues that already passed.
            //
            // Measured on k9s, whose config excludes the path `internal/x`
            // (an unanchored regex, so it covers `internal/xray/`): upstream
            // drops the nolintlint finding on `internal/xray/section.go:64`
            // along with every other finding in that tree, and guff kept it.
            issues.retain(|issue| !self.is_excluded_by_path(issue));
            issues.retain(|issue| {
                !self
                    .exclude_text_res
                    .iter()
                    .any(|re| re.is_match(&issue.text))
            });
            self.drop_excluded_by_rules(issues);
        } else {
            self.drop_excluded_by_rules(issues);
            if !packages.is_empty() {
                let mut idx = NolintIndex::from_packages_for_issues(
                    packages,
                    &self.packages_not_known_to_parse,
                    &self.packages_cached_ill_typed,
                    &self.files_without_nolint,
                    issues,
                    None,
                );
                idx.set_enabled_linters(self.enabled_linters.iter().cloned());
                *issues = idx.filter_issues(std::mem::take(issues), false);
            }
        }

        // Drop issues in generated files (linters.exclusions.generated).
        //
        // Upstream's `GeneratedFileFilter` fails on the first issue whose file
        // it cannot read — a `//line` name that is not a file — and the runner
        // then keeps that processor's *input*: no issue is filtered as
        // generated at all.
        if let Some(mode) = self.generated {
            if mode != guff_fmt::GeneratedMode::Disable {
                let checked = |issue: &&Issue| {
                    !(issue.filename.is_empty()
                        || Path::new(&issue.filename).file_name().is_some_and(|n| n == "go.mod"))
                };
                // Read the leading bytes of every file in parallel; they were
                // read one by one (cluster-api: 1.2ms serial, PERF V9-81).
                // Which file is reported unreadable is still decided in issue
                // order. This does not go through `source_cache`: `--fix`
                // rewrites files below, and the source lines printed after it
                // must be read from what the fixer left.
                let cache: HashMap<&str, Option<bool>> = {
                    use rayon::prelude::*;
                    let mut seen = HashSet::new();
                    let files: Vec<&str> = issues
                        .iter()
                        .filter(checked)
                        .map(|i| i.filename.as_str())
                        .filter(|f| seen.insert(*f))
                        .collect();
                    files
                        .into_par_iter()
                        .map(|f| (f, file_is_generated(f, mode)))
                        .collect()
                };
                let unreadable: Option<String> = issues
                    .iter()
                    .filter(checked)
                    .find(|i| cache.get(i.filename.as_str()).copied().flatten().is_none())
                    .map(|i| i.filename.clone());
                match unreadable {
                    Some(file) => eprintln!(
                        "level=warning msg=\"[runner] Can't process results by generated_file_filter processor: failed to get doc of file {file}\""
                    ),
                    None => {
                        let generated: HashSet<String> = cache
                            .into_iter()
                            .filter(|&(_, g)| g == Some(true))
                            .map(|(f, _)| f.to_string())
                            .collect();
                        issues.retain(|issue| !generated.contains(&issue.filename))
                    }
                }
            }
        }
    }

    /// `ExclusionRules`: drop every issue some `exclusions.rules` entry
    /// matches.
    ///
    /// The issues are independent of each other, so this runs in parallel,
    /// in two passes (PERF V9-81; serially it was 1.2ms on prometheus and
    /// 2.6ms on cluster-api, warm). The first finds, per issue, the first rule
    /// that matches it but for `source:` — the only condition that reads the
    /// file. No rule before that one can match. If that rule has `source:`,
    /// the serial loop would have read the file right there, so the second
    /// pass reads exactly those files up front, in parallel, and then
    /// finishes the walk from that rule on.
    ///
    /// Exactly those files and no others: a file read here lands in the
    /// `source_cache` the printed source lines come from, and those are read
    /// after `--fix` has rewritten the file.
    fn drop_excluded_by_rules(&self, issues: &mut Vec<Issue>) {
        use rayon::prelude::*;
        if self.exclude_rules.is_empty() || issues.is_empty() {
            return;
        }
        let rules = &self.exclude_rules;
        let base = self.path_base.as_deref();
        let first: Vec<Option<usize>> = issues
            .par_iter()
            .map(|issue| rules.iter().position(|r| r.matches_all_but_source(issue, base)))
            .collect();
        preload_source_files(
            issues
                .iter()
                .zip(&first)
                .filter(|(issue, k)| {
                    k.is_some_and(|k| rules[k].source.is_some())
                        && issue.source_line_at_pos().is_none()
                        && issue.line > 0
                })
                .map(|(issue, _)| issue.filename.as_str()),
        );
        let excluded: Vec<bool> = issues
            .par_iter()
            .zip(&first)
            .map(|(issue, k)| k.is_some_and(|k| rules[k..].iter().any(|r| r.matches(issue, base))))
            .collect();
        let mut excluded = excluded.into_iter();
        issues.retain(|_| !excluded.next().unwrap_or(false));
    }

    fn is_excluded_by_path(&self, issue: &Issue) -> bool {
        let path = path_for_match(&issue.filename, self.path_base.as_deref());
        let parent = dirname_slash(path.as_ref());

        for re in &self.exclude_dir_res {
            if re.is_match(parent) || re.is_match(path.as_ref()) {
                return true;
            }
        }
        for re in &self.exclude_file_res {
            if re.is_match(path.as_ref()) {
                return true;
            }
        }
        // paths-except: if configured, drop anything that does not match.
        if !self.paths_except_res.is_empty()
            && !self
                .paths_except_res
                .iter()
                .any(|re| re.is_match(path.as_ref()))
        {
            return true;
        }
        false
    }

    fn assign_severity(&self, issue: &mut Issue) {
        for (rule, sev) in &self.severity_rules {
            if rule.matches(issue, self.path_base.as_deref()) {
                if sev != "@linter" {
                    issue.severity = sev.clone();
                }
                return;
            }
        }
        if let Some(default) = &self.default_severity {
            if default != "@linter" {
                issue.severity = default.clone();
            }
        }
    }
}

impl CompiledRule {
    fn matches(&self, issue: &Issue, path_base: Option<&Path>) -> bool {
        if !self.matches_all_but_source(issue, path_base) {
            return false;
        }
        if let Some(re) = &self.source {
            // Prefer a pre-filled line; otherwise read just for this match so we
            // don't force a full-tree source preload when only a few rules use
            // `source:` (e.g. prometheus godot).
            let owned;
            let line = if let Some(l) = issue.source_line_at_pos() {
                l
            } else {
                owned = read_source_line(&issue.filename, issue.line).unwrap_or_default();
                owned.as_str()
            };
            if !re.is_match(line) {
                return false;
            }
        }
        true
    }

    /// Every condition of [`Self::matches`] but `source:` — the one that
    /// reads the file.
    fn matches_all_but_source(&self, issue: &Issue, path_base: Option<&Path>) -> bool {
        let empty = self.linters.is_empty()
            && self.path.is_none()
            && self.path_except.is_none()
            && self.text.is_none()
            && self.source.is_none();
        if empty {
            return false;
        }
        // Linters first: most rules are linter-scoped; avoid text/path regex
        // work on the other ~10k issues that will never match.
        //
        // The comparison is `slices.Contains(r.linters, issue.FromLinter)` —
        // verbatim, against the linter name only. It is deliberately not the
        // analyzer name: `//nolint:printf` and `linters: [printf]` both name
        // something golangci-lint has never heard of, and both do nothing,
        // however prominently `printf: ` is printed in the message. Matching
        // the analyzer too (and matching alias-normalized names) silently
        // removed findings upstream keeps.
        if !self.linters.is_empty() && !self.linters.iter().any(|l| l == &issue.from_linter) {
            return false;
        }
        if let Some(re) = &self.text {
            if !re.is_match(&issue.text) {
                return false;
            }
        }
        if self.path.is_some() || self.path_except.is_some() {
            let path = path_for_match(&issue.filename, path_base);
            if let Some(re) = &self.path {
                if !re.is_match(path.as_ref()) {
                    return false;
                }
            }
            if let Some(re) = &self.path_except {
                if re.is_match(path.as_ref()) {
                    return false;
                }
            }
        }
        true
    }
}

/// `formatters.exclusions.paths` as `goformat.RunnerOptions` compiles them:
/// a file is excluded when a pattern matches its path relative to `base`, in
/// the sense of [`path_for_match`]. `None` when there is no pattern.
pub(crate) fn formatter_path_exclusion(
    patterns: &[String],
    base: Option<PathBuf>,
) -> Option<guff_fmt::PathExclusion> {
    let mut res = Vec::new();
    for p in patterns {
        push_re(&mut res, p, "formatters.exclusions.paths");
    }
    if res.is_empty() {
        return None;
    }
    Some(guff_fmt::PathExclusion::new(move |path| {
        let path = path.to_string_lossy();
        let rel = path_for_match(&path, base.as_deref());
        res.iter().any(|re| re.is_match(&rel))
    }))
}

/// The error of the first pattern of a v2 `linters.exclusions.paths` or
/// `paths-except` that Go does not compile (`processors.NewExclusionPaths`).
pub(crate) fn exclusion_paths_error(exclusions: &LinterExclusions) -> Option<String> {
    exclusions.paths.iter().chain(&exclusions.paths_except).find_map(|p| {
        let err = go_regexp_error(p)?;
        Some(format!("can't compile regexp {}: {err}", guff_gostd::strconv::quote(p)))
    })
}

fn compile_rule(rule: &ExcludeRule, case_prefix: &str) -> Result<CompiledRule, String> {
    Ok(CompiledRule {
        linters: rule.linters.clone(),
        path: optional_re(rule.path.as_deref(), "")?,
        path_except: optional_re(rule.path_except.as_deref(), "")?,
        text: optional_re(rule.text.as_deref(), case_prefix)?,
        source: optional_re(rule.source.as_deref(), case_prefix)?,
    })
}

fn optional_re(pat: Option<&str>, prefix: &str) -> Result<Option<Regex>, String> {
    match pat {
        None | Some("") => Ok(None),
        Some(p) => {
            let full = format!("{prefix}{p}");
            cached_go_regex(&full)
                .map(Some)
                .map_err(|e| format!("invalid regex `{full}`: {e}"))
        }
    }
}

fn push_re(out: &mut Vec<Regex>, pat: &str, what: &str) {
    match cached_go_regex(pat) {
        Ok(re) => out.push(re),
        Err(e) => eprintln!("guff: invalid {what} regex `{pat}`: {e}"),
    }
}

/// Relativize `filename` against `base` for path-pattern matching.
///
/// golangci runs two processors in a row: `path_absoluter` resolves the file
/// against the working directory, then `path_relativity` sets
/// `RelativePath = filepath.Rel(basePath, file)`, and every `path` /
/// `path-except` regex is matched against *that* (`base_rule.go`). The base is
/// the config file's directory under the default `relative-path-mode: cfg`.
///
/// Matching the absolute path instead lets `.github` (regex `.` = any char) hit
/// `/github.com/` in the checkout path — a nats-server OSS hunt false negative
/// for every finding under a `github.com/...` tree.
///
/// `filepath.Rel` is the whole rule, `..` segments included. This used to walk
/// up to the nearest `go.mod` whenever `base` was not a prefix of the file, on
/// the grounds that a harness may copy the config elsewhere — but that is
/// exactly when the two tools part company. Measured on external-dns, whose
/// config excludes `gochecknoinits` at `^(internal/.*/init\.go|…)$`: with the
/// config at the repo root golangci-lint reports 1 issue in `./internal/...`,
/// with the same config one directory away it reports 2, because the path it
/// matches has become `../../../corpus/cache/external-dns/internal/…` and the
/// `^internal/` anchor no longer holds. A shared `-c ../shared/.golangci.yml`
/// gets the same treatment.
///
/// The answer has `/` on Windows too, which is why the patterns need none of
/// golangci's `NormalizePathInRegex`: it makes `/` in a pattern a backslash to
/// meet its native paths.
pub(crate) fn path_for_match<'a>(filename: &'a str, base: Option<&Path>) -> Cow<'a, str> {
    let norm = normalize_slashes(filename);
    let Some(base) = base else {
        return norm;
    };
    if let Some(rel) = strip_base_prefix(norm.as_ref(), base) {
        return Cow::Owned(rel);
    }
    // Both sides go through the working directory first. golangci resolves the
    // config path before taking its directory, so `-c .golangci.yml` has the
    // checkout as its base, not the empty path — miss that and every anchored
    // rule stops matching for a config named relatively.
    let base_norm = normalize_slashes(&base.to_string_lossy()).into_owned();
    let (Some(base_abs), Some(abs)) = (absolutize(&base_norm), absolutize(norm.as_ref())) else {
        return norm;
    };
    match rel_from_base(Path::new(&base_abs), &abs) {
        Some(rel) => Cow::Owned(rel),
        // `filepath.Rel` failing makes golangci drop the issue outright; guff
        // keeps it and matches the path it has. Unreachable while both sides
        // are absolute, which they are once `absolutize` has run.
        None => norm,
    }
}

/// Resolve a relative path against the working directory (golangci
/// `path_absoluter`). The cwd is read once — this runs per issue.
pub(crate) fn absolutize(norm: &str) -> Option<String> {
    if Path::new(norm).is_absolute() {
        return Some(norm.to_string());
    }
    static CWD: OnceLock<Option<String>> = OnceLock::new();
    let cwd = CWD
        .get_or_init(|| {
            // `filepath.Abs`: `os.Getwd`, the logical directory.
            guff_build::getwd()
                .ok()
                .map(|p| normalize_slashes(&p.to_string_lossy()).into_owned())
        })
        .as_deref()?;
    let cwd = cwd.trim_end_matches('/');
    if norm.is_empty() || norm == "." {
        return Some(cwd.to_string());
    }
    Some(format!("{cwd}/{norm}"))
}

/// Port of `filepath.Rel` for slash-separated paths.
///
/// Returns `None` where Go returns an error: one path relative and the other
/// absolute, or a base that cannot be escaped (`..` left in the base after the
/// common prefix).
fn rel_from_base(base: &Path, target: &str) -> Option<String> {
    let base_s = normalize_slashes(&base.to_string_lossy()).into_owned();
    let base_c = clean_slash(&base_s);
    let targ_c = clean_slash(target);
    if base_c == targ_c {
        return Some(".".to_string());
    }
    if base_c.starts_with('/') != targ_c.starts_with('/') {
        return None;
    }
    // `filepath.Rel` errors across Windows volumes (different drives, or a
    // drive vs a UNC share); without this check the segment walk below
    // happily emits `../../D:/x` for a `C:` base — a path that names
    // nothing, where Go keeps the absolute target.
    if volume_of(&base_c) != volume_of(&targ_c) {
        return None;
    }
    let split = |p: &str| -> Vec<String> {
        p.trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (b, t) = (split(&base_c), split(&targ_c));
    let mut i = 0;
    while i < b.len() && i < t.len() && seg_eq(&b[i], &t[i]) {
        i += 1;
    }
    if b[i..].iter().any(|s| s == "..") {
        return None;
    }
    let mut out: Vec<&str> = std::iter::repeat("..").take(b.len() - i).collect();
    out.extend(t[i..].iter().map(String::as_str));
    if out.is_empty() {
        return Some(".".to_string());
    }
    Some(out.join("/"))
}

/// The Windows volume of a slash-normalized path, lowercased for
/// comparison: `c:` for `C:/x`, `//server/share` for a UNC path, `None`
/// for anything else (POSIX absolute or relative paths).
fn volume_of(p: &str) -> Option<String> {
    let b = p.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return Some(p[..2].to_ascii_lowercase());
    }
    if let Some(rest) = p.strip_prefix("//") {
        let mut parts = rest.splitn(3, '/');
        if let (Some(server), Some(share)) = (parts.next(), parts.next()) {
            if !server.is_empty() && !share.is_empty() {
                return Some(format!(
                    "//{}/{}",
                    server.to_ascii_lowercase(),
                    share.to_ascii_lowercase()
                ));
            }
        }
    }
    None
}

/// Path segment equality: exact on POSIX, ASCII case-insensitive on
/// Windows, whose filesystem folds case (`C:\Repo` from the shell and
/// `c:\repo` from `go list` name the same directory).
fn seg_eq(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// `path.Clean` for slash-separated paths: collapse `//`, drop `.`, resolve
/// `..` where a real element precedes it.
pub(crate) fn clean_slash(p: &str) -> String {
    let rooted = p.starts_with('/');
    // Segments `..` may not pop: a Windows drive letter (`C:`) or the
    // server+share of a UNC path anchor the path the way the root does —
    // `filepath.Clean("C:/../x")` is `C:/x`, not `x`.
    let anchor_len = match volume_of(p) {
        Some(v) if v.starts_with("//") => 2,
        Some(_) => 1,
        None => 0,
    };
    let mut out: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if out.len() > anchor_len {
                    if let Some(last) = out.last() {
                        if *last != ".." {
                            out.pop();
                            continue;
                        }
                    }
                }
                if rooted || anchor_len > 0 {
                    continue;
                }
                out.push("..");
            }
            s => out.push(s),
        }
    }
    let joined = out.join("/");
    if p.starts_with("//") {
        // Keep the UNC marker: `//server/share/x`, not `/server/share/x`.
        format!("//{joined}")
    } else if rooted {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

fn strip_base_prefix(norm: &str, base: &Path) -> Option<String> {
    let base_s = normalize_slashes(&base.to_string_lossy()).into_owned();
    let base_slash = base_s.trim_end_matches('/');
    if base_slash.is_empty() {
        return None;
    }
    let prefix = format!("{base_slash}/");
    // Windows paths compare case-insensitively (see `seg_eq`): the base
    // may come from the shell's spelling while `norm` carries `go list`'s.
    let prefix_match = if cfg!(windows) {
        norm.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(&prefix))
    } else {
        norm.starts_with(&prefix)
    };
    if prefix_match {
        return Some(norm[prefix.len()..].to_string());
    }
    let same = if cfg!(windows) {
        norm.eq_ignore_ascii_case(base_slash)
    } else {
        norm == base_slash
    };
    if same {
        return Some(String::new());
    }
    None
}

/// Normalize `\` → `/` without allocating when the path already uses `/`.
fn normalize_slashes(path: &str) -> Cow<'_, str> {
    if path.as_bytes().contains(&b'\\') {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    }
}

/// Parent directory of a slash-normalized path (no allocation).
fn dirname_slash(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) => "/",
        Some(i) => &path[..i],
        None => "",
    }
}

/// Line `line` (1-based) of `filename` as `str::lines` splits it, or `None`
/// when the file cannot be read as UTF-8 or has no such line.
///
/// Files are read once and kept whole; each call slices the one line it
/// needs. Splitting every file into a `Vec<String>` cost ~70k allocations for
/// 56 printed issues on prometheus (3.4ms serial, PERF V9-78).
fn read_source_line(filename: &str, line: i64) -> Option<String> {
    if filename.is_empty() || line <= 0 {
        return None;
    }
    let idx = (line as usize).checked_sub(1)?;
    let cache = source_cache();
    let mut guard = cache.lock().ok()?;
    if !guard.contains_key(filename) {
        let text = read_source_text(filename);
        guard.insert(filename.to_string(), text);
    }
    guard.get(filename)?.as_ref()?.line(idx).map(str::to_string)
}

/// `SourceCode.transform`: lines `range.from..=range.to` of `filename`, or
/// `None` as soon as one of them cannot be read (upstream logs a warning and
/// keeps the issue without `SourceLines`).
fn read_source_lines(filename: &str, range: guff_analysis::LineRange) -> Option<Vec<String>> {
    if filename.is_empty() || range.from <= 0 {
        return None;
    }
    // An empty range (`To < From`) reads nothing: upstream's loop does not
    // run and `SourceLines` stays nil.
    if range.to < range.from {
        return None;
    }
    let cache = source_cache();
    let mut guard = cache.lock().ok()?;
    if !guard.contains_key(filename) {
        let text = read_source_text(filename);
        guard.insert(filename.to_string(), text);
    }
    let text = guard.get(filename)?.as_ref()?;
    (range.from..=range.to)
        .map(|line| text.line(line as usize - 1).map(str::to_string))
        .collect()
}

/// A whole source file and where each of its lines starts, so that a line is
/// sliced out in O(1). Walking the newlines up to the line on every call cost
/// ~4.6µs an issue on cluster-api's test files (650 printed issues, 3ms
/// serial, PERF V9-81).
struct SourceText {
    text: String,
    /// Byte offset of every line [`nth_line`] would return, in order.
    starts: Vec<usize>,
}

impl SourceText {
    fn new(text: String) -> Self {
        let bytes = text.as_bytes();
        let mut starts = Vec::new();
        if !bytes.is_empty() {
            starts.push(0);
            starts.extend(
                memchr::memchr_iter(b'\n', bytes)
                    .map(|i| i + 1)
                    .filter(|&s| s < bytes.len()),
            );
        }
        SourceText { text, starts }
    }

    /// `self.text.lines().nth(idx)`, the same as [`nth_line`].
    fn line(&self, idx: usize) -> Option<&str> {
        let start = *self.starts.get(idx)?;
        // The next line starts right after this one's `\n`; the last line
        // runs to the end of the text, with or without a final `\n`. Only a
        // `\r` right before a `\n` is part of the line ending: a last line
        // with no `\n` keeps its trailing `\r`, as in `str::lines`.
        let end = match self.starts.get(idx + 1) {
            Some(&next) => next - 1,
            None => match memchr::memchr(b'\n', &self.text.as_bytes()[start..]) {
                Some(n) => start + n,
                None => return Some(&self.text[start..]),
            },
        };
        let l = &self.text[start..end];
        Some(l.strip_suffix('\r').unwrap_or(l))
    }
}

/// The whole-file cache behind [`read_source_line`]. `None` records a file
/// that could not be read (missing, or not UTF-8), which has no lines.
fn source_cache() -> &'static std::sync::Mutex<HashMap<String, Option<SourceText>>> {
    static CACHE: OnceLock<std::sync::Mutex<HashMap<String, Option<SourceText>>>> = OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

/// Forget every file [`read_source_line`] has read. A `guff run --watch`
/// process prints issues once a pass, and the files change between passes:
/// lines kept from an earlier pass would print an old line, or one that has
/// since moved, under an issue found on the new bytes. Everything is dropped
/// rather than the changed paths alone, since the watcher names files by
/// their real path and the cache by the issue's filename.
pub(crate) fn clear_source_cache() {
    if let Ok(mut guard) = source_cache().lock() {
        guard.clear();
    }
}

/// Serializes the tests that look into [`source_cache`] against the one that
/// clears it; reads alone refill whatever a clear drops.
#[cfg(test)]
static SOURCE_CACHE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn read_source_text(filename: &str) -> Option<SourceText> {
    std::fs::read_to_string(filename).ok().map(SourceText::new)
}

/// Fill [`source_cache`] for every file in `filenames` not in it yet, reading
/// them in parallel. Only the order of insertion differs from reading them
/// lazily one by one, and the map has no order.
fn preload_source_files<'a>(filenames: impl Iterator<Item = &'a str>) {
    use rayon::prelude::*;
    let cache = source_cache();
    let missing: Vec<&str> = {
        let Ok(guard) = cache.lock() else { return };
        let mut seen = std::collections::HashSet::new();
        filenames
            .filter(|f| !f.is_empty() && !guard.contains_key(*f) && seen.insert(*f))
            .collect()
    };
    if missing.is_empty() {
        return;
    }
    let read: Vec<(&str, Option<SourceText>)> = missing
        .into_par_iter()
        .map(|f| (f, read_source_text(f)))
        .collect();
    if let Ok(mut guard) = cache.lock() {
        for (f, text) in read {
            guard.entry(f.to_string()).or_insert(text);
        }
    }
}

#[cfg(test)]
/// `text.lines().nth(idx)` without walking the lines before it one by one:
/// lines end at `\n`, a `\r` right before that `\n` is dropped, and the empty
/// remainder after a final `\n` is not a line.
fn nth_line(text: &str, idx: usize) -> Option<&str> {
    let bytes = text.as_bytes();
    let mut start = 0usize;
    if idx > 0 {
        let mut it = memchr::memchr_iter(b'\n', bytes);
        start = it.nth(idx - 1)? + 1;
    }
    if start >= bytes.len() {
        return None;
    }
    match memchr::memchr(b'\n', &bytes[start..]) {
        Some(n) => {
            let l = &text[start..start + n];
            Some(l.strip_suffix('\r').unwrap_or(l))
        }
        None => Some(&text[start..]),
    }
}

/// Leading-bytes generated-file check (avoids reading multi-MB sources fully).
/// `None` when the file cannot be opened.
fn file_is_generated(path: &str, mode: guff_fmt::GeneratedMode) -> Option<bool> {
    const PREFIX: u64 = 16 * 1024;
    let mut f = std::fs::File::open(path).ok()?;
    use std::io::Read;
    let mut buf = vec![0u8; PREFIX as usize];
    let n = f.read(&mut buf).unwrap_or(0);
    buf.truncate(n);
    Some(guff_fmt::is_generated(&buf, mode))
}

/// Build an [`Issue`] from a cached diagnostic's already-resolved position
/// (filename/line/column stored in the issues cache), without a `FileSet`.
/// The lazy warm path uses this so cache hits never need parsing/type-checking.
#[allow(clippy::too_many_arguments)]
pub fn issue_from_cached(
    analyzer: &str,
    filename: &str,
    line: i64,
    column: i64,
    message: &str,
    category: &str,
    url: &str,
    severity: &str,
) -> Issue {
    // Defer source_line to IssueFilter::apply (after exclude pipeline).
    let from_linter = linter_name_for_analyzer(analyzer).to_string();
    let text = format_issue_text(&from_linter, analyzer, category, message);
    Issue {
        from_linter,
        analyzer: analyzer.to_string(),
        text,
        severity: severity.to_string(),
        filename: filename.to_string(),
        line,
        column,
        source_lines: None,
        line_range: None,
        hunk_pos: 0,
        fixes: Vec::new(),
        diagnostic: Diagnostic {
            message: message.to_string(),
            category: category.to_string(),
            url: url.to_string(),
            severity: severity.to_string(),
            ..Diagnostic::default()
        },
    }
}

/// The issues [`IssueFilter::collect_issues`] builds from one diagnostic,
/// rebuilt from its cache entry: the issue with its fixes, then one
/// `(related information)` issue per related entry. golangci caches issues
/// after `buildIssues`, so both survive a warm run there.
pub fn issues_from_cached_diagnostic(d: guff_runner::CachedDiagnostic, out: &mut Vec<Issue>) {
    let mut issue = issue_from_cached(
        &d.analyzer,
        &d.filename,
        d.line,
        d.column,
        &d.message,
        &d.category,
        &d.url,
        &d.severity,
    );
    issue.fixes = d.fixes;
    issue.line_range = d.line_range.map(|(from, to)| guff_analysis::LineRange { from, to });
    let primary = issue.clone();
    out.push(issue);
    for info in d.related {
        // Same rule as `collect_issues`: a related node in another file is
        // reported at the primary's position.
        let (filename, line, column) = if info.filename == primary.filename {
            (info.filename, info.line, info.column)
        } else {
            (primary.filename.clone(), primary.line, primary.column)
        };
        out.push(Issue {
            from_linter: primary.from_linter.clone(),
            analyzer: primary.analyzer.clone(),
            text: format!("{}(related information): {}", primary.analyzer, info.message),
            severity: primary.severity.clone(),
            filename,
            line,
            column,
            source_lines: None,
            line_range: None,
            hunk_pos: 0,
            fixes: Vec::new(),
            diagnostic: Diagnostic {
                message: info.message,
                ..primary.diagnostic.clone()
            },
        });
    }
}

/// golangci-style Text: prefix with pass/check name when it differs from the linter.
fn format_issue_text(from_linter: &str, analyzer: &str, category: &str, message: &str) -> String {
    let pass_name = if !category.is_empty() {
        category
    } else {
        analyzer
    };
    if pass_name != from_linter {
        format!("{pass_name}: {message}")
    } else {
        message.to_string()
    }
}

/// Convenience: build issues from diagnostics and apply `filter`.
pub fn process_diagnostics(
    fset: &FileSet,
    diagnostics: &[(String, Diagnostic)],
    filter: &IssueFilter,
    packages: &[Arc<Package>],
) -> Vec<Issue> {
    filter.apply(IssueFilter::collect_issues(fset, diagnostics), packages)
}

/// `fsutils.Getwd` for `PathShortener`: the working directory with symlinks
/// evaluated. Under a symlinked directory (macOS `/tmp`) a path `go list`
/// printed through the symlink does not start with it and stays absolute,
/// exactly as upstream leaves it.
fn shortener_wd() -> Option<String> {
    let wd = std::env::current_dir().ok()?;
    let wd = std::fs::canonicalize(&wd).unwrap_or(wd);
    Some(without_verbatim_prefix(wd.to_str()?).to_string())
}

/// `C:\m` for the `\\?\C:\m` that `canonicalize` returns on Windows: no path in a
/// message has the prefix, nor has what Go's `EvalSymlinks` returns.
fn without_verbatim_prefix(path: &str) -> &str {
    match path.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest,
        _ => path,
    }
}

/// `PathShortener.Process`: `wd + "/"` and then `wd` itself, every occurrence.
/// A linter's message rarely names a file; go/types' `could not import`
/// through a non-root dependency does (`typecheck::issues_from_import_failures`).
fn shorten_paths_in_text(text: &mut String, wd: &str) {
    if wd.is_empty() || !text.contains(wd) {
        return;
    }
    *text = text.replace(&format!("{wd}/"), "").replace(wd, "");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`nth_line`] against what [`read_source_line`] used to do: split the
    /// whole file with `str::lines` and index.
    #[test]
    fn nth_line_matches_str_lines() {
        let texts = [
            "",
            "\n",
            "\n\n",
            "a",
            "a\n",
            "a\nb",
            "a\nb\n",
            "a\r\nb\r\n",
            "a\r\nb\r",
            "a\rb\nc",
            "\r\n\r\n",
            "\r",
            "x\n\ny\n\n\nz",
            "é\r\n日本\n\r\r\nend",
            "a\r",
            "a\nb\r",
            "\n\r",
            "a\n\n",
        ];
        for text in texts {
            let reference: Vec<&str> = text.lines().collect();
            let indexed = SourceText::new(text.to_string());
            for idx in 0..reference.len() + 3 {
                assert_eq!(nth_line(text, idx), reference.get(idx).copied(), "{text:?} line {idx}");
                assert_eq!(indexed.line(idx), reference.get(idx).copied(), "indexed {text:?} line {idx}");
            }
        }
    }

    /// `guff run --watch` clears the cache between passes; after that a
    /// file is read again, so an edit that moved, changed or removed a line,
    /// or removed the file, shows in the next pass.
    #[test]
    fn clear_source_cache_rereads_edited_files() {
        let _serial = SOURCE_CACHE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "guff-srcclear-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let moved = dir.join("moved.go");
        std::fs::write(&moved, "package p\n\nfunc f() {\n\tx := 1\n}\n").unwrap();
        let shrunk = dir.join("shrunk.go");
        std::fs::write(&shrunk, "package p\n\nvar a = 1\nvar b = 2\n").unwrap();
        let removed = dir.join("removed.go");
        std::fs::write(&removed, "package p\n").unwrap();
        let appeared = dir.join("appeared.go");
        let _ = std::fs::remove_file(&appeared);
        let [moved_s, shrunk_s, removed_s, appeared_s] =
            [&moved, &shrunk, &removed, &appeared].map(|p| p.to_str().unwrap().to_string());

        assert_eq!(read_source_line(&moved_s, 4).as_deref(), Some("\tx := 1"));
        assert_eq!(read_source_line(&shrunk_s, 4).as_deref(), Some("var b = 2"));
        assert_eq!(read_source_line(&removed_s, 1).as_deref(), Some("package p"));
        assert_eq!(read_source_line(&appeared_s, 1), None);

        std::fs::write(&moved, "package p\n\n// doc\n// more\nfunc f() {\n\tx := 1\n}\n").unwrap();
        std::fs::write(&shrunk, "package p\n\nvar a = 1\n").unwrap();
        std::fs::remove_file(&removed).unwrap();
        std::fs::write(&appeared, "package p\n").unwrap();

        // Without a clear the first read is what the next pass would print.
        assert_eq!(read_source_line(&moved_s, 6), None);
        assert_eq!(read_source_line(&moved_s, 4).as_deref(), Some("\tx := 1"));

        clear_source_cache();
        assert_eq!(read_source_line(&moved_s, 6).as_deref(), Some("\tx := 1"));
        assert_eq!(read_source_line(&moved_s, 4).as_deref(), Some("// more"));
        assert_eq!(read_source_line(&shrunk_s, 4), None);
        assert_eq!(read_source_line(&shrunk_s, 3).as_deref(), Some("var a = 1"));
        assert_eq!(read_source_line(&removed_s, 1), None);
        assert_eq!(read_source_line(&appeared_s, 1).as_deref(), Some("package p"));
    }

    #[test]
    fn read_source_lines_reads_the_whole_range_or_nothing() {
        let dir = std::env::temp_dir().join(format!(
            "guff-srclines-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let crlf = dir.join("crlf.go");
        std::fs::write(&crlf, "package p\r\n\r\nfunc f() {\r\n}\r\n").unwrap();
        let crlf = crlf.to_str().unwrap();
        let r = |from, to| guff_analysis::LineRange { from, to };
        assert_eq!(
            read_source_lines(crlf, r(3, 4)),
            Some(vec!["func f() {".to_string(), "}".to_string()])
        );
        assert_eq!(read_source_lines(crlf, r(1, 1)), Some(vec!["package p".to_string()]));
        // `SourceCode.transform` keeps the issue without lines as soon as one
        // line of the range is missing.
        assert_eq!(read_source_lines(crlf, r(3, 9)), None);
        assert_eq!(read_source_lines(crlf, r(0, 1)), None);
        assert_eq!(read_source_lines(crlf, r(4, 3)), None);
    }

    #[test]
    fn get_line_range_falls_back_to_the_issue_line() {
        let mut issue = issue("revive", "a.go", "t");
        issue.line = 7;
        let r = |from, to| guff_analysis::LineRange { from, to };
        assert_eq!(issue.get_line_range(), r(7, 7));
        issue.line_range = Some(r(0, 9));
        assert_eq!(issue.get_line_range(), r(7, 7));
        issue.line_range = Some(r(7, 9));
        assert_eq!(issue.get_line_range(), r(7, 9));
        issue.source_lines = Some(vec!["a".into(), "b".into(), "c".into()]);
        assert_eq!(issue.source_line_at_pos(), Some("a"));
        // gosec's range can start on another line than `Pos` (a `//line`
        // file): the line at `Pos` is then not the first of them.
        issue.line_range = Some(r(5, 7));
        assert_eq!(issue.source_line_at_pos(), None);
    }

    #[test]
    fn read_source_line_reads_files_like_str_lines() {
        let dir = std::env::temp_dir().join(format!(
            "guff-srcline-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let crlf = dir.join("crlf.go");
        std::fs::write(&crlf, "package p\r\n\r\n// x\r\nvar v = 1").unwrap();
        let bad = dir.join("latin1.go");
        std::fs::write(&bad, b"package p\n// \xff\n").unwrap();
        let crlf = crlf.to_str().unwrap();
        let bad = bad.to_str().unwrap();
        let gone = dir.join("missing.go");
        let gone = gone.to_str().unwrap();

        preload_source_files([crlf, bad, gone, crlf, ""].into_iter());
        assert_eq!(read_source_line(crlf, 1).as_deref(), Some("package p"));
        assert_eq!(read_source_line(crlf, 2).as_deref(), Some(""));
        assert_eq!(read_source_line(crlf, 4).as_deref(), Some("var v = 1"));
        assert_eq!(read_source_line(crlf, 5), None);
        assert_eq!(read_source_line(crlf, 0), None);
        assert_eq!(read_source_line(crlf, -1), None);
        // Not UTF-8: `read_to_string` fails, so no line at all — not even
        // the valid first one.
        assert_eq!(read_source_line(bad, 1), None);
        assert_eq!(read_source_line(gone, 1), None);
        assert_eq!(read_source_line("", 1), None);
    }

    #[test]
    fn path_shortener_cuts_the_working_directory_out_of_the_text() {
        let mut text = "could not import x/b (/w/m/b/b.go:3:8: could not import x/a (/w/m/a.go:1:1: e))".to_string();
        shorten_paths_in_text(&mut text, "/w/m");
        assert_eq!(text, "could not import x/b (b/b.go:3:8: could not import x/a (a.go:1:1: e))");
        // `wd` without the slash goes too, and a path elsewhere stays.
        let mut text = "in /w/m and /w/mm/x.go and /tmp/x.go".to_string();
        shorten_paths_in_text(&mut text, "/w/m");
        assert_eq!(text, "in  and m/x.go and /tmp/x.go");
    }

    #[test]
    fn path_shortener_knows_a_windows_directory_without_its_verbatim_prefix() {
        assert_eq!(without_verbatim_prefix(r"\\?\C:\m\a"), r"C:\m\a");
        assert_eq!(without_verbatim_prefix(r"\\?\UNC\host\share"), r"\\?\UNC\host\share");
        assert_eq!(without_verbatim_prefix("/w/m"), "/w/m");
        // Upstream cuts `wd + "/"`, which is not there, and then `wd`.
        let mut text = r"at C:\m\a\a.go:3:7".to_string();
        shorten_paths_in_text(&mut text, without_verbatim_prefix(r"\\?\C:\m\a"));
        assert_eq!(text, r"at \a.go:3:7");
    }

    /// Like [`issue`], but on an explicit line. `uniq-by-line` keys on
    /// (file, line) alone, so a test that wants two issues to survive in the
    /// same file has to put them on different lines.
    fn issue_at(linter: &str, file: &str, line: i64, text: &str) -> Issue {
        Issue {
            line,
            ..issue(linter, file, text)
        }
    }

    fn issue(linter: &str, file: &str, text: &str) -> Issue {
        Issue {
            from_linter: linter.into(),
            analyzer: linter.into(),
            text: text.into(),
            severity: String::new(),
            filename: file.into(),
            line: 1,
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
    fn exclude_rules_by_path_and_linter() {
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            exclude_rules: vec![ExcludeRule {
                linters: vec!["errcheck".into()],
                path: Some(r"bad\.go".into()),
                ..ExcludeRule::default()
            }],
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default());
        let kept = filter.apply(
            vec![
                issue("errcheck", "/tmp/pkg/bad.go", "unchecked error"),
                issue("errcheck", "/tmp/pkg/ok.go", "unchecked error"),
                issue("govet", "/tmp/pkg/bad.go", "something"),
            ],
            &[],
        );
        assert_eq!(kept.len(), 2);
        assert!(kept.iter().any(|i| i.filename.ends_with("ok.go")));
        assert!(kept.iter().any(|i| i.from_linter == "govet"));
    }

    /// `drop_excluded_by_rules` reads a file for `source:` only where the
    /// serial `any` over the rules would have: at the first rule matching an
    /// issue but for `source:`. A file read lands in `source_cache`, and the
    /// lines printed after `--fix` come from it, so reading more would show
    /// lines from before the fix.
    #[test]
    fn exclusion_rules_read_only_the_files_a_source_condition_reaches() {
        let _serial = SOURCE_CACHE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "guff-rulesrc-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |name: &str| {
            let p = dir.join(name);
            std::fs::write(&p, "package p\n// === banner\nvar v = 1\n").unwrap();
            p.to_str().unwrap().to_string()
        };
        // An earlier rule without `source:` excludes it outright.
        let by_path = path("by_path.go");
        // No rule names its linter.
        let other_linter = path("other_linter.go");
        // Reaches the `source:` rule: matched and dropped.
        let banner = path("banner.go");
        // Reaches the `source:` rule, which does not match; kept.
        let plain = path("plain.go");
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            exclude_rules: vec![
                ExcludeRule {
                    path: Some(r"by_path\.go".into()),
                    ..ExcludeRule::default()
                },
                ExcludeRule {
                    linters: vec!["godot".into()],
                    source: Some("^// ===".into()),
                    ..ExcludeRule::default()
                },
            ],
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default());
        let mut issues = vec![
            issue_at("godot", &by_path, 2, "x"),
            issue_at("govet", &other_linter, 2, "x"),
            issue_at("godot", &banner, 2, "x"),
            issue_at("godot", &plain, 3, "x"),
        ];
        filter.drop_excluded_by_rules(&mut issues);
        let kept: Vec<&str> = issues.iter().map(|i| i.filename.as_str()).collect();
        assert_eq!(kept, [other_linter.as_str(), plain.as_str()]);
        let cache = source_cache().lock().unwrap();
        assert!(!cache.contains_key(&by_path));
        assert!(!cache.contains_key(&other_linter));
        assert!(cache.contains_key(&banner));
        assert!(cache.contains_key(&plain));
    }

    #[test]
    fn exclude_rule_path_keeps_a_redundant_slash_escape() {
        // k6 writes its exclusion paths as `js\/modules\/k6\/browser\/.*\.go`.
        // Go's regexp reads `\/` as `/`, and upstream's `NormalizePathInRegex`
        // is the identity function on unix. guff rewrote every `/` into
        // `[/\\]`, including the one inside `\/`, which produced `js\[/\\]…` —
        // a regex that matches nothing, so the rule silently stopped
        // excluding. It was worth 596 of k6's 703 guff-only findings across
        // four rules and four linters.
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            exclude_rules: vec![ExcludeRule {
                linters: vec!["revive".into()],
                path: Some(r"js\/modules\/k6\/browser\/.*\.go".into()),
                ..ExcludeRule::default()
            }],
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default())
            .with_path_base(PathBuf::from("/tmp/k6"));
        let kept = filter.apply(
            vec![
                issue("revive", "/tmp/k6/internal/js/modules/k6/browser/a.go", "exported"),
                issue("revive", "/tmp/k6/internal/js/modules/k6/http/a.go", "exported"),
                issue("govet", "/tmp/k6/internal/js/modules/k6/browser/a.go", "something"),
            ],
            &[],
        );
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert!(kept.iter().any(|i| i.filename.ends_with("k6/http/a.go")));
        assert!(kept.iter().any(|i| i.from_linter == "govet"));
    }

    #[test]
    fn a_slash_in_a_path_pattern_is_the_separator_on_every_platform() {
        for (pat, path) in [
            (r"^js\/modules\/k6\/browser\/.*\.go$", "js/modules/k6/browser/a.go"),
            (r"^(internal/.*/init\.go)$", "internal/a/b/init.go"),
            (r"^internal/[^/]+/gen\.go$", "internal/a/gen.go"),
        ] {
            let mut res = Vec::new();
            push_re(&mut res, pat, "paths");
            assert!(res[0].is_match(&path_for_match(path, None)), "{pat}");
            let windows = path.replace('/', r"\");
            assert!(res[0].is_match(&path_for_match(&windows, None)), "{pat}");
            assert!(!res[0].is_match("internal/a/b/gen.go"), "{pat}");
        }
    }

    #[test]
    fn exclude_text_pattern() {
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            exclude: vec!["hidden".into()],
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default());
        let kept = filter.apply(
            vec![
                issue("errcheck", "a.go", "this is hidden"),
                issue("errcheck", "a.go", "visible"),
            ],
            &[],
        );
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text, "visible");
    }

    #[test]
    fn max_issues_per_linter() {
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 1,
            max_same_issues: 0,
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default());
        let kept = filter.apply(
            vec![
                issue_at("errcheck", "a.go", 1, "one"),
                issue_at("errcheck", "a.go", 2, "two"),
                issue_at("govet", "a.go", 3, "three"),
            ],
            &[],
        );
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].text, "one");
        assert_eq!(kept[1].from_linter, "govet");
    }

    #[test]
    fn max_same_issues_runs_before_max_issues_per_linter() {
        // golangci `Runner.Processors` is MaxSameIssues then MaxFromLinter, so
        // the per-linter budget is spent on what survived the per-text cut.
        // Reversed, the three copies of "dup" fill errcheck's budget of 3 and
        // the per-text cut then leaves one of them — losing "tail" outright.
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 3,
            max_same_issues: 1,
            uniq_by_line: Some(false),
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default());
        let kept = filter.apply(
            vec![
                issue_at("errcheck", "a.go", 1, "dup"),
                issue_at("errcheck", "a.go", 2, "dup"),
                issue_at("errcheck", "a.go", 3, "dup"),
                issue_at("errcheck", "a.go", 4, "tail"),
            ],
            &[],
        );
        let texts: Vec<&str> = kept.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts, vec!["dup", "tail"]);
    }

    #[test]
    fn a_formatter_keeps_one_issue_per_file_after_uniq_by_line() {
        let issues = || {
            vec![
                issue_at("gofmt", "a.go", 1, "fmt"),
                issue_at("gofmt", "a.go", 5, "fmt"),
                issue_at("gofmt", "a.go", 9, "fmt"),
                issue_at("gofmt", "b.go", 1, "fmt"),
                issue_at("golines", "a.go", 5, "fmt"),
                issue_at("golines", "a.go", 7, "fmt"),
                issue_at("errcheck", "a.go", 1, "err"),
                issue_at("misspell", "a.go", 9, "typo"),
                issue_at("misspell", "b.go", 1, "typo"),
            ]
        };
        let mut cfg = IssuesConfig { max_same_issues: 0, ..Default::default() };
        let run = |cfg: &IssuesConfig| -> Vec<(String, String, i64)> {
            IssueFilter::from_config(cfg, &SeverityConfig::default())
                .apply(issues(), &[])
                .into_iter()
                .map(|i| (i.from_linter, i.filename, i.line))
                .collect()
        };
        let want = |w: &[(&str, &str, i64)]| -> Vec<(String, String, i64)> {
            w.iter().map(|(l, f, n)| (l.to_string(), f.to_string(), *n)).collect()
        };
        // errcheck holds a.go:1, so gofmt's is a.go:5, which in turn moves
        // golines to 7. gofmt's a.go:9 is dropped but took misspell's line.
        assert_eq!(
            run(&cfg),
            want(&[
                ("errcheck", "a.go", 1),
                ("gofmt", "a.go", 5),
                ("gofmt", "b.go", 1),
                ("golines", "a.go", 7),
            ])
        );
        cfg.uniq_by_line = Some(false);
        assert_eq!(
            run(&cfg),
            want(&[
                ("errcheck", "a.go", 1),
                ("gofmt", "a.go", 1),
                ("gofmt", "b.go", 1),
                ("golines", "a.go", 5),
                ("misspell", "a.go", 9),
                ("misspell", "b.go", 1),
            ])
        );
    }

    #[test]
    fn uniq_by_line_keeps_one_issue_per_line_across_linters() {
        // golangci's UniqByLine counts per (file, line) — not per linter and not
        // per column — and keeps whichever issue arrived first. Linters run in
        // name order there, so errcheck beats staticcheck on a shared line. This
        // is what hides SA4017 on a call errcheck already flagged.
        let filter =
            IssueFilter::from_config(&IssuesConfig::default(), &SeverityConfig::default());
        let kept = filter.apply(
            vec![
                issue_at("staticcheck", "a.go", 7, "SA4017: mayErr doesn't have side effects"),
                issue_at("errcheck", "a.go", 7, "Error return value is not checked"),
                issue_at("errcheck", "a.go", 8, "Error return value is not checked"),
                issue_at("staticcheck", "b.go", 7, "SA4017: mayErr doesn't have side effects"),
            ],
            &[],
        );
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[0].from_linter, "errcheck");
        assert_eq!(kept[0].line, 7);
        assert_eq!(kept[1].line, 8);
        assert_eq!(kept[2].filename, "b.go");
    }

    /// On Windows nolintlint names a file with `/` and the others with `\`.
    #[test]
    fn uniq_by_line_takes_either_separator_for_one_file() {
        let filter =
            IssueFilter::from_config(&IssuesConfig::default(), &SeverityConfig::default());
        let kept = filter.apply(
            vec![
                issue_at("errcheck", "C:\\m\\a.go", 13, "Error return value is not checked"),
                issue_at("nolintlint", "C:/m/a.go", 13, "directive `//nolint:errcheck` is unused"),
                issue_at("nolintlint", "C:/m/a.go", 14, "directive `//nolint:errcheck` is unused"),
            ],
            &[],
        );
        let kept: Vec<_> = kept.iter().map(|i| (i.from_linter.as_str(), i.line)).collect();
        assert_eq!(kept, [("errcheck", 13), ("nolintlint", 14)]);
    }

    #[test]
    fn uniq_by_line_puts_issue_reporter_linters_first() {
        // golangci's goanalysis runner concatenates the issues of the linters
        // that report through `WithIssuesReporter` (revive, gosec, errcheck, …)
        // *before* the `analysis.Diagnostic`s of the rest (govet,
        // staticcheck, …), each group in name order. So on one line revive's
        // range-val-in-closure beats govet's loopclosure though "govet" <
        // "revive"; within a group, name order still decides.
        let filter =
            IssueFilter::from_config(&IssuesConfig::default(), &SeverityConfig::default());
        let kept = filter.apply(
            vec![
                issue_at("govet", "a.go", 13, "loopclosure: loop variable v captured by func literal"),
                issue_at("revive", "a.go", 13, "range-val-in-closure: loop variable v captured by func literal"),
                issue_at("revive", "a.go", 12, "range-val-address: suspicious assignment of 'v'"),
                issue_at("gosec", "a.go", 12, "G601: Implicit memory aliasing in for loop."),
                issue_at("staticcheck", "a.go", 20, "SA5009: Printf format %d has arg of wrong type string"),
                issue_at("govet", "a.go", 20, "printf: fmt.Printf format %d has arg \"s\" of wrong type string"),
            ],
            &[],
        );
        let mut by_line: Vec<(i64, &str)> =
            kept.iter().map(|i| (i.line as i64, i.from_linter.as_str())).collect();
        by_line.sort();
        assert_eq!(
            by_line,
            vec![(12, "gosec"), (13, "revive"), (20, "govet")],
            "reporter over diagnostic on line 13; name order within a group on 12 and 20"
        );
    }

    #[test]
    fn severity_default_applied() {
        let severity = SeverityConfig {
            default_severity: Some("warning".into()),
            ..SeverityConfig::default()
        };
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &severity);
        let kept = filter.apply(vec![issue("errcheck", "a.go", "x")], &[]);
        assert_eq!(kept[0].severity, "warning");
    }

    #[test]
    fn severity_rule_overrides_default() {
        use crate::config::SeverityRule;
        let severity = SeverityConfig {
            default_severity: Some("warning".into()),
            rules: vec![SeverityRule {
                linters: vec!["errcheck".into()],
                severity: "error".into(),
                ..SeverityRule::default()
            }],
            ..SeverityConfig::default()
        };
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &severity);
        let kept = filter.apply(
            vec![
                issue_at("errcheck", "a.go", 1, "x"),
                issue_at("govet", "a.go", 2, "y"),
            ],
            &[],
        );
        assert_eq!(kept[0].severity, "error");
        assert_eq!(kept[1].severity, "warning");
    }

    #[test]
    fn severity_at_linter_keeps_revive_rule_severity() {
        let severity = SeverityConfig {
            default_severity: Some("@linter".into()),
            ..SeverityConfig::default()
        };
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &severity);
        let mut issue = issue("revive", "a.go", "dot-imports: should not use dot imports");
        issue.severity = "warning".into();
        let kept = filter.apply(vec![issue], &[]);
        assert_eq!(kept[0].severity, "warning");
    }

    #[test]
    fn drops_issues_under_go_cache() {
        let mut filter = IssueFilter::default();
        filter.go_cache_dir = Some(PathBuf::from("/var/gocache"));
        let kept = filter.apply(
            vec![
                issue("gosec", "/var/gocache/xyz/cgo.go", "G103"),
                issue("gosec", "/src/main.go", "G103"),
                issue("gosec", "/tmp/_cgo_gotypes.go", "G103"),
            ],
            &[],
        );
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].filename, "/src/main.go");
    }

    #[test]
    fn comments_preset_drops_st1000_with_staticcheck_from_linter() {
        use crate::config::parse_config_str;
        let yaml = r#"
version: "2"
linters:
  default: none
  enable: [staticcheck]
  exclusions:
    presets: [comments]
"#;
        let cfg = parse_config_str(yaml).unwrap();
        let filter = IssueFilter::from_config(&cfg.effective_issues(), &SeverityConfig::default());
        let mut st = issue(
            "staticcheck",
            "a.go",
            "ST1000: at least one file in a package should have a package comment",
        );
        st.analyzer = "ST1000".into();
        let kept = filter.apply(vec![st, issue("errcheck", "a.go", "unchecked")], &[]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].from_linter, "errcheck");
    }

    #[test]
    fn exclude_rule_linters_names_the_linter_not_the_analyzer() {
        // `baseRule.matchLinter` is `slices.Contains(r.linters, FromLinter)`.
        // `printf` is govet's analyzer, prominent in the message and useless
        // here — matching it as well removed findings upstream keeps.
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            uniq_by_line: Some(false),
            exclude_rules: vec![ExcludeRule {
                linters: vec!["printf".into()],
                path: Some(r"a\.go".into()),
                ..ExcludeRule::default()
            }],
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default());
        let mut printf = issue("govet", "a.go", "printf: wrong type");
        printf.analyzer = "printf".into();
        let kept = filter.apply(vec![printf], &[]);
        assert_eq!(kept.len(), 1, "a rule naming the analyzer matches nothing");
    }

    #[test]
    fn v2_exclusion_rule_text_is_case_sensitive() {
        // v2 compiles exclusion rules with an empty prefix and has no
        // `exclude-case-sensitive` key; the v1 default of `(?i)` would widen
        // every pattern.
        use crate::config::parse_config_str;
        let yaml = r#"
version: "2"
linters:
  default: none
  enable: [errcheck]
  exclusions:
    rules:
      - linters: [errcheck]
        text: ERROR RETURN VALUE
"#;
        let cfg = parse_config_str(yaml).unwrap();
        let filter = IssueFilter::from_config(&cfg.effective_issues(), &cfg.effective_severity());
        let kept = filter.apply(
            vec![issue("errcheck", "a.go", "Error return value is not checked")],
            &[],
        );
        assert_eq!(kept.len(), 1, "the pattern is used verbatim");
    }

    /// `filterIssues` keeps a typecheck issue without asking the filter, so
    /// neither `//nolint`, an excluded path, an excluded text nor a generated
    /// file hides one. The limits are not written with it and do apply. The
    /// whole table was measured on golangci-lint 2.16.0; the golden cases are
    /// `typecheck-{nolint,nolint-import,generated,exclusions}`.
    #[test]
    fn no_exclusion_drops_a_typecheck_issue_but_the_limits_do() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.go");
        std::fs::write(
            &bad,
            "package p //nolint:all\n\n// Code generated by x. DO NOT EDIT.\n",
        )
        .unwrap();
        let file = bad.to_str().unwrap();
        let pkg = Arc::new(Package {
            compiled_go_files: vec![bad.clone()],
            ..Package::default()
        });
        let base = || {
            let mut filter = IssueFilter::from_config(
                &IssuesConfig {
                    exclude_use_default: false,
                    max_issues_per_linter: 0,
                    max_same_issues: 0,
                    ..IssuesConfig::default()
                },
                &SeverityConfig::default(),
            );
            filter.generated = Some(guff_fmt::GeneratedMode::Disable);
            filter.uniq_by_line = false;
            filter
        };
        let count = |filter: &IssueFilter, linter: &str, pkgs: &[Arc<Package>]| {
            let two = vec![issue(linter, file, "undefined: x"), issue(linter, file, "undefined: x")];
            filter.apply(two, pkgs).len()
        };

        // Each filter alone: it drops errcheck's findings (the control) and
        // keeps the typecheck ones.
        let nolint = base();
        assert_eq!(count(&nolint, "errcheck", std::slice::from_ref(&pkg)), 0);
        assert_eq!(count(&nolint, "typecheck", std::slice::from_ref(&pkg)), 2);

        let mut paths = base();
        paths.exclude_file_res.push(Regex::new("bad").unwrap());
        let mut text = base();
        text.exclude_text_res.push(Regex::new("undefined").unwrap());
        let mut generated = base();
        generated.generated = Some(guff_fmt::GeneratedMode::parse(Some("lax")));
        for (name, filter) in [("paths", &paths), ("text", &text), ("generated", &generated)] {
            assert_eq!(count(filter, "errcheck", &[]), 0, "{name}");
            assert_eq!(count(filter, "typecheck", &[]), 2, "{name}");
        }

        let mut uniq = base();
        uniq.uniq_by_line = true;
        let mut same = base();
        same.max_same_issues = 1;
        let mut per_linter = base();
        per_linter.max_issues_per_linter = 1;
        for (name, filter) in [("uniq", &uniq), ("same", &same), ("per linter", &per_linter)] {
            assert_eq!(count(filter, "typecheck", &[]), 1, "{name}");
        }
    }

    /// golangci's `InvalidIssue` processor returns *only* the typecheck
    /// issues when the run produced any, and it sits ahead of `NolintFilter`.
    /// nolintlint is an ordinary linter upstream, so its findings already
    /// exist by then and die there with everything else — a run with a broken
    /// package reports the typecheck error and nothing else.
    ///
    /// guff's copy of that filter is in the same place, but nolintlint's
    /// findings are not born until the nolint processor one step later, so
    /// they walked straight past it — and every finding they would have been
    /// matched against had already been deleted, which made each surviving
    /// directive look unused.
    ///
    /// Measured on woodpecker v3.18.0, whose `web` package does not build from
    /// a clean checkout (`//go:embed all:dist/*` wants a frontend bundle that
    /// is not checked in): upstream reported 1 issue for the whole repo, guff
    /// reported 61 — the same typecheck error plus 60 `directive ... is
    /// unused` naming 13 different linters.
    #[test]
    fn a_typecheck_issue_silences_unused_nolintlint_too() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good.go");
        std::fs::write(&good, "package p\n\nvar x int //nolint:errcheck\n").unwrap();
        let pkg = Arc::new(Package {
            compiled_go_files: vec![good.clone()],
            ..Package::default()
        });

        let mut filter = IssueFilter::from_config(
            &IssuesConfig {
                exclude_use_default: false,
                max_issues_per_linter: 0,
                max_same_issues: 0,
                ..IssuesConfig::default()
            },
            &SeverityConfig::default(),
        );
        filter.nolintlint = Some(crate::nolintlint::NolintlintStyle {
            report_unused: true,
            ..crate::nolintlint::NolintlintStyle::default()
        });
        filter.enabled_linters = ["nolintlint".into(), "errcheck".into()].into_iter().collect();

        // Control: no typecheck issue, so the directive is reported unused.
        let kept = filter.apply(Vec::new(), std::slice::from_ref(&pkg));
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].from_linter, "nolintlint");

        // With one, the run reports that and nothing else.
        let kept = filter.apply(
            vec![issue("typecheck", "/tmp/broken/broken.go", "undefined: x")],
            std::slice::from_ref(&pkg),
        );
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].from_linter, "typecheck");
    }

    /// The `is unused` findings are not the only ones born late: the
    /// directive-shape ones are too, and upstream drops them at the same
    /// point. Both shapes measured against golangci-lint 2.12.2 on a two
    /// package module whose second package fails to build.
    #[test]
    fn a_typecheck_issue_silences_nolintlint_style_findings_too() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good.go");
        std::fs::write(
            &good,
            "package p\n\nvar x int // nolint:errcheck\n\nvar y int //nolint\n",
        )
        .unwrap();
        let pkg = Arc::new(Package {
            compiled_go_files: vec![good.clone()],
            ..Package::default()
        });

        let mut filter = IssueFilter::from_config(
            &IssuesConfig {
                exclude_use_default: false,
                max_issues_per_linter: 0,
                max_same_issues: 0,
                ..IssuesConfig::default()
            },
            &SeverityConfig::default(),
        );
        filter.nolintlint = Some(crate::nolintlint::NolintlintStyle {
            require_specific: true,
            ..crate::nolintlint::NolintlintStyle::default()
        });
        filter.enabled_linters = ["nolintlint".into(), "errcheck".into()].into_iter().collect();

        // Control: the leading space and the bare `//nolint`, one each.
        let kept = filter.apply(Vec::new(), std::slice::from_ref(&pkg));
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert!(kept.iter().all(|i| i.from_linter == "nolintlint"), "{kept:?}");

        let kept = filter.apply(
            vec![issue("typecheck", "/tmp/broken/broken.go", "undefined: x")],
            std::slice::from_ref(&pkg),
        );
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].from_linter, "typecheck");
    }

    #[test]
    fn generated_lax_drops_issues_in_generated_file() {
        let dir = tempfile::tempdir().unwrap();
        let gen = dir.path().join("gen.go");
        let hand = dir.path().join("hand.go");
        std::fs::write(
            &gen,
            "// Code generated by tool. DO NOT EDIT.\npackage p\n",
        )
        .unwrap();
        std::fs::write(&hand, "package p\n").unwrap();

        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            generated: Some("lax".into()),
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default());
        let kept = filter.apply(
            vec![
                issue("revive", gen.to_str().unwrap(), "unused-parameter: x"),
                issue("revive", hand.to_str().unwrap(), "unused-parameter: y"),
            ],
            &[],
        );
        assert_eq!(kept.len(), 1);
        assert!(kept[0].filename.ends_with("hand.go"));
    }

    /// golangci's runner keeps the generated filter's *input* when it fails,
    /// and it fails on an issue whose file does not exist (a `//line` name):
    /// then nothing is dropped as generated, in any file.
    #[test]
    fn generated_filter_keeps_everything_when_a_file_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let gen = dir.path().join("gen.go");
        std::fs::write(&gen, "// Code generated by tool. DO NOT EDIT.\npackage p\n").unwrap();
        let missing = dir.path().join("generated.go");
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            generated: Some("lax".into()),
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default());
        let kept = filter.apply(
            vec![
                issue("revive", gen.to_str().unwrap(), "unused-parameter: x"),
                issue("revive", missing.to_str().unwrap(), "unused-parameter: y"),
            ],
            &[],
        );
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn package_keyword_offset_skips_comments() {
        assert_eq!(package_keyword_offset(b"package p\n"), Some(0));
        assert_eq!(
            package_keyword_offset(b"// Code generated. DO NOT EDIT.\n\n//line x.y:1\npackage p\n"),
            Some(46)
        );
        assert_eq!(package_keyword_offset(b"/* a */ /*\nb */\npackage p"), Some(16));
        assert_eq!(package_keyword_offset(b"// only a comment\n"), None);
    }

    #[test]
    fn diff_filter_spec_wired_from_config() {
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            max_issues_per_linter: 0,
            max_same_issues: 0,
            whole_files: true,
            new_from_merge_base: Some("origin/main".into()),
            ..IssuesConfig::default()
        };
        let filter = IssueFilter::from_config(&issues_cfg, &SeverityConfig::default());
        let spec = filter.diff_spec.expect("diff enabled");
        assert!(spec.whole_files);
        assert_eq!(spec.new_from_merge_base, "origin/main");
    }

    #[test]
    fn dirname_slash_matches_path_parent() {
        assert_eq!(dirname_slash("/tmp/pkg/a.go"), "/tmp/pkg");
        assert_eq!(dirname_slash("/a.go"), "/");
        assert_eq!(dirname_slash("a.go"), "");
        assert_eq!(dirname_slash("pkg/a.go"), "pkg");
    }

    #[test]
    fn path_for_match_strips_base_so_dot_github_does_not_hit_github_com() {
        // Absolute checkout under github.com must not match exclusions.paths: .github
        let abs = "/Users/me/src/github.com/nats-io/nats-server/server/test_test.go";
        let base = Path::new("/Users/me/src/github.com/nats-io/nats-server");
        let rel = path_for_match(abs, Some(base));
        assert_eq!(rel.as_ref(), "server/test_test.go");
        let re = Regex::new(".github").unwrap();
        assert!(
            !re.is_match(rel.as_ref()),
            ".github must not match relativized path {rel}"
        );
        // Without base, `.` matches `/` before `github.com`.
        assert!(re.is_match(abs));
    }

    #[test]
    fn path_for_match_walks_up_with_dotdot_when_the_base_is_elsewhere() {
        // `filepath.Rel`, not "find the module root". A config one directory
        // away from the checkout is what the hunt harness produces and what a
        // shared `-c ../shared/.golangci.yml` produces, and upstream's answer
        // carries `../` — which is why an anchored rule stops matching. guff
        // used to walk up to the nearest `go.mod` here and kept excluding.
        let file = "/Users/me/src/checkout/internal/testutils/init.go";
        let rel = path_for_match(file, Some(Path::new("/Users/me/src/results/run-1")));
        assert_eq!(rel.as_ref(), "../../checkout/internal/testutils/init.go");
        let anchored = Regex::new("^(internal/.*/init\\.go)$").unwrap();
        assert!(
            !anchored.is_match(rel.as_ref()),
            "an anchored rule must miss a path the base cannot reach: {rel}"
        );
        // With the config beside the code, the same rule holds.
        let rel = path_for_match(file, Some(Path::new("/Users/me/src/checkout")));
        assert_eq!(rel.as_ref(), "internal/testutils/init.go");
        assert!(anchored.is_match(rel.as_ref()));
    }

    #[test]
    fn rel_from_base_matches_filepath_rel() {
        let rel = |b: &str, t: &str| rel_from_base(Path::new(b), t);
        assert_eq!(rel("/a/b", "/a/b/c"), Some("c".into()));
        assert_eq!(rel("/a/b", "/a/b"), Some(".".into()));
        assert_eq!(rel("/a/b/c", "/a/d"), Some("../../d".into()));
        assert_eq!(rel("/a/b", "/x/y"), Some("../../x/y".into()));
        // Trailing slashes and `.` segments are cleaned first.
        assert_eq!(rel("/a/b/", "/a/./b/c"), Some("c".into()));
        // Go returns an error when one side is relative and the other is not.
        assert_eq!(rel("/a/b", "c/d"), None);
        assert_eq!(rel("a/b", "/c/d"), None);
        // …and when the base itself climbs out of the tree.
        assert_eq!(rel("../a", "b"), None);
        // Windows volumes: same drive relativizes, different drives or a
        // drive vs a UNC share error like Go. (Drive-letter case folding
        // in the segment walk itself is Windows-only; see `seg_eq`.)
        assert_eq!(rel("C:/a/b", "C:/a/b/c"), Some("c".into()));
        assert_eq!(rel("C:/a/b", "C:/a/d"), Some("../d".into()));
        assert_eq!(rel("C:/a/b", "D:/a/b/c"), None);
        assert_eq!(rel("C:/a", "//srv/share/a/b"), None);
        assert_eq!(rel("//srv/share/a", "//srv/share/a/b"), Some("b".into()));
        assert_eq!(rel("//srv/share/a", "//srv/other/a/b"), None);
        // `..` stops at the drive/share anchor, as in `filepath.Clean`.
        assert_eq!(clean_slash("C:/a/../b"), "C:/b");
        assert_eq!(clean_slash("C:/../x"), "C:/x");
        assert_eq!(clean_slash("//srv/sh/a/../../b"), "//srv/sh/b");
    }

    #[test]
    fn exclusions_paths_dot_github_with_path_base_keeps_server_files() {
        let issues_cfg = IssuesConfig {
            exclude_use_default: false,
            exclude_dirs_use_default: Some(false),
            max_issues_per_linter: 0,
            max_same_issues: 0,
            exclude_files: vec![".github".into()],
            ..IssuesConfig::default()
        };
        let base = PathBuf::from("/Users/me/src/github.com/nats-io/nats-server");
        let filter =
            IssueFilter::from_config(&issues_cfg, &SeverityConfig::default()).with_path_base(base);
        let kept = filter.apply(
            vec![issue(
                "govet",
                "/Users/me/src/github.com/nats-io/nats-server/server/test_test.go",
                "inline: Constant reflect.Ptr should be inlined",
            )],
            &[],
        );
        assert_eq!(kept.len(), 1, "server file must not be dropped by .github");
    }

    #[test]
    fn normalize_slashes_avoids_alloc_without_backslash() {
        let p = "/tmp/pkg/a.go";
        match normalize_slashes(p) {
            Cow::Borrowed(s) => assert_eq!(s, p),
            Cow::Owned(_) => panic!("expected borrow"),
        }
        assert_eq!(normalize_slashes(r"C:\tmp\a.go").as_ref(), "C:/tmp/a.go");
    }
}

/// Linters whose golangci wrapper collects issues itself and hands them over
/// with `WithIssuesReporter` (golangci-lint 2.14.0 `pkg/golinters`), rather
/// than as `analysis.Diagnostic`s. Their issues come first in the runner's
/// output — see the sort in `ExcludeConfig::apply`. `gochecksumtype` left the
/// list in 2.14.0, when its wrapper became the module's own `Analyzer`.
fn reports_through_issue_reporter(linter: &str) -> bool {
    matches!(
        linter,
        "dupl"
            | "errcheck"
            | "gocognit"
            | "goconst"
            | "gocyclo"
            | "gomoddirectives"
            | "gomodguard"
            | "gomodguard_v2"
            | "gosec"
            | "nolintlint"
            | "promlinter"
            | "revive"
            | "unconvert"
            | "unused"
    )
}
