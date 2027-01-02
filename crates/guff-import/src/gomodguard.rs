//! Ports of [`github.com/ryancurrah/gomodguard`](https://github.com/ryancurrah/gomodguard)
//! v1.4.1 (`gomodguard`) and v2.1.3 (`gomodguard_v2`): two linters with their
//! own settings and rules, which share how a `require` or `replace` line found
//! wanting becomes a finding on the imports of that module.
//!
//! Without settings neither reports anything.
//!
//! Test helpers [`analyzer_block_logrus`] / [`analyzer_local_replace`] hard-code
//! common configs so fixtures work without a settings bag.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use guff::ast::File;
use guff::position::FileSet;
use guff_analysis::golinters;
use guff_analysis::passes::inspect;
use guff_analysis::regex_cache::cached_go_regex;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_gostd::strconv::quote;

use crate::gomod::{find_gomod, is_package_in_module, parse_gomod, Directive, GoMod, Require};
use crate::options::{BlockedModule, GomodguardOptions, GomodguardV2Options, ModuleRule};
use crate::semver::{Constraints, Version};

/// The reasons are format strings: `isBlockedPackageFromModFile` fills in the
/// package once the rest of the text is behind them. See [`sprintf`].
const NOT_IN_ALLOWED_LIST: &str =
    "import of package `%s` is blocked because the module is not in the allowed modules list.";
const IN_BLOCKED_LIST: &str =
    "import of package `%s` is blocked because the module is in the blocked modules list.";
const HAS_LOCAL_REPLACE: &str =
    "import of package `%s` is blocked because the module has a local replace directive.";
const INVALID_VERSION_CONSTRAINT: &str =
    "import of package `%s` is blocked because the version constraint is invalid.";

/// `blockedModulesFromModFile`: the modules whose import is reported, each with
/// its reasons.
#[derive(Default)]
struct Blocked(Vec<(String, Vec<String>)>);

impl Blocked {
    fn add(&mut self, module: &str, reason: String) {
        match self.0.iter_mut().find(|(m, _)| m == module) {
            Some((_, reasons)) => reasons.push(reason),
            None => self.0.push((module.to_string(), vec![reason])),
        }
    }

    /// `isBlockedPackageFromModFile`. Upstream takes the first module of a map
    /// that `pkg` lies in, so with one inside another (`x/a` and `x/a/b`) its
    /// answer changes from run to run; this is the module `pkg` is from.
    fn reasons(&self, pkg: &str) -> &[String] {
        let modules = self.0.iter().filter(|(module, _)| is_package_in_module(pkg, module));
        modules.max_by_key(|(module, _)| module.len()).map_or(&[], |(_, reasons)| reasons)
    }
}

/// `Processor.SetBlockedModules` of v1.
fn blocked_v1(opts: &GomodguardOptions, gomod: &GoMod) -> Blocked {
    let mut blocked = Blocked::default();
    let allows = |module: &str| {
        let domain = |d: &String| module.to_lowercase().starts_with(d.to_lowercase().trim());
        opts.allowed_modules.is_empty() && opts.allowed_domains.is_empty()
            || opts.allowed_domains.iter().any(domain)
            || opts.allowed_modules.iter().any(|m| m.trim() == module)
    };
    for Require { path, version } in &gomod.requires {
        let rule = opts.blocked_modules.iter().find(|m| m.module.trim() == path);
        let version_rule = opts.blocked_versions.iter().find(|v| v.module.trim() == path);
        if rule.is_none() && version_rule.is_none() && !allows(path) {
            blocked.add(path, NOT_IN_ALLOWED_LIST.to_string());
            continue;
        }
        if let Some(rule) = rule.filter(|r| !recommends_itself(r, gomod)) {
            blocked.add(path, format!("{IN_BLOCKED_LIST} {}", block_reason(rule, String::new())));
        }
        let Some(rule) = version_rule.filter(|v| !v.version.is_empty()) else { continue };
        match Constraints::parse(&rule.version).and_then(|c| Ok(c.check(&Version::parse(version)?))) {
            Ok(false) => {}
            Ok(true) => {
                let mut why = version_reason(version, &rule.version);
                if !rule.reason.is_empty() {
                    why.push_str(&format!(" {}.", rule.reason.trim_end_matches('.')));
                }
                blocked.add(path, format!("{IN_BLOCKED_LIST} {why}"));
            }
            Err(err) => blocked.add(path, format!("{INVALID_VERSION_CONSTRAINT} {err}")),
        }
    }
    if opts.local_replace_directives {
        for r in gomod.replaces.iter().filter(|r| r.is_local()) {
            blocked.add(&r.old_path, HAS_LOCAL_REPLACE.to_string());
        }
    }
    blocked
}

