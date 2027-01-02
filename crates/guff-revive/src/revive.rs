//! `revive` analyzer — runs enabled revive rules on each package.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, FactStore, Pass, PassInput, RunError, RunFn,
};

use crate::config;
use crate::rules;

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "revive",
        doc: "Fast, configurable, extensible, flexible, and beautiful linter for Go. Drop-in replacement of golint.",
        url: "https://github.com/mgechev/revive",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "revive requires inspect analyzer".to_string())?;

    // `setup revive: …`: golangci-lint leaves the analyzer a `DummyRun`.
    if config::effective_settings(pass).config_error.is_some() {
        return Ok(None);
    }

    // revive reads the files golangci-lint names, not the pass's syntax; in a
    // cgo package those are the original sources (see `source_view`).
    let Some(view) = crate::source_view::build(pass) else {
        lint(pass);
        return Ok(None);
    };
    let fset = Arc::clone(pass.fset());
    let mut diagnostics = Vec::new();
    let mut facts = FactStore::default();
    let mut view_pass = PassInput {
        analyzer: pass.analyzer,
        fset: &fset,
        files: &view.files,
        pkg: &view.pkg,
        pkg_arc: None,
        types_info: view.info.as_deref(),
        types_sizes: pass.types_sizes(),
        diagnostics: &mut diagnostics,
        result_of: HashMap::new(),
        facts: &mut facts,
        settings: pass.settings_arc(),
    }
    .build();
    lint(&mut view_pass);
    drop(view_pass);
    for mut diagnostic in diagnostics {
        if view
            .replaced
            .iter()
            .any(|&(start, end)| (start..=end).contains(&diagnostic.pos))
        {
            diagnostic.suggested_fixes.clear();
        }
        pass.report(diagnostic);
    }
    Ok(None)
}

