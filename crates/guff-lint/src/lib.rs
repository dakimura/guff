//! `guff` (`guff-lint` crate) — multi-linter CLI and analyzer registry.
//!
//! Bundles golangci-lint `standard` preset linters behind a single
//! `guff_runner::run` invocation.

mod build_tags;
pub mod cli;
mod compare;
mod config;
mod config_format;
mod config_types;
mod custom;
mod debug;
mod diff;
mod duration;
mod exclude;
mod fix;
mod format;
mod go_version;
mod listing;
mod nolint;
pub mod nolintlint;
mod pathutil;
mod registry;
mod revive_config;
mod settings;
mod sort_results;
mod typecheck;
mod watch;
mod weak;

pub use config::{
    backup_path, config_search_paths, discover_config, discover_config_for_args, expand_config_path,
    load_config, load_config_under_flags, FlagKeys, migrate_config_file, normalize_linter_name,
    parse_config_str, parse_gofmt_settings, validate_gocritic_options, ConfigError, ConfigFile,
    ConfigV2, ExcludeRule,
    FormatterExclusions, FormattersV2, IssuesConfig, LinterDefault, LinterExclusions,
    LinterFlags, LinterSelection, OutputConfig, RunConfig, SeverityConfig, SeverityRule, CONFIG_FILE_NAMES,
    DEPRECATED_LINTERS, FORMATTER_NAMES,
};

pub use custom::{
    build_custom, discover_custom_config, generate_custom_project, load_custom_config,
    parse_custom_config, resolve_guff_src, BuildCustomOptions, CustomError, CustomGclConfig,
    CustomPluginEntry, CUSTOM_CONFIG_NAMES,
};

pub use duration::parse_go_duration;
pub use exclude::{
    default_exclude_patterns, issue_from_cached, issues_from_cached_diagnostic, process_diagnostics, DefaultExcludePattern, Issue,
    IssueFilter, DEFAULT_EXCLUDE_DIRS,
};
pub use format::{
    format_diagnostic_text, format_issue_text, formats_from_output_config,
    print_issues, resolve_out_formats, use_color, CheckstyleFormatter, ColorWhen, FormatFlag, Formats, Formatter,
    GithubActionsFormatter, JsonFormatter, JsonReport, JsonWarning, OutputFormatKind, OutputSpec,
    PrinterOptions, SarifFormatter, TabFormatter, TextFormatter,
};
pub use listing::linter_description;
pub use nolint::{NolintIndex, NOLINTLINT_NAME};
pub use nolintlint::NolintlintStyle;
pub use pathutil::{format_issue_path, PathMode};
pub use registry::{
    analyzers_for_linter, analyzers_for_linter_with_settings,
    is_meta_linter, linter_name_for_analyzer, resolve_linters, resolve_linters_with_settings, standard_analyzers,
    KNOWN_LINTER_NAMES, STANDARD_LINTER_NAMES,
};
pub use fix::{apply_fixes, FixError};
pub use settings::{
    BodycloseSettings, CustomLinterConfig, DepguardDenySetting, DepguardRuleSetting,
    DepguardSettings, DupwordSettings, ErrcheckSettings, ErrchkjsonSettings, FuncorderSettings,
    GodoclintMaxLenOptions, GodoclintRequireDocOptions, GodoclintRuleOptions,
    GodoclintSettings, GodoclintStartWithNameOptions, GodotSettings, GodoxSettings,
    GomoddirectivesSettings,
    GovetSettings, LinterSettings, ReviveRuleSetting, ReviveSettings, RowserrcheckSettings,
    StaticcheckSettings, VarnamelenSettings, WrapcheckSettings,
};

/// golangci-lint version this release targets for config / finding-set parity.
///
/// guff uses its own SemVer; bump this when the compatibility pin moves.
pub const GOLANGCI_LINT_COMPAT: &str = "2.16.0";

/// Version string of a binary built by `guff custom`, set by its generated
/// `main` before [`cli::main`] runs (see [`set_custom_gcl_hash`]).
static CUSTOM_VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Package version (`CARGO_PKG_VERSION`), for `guff version --short`, the
/// banner and the issues-cache salt. A `guff custom` binary reports
/// `<ver>-custom-gcl-<hash>` instead, like golangci-lint's custom builds.
pub fn guff_version() -> &'static str {
    match CUSTOM_VERSION.get() {
        Some(v) => v.as_str(),
        None => env!("CARGO_PKG_VERSION"),
    }
}

/// Called by the `main` that `guff custom` generates, with the plugin hash
/// from `custom::plugins_version_hash`: from then on [`guff_version`] is
/// golangci-lint's `createVersion` shape, so a plugin whose source or version
/// changed gets a new version string and a new issues-cache salt. An empty
/// hash, or a second call, leaves the version alone.
#[doc(hidden)]
pub fn set_custom_gcl_hash(hash: &str) {
    if hash.is_empty() {
        return;
    }
    let _ = CUSTOM_VERSION.set(custom::custom_version(env!("CARGO_PKG_VERSION"), hash));
}

/// Default one-line version banner, matching golangci-lint's style plus compat pin.
pub fn version_banner() -> String {
    format!(
        "guff has version {} (golangci-lint compat {})",
        guff_version(),
        GOLANGCI_LINT_COMPAT
    )
}

/// Exit code when the configuration selects nothing to run — no linters and no
/// formatters (golangci-lint's "Running error: no linters enabled" uses 3).
pub const EXIT_NO_LINTERS: i32 = 3;

/// Exit code when guff refuses to start on the given configuration
/// (golangci-lint's `exitcodes.Failure`). Same value as [`EXIT_NO_LINTERS`];
/// named separately because "I will not run this config" and "this config runs
/// nothing" are different answers to the user.
pub const EXIT_CONFIG_ERROR: i32 = 3;

/// Exit code when an analyzer fails the run (golangci-lint's `Running error:
/// can't run linter goanalysis_metalinter`, `exitcodes.Failure`) — see
/// `guff_analysis::run_failure`.
pub const EXIT_RUN_FAILURE: i32 = 3;

/// Exit code when the run printed no issue but logged an error
/// (golangci-lint's `exitcodes.ErrorWasLogged`), e.g. a path argument
/// `go list` could not find.
pub const EXIT_ERROR_WAS_LOGGED: i32 = 7;

/// Exit code when the arguments leave nothing to lint (golangci-lint's
/// `exitcodes.NoGoFiles`), e.g. a directory with no `.go` file.
pub const EXIT_NO_GO_FILES: i32 = 5;

/// Exit code when `--timeout` / `run.timeout` is exceeded (golangci-lint uses 4).
pub const EXIT_TIMEOUT: i32 = 4;

/// Exit code for any error a command returns (golangci-lint's
/// `exitcodes.Failure`): `cmd/golangci-lint/main.go` ends every `Execute`
/// error — a config that does not load, a bad flag value, an unknown flag or
/// command — with `os.Exit(exitcodes.Failure)`, whatever the subcommand.
pub const EXIT_FAILURE: i32 = 3;

/// `exitcodes.NoConfigFileDetected`: `config path` without a config file.
pub const EXIT_NO_CONFIG_FILE: i32 = 6;

/// Exit code of Go's `log.Fatal`, which golangci-lint reaches when
/// `internal/go/cache.initDefaultCache` cannot locate a cache directory.
pub const EXIT_LOG_FATAL: i32 = 1;

/// Default `run.timeout`: none, like golangci-lint v2 (v1's was `1m`).
pub const DEFAULT_TIMEOUT: &str = "0";

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::sync::mpsc;
use std::time::Duration;

use guff_analysis::{Analyzer, SettingsBag};
use guff_packages::{
    load_for_go_analysis, load_graph, typecheck_roots_with_prebuilt_seed, Config, ErrorKind, LoadMode,
    TypecheckEnv, start_seed_speculation,
};
use guff_runner::{
    build_salt, default_cache_dir, detect_go_version, run_on_packages, GoEnvProbe, HashMode, IssueCache,
    RunnerError, RunnerOptions, RunResult,
};

/// Options for [`run_linters`].
#[derive(Debug, Clone)]
pub struct LintOptions {
    pub patterns: Vec<String>,
    pub analyzers: Vec<&'static Analyzer>,
    pub sequential: bool,
    /// Exit code when at least one diagnostic is found (golangci `--issues-exit-code`).
    pub issues_exit_code: i32,
    /// `run.build-tags` / `--build-tags` as written; split as cmd/go splits
    /// `-tags` before use.
    pub build_tags: Vec<String>,
    /// `run.modules-download-mode` / `--modules-download-mode`, passed to
    /// `go list` as `-mod=<mode>`. `None` (or empty) leaves `go` its default.
    pub modules_download_mode: Option<String>,
    /// Include test packages (`run.tests`).
    pub tests: bool,
    /// Post-processing filter (`issues` + `severity`).
    pub filter: IssueFilter,
    /// Per-linter settings (`linters.settings` / `linters-settings`).
    pub settings: std::sync::Arc<SettingsBag>,
    /// Canonical fingerprint of the raw `linters.settings` YAML, used in the
    /// issues-cache salt.
    ///
    /// [`SettingsBag`] is type-erased, so its `Debug` can only name the keys —
    /// fingerprinting that alone made every settings *value* invisible to the
    /// cache, and `guff run` served stale diagnostics after a config edit.
    /// Empty means "no linter settings" (or a caller that never set it), which
    /// simply salts as the empty string.
    pub settings_fingerprint: String,
    /// Whole-run timeout. [`Duration::ZERO`] / `None` means no timeout.
    pub timeout: Option<Duration>,
    /// Requested concurrency (`-j` / `run.concurrency`).
    ///
    /// `Some(1)` forces sequential. Values `> 1` (or `None` and `Some(0)`, with
    /// available parallelism) size the runner's rayon thread pool.
    pub concurrency: Option<usize>,
    /// Output formats (`--out-format`, default `[Text]` on stdout).
    /// Each entry may include a file path (`format:path`).
    pub out_formats: Vec<OutputSpec>,
    /// Use persistent issues cache (default true). Disable with `--no-cache`.
    pub use_cache: bool,
    /// Override cache directory (`GUFF_CACHE` / `GOLANGCI_LINT_CACHE` otherwise).
    pub cache_dir: Option<std::path::PathBuf>,
    /// Apply the first suggested fix for each diagnostic to source files (`--fix`).
    pub fix: bool,
    /// Optional formatter diagnostics for `guff run` (golangci `formatters`).
    /// When set, unformatted files are reported as issues (or fixed with `fix`).
    pub formatters: Option<FormatterRunConfig>,
    /// golangci `output.path-mode` (default: relative to cwd).
    pub path_mode: PathMode,
    /// golangci `output.path-prefix`.
    pub path_prefix: Option<String>,
    /// golangci `output.show-stats` / `--show-stats`: after the report, print
    /// `0 issues.` or `N issues:` with one `* linter: n` line per linter to
    /// `out` (stdout), like `runCommand.printStats`. The CLI defaults it to
    /// true as upstream does; the library default is false.
    pub show_stats: bool,
}

/// A place [`FormatterRunConfig::paths`] names: a file, the files of a
/// directory, or with `recursive` everything below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatRoot {
    pub path: std::path::PathBuf,
    pub recursive: bool,
}

/// Formatter configuration for `guff run` diagnostics (golangci `formatters`).
///
/// Held as plain data (all fields `Clone`) so [`LintOptions`] stays cloneable;
/// the formatters are built lazily during the run.
#[derive(Debug, Clone)]
pub struct FormatterRunConfig {
    /// Implemented formatter names in `enable` order (gofmt/gofumpt/…/swaggo).
    pub enable: Vec<String>,
    pub gofmt: guff_fmt::GofmtOptions,
    pub gofumpt: guff_fmt::GofumptOptions,
    pub goimports: guff_fmt::GoimportsOptions,
    pub gci: guff_fmt::GciOptions,
    pub golines: guff_fmt::GolinesOptions,
    pub generated: guff_fmt::GeneratedMode,
    /// `formatters.exclusions.paths`. The issue filter has them as exclusion
    /// rules, as upstream; skipping the files here saves formatting them.
    pub exclude: Option<guff_fmt::PathExclusion>,
    /// Where to look for files before the packages are loaded, from the run
    /// patterns. What is reported does not depend on it.
    pub paths: Vec<FormatRoot>,
    /// Enable `${GUFF_CACHE}/fmt_check` warm cache (off with `--no-cache`).
    pub use_format_cache: bool,
    /// Explicit cache root (same as issue cache). `None` → env / default.
    pub cache_dir: Option<std::path::PathBuf>,
    /// golangci `run.tests` — when false, skip `*_test.go` format diagnostics.
    pub include_tests: bool,
    /// golangci `run.build-tags` for build-constraint filtering.
    pub build_tags: Vec<String>,
}