/// `Processor.SetBlockedModules` of v2. `wd` is what a relative path in a
/// `replace` is taken against: `os.Getwd()`, not the directory of `go.mod`.
fn blocked_v2(opts: &GomodguardV2Options, gomod: &GoMod, wd: &Path) -> Blocked {
    let mut blocked = Blocked::default();
    let blocked_rules = RuleIndex::new(&opts.blocked, |r| &r.rule);
    let allowed_rules = RuleIndex::new(&opts.allowed, |r| r);
    // `None` without a constraint. One that does not parse has ended the run.
    let meets = |rule: &ModuleRule, version: &str| {
        let c = Some(&rule.version).filter(|v| !v.is_empty()).and_then(|v| Constraints::parse(v).ok())?;
        Some((Version::parse(version).map(|v| c.check(&v)), c))
    };
    for Require { path, version } in &gomod.requires {
        let rule = blocked_rules.best_match(path).filter(|r| !recommends_itself(&r.module, gomod));
        if let Some(rule) = rule {
            let version_clause = match meets(&rule.rule, version) {
                None => Some(String::new()),
                Some((Ok(true), c)) => Some(version_reason(version, &c.to_string())),
                Some((Ok(false), _)) => None,
                Some((Err(err), _)) => {
                    blocked.add(path, format!("{IN_BLOCKED_LIST} unable to parse version `{version}`: {err}"));
                    continue;
                }
            };
            if let Some(clause) = version_clause {
                blocked.add(path, format!("{IN_BLOCKED_LIST} {}", block_reason(&rule.module, clause)));
                continue;
            }
        }
        if opts.allowed.is_empty() {
            continue;
        }
        let why = match allowed_rules.best_match(path).map(|r| meets(r, version)) {
            None => "is blocked because the module is not in the allowed modules list.".to_string(),
            Some(None | Some((Ok(true), _))) => continue,
            Some(Some((Ok(false), c))) => format!(
                "is blocked because version `{version}` does not meet the allowed version constraint `{c}`."
            ),
            Some(Some((Err(err), _))) => {
                format!("is blocked because the module version `{version}` could not be parsed: {err}")
            }
        };
        blocked.add(path, format!("import of package `%s` {why}"));
    }
    if opts.local_replace_directives {
        // A module of the same repository is no development override.
        let is_sibling = |dir: &str, module: &str| {
            let path = guff_build::join_clean(wd, &Path::new(dir).join("go.mod"));
            parse_gomod(&path).is_some_and(|m| versions_are_strict(&m) && m.module.as_ref().is_some_and(|m| m.value == module))
        };
        for r in gomod.replaces.iter().filter(|r| r.is_local() && !is_sibling(&r.new_path, &r.old_path)) {
            blocked.add(&r.old_path, HAS_LOCAL_REPLACE.to_string());
        }
    }
    blocked
}

/// What `modfile.Parse` asks of the `go` and `toolchain` lines. `go list` reads
/// the go.mod of a dependency with `ParseLax`, so it has not refused them.
fn versions_are_strict(gomod: &GoMod) -> bool {
    let fits = |line: &Option<Directive>, pattern: &str| {
        line.as_ref().is_none_or(|d| cached_go_regex(pattern).is_ok_and(|re| re.is_match(&d.value)))
    };
    fits(&gomod.go, r"^([1-9][0-9]*)\.(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*))?([a-z]+[0-9]+)?$")
        && fits(&gomod.toolchain, r"^default$|^go1($|\.)")
}

/// `ruleIndex`: a rule for the exact module wins, then the longest prefix,
/// then the alphabetically first regexp. Of two rules for the same `module`,
/// the later replaces the earlier.
struct RuleIndex<'a, R> {
    exact: HashMap<&'a str, &'a R>,
    prefix: Vec<(&'a str, &'a R)>,
    regex: Vec<(&'a str, &'a R)>,
}