/// Run the enabled rules over `pass`'s files and report what survives.
fn lint(pass: &mut Pass<'_>) {
    // Owned: reporting below needs `pass` mutably.
    let settings = config::effective_settings(pass).into_owned();
    // Rules that read comments share one PARSE_COMMENTS reparse per file; the
    // cache is scoped to this package so its ASTs are dropped with it.
    crate::util::clear_reparse_cache();
    let mut failures = rules::run_enabled_rules(pass);
    // `lintPackage` leaves generated files out of the package, whatever
    // `linters.exclusions.generated` says: golangci-lint does not pass
    // `ignore-generated-header` on. A line with the marker counts anywhere in
    // the file, so a generator with its header in a raw string is one too.
    if !failures.is_empty() {
        let generated: Vec<(i64, i64)> = pass
            .files()
            .iter()
            .zip(crate::typecheck::generated_files(pass))
            .filter(|(_, generated)| *generated)
            .map(|(file, _)| (file.file_start.0, file.file_end.0))
            .collect();
        failures.retain(|f| {
            let pos = i64::from(f.pos);
            !generated.iter().any(|&(start, end)| start <= pos && pos <= end)
        });
    }
    // What a typed rule reported from guff's own types, it reports only if
    // revive's own type check agrees (see `revive_types`). That check can
    // only take reports away, so the survivors keep their place: the order
    // decides which of two findings on one line `uniq-by-line` keeps.
    let typed: Vec<&'static str> = crate::revive_types::TYPED_RULES
        .iter()
        .copied()
        .filter(|r| {
            failures.iter().any(|f| {
                // The zero-value half of `var-declaration` asks for no type.
                f.rule == *r && (f.rule != "var-declaration" || f.message.contains("omit type"))
            })
        })
        .collect();
    if !typed.is_empty() {
        if let Some(replayed) = crate::revive_types::rerun(pass, &typed, rules::apply_typed_rule) {
            let kept: std::collections::HashSet<(&str, u32, String)> = replayed
                .into_iter()
                .flat_map(|(_, again)| again)
                .map(|f| (f.rule, f.pos, f.message))
                .collect();
            failures.retain(|f| {
                !typed.contains(&f.rule) || kept.contains(&(f.rule, f.pos, f.message.clone()))
            });
        }
    }
    // A rule that gives up when `TypeCheck` errs, and is the only one ever to
    // call it, always gets the error (see `typecheck`).
    if crate::typecheck::matters(pass) {
        if let Some(rule) =
            crate::typecheck::TypeCheckCalls::of(pass).and_then(|calls| calls.silenced_rule())
        {
            failures.retain(|f| f.rule != rule);
        }
    }
    // `//revive:disable[...]` comments, read from the same reparse the
    // comment-reading rules use, before the cache is dropped.
    let enabled_rules: Vec<String> = config::all_rules()
        .iter()
        .filter(|r| config::rule_enabled(pass, r))
        .map(|r| (*r).to_string())
        .collect();
    let mut directive_failures = Vec::new();
    let directives =
        crate::directives::collect(pass, &enabled_rules, &settings, &mut directive_failures);
    failures = crate::directives::filter(pass, &directives, failures);
    // A directive's own failure is not subject to any directive.
    failures.extend(directive_failures);
    crate::util::clear_reparse_cache();
    // `lint/file.go` skips a rule for a file its `exclude` list matches, before
    // the rule ever runs:
    //
    //     ruleConfig := rulesConfig[currentRule.Name()]
    //     if ruleConfig.MustExclude(f.Name) { continue }
    //
    // guff runs a rule over the package and filters here instead, which is the
    // same set as long as the rule's answer for a file does not depend on the
    // files around it. `f.Name` is the absolute path golangci-lint hands
    // revive (`internal.GetGoFileNames`), so that is what the patterns see —
    // telegraf's are all `**/…` for exactly that reason.
    let excludes = config::rule_excludes(pass);
    let unadjusted = unadjusted_names(pass);
    for failure in failures {
        if failure.confidence() < settings.confidence_threshold() {
            continue;
        }
        if !reaches_a_go_file(pass, &unadjusted, failure.pos) {
            continue;
        }
        if let Some(filters) = excludes.get(failure.rule) {
            let fpos = guff::position::Pos(i64::from(failure.pos));
            if let Some(file) = pass.fset().file(fpos) {
                if crate::filefilter::must_exclude(filters, file.name()) {
                    continue;
                }
            }
        }
        let message = failure.format();
        let line_range = line_range(pass, &failure);
        pass.report(Diagnostic {
            pos: failure.pos,
            suggested_fixes: replacement_fix(pass, &failure, &message),
            message,
            severity: match failure.rule {
                crate::directives::SPECIFY_DISABLE_REASON | crate::directives::SPECIFY_DISABLE_RULE => {
                    match settings.directive_severity(failure.rule) {
                        Some("error") => "error".to_string(),
                        _ => "warning".to_string(),
                    }
                }
                _ => config::rule_severity(pass, failure.rule),
            },
            column: failure.column,
            line_range,
            ..Diagnostic::default()
        });
    }
}

/// The `//line`-adjusted file names golangci-lint's `filename_unadjuster`
/// maps back to the physical file: the name a package clause is adjusted to,
/// in a physical `.go` file (`processUnadjusterFile`). Built over the
/// compiled files of every package of the run upstream; a `//line` naming
/// another package's file is not followed here.
fn unadjusted_names(pass: &Pass<'_>) -> std::collections::HashSet<String> {
    let fset = pass.fset();
    pass.files()
        .iter()
        .filter_map(|file| {
            let physical = fset.file(file.pos())?.name().to_string();
            let adjusted = fset.position(file.package).filename;
            (!adjusted.is_empty() && adjusted != physical && physical.ends_with(".go")).then_some(adjusted)
        })
        .collect()
}

