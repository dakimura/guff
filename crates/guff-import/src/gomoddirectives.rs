//! Port of [`github.com/ldez/gomoddirectives`](https://github.com/ldez/gomoddirectives)
//! (golangci-lint wrapper in `pkg/golinters/gomoddirectives`).
//!
//! Defaults match golangci-lint: replace directives are forbidden (unless listed /
//! local allowed — both off by default); retract requires a rationale comment;
//! exclude / toolchain / tool / godebug are allowed unless explicitly forbidden.
//!
//! Settings: `linters.settings.gomoddirectives` (`replace-local`,
//! `replace-allow-list`, `retract-allow-no-explanation`, `exclude-forbidden`,
//! `toolchain-forbidden`, `tool-forbidden`, `go-debug-forbidden`).
//! `replace-allow-all` and `ignore-forbidden` are gomoddirectives v0.9 / v0.10
//! (golangci-lint 2.13 / 2.14), as is the unconditional check that an `ignore`
//! path does not name a directory the go command already skips.
//! `toolchain-pattern`, `go-version-pattern` and `check-module-path`
//! (`module.CheckPath`, in [`crate::module_path`]) are off unless set.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use guff_analysis::passes::inspect;
use guff_analysis::regex_cache::cached_go_regex;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};

use crate::gomod::{find_gomod, parse_gomod_str, Directive, Replace};
use crate::module_path::check_path;
use crate::options::GomoddirectivesOptions;

const REASON_REPLACE: &str = "replacement are not allowed";
const REASON_REPLACE_LOCAL: &str = "local replacement are not allowed";
const REASON_REPLACE_DUPLICATE: &str = "multiple replacement of the same module";
const REASON_REPLACE_IDENTICAL: &str = "the original module and the replacement are identical";
const REASON_RETRACT: &str = "a comment is mandatory to explain why the version has been retracted";
const REASON_EXCLUDE: &str = "exclude directive is not allowed";
const REASON_TOOLCHAIN: &str = "toolchain directive is not allowed";
const REASON_TOOL: &str = "tool directive is not allowed";
const REASON_GODEBUG: &str = "godebug directive is not allowed";
const REASON_IGNORE: &str = "ignore directive is not allowed";
const REASON_IGNORED_BY_DEFAULT_HIDDEN: &str =
    "files/directories starting with '.' and '_' are ignored by default";