impl<'a, R> RuleIndex<'a, R> {
    fn new(rules: &'a [R], rule_of: impl Fn(&'a R) -> &'a ModuleRule) -> Self {
        let mut index = Self { exact: HashMap::new(), prefix: Vec::new(), regex: Vec::new() };
        for (i, r) in rules.iter().enumerate() {
            let ModuleRule { module, match_type, .. } = rule_of(r);
            if rules[i + 1..].iter().any(|later| rule_of(later).module == *module) {
                continue;
            }
            match match_type.as_str() {
                "prefix" => index.prefix.push((module, r)),
                "regex" => index.regex.push((module, r)),
                _ => {
                    index.exact.insert(module.trim(), r);
                }
            }
        }
        index.prefix.sort_by_key(|(module, _)| std::cmp::Reverse(module.len()));
        index.regex.sort_by_key(|(module, _)| *module);
        index
    }

    fn best_match(&self, path: &str) -> Option<&'a R> {
        let lower = path.to_lowercase();
        let prefix = |m: &str| lower.starts_with(&m.trim().to_lowercase());
        let regex = |m: &str| cached_go_regex(m.trim()).is_ok_and(|re| re.is_match(path));
        self.exact
            .get(path)
            .or_else(|| self.prefix.iter().find(|(m, _)| prefix(m)).map(|(_, r)| r))
            .or_else(|| self.regex.iter().find(|(m, _)| regex(m)).map(|(_, r)| r))
            .copied()
    }
}

/// `Configuration.InitMatchers`: what keeps `gomodguard_v2` from being set up.
fn init_matchers(opts: &GomodguardV2Options) -> Result<(), String> {
    let allowed = opts.allowed.iter().map(|r| ("allowed", r));
    for (list, ModuleRule { module, match_type, .. }) in allowed.chain(opts.blocked.iter().map(|r| ("blocked", &r.rule))) {
        let compiled = match match_type.as_str() {
            "" | "exact" | "prefix" => Ok(()),
            "regex" => cached_go_regex(module.trim()).map(drop),
            other => Err(format!("unknown match-type {} for pattern {}", quote(other), quote(module))),
        };
        compiled.map_err(|err| format!("failed compiling {list} matcher for '{module}': {err}"))?;
    }
    Ok(())
}

/// The `go.mod` both linters read: that of the directory golangci-lint runs
/// in, whatever module a package is from.
fn gomod_path(work_dir: Option<&Path>, pkg_dir: &Path) -> Option<PathBuf> {
    find_gomod(work_dir.unwrap_or(pkg_dir))
}

/// Why `NewProcessor` fails: golangci-lint then warns, and the linter reports
/// nothing.
fn setup_error(work_dir: Option<&Path>, matchers: Result<(), String>) -> Option<String> {
    if work_dir.is_some_and(|wd| find_gomod(wd).is_none()) {
        return Some(
            "unable to read module file go.mod: current working directory must have a go.mod file".to_string(),
        );
    }
    matchers.err()
}

pub fn setup_error_v1(opts: &GomodguardOptions) -> Option<String> {
    setup_error(opts.work_dir.as_deref(), Ok(()))
}

pub fn setup_error_v2(opts: &GomodguardV2Options) -> Option<String> {
    setup_error(opts.work_dir.as_deref(), init_matchers(opts))
}

/// The first `version` that ends golangci-lint while it constructs
/// `gomodguard_v2`, whether the linter is enabled or not.
pub fn invalid_constraint(opts: &GomodguardV2Options) -> Option<String> {
    let rules = opts.allowed.iter().chain(opts.blocked.iter().map(|b| &b.rule));
    rules.filter(|r| !r.version.is_empty()).find_map(|r| Constraints::parse(&r.version).err())
}

/// `IsCurrentModuleARecommendation`: the module linted may well wrap the one
/// it is recommended over.
fn recommends_itself(blocked: &BlockedModule, gomod: &GoMod) -> bool {
    let current = gomod.module.as_ref().map_or("", |m| m.value.trim());
    blocked.recommendations.iter().any(|r| r.trim() == current)
}