/// The format checks of the files the run patterns seem to name, made while
/// the packages load. [`Self::report`] keeps what upstream would have said.
struct FormatChecks {
    /// Absolute, as the package listing names them.
    files: HashSet<std::path::PathBuf>,
    checked: guff_fmt::FilesCheck,
}

/// Check formatting for `guff run`, over the files [`FormatterRunConfig::paths`]
/// lead to.
///
/// Each enabled formatter is checked independently (matching golangci, which
/// runs one analyzer per formatter), so issues are attributed to the specific
/// formatter.
fn run_format_checks(cfg: &FormatterRunConfig) -> Result<FormatChecks, RunError> {
    // One tree walk + one read per file for all formatters (B-10). Attribution
    // stays per-formatter (golangci-style). Native gci+gofumpt also share a
    // skip-object parse inside `check_files_multi`.
    let detail = crate::debug::detailed();
    let t_collect = std::time::Instant::now();
    let cwd = guff_build::getwd().map_err(RunError::Io)?;
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for root in &cfg.paths {
        // `..` is resolved in the path's text, as `go list` does: under a
        // symlinked directory the file system would lead elsewhere.
        let path = if root.path.components().any(|c| c == std::path::Component::ParentDir) {
            guff_build::join_clean(&cwd, &root.path)
        } else {
            root.path.clone()
        };
        // A directory that cannot be walked is `go list`'s to complain about.
        let found = guff_fmt::Runner::collect_package_files(&path, root.recursive).unwrap_or_default();
        files.extend(found.into_iter().filter(|f| seen.insert(guff_build::join_clean(&cwd, f))));
    }
    if detail {
        eprintln!(
            "guff:     format collect_paths {:.2}s ({} files, {} roots)",
            t_collect.elapsed().as_secs_f64(),
            files.len(),
            cfg.paths.len(),
        );
    }
    let mut checked = check_format(cfg, &files, false)?;
    // `PathAbsoluter`: the paths here are what the walk from `.` spells
    // (`./a.go`), and `uniq-by-line` compares them with the analysis'.
    let abs = |p: &std::path::Path| guff_build::join_clean(&cwd, p);
    for f in &mut checked.findings {
        f.file = abs(f.file.as_ref()).to_string_lossy().into_owned();
    }
    for (path, _) in &mut checked.errors {
        *path = abs(path);
    }
    for path in &checked.constrained {
        seen.remove(&abs(path));
    }
    Ok(FormatChecks { files: seen, checked })
}

/// Run the enabled formatters over `files`. `loaded` says they are known to
/// belong to a package, whatever their build constraints look like.
fn check_format(
    cfg: &FormatterRunConfig,
    files: &[std::path::PathBuf],
    loaded: bool,
) -> Result<guff_fmt::FilesCheck, RunError> {
    use guff_fmt::{format_cache_dir_from_env, FormatCheckCache, MetaFormatter, RunnerOptions};

    let format_cache = if cfg.use_format_cache {
        let dir = format_cache_dir_from_env()
            .or_else(|| cfg.cache_dir.clone())
            .or_else(|| default_cache_dir().ok());
        dir.and_then(|d| FormatCheckCache::open(d).ok())
    } else {
        None
    };
    let meta = MetaFormatter::new(
        &cfg.enable,
        cfg.gofmt.clone(),
        cfg.gofumpt.clone(),
        cfg.goimports.clone(),
        cfg.gci.clone(),
        cfg.golines.clone(),
    )
    .map_err(|e| RunError::Message(e.to_string()))?;
    let formatters = meta.into_formatters();
    let runner_opts = RunnerOptions {
        exclude: cfg.exclude.clone(),
        generated: cfg.generated,
        format_cache,
        include_tests: cfg.include_tests,
        build_tags: build_tags::split(&cfg.build_tags).unwrap_or_default(),
        filter_build_constraints: !loaded,
        // The checks read every file of the linted directories, usually while
        // the package graph loads; the issue cache keys the root packages by
        // the same files' contents (PERF V9-83). A no-op outside the run's
        // stash scope and once the type check has released it.
        on_read: (!loaded).then_some(offer_format_read as fn(std::path::PathBuf, Vec<u8>)),
        ..Default::default()
    };
    let t_fmt = std::time::Instant::now();
    let checked = guff_fmt::check_files_multi_each(&formatters, files, &runner_opts);
    if crate::debug::detailed() {
        let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for f in &checked.findings {
            *counts.entry(f.formatter.as_str()).or_default() += 1;
        }
        let summary: Vec<String> = cfg
            .enable
            .iter()
            .map(|n| format!("{n}={}", counts.get(n.as_str()).copied().unwrap_or(0)))
            .collect();
        eprintln!(
            "guff:     format multi {:.2}s ({} files, {} formatters; unformatted {})",
            t_fmt.elapsed().as_secs_f64(),
            files.len(),
            formatters.len(),
            summary.join(", "),
        );
        for line in guff_fmt::format_stage_report() {
            eprintln!("{line}");
        }
    }
    Ok(checked)
}

impl FormatChecks {
    /// Add the issues for unformatted files to `issues`, the analysis' own.
    ///
    /// golangci-lint's formatters are analyzers over `pass.Files`, so they see
    /// the files of the loaded packages (`packages`, the run's roots) and no
    /// others. The checks started from paths instead, which is not the same
    /// set: what they found elsewhere (a directory go.mod's `ignore` names,
    /// one outside the main module) is dropped, and loaded files they did not
    /// come across (`./o...`, a symlink, `node_modules`) are checked now.
    ///
    /// The issues have not been through the filter: the caller has one
    /// [`IssueFilter::apply`] for all, so that `//nolint:gofumpt` marks
    /// correctly and `--fix` formats only what is left.
    fn report(
        self,
        cfg: &FormatterRunConfig,
        packages: &[std::sync::Arc<guff_packages::Package>],
        issues: &mut Vec<Issue>,
    ) -> Result<(), RunError> {
        // `go_files`, not `compiled_go_files`: the files a cgo package compiles
        // are cmd/go's, and upstream maps them back (`GetGoFilePosition`).
        let loaded: HashSet<&std::path::Path> =
            packages.iter().flat_map(|p| &p.go_files).map(|p| p.as_path()).collect();
        let guff_fmt::FilesCheck { mut findings, mut errors, .. } = self.checked;
        findings.retain(|f| loaded.contains(std::path::Path::new(&f.file)));
        errors.retain(|(path, _)| loaded.contains(path.as_path()));

        let mut missed: Vec<std::path::PathBuf> = loaded
            .iter()
            .filter(|p| !self.files.contains(**p))
            .map(|p| p.to_path_buf())
            .collect();
        if !missed.is_empty() {
            missed.sort_unstable();
            let more = check_format(cfg, &missed, true)?;
            findings.extend(more.findings);
            errors.extend(more.errors);
            let rank = |name: &str| cfg.enable.iter().position(|n| n == name);
            findings.sort_by(|a, b| {
                (rank(&a.formatter), &a.file, a.line).cmp(&(rank(&b.formatter), &b.file, b.line))
            });
        }
        // A package that does not parse is ill-typed, and no analyzer runs on
        // it: the `typecheck` issue is the whole report.
        if !issues.iter().any(|i| i.from_linter == "typecheck") {
            if let Some((_, e)) = errors.into_iter().next() {
                return Err(RunError::Message(e.to_string()));
            }
        }
        issues.extend(findings.into_iter().map(|f| {
            issue_from_cached(
                &f.formatter,
                &f.file,
                f.line,
                1,
                "File is not properly formatted",
                "",
                "",
                // golangci-lint leaves a formatter issue's severity empty — gosec
                // is the only linter it attaches one to by default. Hardcoding
                // "error" here made every formatter finding differ from upstream in
                // a field the finding-set diff does not key on, so only the
                // check-level golden could see it.
                "",
            )
        }));
        Ok(())
    }
}

/// `RunnerOptions::on_read` for the format checks: hand a file's bytes to the
/// package load's source stash under the path the load knows it by.
///
/// The checks name files as their tree walk found them (`./x/y.go` for the
/// default `./...`); the listing names them `go list`-style, the logical
/// working directory joined and cleaned (`guff_build::wd`). Both are read
/// relative to the same directory, so the joined path is the file the checks
/// read — except across `..`: the read resolves it physically and the join
/// lexically, so under a symlinked working directory the two can name
/// different files. Such paths are not offered. The working directory is
/// looked up once: `abs_path` would stat `$PWD` and `.` for every file.
fn offer_format_read(path: std::path::PathBuf, bytes: Vec<u8>) {
    static WD: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return;
    }
    let path = if path.is_absolute() {
        guff_build::clean_path(&path)
    } else {
        match WD.get_or_init(|| guff_build::getwd().ok()) {
            Some(wd) => guff_build::join_clean(wd, &path),
            None => return,
        }
    };
    guff_packages::source_stash::offer(path, bytes);
}

/// Hybrid cold path is on by default. `GUFF_DEP_SOURCE=0` / `false` / `off` opts
/// out to the legacy export-data dependency seed; any other value (or unset)
/// keeps hybrid enabled.
fn dep_source_enabled() -> bool {
    match std::env::var("GUFF_DEP_SOURCE") {
        Ok(v) => {
            let v = v.trim();
            !(v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("off"))
        }
        Err(_) => true,
    }
}

impl LintOptions {
    pub fn standard(patterns: Vec<String>) -> Self {
        Self {
            patterns,
            analyzers: standard_analyzers(),
            sequential: false,
            issues_exit_code: 1,
            build_tags: Vec::new(),
            modules_download_mode: None,
            tests: false,
            settings_fingerprint: String::new(),
            filter: IssueFilter::default(),
            settings: std::sync::Arc::new(SettingsBag::default()),
            timeout: None,
            concurrency: None,
            out_formats: vec![OutputSpec::new(OutputFormatKind::Text)],
            use_cache: true,
            cache_dir: None,
            fix: false,
            formatters: None,
            path_mode: PathMode::Rel,
            path_prefix: None,
            show_stats: false,
        }
    }
}

/// Analyzers that read `ast::Ident.obj` (filled by parser object resolution).
///
/// When none of them is enabled, target parse can set
/// [`TypecheckEnv::skip_object_resolution`] (P0-3) and skip the walk.
///
/// **An analyzer missing from this list does not fail — it goes quiet.** The
/// field is simply `None` for every identifier, so whatever the analyzer asks
/// of it answers "no". `testinggoroutine` was written, tested against the
/// golden tier, and found short by exactly one finding for this reason: the one
/// shape whose region is reached through `Ident.obj` (`fn := func(){…}; go fn()`).
/// `promlinter` cost eight findings on cert-manager the same way: it resolves
/// `Namespace: namespace` through `Obj.Decl`, and an unresolved name makes the
/// whole `Opts` literal unparseable, so the metric is dropped rather than
/// mis-named.
const AST_OBJECT_RESOLUTION_ANALYZERS: &[&str] =
    &["ineffassign", "maintidx", "testinggoroutine", "promlinter", "gocognit"];

fn analyzers_need_ast_object_resolution(analyzers: &[&Analyzer]) -> bool {
    analyzers
        .iter()
        .any(|a| AST_OBJECT_RESOLUTION_ANALYZERS.contains(&a.name))
}