/// Go's `path.Clean`, for splitting an `ignore` path into elements the way
/// upstream does (`strings.SplitSeq(path.Clean(value.Path), "/")`).
fn go_path_clean(p: &str) -> String {
    if p.is_empty() {
        return ".".to_string();
    }
    let absolute = p.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if out.last().is_some_and(|l| *l != "..") {
                    out.pop();
                } else if !absolute {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    let joined = out.join("/");
    if absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

/// `checkIgnoreDirectives` (v0.10): one finding per *element* that the go
/// command would skip anyway — `vendor`, `testdata`, or a name starting with
/// `.` or `_`. `..` starts with `.`, so `ignore ../x` is reported too; that
/// is upstream's, and kept.
fn ignored_by_default(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    for elem in go_path_clean(value).split('/') {
        if elem == "." {
            continue;
        }
        if elem == "vendor" || elem == "testdata" {
            out.push(format!("directories named '{elem}' are ignored by default"));
        } else if elem.starts_with('.') || elem.starts_with('_') {
            out.push(REASON_IGNORED_BY_DEFAULT_HIDDEN.to_string());
        }
    }
    out
}

/// Deduplicate analysis across packages that share a module root.
fn checked_gomods() -> &'static Mutex<HashSet<String>> {
    static CHECKED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    CHECKED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn check_replace(r: &Replace, opts: &GomoddirectivesOptions) -> Option<String> {
    if opts.replace_allow_all {
        return None;
    }
    // The allow list is for replacements by another module only.
    if r.is_local() {
        return (!opts.replace_local).then(|| format!("{REASON_REPLACE_LOCAL}: {}", r.old_path));
    }
    if opts.replace_allow_list.contains(&r.old_path) {
        return None;
    }
    Some(format!("{REASON_REPLACE}: {}", r.old_path))
}

/// The finding for a `go` or `toolchain` line whose value does not match
/// `pattern`. Settings with a pattern Go refuses never get here.
fn check_pattern(verb: &str, directive: &Directive, pattern: &str) -> Option<String> {
    if pattern.is_empty() || cached_go_regex(pattern).ok()?.is_match(&directive.value) {
        return None;
    }
    Some(format!("{verb} directive ({}) doesn't match the pattern '{pattern}'", directive.value))
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "gomoddirectives requires inspect analyzer".to_string())?;

    let opts = pass
        .settings::<GomoddirectivesOptions>("gomoddirectives")
        .cloned()
        .unwrap_or_default();

    let Some(gomod_path) = find_gomod(&pass.pkg().dir) else {
        return Ok(None);
    };
    let key = gomod_path.to_string_lossy().to_string();
    {
        let mut checked = checked_gomods().lock().unwrap();
        if !checked.insert(key) {
            return Ok(None);
        }
    }

    let src = std::fs::read_to_string(&gomod_path)
        .map_err(|e| format!("gomoddirectives: read {}: {e}", gomod_path.display()))?;
    let Some(gomod) = parse_gomod_str(&src) else {
        return Ok(None);
    };

    // Register go.mod in the analysis FileSet so reports land on the directive
    // line (golangci/ldez also point at go.mod, not a .go file).
    let filename = gomod_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("go.mod");
    let gomod_file = pass.fset().add_file(filename, -1, src.len() as i64);
    gomod_file.set_lines_for_content(src.as_bytes());
    let mut pending: Vec<(usize, String)> = Vec::new();

    // In the order of `AnalyzeFile`.
    if let Some(module) = gomod.module.as_ref().filter(|_| opts.check_module_path) {
        if let Err(err) = check_path(&module.value) {
            pending.push((module.offset, err));
        }
    }
    if !opts.retract_allow_no_explanation {
        for retract in gomod.retracts.iter().filter(|r| r.rationale.is_empty()) {
            pending.push((retract.offset, REASON_RETRACT.to_string()));
        }
    }
    let mut forbid = |forbidden: bool, directives: &[Directive], reason: &str| {
        if forbidden {
            pending.extend(directives.iter().map(|d| (d.offset, reason.to_string())));
        }
    };
    forbid(opts.exclude_forbidden, &gomod.excludes, REASON_EXCLUDE);
    forbid(opts.tool_forbidden, &gomod.tools, REASON_TOOL);
    for ig in &gomod.ignores {
        pending.extend(ignored_by_default(&ig.value).into_iter().map(|reason| (ig.offset, reason)));
    }
    if opts.ignore_forbidden {
        pending.extend(gomod.ignores.iter().map(|ig| (ig.offset, REASON_IGNORE.to_string())));
    }

    let mut uniq = HashSet::new();
    for r in &gomod.replaces {
        if let Some(reason) = check_replace(r, &opts) {
            pending.push((r.offset, reason));
            continue;
        }
        if r.old_path == r.new_path && r.old_version == r.new_version {
            pending.push((r.offset, REASON_REPLACE_IDENTICAL.to_string()));
            continue;
        }
        if !uniq.insert(format!("{}{}", r.old_path, r.old_version)) {
            pending.push((r.offset, REASON_REPLACE_DUPLICATE.to_string()));
        }
    }

    if let Some(tc) = &gomod.toolchain {
        let reason = if opts.toolchain_forbidden {
            Some(REASON_TOOLCHAIN.to_string())
        } else {
            check_pattern("toolchain", tc, &opts.toolchain_pattern)
        };
        pending.extend(reason.map(|reason| (tc.offset, reason)));
    }
    if opts.go_debug_forbidden {
        pending.extend(gomod.godebugs.iter().map(|d| (d.offset, REASON_GODEBUG.to_string())));
    }
    if let Some(go) = &gomod.go {
        let reason = check_pattern("go", go, &opts.go_version_pattern);
        pending.extend(reason.map(|reason| (go.offset, reason)));
    }

    for (offset, message) in pending {
        pass.reportf(gomod_file.pos(offset as i64).0 as u32, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "gomoddirectives",
        doc: "Manage the use of 'replace', 'retract', and 'excludes' directives in go.mod.",
        url: "https://github.com/ldez/gomoddirectives",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