fn version_reason(version: &str, constraint: &str) -> String {
    format!("version `{version}` is blocked because it does not meet the version constraint `{constraint}`.")
}

/// `BlockedModule.BlockReason` (`Message` in v1), behind the clause about the
/// version.
///
/// The recommendation list is spelled by upstream's four-arm `switch` and is
/// not a plain join: one module reads ``` `errors` is a recommended module.```,
/// two read ``` `errors` and `fmt` are recommended modules.```, and three
/// read ``` `a`, `b` and `c` are recommended modules.``` — note the comma
/// before the last-but-one but not before `and`.
fn block_reason(blocked: &BlockedModule, version_clause: String) -> String {
    let mut sb = version_clause;

    let recs = &blocked.recommendations;
    let n = recs.len();
    if n > 0 && !sb.is_empty() {
        sb.push(' ');
    }
    for (i, rec) in recs.iter().enumerate() {
        if n == 1 {
            sb.push_str(&format!("`{rec}` is a recommended module."));
        } else if i + 1 != n && i + 2 == n {
            sb.push_str(&format!("`{rec}` "));
        } else if i + 1 != n {
            sb.push_str(&format!("`{rec}`, "));
        } else {
            sb.push_str(&format!("and `{rec}` are recommended modules."));
        }
    }

    if !blocked.reason.is_empty() {
        // `strings.TrimRight(r.Reason, ".")` — every trailing dot, then one
        // is put back, so a reason that already ends in `.` is left alone.
        let reason = blocked.reason.trim_end_matches('.');
        if sb.is_empty() {
            sb.push_str(&format!("{reason}."));
        } else {
            sb.push_str(&format!(" {reason}."));
        }
    }

    sb
}

/// `fmt.Sprintf(format, pkg)`.
///
/// A reason has been through one `Sprintf` already, so by the time it gets here
/// it is *one* format string that happens to carry the user's text inside it.
/// Go runs it anyway, with a single argument: the first verb takes the package
/// name and every verb after it renders as `%!<verb>(MISSING)`. beats blocks
/// `github.com/pkg/errors` with the reason "use `fmt.Errorf` with `%w`
/// instead", and golangci-lint prints that `%w` as `%!w(MISSING)`.
///
/// Only `%[1]…` reaches the argument again. Of such a verb the flags, the width
/// and the precision are ignored here, and `x` is not known.
fn sprintf(format: &str, pkg: &str) -> String {
    let mut out = String::new();
    let mut rest = format;
    let mut arg = 0;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        rest = rest[at + 1..].trim_start_matches(['#', '0', '+', '-', ' ']);
        let mut good = true;
        let mut indexed = arg_number(&mut rest, &mut arg, &mut good);
        // The width, then the precision. `*` wants an int, which `pkg` is not.
        if let Some(r) = rest.strip_prefix('*') {
            rest = r;
            out.push_str("%!(BADWIDTH)");
            arg = (arg + 1).min(1);
            indexed = false;
        } else if number(&mut rest) && indexed {
            good = false;
        }
        // A `.` with nothing behind it is the verb.
        if let Some(r) = rest.strip_prefix('.').filter(|r| !r.is_empty()) {
            rest = r;
            good &= !indexed;
            indexed = arg_number(&mut rest, &mut arg, &mut good);
            if let Some(r) = rest.strip_prefix('*') {
                rest = r;
                out.push_str("%!(BADPREC)");
                arg = (arg + 1).min(1);
                indexed = false;
            } else {
                number(&mut rest);
            }
        }
        if !indexed {
            arg_number(&mut rest, &mut arg, &mut good);
        }
        let Some(verb) = rest.chars().next() else {
            out.push_str("%!(NOVERB)");
            return out;
        };
        rest = &rest[verb.len_utf8()..];
        match verb {
            '%' => out.push('%'),
            _ if !good => out.push_str(&format!("%!{verb}(BADINDEX)")),
            _ if arg > 0 => out.push_str(&format!("%!{verb}(MISSING)")),
            _ => {
                arg = 1;
                match verb {
                    's' | 'v' => out.push_str(pkg),
                    'q' => out.push_str(&quote(pkg)),
                    'T' => out.push_str("string"),
                    _ => out.push_str(&format!("%!{verb}(string={pkg})")),
                }
            }
        }
    }
    out.push_str(rest);
    out
}