/// For an analyzer a module plugin built, whether the plugin asks for syntax
/// only: `PluginModuleBuilder` then skips `WithLoadForGoAnalysis()` as well.
fn plugin_is_syntax(analyzer: &Analyzer) -> Option<bool> {
    guff_plugin::analyzer_load_mode(analyzer).map(|mode| mode == guff_plugin::LoadMode::Syntax)
}

/// Whether golangci-lint would load this run with `LoadModeSyntax`: every
/// enabled analyzer belongs to a linter of the `fast` set (the linters built
/// without `WithLoadForGoAnalysis()`, [`crate::registry::FAST_LINTER_NAMES`]).
/// Such a run is never type-checked upstream, so a type error must not make a
/// package ill-typed ([`TypecheckEnv::syntax_only_run`]).
fn analyzers_are_syntax_only(analyzers: &[&Analyzer]) -> bool {
    let fast: HashSet<&'static str> = crate::registry::FAST_LINTER_NAMES
        .iter()
        .filter_map(|n| crate::registry::all_analyzers_for_linter(n))
        .flatten()
        .map(|a| a.name)
        .collect();
    analyzers.iter().all(|a| plugin_is_syntax(a).unwrap_or_else(|| fast.contains(a.name)))
}

/// Linters golangci-lint 2.15.0 builds without `WithLoadForGoAnalysis()` that
/// are not in the `fast` set: revive (`ConsiderSlow()` alone) and the
/// formatters, which are linters too (`lintersdb/builder_linter.go`).
const NO_EXPORT_DATA_SLOW_LINTERS: &[&str] =
    &["revive", "gci", "gofmt", "gofumpt", "golines", "goimports", "swaggo"];

/// Whether golangci-lint's go/packages load asks for export data: the mode is
/// the union of the enabled linters' (`findLoadMode`), and only
/// `WithLoadForGoAnalysis()` adds `NeedExportFile`. Not
/// [`analyzers_are_syntax_only`]: revive is slow but loads no export data, so
/// a revive-only run is still a syntax load to go/packages.
fn upstream_load_uses_export_data(analyzers: &[&Analyzer]) -> bool {
    let no_export: HashSet<&'static str> = crate::registry::FAST_LINTER_NAMES
        .iter()
        .chain(NO_EXPORT_DATA_SLOW_LINTERS)
        .filter_map(|n| crate::registry::all_analyzers_for_linter(n))
        .flatten()
        .map(|a| a.name)
        .collect();
    !analyzers.iter().all(|a| plugin_is_syntax(a).unwrap_or_else(|| no_export.contains(a.name)))
}

/// Linters golangci-lint 2.15.0 builds with `WithLoadMode(goanalysis.LoadModeSyntax)`
/// (`pkg/golinters/*/`; every other linter there says `LoadModeTypesInfo`).
///
/// Not the `fast` preset: revive, misspell, ineffassign, lll, mnd and others
/// are loaded for go/analysis (`WithLoadForGoAnalysis()`) yet ask the runner
/// for syntax only. The runner takes the largest mode of the enabled set
/// (`MetaLinter.getLoadMode`), and below `LoadModeTypesInfo`
/// `loadFromSource` returns after parsing — no root is type-checked, so a
/// dependency that fails to list never becomes `could not import`.
const SYNTAX_LOAD_MODE_LINTERS: &[&str] = &[
    "asciicheck", "bidichk", "copyloopvar", "cyclop", "decorder", "depguard",
    "dogsled", "dupl", "dupword", "embeddedstructfieldcheck", "funcorder",
    "funlen", "gocheckcompilerdirectives", "gochecknoinits", "gocognit",
    "gocyclo", "godoclint", "godot", "godox", "goheader", "gomoddirectives",
    "gomodguard", "gomodguard_v2", "goprintffuncname", "grouper", "inamedparam",
    "ineffassign", "interfacebloat", "iotamixing", "lll", "maintidx", "misspell",
    "mnd", "nakedret", "nestif", "nlreturn", "nolintlint", "nosprintfhostport",
    "promlinter", "revive", "tagalign", "testableexamples", "testpackage",
    "unqueryvet", "usestdlibvars", "whitespace", "wsl",
];

/// Whether golangci-lint's runner would type-check the roots of this run:
/// some enabled analyzer belongs to a linter outside
/// [`SYNTAX_LOAD_MODE_LINTERS`].
fn analyzers_type_check_roots(analyzers: &[&Analyzer]) -> bool {
    let syntax: HashSet<&'static str> = SYNTAX_LOAD_MODE_LINTERS
        .iter()
        .filter_map(|n| crate::registry::all_analyzers_for_linter(n))
        .flatten()
        .map(|a| a.name)
        .collect();
    !analyzers.iter().all(|a| plugin_is_syntax(a).unwrap_or_else(|| syntax.contains(a.name)))
}

/// The settings the analyzers get. guff has types in every run, upstream only
/// where [`analyzers_type_check_roots`]: without them unqueryvet takes no call
/// for one of a SQL builder.
fn settings_for_load_mode(opts: &LintOptions) -> std::sync::Arc<SettingsBag> {
    if analyzers_type_check_roots(&opts.analyzers)
        || !opts.analyzers.iter().any(|a| a.name == "unqueryvet")
    {
        return std::sync::Arc::clone(&opts.settings);
    }
    let mut options = opts
        .settings
        .get::<guff_style::UnqueryvetOptions>("unqueryvet")
        .cloned()
        .unwrap_or_default();
    options.check_sql_builders = false;
    let mut settings = SettingsBag::clone(&opts.settings);
    settings.insert("unqueryvet", options);
    std::sync::Arc::new(settings)
}

/// The same question for revive, which cannot be answered from the analyzer
/// list alone: only one *rule* of it reads `Ident.obj` (`defer`'s `methodCall`
/// sub-case), and whether that sub-case runs depends on the rule's arguments.
///
/// Asking precisely keeps the resolution walk off for configurations that
/// enable revive but cannot use it — tailscale is one, and the walk costs it
/// about 0.2s of 5.2s.
fn revive_needs_ast_object_resolution(opts: &LintOptions) -> bool {
    if !opts.analyzers.iter().any(|a| a.name == "revive") {
        return false;
    }
    guff_revive::needs_ast_object_resolution(opts.settings.get("revive"))
}

/// Load packages and run analyzers. Returns diagnostics and non-zero exit hint.
pub fn run_linters(opts: &LintOptions) -> Result<LintResult, RunnerError> {
    guff_runner::init_rayon_global_stack();
    // The metadata load lists every package (reading each short `.go` file
    // whole) and the analysis load type-checks them; the scope lets the second
    // take the first's bytes instead of reopening ~17k files on a cold
    // prometheus run (V9-21). Leftovers are dropped when it ends.
    let _stash = guff_packages::source_stash::Scope::enter();
    let prepared = prepare_linter_run(opts)?;
    run_linters_on_graph(opts, &prepared.graph, prepared.cache, prepared.speculate_job)
}

/// Metadata-only package graph (`go list`), shared by one-shot and `--watch`.
#[derive(Clone)]
pub struct MetadataGraph {
    pub roots: Vec<std::sync::Arc<guff_packages::Package>>,
    pub all_packages: Vec<std::sync::Arc<guff_packages::Package>>,
}

pub(crate) struct PreparedLint {
    pub(crate) graph: MetadataGraph,
    pub(crate) cache: Option<std::sync::Arc<IssueCache>>,
    pub(crate) speculate_job: Option<guff_packages::SpeculativeSeedJob>,
}

/// golangci-lint's `PackageLoader.makeBuildFlags`, minus `-buildvcs=false`:
/// the build tags, then `-mod=<run.modules-download-mode>`.
///
/// Tags are spelled `-tags=a,b` where upstream passes `-tags`, `a b`: cmd/go
/// splits either into the same list, and the native lister reads only this
/// spelling. A value cmd/go refuses keeps upstream's spelling, which the native
/// lister leaves to `go list`, so the run fails the way upstream's does.
/// `-buildvcs=false` is left out because `go list`
/// stamps VCS information only for `-export` or the `Stale` fields, and the
/// native lister refuses any flag it does not model.
fn go_build_flags(build_tags: &[String], modules_download_mode: Option<&str>) -> Vec<String> {
    let mut flags = Vec::new();
    if !build_tags.is_empty() {
        match build_tags::split(build_tags) {
            // No tag left is still `-tags=`: it overrides `GOFLAGS=-tags=…`.
            Some(tags) => flags.push(format!("-tags={}", tags.join(","))),
            None => flags.extend(["-tags".to_string(), build_tags::joined(build_tags)]),
        }
    }
    if let Some(mode) = modules_download_mode.filter(|m| !m.is_empty()) {
        flags.push(format!("-mod={mode}"));
    }
    flags
}

fn metadata_and_full_cfg(opts: &LintOptions) -> (Config, Config, LoadMode, bool, bool) {
    let build_flags = go_build_flags(&opts.build_tags, opts.modules_download_mode.as_deref());
    let sequential = opts.sequential || opts.concurrency == Some(1);
    let analysis_mode = load_for_go_analysis();
    let metadata_mode = LoadMode::NEED_NAME
        | LoadMode::NEED_FILES
        | LoadMode::NEED_COMPILED_GO_FILES
        | LoadMode::NEED_IMPORTS
        | LoadMode::NEED_DEPS
        | LoadMode::NEED_EXPORT_FILE
        | LoadMode::NEED_MODULE;
    let dep_source = dep_source_enabled();
    let upstream_export_data = upstream_load_uses_export_data(&opts.analyzers);
    let meta_cfg = Config {
        mode: metadata_mode,
        build_flags: build_flags.clone(),
        tests: opts.tests,
        disable_cache: !opts.use_cache,
        dep_source,
        upstream_export_data,
        deps_api_only: true,
        ..Config::default()
    };
    let full_cfg = Config {
        mode: analysis_mode,
        build_flags,
        tests: opts.tests,
        disable_cache: !opts.use_cache,
        dep_source,
        upstream_export_data,
        ..Config::default()
    };
    (meta_cfg, full_cfg, analysis_mode, dep_source, sequential)
}

pub(crate) fn prepare_linter_run(opts: &LintOptions) -> Result<PreparedLint, RunnerError> {
    let (meta_cfg, _full_cfg, _analysis_mode, dep_source, sequential) = metadata_and_full_cfg(opts);
    let timing = crate::debug::enabled();
    let t0 = std::time::Instant::now();

    let mut speculate_env = TypecheckEnv::from_env(&meta_cfg.resolved_env(), "gc");
    speculate_env.from_source = dep_source;
    speculate_env.parallel = !sequential;
    speculate_env.skip_object_resolution = !analyzers_need_ast_object_resolution(&opts.analyzers)
        && !revive_needs_ast_object_resolution(opts);
    speculate_env.syntax_only_run = analyzers_are_syntax_only(&opts.analyzers);
    speculate_env.compile_errors = upstream_load_uses_export_data(&opts.analyzers);
    let speculate_job = if !opts.use_cache && dep_source {
        start_seed_speculation(&meta_cfg, &opts.patterns, &speculate_env)
    } else {
        None
    };

    // The cache salt's `go env GOOS GOARCH CGO_ENABLED` runs alongside `go list`.
    let go_env_probe = opts
        .use_cache
        .then(|| GoEnvProbe::start(meta_cfg.resolved_env()));
    let (roots, all_packages) =
        load_graph(&meta_cfg, &opts.patterns).map_err(RunnerError::Load)?;
    if let Some(err) = crate::typecheck::package_loader_error(&roots) {
        return Err(RunnerError::Load(err));
    }
    if timing {
        eprintln!(
            "guff: phase load_graph (go list) {:.2}s ({} roots, {} total pkgs)",
            t0.elapsed().as_secs_f64(),
            roots.len(),
            all_packages.len(),
        );
    }

    let cache = if opts.use_cache {
        let go_env = go_env_probe.map(GoEnvProbe::finish).unwrap_or_default();
        open_issue_cache(opts, &go_env).map(|mut c| {
            if let Err(err) = c.set_dep_hashes(&all_packages) {
                eprintln!("guff: cache dep-hash registry failed ({err})");
            }
            std::sync::Arc::new(c)
        })
    } else {
        None
    };

    Ok(PreparedLint {
        graph: MetadataGraph {
            roots,
            all_packages,
        },
        cache,
        speculate_job,
    })
}