/// Does a revive failure at `pos` survive golangci-lint's `invalid_issue`?
///
/// `toIssue` builds the issue from `failure.Position.Start` as revive computed
/// it — `fset.Position`, `//line`-adjusted — and not from a `token.Pos` the
/// way analyzer diagnostics are, so a finding past a `//line gen.y:N` is an
/// issue *in `gen.y`*. `filename_unadjuster` maps it back only for a name in
/// `unadjusted`; anything else not ending in `.go` is dropped as invalid.
fn reaches_a_go_file(pass: &Pass<'_>, unadjusted: &std::collections::HashSet<String>, pos: u32) -> bool {
    let name = pass.fset().position(guff::position::Pos(i64::from(pos))).filename;
    name.ends_with(".go")
        || unadjusted.contains(&name)
        || std::path::Path::new(&name).file_name().is_some_and(|n| n == "go.mod")
}

/// golangci's `toIssue`: `LineRange{From: Start.Line, To: End.Line}`, with
/// `To: Start.Line` for `exported` (whose node is a whole declaration).
/// `End` is the failure's [`crate::failure::Failure::end`], or `pos` where the
/// rule's node ends on its first line. The
/// lines are `fset.Position`'s, `//line`-adjusted, and golangci never maps
/// them back.
fn line_range(pass: &Pass<'_>, failure: &crate::failure::Failure) -> Option<guff_analysis::LineRange> {
    let fset = pass.fset();
    let from = fset.position(guff::position::Pos(i64::from(failure.pos))).line;
    let to = match failure.end {
        // `file-length-limit` builds its position by hand with only `Start`,
        // so `End.Line` is 0: json shows `"To":0` and `SourceCode` reads no
        // line at all.
        _ if failure.rule == "file-length-limit" => 0,
        Some(end) if failure.rule != "exported" => {
            fset.position(guff::position::Pos(i64::from(end))).line
        }
        _ => from,
    };
    Some(guff_analysis::LineRange { from, to })
}

/// A revive `ReplacementLine` as golangci-lint applies it: one edit covering
/// whole lines, from the start of the failure's first to the end of its last.
///
/// Port of `pkg/golinters/revive/revive.go`. The replacement is a line, so the
/// edit has to span lines — replacing just the node would leave whatever the
/// rule rewrote around it. The trailing newline is added here for the same
/// reason upstream adds it: `ReplacementLine` does not carry one, and the span
/// being replaced ends before the line's own newline.
fn replacement_fix(
    pass: &Pass<'_>,
    failure: &crate::failure::Failure,
    message: &str,
) -> Vec<guff_analysis::SuggestedFix> {
    let Some(line_text) = failure.replacement_line.as_ref() else {
        return Vec::new();
    };
    let fpos = guff::position::Pos(i64::from(failure.pos));
    let Some(file) = pass.fset().file(fpos) else {
        return Vec::new();
    };
    // Under a `//line` naming another file the failure is that file's, and
    // upstream attaches no fix.
    if pass.fset().position(fpos).filename != file.name() {
        return Vec::new();
    }
    let start_line = file.line_for(fpos, false);
    let end_pos = failure.replacement_end.unwrap_or(failure.pos);
    let end_line = file.line_for(guff::position::Pos(i64::from(end_pos)), false);
    if start_line <= 0 || end_line < start_line {
        return Vec::new();
    }
    let pos = file.line_start(start_line as usize).0 as u32;
    // The replaced span ends *past* the line's newline, which is why the
    // replacement text carries one of its own.
    //
    // Upstream spells this `EndOfLinePos` = `LineStart(line+1) - 1`, which
    // points at the newline rather than past it — but `fixer.go` casts the
    // `token.Pos` straight to a byte offset instead of resolving it through
    // `Fset.Position`, so the offset it applies is the one after. guff's
    // offsets are real, so the intent has to be written out: without this the
    // original newline survives and every fixed line gains a blank one after
    // it.
    let end = if end_line as usize >= file.line_count() {
        file.pos(file.size()).0 as u32
    } else {
        file.line_start(end_line as usize + 1).0 as u32
    };
    vec![guff_analysis::SuggestedFix {
        message: message.to_string(),
        text_edits: vec![guff_analysis::TextEdit {
            pos,
            end,
            new_text: format!("{line_text}\n"),
            empty_non_nil: false,
        }],
    }]
}