/// `parsenum`: whether there was a number.
fn number(rest: &mut &str) -> bool {
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    *rest = &rest[digits..];
    digits > 0
}

/// `(*pp).argNumber`: `[n]`, whether there was one.
fn arg_number(rest: &mut &str, arg: &mut usize, good: &mut bool) -> bool {
    let Some(inner) = rest.strip_prefix('[') else { return false };
    let Some(end) = inner.find(']') else {
        *rest = inner;
        *good = false;
        return false;
    };
    *rest = &inner[end + 1..];
    let n = inner[..end].parse::<usize>().ok().filter(|_| !inner.starts_with('+'));
    // There is one argument.
    if n == Some(1) {
        *arg = 0;
    } else {
        *good = false;
    }
    n.is_some()
}

/// `strings.TrimSpace(strings.Trim(imports[n].Path.Value, "\""))`
/// (gomodguard processor.go): only the double quotes come off, so a raw
/// `` `example.org/m` `` literal matches no blocked module upstream.
fn unquote_import(path: &str) -> &str {
    path.trim_matches('"').trim()
}

fn options_block_logrus() -> GomodguardOptions {
    GomodguardOptions {
        blocked_modules: vec![BlockedModule {
            module: "github.com/sirupsen/logrus".into(),
            recommendations: vec!["log/slog".into()],
            reason: "use log/slog".into(),
        }],
        ..GomodguardOptions::default()
    }
}

fn options_local_replace() -> GomodguardOptions {
    GomodguardOptions { local_replace_directives: true, ..GomodguardOptions::default() }
}

fn run_v1(pass: &mut Pass<'_>, default: GomodguardOptions) -> Result<Option<AnalysisResult>, RunError> {
    let opts = pass.settings::<GomodguardOptions>("gomodguard").cloned().unwrap_or(default);
    if (GomodguardOptions { work_dir: opts.work_dir.clone(), ..GomodguardOptions::default() }) == opts {
        return Ok(None);
    }
    let gomod = gomod_path(opts.work_dir.as_deref(), &pass.pkg().dir).and_then(|path| parse_gomod(&path));
    if let Some(gomod) = gomod {
        report(pass, &blocked_v1(&opts, &gomod));
    }
    Ok(None)
}

fn run_v2(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let Some(opts) = pass.settings::<GomodguardV2Options>("gomodguard_v2").cloned() else {
        return Ok(None);
    };
    let nothing_set = opts.allowed.is_empty() && opts.blocked.is_empty() && !opts.local_replace_directives;
    if nothing_set || init_matchers(&opts).is_err() {
        return Ok(None);
    }
    let Some(path) = gomod_path(opts.work_dir.as_deref(), &pass.pkg().dir) else {
        return Ok(None);
    };
    if let Some(gomod) = parse_gomod(&path) {
        let wd = opts.work_dir.as_deref().or(path.parent()).unwrap_or(Path::new("."));
        report(pass, &blocked_v2(&opts, &gomod, wd));
    }
    Ok(None)
}

/// `Processor.ProcessFiles`.
fn report(pass: &mut Pass<'_>, blocked: &Blocked) {
    if blocked.0.is_empty() {
        return;
    }
    let fset = pass.fset().clone();
    let mut pending = Vec::new();
    for file in pass.files() {
        if !reads_own_source(&fset, file, &pass.pkg().go_files) {
            continue;
        }
        for imp in &file.imports {
            let pkg = unquote_import(&imp.path.value);
            // `imports[n].Pos()` — `ast.ImportSpec.Pos()` is the *name* when the
            // spec has one, so a blank import reports at the `_`, not at the
            // path literal two columns later.
            let pos = imp
                .name
                .as_ref()
                .map(|n| n.pos().0 as u32)
                .unwrap_or(imp.path.value_pos.0 as u32);
            pending.extend(blocked.reasons(pkg).iter().map(|reason| (pos, sprintf(reason, pkg))));
        }
    }
    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
}