/// Analyze a preloaded metadata graph (used by one-shot and `--watch` re-runs).
///
/// `speculate_job` is only set on the first cold `--no-cache` path; watch
/// re-runs pass `None`.
pub(crate) fn run_linters_on_graph(
    opts: &LintOptions,
    graph: &MetadataGraph,
    cache: Option<std::sync::Arc<IssueCache>>,
    speculate_job: Option<guff_packages::SpeculativeSeedJob>,
) -> Result<LintResult, RunnerError> {
    let (_, full_cfg, analysis_mode, dep_source, sequential) = metadata_and_full_cfg(opts);
    let timing = crate::debug::enabled();
    let t1 = std::time::Instant::now();
    let roots = &graph.roots;
    let all_packages = &graph.all_packages;

    // Partition roots into cache hits (issues restored from disk — no parsing)
    // and misses (need type-checking + analysis). Parallelize lookups: each hit
    // path hashes the package's sources + reads a JSON entry (warm ~0.1s serial).
    let mut cached_issues: Vec<Issue> = Vec::new();
    let mut miss_ids: Vec<String> = Vec::new();
    let mut hit_roots: Vec<std::sync::Arc<guff_packages::Package>> = Vec::new();
    // Hit roots are the listing's packages: never type checked this run, so
    // their `ill_typed` says nothing. The cache entry remembers it.
    let mut hits_not_known_to_parse: HashSet<String> = HashSet::new();
    // Among those, the ones the entry records as ill-typed (`Some(true)`).
    let mut hits_ill_typed: HashSet<String> = HashSet::new();
    let mut hits = 0usize;

    enum Part {
        Empty,
        Hit(guff_runner::CachedResult),
        Miss,
    }

    let compile_errors = upstream_load_uses_export_data(&opts.analyzers);
    let parts: Vec<Part> = {
        use rayon::prelude::*;
        roots
            .par_iter()
            .map(|root| {
                if root.compiled_go_files.is_empty() {
                    return Part::Empty;
                }
                match cache
                    .as_ref()
                    .and_then(|c| c.get_cached(root, HashMode::NeedAllDeps).ok())
                {
                    // An ill-typed root's `typecheck` issue is rebuilt from the
                    // type checker's errors every run and is not in the entry
                    // (`unfiltered_issues`), so a hit would drop it and print
                    // the other linters' findings instead (issue #332). Such a
                    // root is checked again; a package that does not compile
                    // is a passing state. Syntax errors are `typecheck`
                    // issues whatever the linters load.
                    Some(diags)
                        if diags.ill_typed == Some(true)
                            && (compile_errors || diags.unparsed != Some(false)) =>
                    {
                        Part::Miss
                    }
                    Some(diags) => Part::Hit(diags),
                    None => Part::Miss,
                }
            })
            .collect()
    };

    // `get_cached` hashed every root file above, reading its bytes; what it
    // saw there tells the nolint index which files it need not read again.
    let files_without_nolint: HashSet<std::path::PathBuf> = cache
        .as_ref()
        .map(|c| {
            roots
                .iter()
                .flat_map(|r| &r.compiled_go_files)
                .filter(|p| c.read_without_nolint(p))
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    for (root, part) in roots.iter().zip(parts) {
        match part {
            Part::Empty => {
                hits += 1;
                hit_roots.push(std::sync::Arc::clone(root));
            }
            Part::Hit(cached) => {
                hits += 1;
                hit_roots.push(std::sync::Arc::clone(root));
                if cached.ill_typed != Some(false) {
                    hits_not_known_to_parse.insert(root.id.clone());
                }
                if cached.ill_typed == Some(true) {
                    hits_ill_typed.insert(root.id.clone());
                }
                for d in cached.diagnostics {
                    issues_from_cached_diagnostic(d, &mut cached_issues);
                }
            }
            Part::Miss => {
                if timing {
                    eprintln!(
                        "guff:   cache miss root id={} path={}",
                        root.id, root.pkg_path
                    );
                }
                miss_ids.push(root.id.clone());
            }
        }
    }

    if timing {
        eprintln!(
            "guff: phase cache setup+partition {:.2}s ({} hits, {} misses)",
            t1.elapsed().as_secs_f64(),
            hits,
            miss_ids.len(),
        );
    }
    let t2 = std::time::Instant::now();

    // Type-check + analyze only the packages that missed the cache.
    // contextcheck needs same-module imported packages typechecked so package
    // facts can be computed — otherwise cross-pkg findings are silently dropped
    // (helm). Other fact producers (modernize, deprecated, …) do not need this
    // expansion; gating on any `fact_types` inflated peak RSS by hundreds of MB
    // on prometheus without changing findings.
    let root_miss_ids = miss_ids.clone();
    let need_fact_pkgs = analyzers_need_same_module_fact_packages(&opts.analyzers);
    // exhaustive's `-i`/`-B` (enumerated v0.18) decide a dependency's enum
    // members and constants over its own syntax, so a module package's
    // facts must reach the packages importing it — also when that package
    // is not a root, or is a root the cache already answered. Without either
    // flag its facts change nothing the scope fallback does not already give.
    // A package outside the module (std included) is not type-checked for
    // this: exhaustive reads its constants' value expressions straight from
    // its files (`exhaustive/foreign.rs`).
    let exhaustive_facts = opts.analyzers.iter().any(|a| a.name == "exhaustive")
        && opts
            .settings
            .get::<guff_style::ExhaustiveOptions>("exhaustive")
            .is_some_and(|o| o.only_iota_constants || o.disregard_constants_bitwise);
    let typecheck_ids = if need_fact_pkgs || exhaustive_facts {
        expand_fact_typecheck_ids(all_packages, &root_miss_ids)
    } else {
        root_miss_ids.clone()
    };
    let mut env = TypecheckEnv::from_env(&full_cfg.resolved_env(), "gc");
    env.from_source = dep_source;
    env.parallel = !sequential;
    env.skip_object_resolution = !analyzers_need_ast_object_resolution(&opts.analyzers)
        && !revive_needs_ast_object_resolution(opts);
    env.syntax_only_run = analyzers_are_syntax_only(&opts.analyzers);
    env.compile_errors = upstream_load_uses_export_data(&opts.analyzers);
    env.build_flags = full_cfg.build_flags.clone();
    let prebuilt = speculate_job.and_then(|job| {
        job.finish_if_matches(all_packages, &typecheck_ids)
            .map(|s| (s.seed, s.fset))
    });
    let mut typed =
        typecheck_roots_with_prebuilt_seed(all_packages, &typecheck_ids, analysis_mode, &env, prebuilt);
    // Nothing reads the listing's bytes after the type check. Entries nobody
    // took (cache-hit roots, export-data deps, cgo originals) would otherwise
    // stay alive through analyze, where peak RSS is.
    guff_packages::source_stash::release();
    // The runner resolves an import stub to the type-checked package of the same
    // id through this table. Handing it the packages instead of rewriting each
    // one's `imports` keeps `Package`'s `Vec<File>` of syntax un-cloned: doing
    // the rewrite cost +36% peak RSS on jaeger, and doing it non-transitively —
    // every import pointing at a pre-rewrite instance whose own imports were
    // still stubs — did not even work.
    let (miss_roots, typed_by_id): (
        Vec<std::sync::Arc<guff_packages::Package>>,
        Option<std::sync::Arc<HashMap<String, std::sync::Arc<guff_packages::Package>>>>,
    ) = {
        // Every run gets the table: printf's wrapper facts, ctrlflow's
        // no-return and purity's pure functions cross from one package of the
        // module to another (`TypedImports` below). Only contextcheck widens
        // it to every fact producer, and to imports that are not roots.
        let by_id: HashMap<String, std::sync::Arc<guff_packages::Package>> = typed
            .iter()
            .map(|p| (p.id.clone(), std::sync::Arc::clone(p)))
            .collect();
        let roots = root_miss_ids
            .iter()
            .filter_map(|id| by_id.get(id).cloned())
            .collect();
        (roots, Some(std::sync::Arc::new(by_id)))
    };
    let typed_imports = if need_fact_pkgs {
        guff_runner::TypedImports::All
    } else if exhaustive_facts {
        guff_runner::TypedImports::Only(&[
            "printf",
            "fact_ctrlflow",
            "fact_purity",
            "fact_nilness",
            "exhaustive",
        ])
    } else {
        guff_runner::TypedImports::Only(&["printf", "fact_ctrlflow", "fact_purity", "fact_nilness"])
    };
    if timing {
        eprintln!(
            "guff: phase typecheck_roots {:.2}s ({} pkgs, {} analyze roots)",
            t2.elapsed().as_secs_f64(),
            typecheck_ids.len(),
            miss_roots.len(),
        );
    }
    guff_packages::report_process("post typecheck_roots");
    guff_packages::report_packages("post typecheck_roots", &miss_roots);
    crate::debug::report_rss_after_collect("post typecheck_roots");
    let t3 = std::time::Instant::now();
    let pack_cache = cache.clone();

    let result = run_on_packages(
        &opts.analyzers,
        &miss_roots,
        &RunnerOptions {
            sequential,
            concurrency: opts.concurrency,
            settings: settings_for_load_mode(opts),
            cache,
            typed_by_id,
            typed_imports,
            // `typed` was type-checked for this run alone (watch re-checks every
            // pass) and nothing below reads the trees: issues, nolint and
            // `--fix` work from positions and `source_files`.
            release_syntax: true,
            ..RunnerOptions::default()
        },
    )
    .map_err(RunnerError::Validate)?;
    // The analyzed roots' entries are written by now; one file then answers
    // every root of the next warm run (PERF V9-87).
    if let Some(c) = &pack_cache {
        c.finish_pack();
    }
    if timing {
        eprintln!(
            "guff: phase analyze (run_on_packages) {:.2}s",
            t3.elapsed().as_secs_f64(),
        );
    }
    guff_packages::report_process("post analyze");
    guff_packages::report_packages("post analyze", &miss_roots);
    crate::debug::report_rss_after_collect("post analyze");

    if crate::debug::enabled() {
        eprintln!(
            "guff: cache hits={} misses={} (lazy: type-checked {} of {} roots)",
            hits,
            root_miss_ids.len(),
            miss_roots.len(),
            roots.len(),
        );
    }

    let mut packages = miss_roots;
    packages.extend(hit_roots);

    // Roots whose dependencies failed to list, as go/types' `could not
    // import` (`typecheck::issues_from_import_failures`). Read off the listed
    // graph, so a cache hit gets them too. A run whose linters all load
    // syntax only never type-checks a root upstream and reports none.
    //
    // With export data, `go list -export` also compiles every dependency, and
    // one that does not compile fails its importers the same way (issue #351).
    //
    // A package with test files only does not build either, though it lists
    // without an error.
    let with_unbuildable;
    let mut all_packages = all_packages;
    if env.compile_errors {
        let mut unbuildable = crate::typecheck::imported_without_go_files(all_packages);
        if !unbuildable.is_empty() {
            // One given as a root says so itself (`logged_package_errors`).
            for root in packages.iter_mut() {
                if let Some(failed) = unbuildable.get(&root.id) {
                    *root = std::sync::Arc::clone(failed);
                }
            }
            let mut all: Vec<_> =
                all_packages.iter().map(|p| unbuildable.remove(&p.id).unwrap_or_else(|| p.clone())).collect();
            all.extend(unbuildable.into_values());
            with_unbuildable = all;
            all_packages = &with_unbuildable;
        }
    }
    let checked_packages;
    let all_packages = if env.compile_errors && analyzers_type_check_roots(&opts.analyzers) {
        checked_packages =
            with_dependency_compile_errors(roots, &packages, all_packages, &env, pack_cache.as_deref());
        checked_packages.as_deref().unwrap_or(all_packages)
    } else {
        all_packages
    };
    let mut withdrawn_errors = crate::typecheck::WithdrawnErrors {
        builds: crate::typecheck::withdrawn_build_errors(&packages, all_packages),
        unparsed: packages
            .iter()
            .filter(|p| p.errors.iter().any(|e| e.kind == ErrorKind::Parse))
            .map(|p| p.id.clone())
            .collect(),
        ..Default::default()
    };
    let import_failures = if analyzers_type_check_roots(&opts.analyzers) {
        withdrawn_errors.cancelled = crate::typecheck::cancelled_roots(&packages, all_packages);
        let importers = crate::typecheck::issues_from_import_failures(roots, all_packages, &withdrawn_errors);
        let base = guff_build::getwd().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let own = crate::typecheck::own_errors_of_importers(&importers, all_packages, &env, &base);
        let of_files = crate::typecheck::type_errors_of_file_arguments(&packages, &importers, &base);
        let mut issues = crate::typecheck::issues_of_importers(importers, own);
        issues.extend(of_files);
        issues
    } else {
        Vec::new()
    };

    let mut filter = opts.filter.clone();
    filter.set_packages_not_known_to_parse(hits_not_known_to_parse);
    filter.set_packages_cached_ill_typed(hits_ill_typed);
    filter.set_files_without_nolint(files_without_nolint);
    Ok(LintResult {
        packages,
        run: result,
        filter,
        cached_issues,
        import_failures,
        withdrawn_errors,
        path_mode: opts.path_mode,
        path_prefix: opts.path_prefix.clone(),
    })
}

/// `all` with the compiler's report added, as a `go list` error, to each
/// main-module package that is not a root and does not compile; `None` when
/// every one compiles (issue #351).
///
/// golangci-lint's `go list -export` compiles every package of the graph, so a
/// broken dependency becomes `could not import` on its importers
/// (`typecheck::issues_from_import_failures`). guff checks its dependencies
/// without function bodies, so it compiles these itself. Only the packages of
/// the main modules and of modules replaced by a local directory: the
/// standard library and the module cache are taken to build, and checking
/// their bodies would cost every run. A `./...` run has no
/// such package at all; the others are answered from the issue cache once
/// checked.
///
/// A function without a body is in the listing already. It gives way to what
/// the type checker says, which stops the compiler first, and to a dependency
/// that failed, for then the package is not built. The cached report leaves it
/// out: an assembly file next to the package decides it, which is not in the
/// key.
///
/// `checked` are the roots with what the type checker said of them. One that
/// fails is a dependency that failed as well, by its path: `P [P.test]` is
/// linted and `P` imported.
fn with_dependency_compile_errors(
    roots: &[std::sync::Arc<guff_packages::Package>],
    checked: &[std::sync::Arc<guff_packages::Package>],
    all: &[std::sync::Arc<guff_packages::Package>],
    env: &TypecheckEnv,
    cache: Option<&IssueCache>,
) -> Option<Vec<std::sync::Arc<guff_packages::Package>>> {
    let id_path = |id: &str| id.split_once(" [").map_or(id, |(path, _)| path).to_string();
    let root_paths: HashSet<String> = roots.iter().map(|r| id_path(&r.id)).collect();
    let lacks_body = |p: &guff_packages::Package| {
        p.errors.iter().any(|e| e.kind == ErrorKind::List && guff_packages::is_missing_body_report(&e.msg))
    };
    let candidates: Vec<&std::sync::Arc<guff_packages::Package>> = all
        .iter()
        .filter(|p| {
            guff_packages::in_local_module(p)
                && !p.id.contains(" [")
                && !p.compiled_go_files.is_empty()
                && !root_paths.contains(&id_path(&p.id))
                && (!p.errors.iter().any(|e| e.kind == ErrorKind::List) || lacks_body(p))
        })
        .collect();
    if candidates.is_empty() && !all.iter().any(|p| p.errors.iter().any(|e| e.kind == ErrorKind::List)) {
        return None;
    }
    let mut reports: HashMap<String, Option<String>> = HashMap::new();
    let mut misses: Vec<String> = Vec::new();
    // The reports name files relative to this (`compile_error`).
    let wd = guff_build::getwd().ok();
    let cache = cache.zip(wd.as_deref());
    for pkg in &candidates {
        match cache.map(|(c, wd)| c.get_compile_check(pkg, wd)) {
            Some(Ok(report)) => {
                reports.insert(pkg.id.clone(), report);
            }
            _ => misses.push(pkg.id.clone()),
        }
    }
    if !misses.is_empty() {
        let mut env = env.clone();
        env.compile_errors = true;
        env.syntax_only_run = false;
        let checked = guff_packages::typecheck_roots(all, &misses, LoadMode::NEED_TYPES, &env);
        for pkg in &checked {
            let report = guff_packages::dependency_compile_error(pkg);
            if let Some((c, wd)) = cache.filter(|_| !guff_packages::compiler_was_not_asked(pkg)) {
                if let Some(listed) = candidates.iter().find(|p| p.id == pkg.id) {
                    let _ = c.put_compile_check(listed, wd, report.as_deref());
                }
            }
            reports.insert(pkg.id.clone(), report);
        }
    }
    // A package whose dependency failed is never built (`go build` stops at
    // the dependency): only the dependency's report shows, through it.
    let failed: HashSet<String> = reports
        .iter()
        .filter(|(_, r)| r.is_some())
        .map(|(id, _)| id.clone())
        .chain(
            all.iter()
                .filter(|p| p.errors.iter().any(|e| e.kind == ErrorKind::List))
                .map(|p| p.id.clone()),
        )
        .collect();
    let failed_roots: HashSet<String> = checked
        .iter()
        .filter(|p| p.errors.iter().any(|e| matches!(e.kind, ErrorKind::List | ErrorKind::Parse)))
        .map(|p| id_path(&p.id))
        .collect();
    let is_built = |p: &guff_packages::Package| {
        !p.deps
            .iter()
            .any(|d| failed.contains(&**d) || (!failed_roots.is_empty() && failed_roots.contains(&id_path(d))))
    };
    // Cgo's error is left to `typecheck::Failures::own_error`.
    let fails_in_build = |p: &guff_packages::Package| {
        !p.cgo_failed
            && p.errors.iter().any(|e| e.kind == ErrorKind::List && e.pos.is_empty() && e.msg.starts_with("# "))
    };
    let mut changed = false;
    let out = all
        .iter()
        .map(|p| {
            let report = reports.get(&p.id).and_then(Option::as_ref).filter(|_| is_built(p));
            let is_root = || root_paths.contains(&id_path(&p.id));
            if report.is_none() && (!fails_in_build(p) || is_root() || is_built(p)) {
                return std::sync::Arc::clone(p);
            }
            changed = true;
            let mut p = guff_packages::Package::clone(p);
            p.errors.retain(|e| e.kind != ErrorKind::List);
            match report {
                Some(report) => crate::typecheck::with_list_error(&p, report.clone()),
                None => std::sync::Arc::new(p),
            }
        })
        .collect();
    changed.then_some(out)
}

/// Whether any enabled analyzer needs same-module import packages typechecked
/// so its package facts can be produced (kkHAIKE/contextcheck `getPkgRoot`).
///
/// Do **not** key this off arbitrary `fact_types`: expanding for every fact
/// producer regresses peak RSS on large corpora (prometheus).
///
/// This note used to say `exhaustive` belongs here, because a `switch` over an
/// enum declared in another package saw no members and so was never
/// non-exhaustive — and that reaching an enum in another *module* would need
/// whole-program mode and the RSS budget for it (continuation 174).
///
/// **It does not belong here, and it never needed the syntax.** The members
/// upstream can ask of a foreign enum are exactly its *exported* constants
/// (`checklist.add` passes `includeUnexported = pass.Pkg == e.typ.Pkg()`), and
/// those are in the imported package's scope however the package arrived. The
/// analyzer reads them there when no fact exists; same module and other module
/// close together, at no cost to this function — see COMPAT-HARDENING 続き 201.
pub(crate) fn analyzers_need_same_module_fact_packages(
    analyzers: &[&guff_analysis::Analyzer],
) -> bool {
    fn needs(a: &guff_analysis::Analyzer) -> bool {
        a.name == "contextcheck" || a.requires.iter().any(|r| needs(r))
    }
    analyzers.iter().any(|a| needs(a))
}

/// Extend cache-miss root ids with same-module imported packages that have
/// source files, so contextcheck fact producers can run on them.
fn expand_fact_typecheck_ids(
    all_packages: &[std::sync::Arc<guff_packages::Package>],
    miss_ids: &[String],
) -> Vec<String> {
    let by_id: HashMap<&str, &std::sync::Arc<guff_packages::Package>> = all_packages
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();
    let mut out: Vec<String> = miss_ids.to_vec();
    let mut seen: HashSet<String> = miss_ids.iter().cloned().collect();
    let mut stack = miss_ids.to_vec();
    let root_modules: HashSet<String> = miss_ids
        .iter()
        .filter_map(|id| by_id.get(id.as_str()).map(|p| guff_packages::package_module_key(p)))
        .collect();
    while let Some(id) = stack.pop() {
        let Some(pkg) = by_id.get(id.as_str()) else {
            continue;
        };
        for dep in pkg.imports.values() {
            if dep.compiled_go_files.is_empty() {
                continue;
            }
            if !root_modules.contains(&guff_packages::package_module_key(dep)) {
                continue;
            }
            // The import names the plain `P`, which is exactly the id
            // `filter_duplicate_packages` removes when `P [P.test]` is loaded
            // too. Type-checking an id that is no longer in `all_packages`
            // produces nothing at all, so ask for the variant that is there.
            let dep_id = if by_id.contains_key(dep.id.as_str()) {
                dep.id.clone()
            } else {
                let variant = guff_packages::same_package_test_variant_id(&dep.id);
                if !by_id.contains_key(variant.as_str()) {
                    continue;
                }
                variant
            };
            if seen.insert(dep_id.clone()) {
                out.push(dep_id.clone());
                stack.push(dep_id);
            }
        }
    }
    out
}

fn open_issue_cache(opts: &LintOptions, go_env: &str) -> Option<IssueCache> {
    let dir = match &opts.cache_dir {
        Some(p) => p.clone(),
        None => match default_cache_dir() {
            Ok(p) => p,
            Err(_) => return None,
        },
    };
    let mut names: Vec<&str> = opts.analyzers.iter().map(|a| a.name).collect();
    names.sort_unstable();
    // Keys alone are not enough: two runs that enable the same linters with
    // different settings must not share cache entries. `-mod` picks which copy
    // of a dependency (`vendor/` or the module cache) is type-checked against.
    // `computeGoModSalt`: gomodguard and gomoddirectives report what is in
    // go.mod, which no source file of a package tells.
    let gomod = guff_build::getwd().ok().and_then(|wd| guff_import::find_gomod(&wd));
    let gomod = gomod.and_then(|path| std::fs::read(path).ok()).unwrap_or_default();
    let settings_fp = format!(
        "keys={:?} raw={} mod={:?} go.mod={:02x?}",
        opts.settings,
        opts.settings_fingerprint,
        opts.modules_download_mode,
        <sha2::Sha256 as sha2::Digest>::digest(&gomod).as_slice()
    );
    let salt = build_salt(
        guff_version(),
        &names,
        // Unsplittable values never get as far as an entry.
        &build_tags::split(&opts.build_tags).unwrap_or_default(),
        &settings_fp,
        &detect_go_version(),
        go_env,
    );
    match IssueCache::open(dir, salt) {
        Ok(c) => Some(c),
        Err(err) => {
            eprintln!("guff: cache disabled ({err})");
            None
        }
    }
}

/// Output from [`run_linters`].
pub struct LintResult {
    /// The analyzed packages. Their `syntax` is **empty** and their `Info`
    /// maps are gone: the run frees each package's trees and maps as soon as
    /// its last analyze action has finished (`RunnerOptions::release_syntax`).
    /// Positions (`fset`), `source_files` and the type arenas are kept.
    pub packages: Vec<std::sync::Arc<guff_packages::Package>>,
    pub run: RunResult,
    pub filter: IssueFilter,
    /// Issues restored from the persistent cache for packages that were not
    /// re-analyzed. Positions are already resolved (no `FileSet` needed).
    pub cached_issues: Vec<Issue>,
    /// `typecheck` issues for roots whose dependencies failed to list
    /// (`could not import P (…)`), with the other errors of those roots,
    /// and the type errors of roots made of `.go` arguments; positions resolved,
    /// paths absolute.
    pub import_failures: Vec<Issue>,
    /// Errors of roots that upstream never sees, because a dependency failed.
    pub withdrawn_errors: crate::typecheck::WithdrawnErrors,
    pub path_mode: PathMode,
    pub path_prefix: Option<String>,
}

impl LintResult {
    /// Diagnostics before exclude / `//nolint` / severity / limits.
    ///
    /// Positions are resolved; paths are still absolute (filters need that).
    pub fn unfiltered_issues(&self) -> Vec<Issue> {
        let mut issues = self.cached_issues.clone();
        issues.extend(self.import_failures.iter().cloned());
        // Each analyze root may share a FileSet Arc after typecheck_roots, but
        // empty packages get a private empty FileSet. Resolve each diagnostic
        // against the producing package's fset (`analyzer@pkg_path`) so positions
        // from later roots are not dropped or remapped through the wrong set.
        let mut fsets = std::collections::HashMap::<&str, &guff::position::FileSet>::new();
        for pkg in &self.packages {
            if let Some(fs) = pkg.fset.as_ref() {
                fsets.insert(pkg.pkg_path.as_str(), fs);
            }
        }
        for (action_id, diag) in self.run.diagnostics() {
            let pkg_path = action_id.split('@').nth(1).unwrap_or("");
            let Some(fset) = fsets.get(pkg_path) else {
                continue;
            };
            issues.extend(IssueFilter::collect_issues(fset, &[(action_id, diag)]));
        }
        // The loader's own errors, as golangci's `typecheck` pseudo linter.
        // They come from the packages rather than from the analysis, so they
        // are rebuilt every run and never take part in the issue cache.
        // `go list` relativizes error positions against its own `base.Cwd()`
        // (`os.Getwd`, logical).
        let base = guff_build::getwd().unwrap_or_else(|_| std::path::PathBuf::from("."));
        issues.extend(crate::typecheck::issues_from_package_errors(
            &self.packages,
            &base,
            &self.withdrawn_errors,
        ));
        issues
    }

    /// `go list` errors golangci-lint logs instead of reporting
    /// (`typechecking error: …`), see [`crate::typecheck::logged_package_errors`].
    pub fn logged_errors(&self) -> Vec<String> {
        let base = guff_build::getwd().unwrap_or_else(|_| std::path::PathBuf::from("."));
        crate::typecheck::logged_package_errors(&self.packages, &base)
    }

    /// Print [`Self::logged_errors`] the way golangci-lint's logrus does
    /// (`level=error msg="[linters_context] typechecking error: …"`, the
    /// message `%q`-quoted) and say whether there was any.
    pub fn log_errors(&self) -> bool {
        let logged = self.logged_errors();
        for msg in &logged {
            eprintln!(
                "level=error msg={}",
                guff_gostd::strconv::quote(&format!("[linters_context] typechecking error: {msg}"))
            );
        }
        !logged.is_empty()
    }

    /// Apply the configured post-processing filter and path display mode.
    pub fn filter_issues(&self, issues: Vec<Issue>) -> Vec<Issue> {
        self.filter_issues_fixing(issues, None).0
    }

    /// [`filter_issues`], writing `--fix` at golangci's Fixer position.
    ///
    /// The fixer belongs *inside* the pipeline, between `Diff` and
    /// `UniqByLine`, not after it — see `IssueFilter::apply_with_fixer`.
    /// Running it afterwards left every issue that dedup or a cap dropped
    /// unfixed, which is the whole of `issues-uniq-by-line-order`.
    pub fn filter_issues_fixing(
        &self,
        issues: Vec<Issue>,
        fixer: Option<crate::exclude::FixerCtx<'_>>,
    ) -> (Vec<Issue>, usize) {
        let (mut issues, fixed) = self.filter.apply_with_fixer(issues, &self.packages, fixer);
        let prefix = self.path_prefix.as_deref();
        let base = self.filter.path_base();
        for issue in &mut issues {
            issue.filename = format_issue_path(&issue.filename, self.path_mode, prefix, base);
        }
        // `SortResults`, the processor after `PathPrettifier`: `file` orders by
        // the path as printed.
        crate::sort_results::sort_results(&mut issues, self.filter.sort_order());
        (issues, fixed)
    }

    /// Issues after applying the configured post-processing filter.
    pub fn issues(&self) -> Vec<Issue> {
        // Cache-restored issues carry resolved positions already. Freshly
        // analyzed diagnostics are resolved against each producing package's
        // FileSet (see [`Self::unfiltered_issues`]). Both streams then go through
        // the same filter pipeline (exclude rules, //nolint, severity, limits).
        self.filter_issues(self.unfiltered_issues())
    }

    pub fn diagnostic_count(&self) -> usize {
        self.issues().len()
    }

    /// Unfiltered diagnostic count from the runner (before exclude pipeline).
    pub fn raw_diagnostic_count(&self) -> usize {
        self.run.diagnostics().len()
    }

    /// Exit code after a successful run: `issues_exit_code` if any diagnostic, else 0.
    pub fn exit_code(&self, issues_exit_code: i32) -> i32 {
        if self.diagnostic_count() > 0 {
            issues_exit_code
        } else {
            0
        }
    }

    /// Print filtered diagnostics using `formats` (default: text). Returns the number of issues.
    pub fn print_with(
        &self,
        formats: &[OutputSpec],
        out: &mut dyn Write,
    ) -> io::Result<usize> {
        print_issues(formats, &self.issues(), out)
    }

    /// Print filtered diagnostics in text format to `out`. Returns the number printed.
    pub fn print_text(&self, out: &mut dyn Write) -> io::Result<usize> {
        self.print_with(&[OutputSpec::new(OutputFormatKind::Text)], out)
    }

    /// Filtered issues, optionally applying suggested fixes to disk.
    pub fn issues_and_fix(&self, apply_fix: bool) -> Result<(Vec<Issue>, usize), FixError> {
        let issues = self.issues();
        if !apply_fix {
            return Ok((issues, 0));
        }
        // No formatter config reaches this API, so use the default meta —
        // which is upstream's `format.Source` fallback.
        let meta = guff_fmt::MetaFormatter::new(
            &[],
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
        )
        .ok();
        apply_fixes(&issues, meta.as_ref())
    }
}

/// What to do with the analysis artifacts once the diagnostics are printed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Teardown {
    /// Free the package graph, syntax trees and type arenas before returning.
    Free,
    /// Leave them allocated because the process is about to exit.
    ///
    /// A cold `./...` sweep over Prometheus keeps ~3.7 GiB of packages, ASTs and
    /// type arenas reachable from [`LintResult`]. Walking that graph to free it
    /// costs **0.28s single-threaded** (docs/PERF_TASKS_V2.md §A-10) and happens
    /// *after* the last diagnostic has been written, so a one-shot CLI pays it as
    /// pure latency for memory the kernel is about to reclaim wholesale.
    ///
    /// Only correct when nothing runs after the call. Anything long-lived
    /// (`--watch`, tests, embedders) must use [`Teardown::Free`].
    LeakOnProcessExit,
}

/// Run linters and print text diagnostics to stdout.
///
/// Returns [`LintOptions::issues_exit_code`] if any diagnostic, otherwise 0.
/// Internal errors are returned as [`Err`] (caller maps them to exit code 2).
pub fn run_and_print(opts: &LintOptions) -> Result<i32, RunError> {
    run_and_write(opts, &mut io::stdout())
}

/// Like [`run_and_print`], but writes diagnostics to `out` (for tests / custom sinks).
pub fn run_and_write(opts: &LintOptions, out: &mut dyn Write) -> Result<i32, RunError> {
    run_and_write_with_teardown(opts, out, Teardown::Free)
}

/// Like [`run_and_write`], but lets a process that exits next skip the teardown.
pub fn run_and_write_with_teardown(
    opts: &LintOptions,
    out: &mut dyn Write,
    teardown: Teardown,
) -> Result<i32, RunError> {
    // nolintlint alone enables zero analyzers but still needs package load +
    // unused-directive reporting (golangci parity). So does a format-only
    // config (`linters.default: none` with `formatters.enable`), which
    // golangci-lint runs normally.
    if opts.analyzers.is_empty()
        && opts.filter.nolintlint.is_none()
        && opts.formatters.is_none()
    {
        eprintln!("guff: no analyzers enabled (missing linter crates?)");
        return Ok(0);
    }

    match opts.timeout {
        Some(t) if !t.is_zero() => run_and_write_with_timeout(opts, out, t, teardown),
        _ => run_and_write_inner(opts, out, teardown),
    }
}

/// Number of threads for the private format-check rayon pool.
///
/// The default is 2, and that is not arbitrary: format checks fully *overlap*
/// the `go list` + typecheck + analyze window, so the phase never sits on the
/// critical path. A cold `./...` sweep on a 10-core host (docs/PERF_TASKS_V2.md
/// P0-1) shows wall is minimized at 2 threads (4.50s) and rises as the pool
/// grows (4→4.73s, 10→4.80s): extra format threads finish the phase sooner
/// (fmt 1.6s→0.6s) but only add CPU contention to the analysis that actually
/// bounds the run. Seed-hot behaves the same (wall flat ~3.46s from 2 threads
/// up). So 2 stays.
///
/// Private rayon pool size for overlapped format checks.
///
/// P0-1 (2026-07-27) found that with analysis ≈ 4s, format was fully overlapped
/// and raising the count only stole CPU from typecheck — default stayed 2.
/// After C-3c / B-10 (2026-07-31) analysis is ~1.1–1.9s and seed-hot
/// `format_checks waited` is ~0.5–0.6s with 2 threads, so format is on the
/// critical path. Remeasured sweep (prometheus `./...`, 10-core arm64):
///
/// | threads | seed-hot wall (med) | empty-cold wall (med) |
/// |---:|---:|---:|
/// | 2 | 1.69s | 2.14s |
/// | 3 | 1.24s | 2.03s |
/// | 4 | 1.24s | 2.01s |
/// | 6 | 1.23s | 2.01s |
///
/// Default is `(ncpu/3).clamp(2, 4)` (10-core → 3). `GUFF_FMT_THREADS` still
/// overrides. With `-j 1` / sequential analysis, format also uses 1 thread.
fn fmt_thread_count(concurrency: Option<usize>, sequential: bool) -> usize {
    if let Some(v) = std::env::var_os("GUFF_FMT_THREADS") {
        if let Some(n) = v.to_str().and_then(|s| s.trim().parse::<usize>().ok()) {
            return n.max(1);
        }
    }
    if sequential || concurrency == Some(1) {
        return 1;
    }
    let ncpu = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    (ncpu / 3).clamp(2, 4)
}

/// Errors golangci's linter context setters log (`lintCtx.Log.Errorf`) and
/// carry on past: depguard's `create analyzer: …` when its settings do not
/// compile. The metalinter's pre-run calls the setters before any analyzer
/// runs, so the line comes first; depguard's `Run` then fails on the same
/// error, which fails the run. revive's `setup revive: …` leaves its analyzer
/// doing nothing, and the run goes on without revive.
///
/// The setters are called in name order. One that comes after a linter whose
/// pre-run failed is not reached, and both of those ([`pre_run_failure`]) sort
/// between depguard and revive.
///
/// Returns whether an error was logged.
fn log_context_setter_errors(opts: &LintOptions, pre_run_failed: bool) -> bool {
    let enabled = |name: &str| opts.analyzers.iter().any(|a| a.name == name);
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    if enabled("depguard") {
        let dg = opts.settings.get::<guff_import::DepguardOptions>("depguard");
        if let Some(err) = dg.and_then(guff_import::depguard_compile_error) {
            errors.push(format!("create analyzer: {err}"));
        }
    }
    // Both of these only warn.
    if !pre_run_failed {
        let v1 = opts.settings.get::<guff_import::GomodguardOptions>("gomodguard");
        let v2 = opts.settings.get::<guff_import::GomodguardV2Options>("gomodguard_v2");
        let v1 = v1.filter(|_| enabled("gomodguard")).and_then(guff_import::gomodguard_setup_error);
        let v2 = v2.filter(|_| enabled("gomodguard_v2")).and_then(guff_import::gomodguard_v2_setup_error);
        for err in v1.into_iter().chain(v2) {
            warnings.push(format!(
                "running gomodguard failed: {err}: if you are not using go modules it is suggested to disable this linter"
            ));
        }
    }
    if enabled("revive") && !pre_run_failed {
        let revive = opts.settings.get::<guff_revive::Settings>("revive");
        if let Some(err) = revive.and_then(|r| r.config_error.as_ref()) {
            errors.push(format!("setup revive: {err}"));
        }
    }
    let log = |level: &str, msg: &String| {
        eprintln!("level={level} msg={}", guff_gostd::strconv::quote(&format!("[linters_context] {msg}")));
    };
    warnings.iter().for_each(|w| log("warning", w));
    errors.iter().for_each(|e| log("error", e));
    !errors.is_empty()
}

/// The error golangci-lint's `goanalysis.Linter.preRun` returns for the
/// enabled linters' settings, worded as `MetaLinter.Run` wraps it.
///
/// `MetaLinter.Run` pre-runs the linters in name order and stops at the
/// first failure, so `exhaustive` wins over `nilnil`.
fn pre_run_failure(opts: &LintOptions) -> Option<String> {
    let enabled = |name: &str| opts.analyzers.iter().any(|a| a.name == name);
    let failure = |name: &str, err: &str| {
        format!("failed to pre-run {name}: failed to configure analyzers: {err}")
    };
    if enabled("exhaustive") {
        if let Some(err) = opts
            .settings
            .get::<guff_style::ExhaustiveOptions>("exhaustive")
            .and_then(|o| o.config_error.as_ref())
        {
            return Some(failure("exhaustive", err));
        }
    }
    if enabled("nilnil") {
        if let Some(err) = opts
            .settings
            .get::<guff_gostaticanalysis::NilnilOptions>("nilnil")
            .and_then(|o| o.config_error.as_ref())
        {
            return Some(failure("nilnil", err));
        }
    }
    None
}

fn run_and_write_inner(
    opts: &LintOptions,
    out: &mut dyn Write,
    teardown: Teardown,
) -> Result<i32, RunError> {
    let timing = crate::debug::enabled();

    // Formatting reads files straight from disk and needs the package graph
    // only to say which of them count (`FormatChecks::report`), while
    // `run_linters` opens with a `go list` subprocess that leaves the cores
    // idle for over a second. Start the checks now and
    // collect them below, so they cost wall time only if they outlast the
    // analysis. That goes for `--fix` too: nothing is written before both are
    // done and their issues filtered.
    // Entered before the format checks start, so the bytes they read are
    // kept for the issue cache and the type checker (see `run_linters`).
    let _stash = guff_packages::source_stash::Scope::enter();
    let fmt_threads = fmt_thread_count(
        opts.concurrency,
        opts.sequential || opts.concurrency == Some(1),
    );
    let fmt_job = opts
        .formatters
        .as_ref()
        .map(|cfg| {
            let cfg = cfg.clone();
            std::thread::spawn(move || {
                let started = std::time::Instant::now();
                // Format checks run native Rust formatters over every file via
                // rayon; pin them to a private pool so they don't steal the
                // whole global pool from typecheck/analyze. Pool size: see
                // `fmt_thread_count` (raised after C-3c made format critical
                // on seed-hot).
                let pool = rayon::ThreadPoolBuilder::new()
                    .num_threads(fmt_threads)
                    .thread_name(|i| format!("guff-fmt-{i}"))
                    .build()
                    .expect("format rayon pool");
                // Raw findings: merged with analysis before one filter.apply so
                // //nolint:gofumpt (etc.) marks as used (golangci parity).
                let result = pool.install(|| run_format_checks(&cfg));
                (result, started.elapsed())
            })
        });

    let result = run_linters(opts)?;
    // A pre-run failure returns from `MetaLinter.Run` before `runAnalyzers`,
    // which is where typechecking errors are logged: none is printed then.
    let pre_run = pre_run_failure(opts);
    let setter_failed = log_context_setter_errors(opts, pre_run.is_some());
    // `BuildIssuesFromIllTypedError` logs these while it collects the
    // runner's errors — before an analyzer failure is returned, and before
    // any issue is printed. logrus quotes the whole message (`%q`).
    let logged = (pre_run.is_none() && result.log_errors()) || setter_failed;
    // An analyzer error fails golangci's `goanalysis_metalinter`, and with it
    // the run: `Runner.Run` logs the warning, `run` returns the joined error,
    // no issue is printed and the exit code is `exitcodes.Failure`.
    // A linter's pre-run (setting its analyzer's flags) fails the metalinter
    // before any analyzer runs, so it wins over a run failure and does not
    // depend on whether the analyzer got to run on any package (an
    // ill-typed package skips it).
    let failure = pre_run.or_else(|| result.run.graph.run_failures().into_iter().next());
    if let Some(failure) = &failure {
        // logrus prints a message with spaces through `%q`.
        eprintln!(
            "level=warning msg={}",
            guff_gostd::strconv::quote(&format!(
                "[runner] Can't run linter goanalysis_metalinter: {failure}"
            ))
        );
        eprintln!(
            "level=error msg={}",
            guff_gostd::strconv::quote(&format!(
                "Running error: can't run linter goanalysis_metalinter\n{failure}"
            ))
        );
        return Ok(EXIT_RUN_FAILURE);
    }
    let tf = std::time::Instant::now();
    let mut issues = result.unfiltered_issues();
    let mut fmt_ran = None;
    let mut fmt_waited = None;
    if let Some(job) = fmt_job {
        let twait = std::time::Instant::now();
        let (fmt_result, ran) = job.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
        fmt_waited = Some(twait.elapsed());
        fmt_ran = Some(ran);
        if let Some(cfg) = &opts.formatters {
            fmt_result?.report(cfg, &result.packages, &mut issues)?;
        }
    }
    let (issues, fixes_applied) = {
        // Same formatters the `formatters:` config selects, so a repo
        // configured for gofumpt gets gofumpt after a fix — matching
        // golangci's `NewMetaFormatter(cfg.Formatters)`.
        let meta = if opts.fix {
            let fmt_cfg = opts.formatters.as_ref();
            guff_fmt::MetaFormatter::new(
                fmt_cfg.map(|c| c.enable.as_slice()).unwrap_or(&[]),
                fmt_cfg.map(|c| c.gofmt.clone()).unwrap_or_default(),
                fmt_cfg.map(|c| c.gofumpt.clone()).unwrap_or_default(),
                fmt_cfg.map(|c| c.goimports.clone()).unwrap_or_default(),
                fmt_cfg.map(|c| c.gci.clone()).unwrap_or_default(),
                fmt_cfg.map(|c| c.golines.clone()).unwrap_or_default(),
            )
            .ok()
        } else {
            None
        };
        // No `FileSet` needed: every issue's fixes are file offsets already,
        // including a cache hit's, whose package nothing parsed this run.
        let fixer = opts.fix.then(|| crate::exclude::FixerCtx {
            formatter: meta.as_ref(),
        });
        result.filter_issues_fixing(issues, fixer)
    };
    if timing {
        eprintln!("guff: phase issues+filter {:.2}s", tf.elapsed().as_secs_f64());
        if let (Some(ran), Some(waited)) = (fmt_ran, fmt_waited) {
            eprintln!(
                "guff: phase format_checks {:.2}s (overlapped with analysis; {:.2}s waited)",
                ran.as_secs_f64(),
                waited.as_secs_f64(),
            );
        }
    }
    if fixes_applied > 0 {
        eprintln!("guff: fixed {fixes_applied} issue(s)");
    }
    let tp = std::time::Instant::now();
    print_issues(&opts.out_formats, &issues, out)
        .map_err(|e| RunError::Failure(e.to_string(), EXIT_RUN_FAILURE))?;
    if opts.show_stats {
        write_stats(&issues, out).map_err(RunError::Io)?;
    }
    if timing {
        eprintln!("guff: phase print {:.2}s", tp.elapsed().as_secs_f64());
    }
    // `setExitCodeIfIssuesFound`, then `setupExitCode`: an error-level log
    // turns a code that is still 0 into `exitcodes.ErrorWasLogged` — also
    // when issues were found under `--issues-exit-code 0`.
    let code = run_exit_code(issues.is_empty(), opts.issues_exit_code, logged);
    let td = std::time::Instant::now();
    if rss_category_probe_enabled() {
        rss_category_probe(result);
    } else {
        match teardown {
            Teardown::Free => drop(result),
            Teardown::LeakOnProcessExit => std::mem::forget(result),
        }
    }
    if timing {
        eprintln!(
            "guff: phase teardown {:.2}s ({})",
            td.elapsed().as_secs_f64(),
            match teardown {
                Teardown::Free => "freed",
                Teardown::LeakOnProcessExit => "left to process exit",
            },
        );
    }
    Ok(code)
}

/// golangci `runCommand.printStats`: `0 issues.`, or `N issues:` followed by
/// `* <linter>: <count>` in linter-name order. It counts the issues that were
/// printed — after exclusions, `max-*` limits and `--fix` dropped the fixed
/// ones — and is written to stdout whatever `output.formats` says, so a JSON
/// report on stdout is followed by it too (measured on 2.15.0).
pub(crate) fn write_stats(issues: &[Issue], out: &mut dyn Write) -> io::Result<()> {
    if issues.is_empty() {
        return writeln!(out, "0 issues.");
    }
    let mut stats: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for issue in issues {
        *stats.entry(issue.from_linter.as_str()).or_default() += 1;
    }
    writeln!(out, "{} issues:", issues.len())?;
    for (linter, n) in stats {
        writeln!(out, "* {linter}: {n}")?;
    }
    Ok(())
}

/// `setExitCodeIfIssuesFound`, then `setupExitCode`: an error-level log turns
/// a code that is still 0 into `exitcodes.ErrorWasLogged` — also when issues
/// were found under `--issues-exit-code 0`.
pub(crate) fn run_exit_code(no_issues: bool, issues_exit_code: i32, error_logged: bool) -> i32 {
    let code = if no_issues { 0 } else { issues_exit_code };
    if code == 0 && error_logged {
        EXIT_ERROR_WAS_LOGGED
    } else {
        code
    }
}

/// Whether `GUFF_DEBUG_RSS=3` asked for the destructive category probe.
fn rss_category_probe_enabled() -> bool {
    std::env::var_os("GUFF_DEBUG_RSS").is_some_and(|v| v.to_str() == Some("3"))
}

/// Take the run's retained memory apart one category at a time, printing RSS
/// after each, so the categories are *measured* rather than estimated.
///
/// `rss::attribute_packages` estimates: a flat 192 bytes per AST node, arena
/// slots without the heap hanging off each type, `Info` maps by entry count. It
/// names 1.29 GiB of a 2.17 GiB process on prometheus `./...` and says so, but
/// an estimate cannot tell you whether the missing 0.88 GiB is one structure
/// nobody counted or every estimate being 40% low (PERF_TASKS_V6 §4.1).
/// Dropping a category and reading RSS back answers that exactly.
///
/// Destructive and debug-only: it runs after issues are printed, in place of
/// the teardown that would otherwise leak the result to process exit.
fn rss_category_probe(mut result: LintResult) {
    guff_packages::report_process("teardown start");
    // Every action holds an `Arc<Package>`; until the graph is gone the package
    // Arcs are shared and cannot be taken apart in place.
    result.run.graph = guff_runner::Graph::empty();
    result.run.packages.clear();
    guff_packages::report_process("after dropping the action graph");

    let mut shared = 0usize;
    let mut with_syntax = 0usize;
    for pkg in &mut result.packages {
        match std::sync::Arc::get_mut(pkg) {
            Some(p) => {
                if !p.syntax.is_empty() {
                    with_syntax += 1;
                }
                p.syntax = Default::default();
                p.source_files = Vec::new();
            }
            None => shared += 1,
        }
    }
    guff_packages::report_process(&format!(
        "after dropping syntax + source bytes ({with_syntax} pkgs, {shared} still shared)"
    ));

    for pkg in &mut result.packages {
        if let Some(p) = std::sync::Arc::get_mut(pkg) {
            p.types_info = None.into();
        }
    }
    guff_packages::report_process("after dropping Info maps");

    for pkg in &mut result.packages {
        if let Some(p) = std::sync::Arc::get_mut(pkg) {
            p.type_artifacts = None;
        }
    }
    guff_packages::report_process("after dropping type artifacts (arenas)");

    for pkg in &mut result.packages {
        if let Some(p) = std::sync::Arc::get_mut(pkg) {
            p.fset = None;
            p.imports.clear();
            p.deps = Vec::new();
        }
    }
    guff_packages::report_process("after dropping FileSet + import graph + dep lists");

    drop(result);
    guff_packages::report_process("after dropping everything");
}

/// Run on a worker thread and abort the process-visible wait when `timeout` elapses.
///
/// The worker cannot be killed from Rust; on timeout we return [`RunError::Timeout`]
/// so the CLI can exit with [`EXIT_TIMEOUT`]. The OS reclaims the thread when the
/// process exits.
fn run_and_write_with_timeout(
    opts: &LintOptions,
    out: &mut dyn Write,
    timeout: Duration,
    teardown: Teardown,
) -> Result<i32, RunError> {
    // Collect into a buffer on the worker so we only print on success.
    let opts = opts.clone();
    const LINT_WORKER_STACK: usize = 8 * 1024 * 1024;
    // `Err(Ok((msg, code)))` is a `RunError::Failure`, `Err(Err(msg))` anything else.
    #[allow(clippy::type_complexity)]
    let (tx, rx) = mpsc::channel::<Result<(Vec<u8>, i32), Result<(String, i32), String>>>();
    std::thread::Builder::new()
        .stack_size(LINT_WORKER_STACK)
        .spawn(move || {
            let mut buf = Vec::new();
            let result = run_and_write_inner(&opts, &mut buf, teardown);
            let _ = tx.send(match result {
                Ok(code) => Ok((buf, code)),
                Err(RunError::Failure(m, code)) => Err(Ok((m, code))),
                Err(e) => Err(Err(e.to_string())),
            });
        })
        .map_err(|e| RunError::Message(format!("failed to spawn lint worker: {e}")))?;

    match rx.recv_timeout(timeout) {
        Ok(Ok((buf, code))) => {
            out.write_all(&buf).map_err(RunError::Io)?;
            Ok(code)
        }
        Ok(Err(Ok((msg, code)))) => Err(RunError::Failure(msg, code)),
        Ok(Err(Err(msg))) => Err(RunError::Message(msg)),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(RunError::Timeout),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(RunError::Message(
                "lint worker exited without a result".into(),
            ))
        }
    }
}