/// Whether the file golangci-lint hands gomodguard for this pass file
/// (`internal.GetGoFileNames` → `goanalysis.GetGoFilePosition`) is this
/// file's own source, so the pass's imports and their `//line`-adjusted
/// positions are what gomodguard's own `os.ReadFile` + `parser.ParseFile`
/// would see.
///
/// - No `.go` name at all (a cgo build-cache file no `//line` maps): skipped
///   upstream.
/// - The adjusted name is the physical file (no `//line` above the package
///   clause, or one naming the file itself): the same source.
/// - A cmd/cgo cooked file, whose package clause `//line` names the original
///   `x.go`: the original holds the same imports at the positions the cooked
///   copy's `//line`s map back to.
/// - Any other `.go` name (`//line other.go:N` above a hand-written package
///   clause): gomodguard reads *that* file. Missing or unparsable, it yields an
///   issue at the zero position that golangci-lint drops, so nothing is
///   reported for this file.
///
/// DEFERRED: a `//line` naming another readable `.go` file makes gomodguard
/// lint that file's imports, and golangci-lint's filename unadjuster then
/// maps their positions back through this file's `//line` to lines that need
/// not exist (measured on 2.16.0: both copies land on the directive's line,
/// at a column taken from the other file). The port reports nothing for such
/// a file, which agrees whenever the named file imports no blocked module.
fn reads_own_source(fset: &FileSet, file: &File, go_files: &[std::path::PathBuf]) -> bool {
    let Some(target) = golinters::go_file_position(fset, file) else {
        return false;
    };
    let Some(ft) = fset.file(file.package) else {
        return false;
    };
    let physical = ft.position_for(file.package, false).filename;
    if target.filename == physical {
        return true;
    }
    let is_source = |name: &str| go_files.iter().any(|p| p.to_string_lossy() == name);
    // The cooked copy lives in the build cache, outside `GoFiles`; the file its
    // `//line` names is one of them.
    !is_source(&physical) && is_source(&target.filename)
}

fn run_default(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    run_v1(pass, GomodguardOptions::default())
}

fn run_block_logrus(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    run_v1(pass, options_block_logrus())
}

fn run_local_replace(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    run_v1(pass, options_local_replace())
}

fn make_analyzer(name: &'static str, run: RunFn) -> Analyzer {
    Analyzer {
        name,
        doc: "Allow and blocklist linter for direct Go module dependencies.",
        url: "https://github.com/ryancurrah/gomodguard",
        run,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| make_analyzer("gomodguard", run_default as RunFn))
}

pub fn analyzer_v2() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| make_analyzer("gomodguard_v2", run_v2 as RunFn))
}

/// Test helper: block `github.com/sirupsen/logrus`.
pub fn analyzer_block_logrus() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| make_analyzer("gomodguard", run_block_logrus as RunFn))
}

/// Test helper: block imports of modules with a local `replace`.
pub fn analyzer_local_replace() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| make_analyzer("gomodguard", run_local_replace as RunFn))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprintf_with_one_argument() {
        for (format, want) in [
            ("`%s` 100% sure % d %5.2f %w", "`p` 100%!s(MISSING)ure %!d(MISSING) %!f(MISSING) %!w(MISSING)"),
            ("%s %[1]s %[1]q %[1]d", "p p \"p\" %!d(string=p)"),
            ("%s %*d %.*d", "p %!(BADWIDTH)%!d(MISSING) %!(BADPREC)%!d(MISSING)"),
            ("%s %! %% %é %[3]v %[x]v", "p %!!(MISSING) % %!é(MISSING) %!v(BADINDEX) %!v(BADINDEX)"),
            ("%s %.", "p %!.(MISSING)"),
            ("%s %", "p %!(NOVERB)"),
        ] {
            assert_eq!(sprintf(format, "p"), want, "{format}");
        }
    }

    #[test]
    fn the_module_a_package_is_from_has_the_say() {
        let mut blocked = Blocked::default();
        for (module, reason) in [("x/a", "outer"), ("x/a/b", "inner"), ("x/a", "again")] {
            blocked.add(module, reason.to_string());
        }
        assert_eq!(blocked.reasons("x/a/b/c"), ["inner"]);
        assert_eq!(blocked.reasons("x/a/bc"), ["outer", "again"]);
        assert!(blocked.reasons("x/a/v2beta/c").is_empty());
    }
}