/// Errors from the lint driver.
#[derive(Debug)]
pub enum RunError {
    Runner(RunnerError),
    Io(io::Error),
    Config(ConfigError),
    /// Whole-run timeout exceeded.
    Timeout,
    /// Worker finished with an error string (Io/Runner aren't Send through the channel).
    Message(String),
    /// golangci-lint's `Running error: <msg>`: the run itself failed. The CLI
    /// prints it the way logrus does and exits with the code — usually
    /// [`EXIT_RUN_FAILURE`] (`exitcodes.Failure`), [`EXIT_NO_GO_FILES`] when
    /// there was nothing to lint.
    Failure(String, i32),
    /// Upstream stops with `log.Fatalf` (exit [`EXIT_LOG_FATAL`]) rather than
    /// returning an error, e.g. a `run` with no usable cache directory.
    Fatal(String),
}

impl RunError {
    /// `level=error msg=…` exactly as golangci-lint's logrus text formatter
    /// writes it: the value is `%q`-quoted, since it always has a space.
    pub fn failure_log_line(msg: &str) -> String {
        format!(
            "level=error msg={}",
            guff_gostd::strconv::quote(&format!("Running error: {msg}"))
        )
    }
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Runner(e) => write!(f, "{e}"),
            Self::Io(e) => write!(f, "{e}"),
            Self::Config(e) => write!(f, "{e}"),
            Self::Timeout => write!(
                f,
                "Timeout exceeded: try increasing it by passing --timeout option"
            ),
            Self::Message(m) => write!(f, "{m}"),
            Self::Failure(m, _) => write!(f, "Running error: {m}"),
            Self::Fatal(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for RunError {}

impl From<RunnerError> for RunError {
    fn from(value: RunnerError) -> Self {
        match value {
            // `ContextBuilder.Build` → `PackageLoader.Load` →
            // `loadPackages` → `buildPackages`, each wrapping the error
            // go/packages returned.
            RunnerError::Load(guff_packages::LoadError::GoPackages(msg)) => Self::Failure(
                format!(
                    "context loading failed: failed to load packages: failed to load packages: \
                     failed to load with go/packages: {msg}"
                ),
                EXIT_RUN_FAILURE,
            ),
            // `PackageLoader.loadPackages` → `parseLoadedPackagesErrors`,
            // wrapped like the go/packages error above minus its own layer.
            RunnerError::Load(
                err @ (guff_packages::LoadError::NoGoFiles(Some(_))
                | guff_packages::LoadError::CannotFindPackage(_)),
            ) => {
                let code = match err {
                    guff_packages::LoadError::NoGoFiles(_) => EXIT_NO_GO_FILES,
                    _ => EXIT_RUN_FAILURE,
                };
                Self::Failure(
                    format!(
                        "context loading failed: failed to load packages: failed to load packages: {err}"
                    ),
                    code,
                )
            }
            // `ContextBuilder.Build` with no package left.
            RunnerError::Load(guff_packages::LoadError::NoGoFiles(None)) => Self::Failure(
                "context loading failed: no go files to analyze: \
                 running `go mod tidy` may solve the problem"
                    .to_string(),
                EXIT_NO_GO_FILES,
            ),
            other => Self::Runner(other),
        }
    }
}

impl From<ConfigError> for RunError {
    fn from(value: ConfigError) -> Self {
        Self::Config(value)
    }
}

impl From<FixError> for RunError {
    fn from(value: FixError) -> Self {
        Self::Message(value.to_string())
    }
}

#[cfg(test)]
mod format_check_tests {
    use super::*;

    /// The issues for `path`, the only file of the only package loaded.
    fn issues_of(path: &std::path::Path) -> Vec<Issue> {
        let cfg = cfg(vec![FormatRoot { path: path.to_path_buf(), recursive: false }]);
        let pkg = guff_packages::Package {
            go_files: vec![path.to_path_buf()],
            ..Default::default()
        };
        let mut issues = Vec::new();
        let checks = run_format_checks(&cfg).unwrap();
        checks.report(&cfg, &[std::sync::Arc::new(pkg)], &mut issues).unwrap();
        issues
    }

    fn cfg(paths: Vec<FormatRoot>) -> FormatterRunConfig {
        FormatterRunConfig {
            enable: vec!["gofmt".to_string()],
            gofmt: guff_fmt::GofmtOptions::default(),
            gofumpt: guff_fmt::GofumptOptions::default(),
            goimports: guff_fmt::GoimportsOptions::default(),
            gci: guff_fmt::GciOptions::default(),
            golines: guff_fmt::GolinesOptions::default(),
            generated: guff_fmt::GeneratedMode::Lax,
            exclude: None,
            paths,
            use_format_cache: false,
            cache_dir: None,
            include_tests: true,
            build_tags: Vec::new(),
        }
    }

    #[test]
    fn analyzers_need_ast_object_resolution_gates_p0_3() {
        assert!(!analyzers_need_ast_object_resolution(&[]));
        let printf = guff_govet::analyzers()
            .into_iter()
            .find(|a| a.name == "printf")
            .expect("printf");
        assert!(!analyzers_need_ast_object_resolution(&[printf]));
        assert!(analyzers_need_ast_object_resolution(&[
            guff_ineffassign::analyzer()
        ]));
        assert!(analyzers_need_ast_object_resolution(&[guff_style::maintidx()]));
        assert!(analyzers_need_ast_object_resolution(&[
            printf,
            guff_ineffassign::analyzer(),
        ]));
    }

    #[test]
    fn syntax_only_run_is_the_fast_set() {
        let fast: Vec<&'static Analyzer> = crate::registry::FAST_LINTER_NAMES
            .iter()
            .filter_map(|n| crate::registry::analyzers_for_linter(n))
            .flatten()
            .collect();
        assert!(!fast.is_empty());
        assert!(analyzers_are_syntax_only(&fast));
        assert!(analyzers_are_syntax_only(&[guff_ineffassign::analyzer()]));
        let printf = guff_govet::analyzers()
            .into_iter()
            .find(|a| a.name == "printf")
            .expect("printf");
        assert!(!analyzers_are_syntax_only(&[guff_ineffassign::analyzer(), printf]));
    }

    #[test]
    fn upstream_export_data_unless_every_linter_skips_load_for_go_analysis() {
        let of = |n: &str| crate::registry::analyzers_for_linter(n).expect(n);
        let revive = of("revive");
        let godot = of("godot");
        assert!(!upstream_load_uses_export_data(&revive));
        assert!(!upstream_load_uses_export_data(&[revive[0], godot[0]]));
        // revive is not fast: the run is still type-checked elsewhere.
        assert!(!analyzers_are_syntax_only(&revive));
        let unused = of("unused");
        assert!(upstream_load_uses_export_data(&[godot[0], unused[0]]));
        assert!(upstream_load_uses_export_data(&of("errcheck")));
    }

    #[test]
    fn roots_are_type_checked_unless_every_linter_loads_syntax_only() {
        // Every name must be a linter guff knows, or a typo silently turns a
        // syntax-only run into a type-checked one.
        for name in SYNTAX_LOAD_MODE_LINTERS {
            assert!(
                crate::registry::all_analyzers_for_linter(name).is_some(),
                "{name} is not a linter"
            );
        }
        let syntax: Vec<&'static Analyzer> = SYNTAX_LOAD_MODE_LINTERS
            .iter()
            .filter_map(|n| crate::registry::all_analyzers_for_linter(n))
            .flatten()
            .collect();
        assert!(!analyzers_type_check_roots(&syntax));
        // revive is loaded for go/analysis but asks for syntax only.
        let revive: Vec<&'static Analyzer> =
            crate::registry::all_analyzers_for_linter("revive").unwrap();
        assert!(!analyzers_type_check_roots(&revive));
        let printf = guff_govet::analyzers()
            .into_iter()
            .find(|a| a.name == "printf")
            .expect("printf");
        assert!(analyzers_type_check_roots(&[guff_ineffassign::analyzer(), printf]));
    }

    /// The settings of the linters say nothing of which others are on.
    #[test]
    fn sql_builders_need_a_linter_that_loads_types() {
        let of = |linters: &[&str]| {
            let analyzers = linters
                .iter()
                .flat_map(|n| crate::registry::all_analyzers_for_linter(n).unwrap())
                .collect();
            let opts = LintOptions { analyzers, ..LintOptions::standard(Vec::new()) };
            settings_for_load_mode(&opts)
                .get::<guff_style::UnqueryvetOptions>("unqueryvet")
                .is_none_or(|o| o.check_sql_builders)
        };
        assert!(!of(&["unqueryvet"]));
        assert!(!of(&["unqueryvet", "revive", "misspell"]));
        assert!(of(&["unqueryvet", "errcheck"]));
    }

    #[test]
    fn reports_unformatted_file_as_issue() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.go");
        std::fs::write(&path, "package main\nfunc main(  ) {\n}\n").unwrap();

        let issues = issues_of(&path);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].from_linter, "gofmt");
        assert_eq!(issues[0].text, "File is not properly formatted");
        // File is untouched in check mode.
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "package main\nfunc main(  ) {\n}\n"
        );
    }

    #[test]
    fn formatted_file_yields_no_issue() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.go");
        std::fs::write(&path, "package main\n\nfunc main() {}\n").unwrap();
        let issues = issues_of(&path);
        assert!(issues.is_empty(), "unexpected: {issues:?}");
    }
}
