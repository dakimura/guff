//! Shared CLI entry for `guff` and custom binaries built by `guff custom`.

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use guff_fmt::{MetaFormatter, Runner, RunnerOptions};
use guff_runner::{cache_dir_size, clean_cache, default_cache_dir, CacheError};

use crate::custom::{
    build_custom, discover_custom_config, load_custom_config, BuildCustomOptions, CustomError,
};
use crate::{
    discover_config_for_args, expand_config_path, formats_from_output_config,
    guff_version, is_meta_linter, load_config, load_config_under_flags, migrate_config_file, parse_go_duration,
    resolve_linters_with_settings, resolve_out_formats, use_color,
    run_and_write_with_teardown, version_banner, ConfigError, ConfigFile, FormattersV2,
    IssueFilter, LinterFlags, LinterSelection, LinterSettings, LintOptions,
    ColorWhen, FlagKeys, FormatFlag, Formats, OutputSpec, RunError, Teardown, DEFAULT_TIMEOUT,
    EXIT_FAILURE, EXIT_LOG_FATAL, EXIT_NO_CONFIG_FILE, EXIT_TIMEOUT, NOLINTLINT_NAME,
};
use crate::config::ModulePlugin;
use crate::listing;
use crate::watch::run_watch;

#[derive(Parser)]
#[command(name = "guff", about = "Run Go linters through the guff analysis pipeline", disable_help_subcommand = true)]
struct Cli {
    /// Use color when printing: `always`, `auto` (a terminal, and neither
    /// `NO_COLOR` nor `TERM=dumb`) or `never`. `run`'s report and the lists of
    /// linters and formatters use it.
    #[arg(long, global = true, value_name = "WHEN", default_value = "auto", overrides_with = "color")]
    color: ColorWhen,

    /// Say on stderr which config file is used, which linters run and how long
    /// the run took.
    #[arg(short = 'v', long, global = true, overrides_with = "verbose", value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    verbose: Option<bool>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run enabled linters on packages.
    Run(RunArgs),
    /// Format Go source files (gofmt / gofumpt / goimports / gci / golines / swaggo).
    Fmt(FmtArgs),
    /// Migrate a golangci-lint v1 config file to v2 format.
    Migrate(MigrateArgs),
    /// Display the guff version.
    Version(VersionArgs),
    /// List enabled / disabled linters for the current configuration.
    Linters(LintersArgs),
    /// List enabled / disabled formatters for the current configuration.
    Formatters(FormattersArgs),
    /// Configuration file information.
    Config(ConfigArgs),
    /// Display extra help: every linter (`help linters`), every formatter
    /// (`help formatters`), or a command's usage.
    Help(HelpArgs),
    /// Cache control and information.
    Cache(CacheArgs),
    /// Build a custom guff binary with module plugins (golangci `custom`).
    Custom(CustomArgs),
    /// Run golangci-lint and guff on the same packages and list the findings
    /// only one of them reports.
    Compare(CompareArgs),
}

#[derive(Parser)]
struct CompareArgs {
    /// Package patterns (default: `./...`).
    patterns: Vec<String>,

    /// Read config from this path (passed to both tools; default: discover).
    #[arg(short = 'c', long, value_parser = config_path_arg())]
    config: Option<PathBuf>,

    /// Do not read a configuration file (passed to both tools).
    #[arg(long)]
    no_config: bool,

    /// Build tags (repeatable; passed to both tools, which merge them with
    /// `run.build-tags`).
    #[arg(long = "build-tags", value_name = "TAGS", allow_hyphen_values = true, value_parser = checked_string_slice)]
    build_tags: Vec<String>,

    /// golangci-lint v2 binary to compare against.
    #[arg(long = "golangci-lint", value_name = "PATH", default_value = "golangci-lint")]
    golangci_lint: PathBuf,

    /// How many differing findings to list per side (`0` lists all).
    #[arg(long, default_value_t = 20)]
    limit: usize,
}

#[derive(Parser)]
struct CustomArgs {
    /// Path to `.custom-gcl.yml` / `.custom-guff.yml` (default: discover).
    #[arg(short = 'c', long)]
    config: Option<PathBuf>,
}

#[derive(Parser)]
#[command(args_override_self = true)]
struct FmtArgs {
    /// Paths to format (default: `.`).
    #[arg(default_value = ".")]
    paths: Vec<String>,

    /// Read config from this path (default: discover `.golangci.{json,toml,yaml,yml}` / `.guff.yml`).
    #[arg(short = 'c', long, value_parser = config_path_arg())]
    config: Option<PathBuf>,

    /// Do not read a configuration file.
    #[arg(long, action = clap::ArgAction::Set, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_value = "false", default_missing_value = "true", hide_default_value = true, value_parser = go_bool)]
    no_config: bool,

    #[command(flatten)]
    formatters: FormatterArgs,

    /// Display diffs instead of rewriting files.
    #[arg(short = 'd', long = "diff", value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    diff: Option<bool>,

    /// Display diffs instead of rewriting files, with colors whether or not
    /// stdout is a terminal.
    #[arg(long = "diff-colored", value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    diff_colored: Option<bool>,

    /// Disable ANSI colors in `--diff` output (colors are on by default on a TTY).
    #[arg(long = "no-color")]
    no_color: bool,

    /// Read source from stdin; write formatted result to stdout.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    stdin: Option<bool>,
}

/// golangci-lint's `setupFormattersFlagSet`.
#[derive(clap::Args)]
struct FormatterArgs {
    /// Enable these formatters instead of the config's `formatters.enable`
    /// (repeatable; `a,b` is two names; an empty value is none).
    #[arg(short = 'E', long = "enable", value_name = "NAMES", allow_hyphen_values = true)]
    enable: Vec<StringSlice>,
}

impl FormatterArgs {
    /// What replaces `formatters.enable`. `-E ""` replaces it with nothing.
    fn given(&self) -> Option<Vec<String>> {
        (!self.enable.is_empty()).then(|| concat(&self.enable))
    }
}

/// A repeated flag takes its last value, as pflag's do; the list flags append.
#[derive(Parser)]
#[command(args_override_self = true)]
struct RunArgs {
    /// Package patterns (default: `./...`; see [`build_args`]).
    patterns: Vec<String>,

    /// Read config from this path (default: discover `.golangci.{json,toml,yaml,yml}` / `.guff.yml`).
    #[arg(short = 'c', long, value_parser = config_path_arg())]
    config: Option<PathBuf>,

    /// Do not read a configuration file.
    #[arg(long, action = clap::ArgAction::Set, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_value = "false", default_missing_value = "true", hide_default_value = true, value_parser = go_bool)]
    no_config: bool,

    #[command(flatten)]
    linters: LinterArgs,

    /// Run analyzers sequentially (tests / deterministic output).
    #[arg(long)]
    sequential: bool,

    /// Analyze `_test.go` files (`run.tests`, default true).
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    tests: Option<bool>,

    #[command(flatten)]
    issues: IssuesArgs,

    /// Exit code when at least one issue is found.
    /// Default: config `run.issues-exit-code`, else 1.
    #[arg(long, allow_hyphen_values = true, value_parser = go_int)]
    issues_exit_code: Option<i64>,

    /// Build tags passed to `go list` (repeatable; merged with `run.build-tags`).
    #[arg(long = "build-tags", value_name = "TAGS", allow_hyphen_values = true)]
    build_tags: Vec<StringSlice>,

    /// Modules download mode (`run.modules-download-mode`). If not empty,
    /// passed as `-mod=<mode>` to go tools.
    #[arg(long = "modules-download-mode")]
    modules_download_mode: Option<String>,

    /// Timeout for the whole run (Go duration: `1m`, `5m`, `30s`). `0` disables.
    /// Default: config `run.timeout`, else none.
    #[arg(long)]
    timeout: Option<String>,

    /// Number of concurrent workers (`run.concurrency`). `1` forces sequential,
    /// `0` means every CPU.
    #[arg(short = 'j', long = "concurrency", value_name = "N", allow_hyphen_values = true, value_parser = worker_count)]
    concurrency: Option<usize>,

    /// Output format (repeatable). Replaces what the config and the
    /// `--output.*` flags select; the default is theirs, or else text.
    /// Supported: `text`, `line-number`, `colored-line-number`, `json`,
    /// `checkstyle`, `sarif`, `tab`, `colored-tab`, `github-actions`,
    /// `teamcity`, `junit-xml`, `code-climate`, `html`.
    #[arg(long = "out-format", value_name = "FORMAT")]
    out_format: Vec<String>,

    /// Path display mode: `rel` (default, like golangci) or `abs`.
    #[arg(long = "path-mode", value_name = "MODE")]
    path_mode: Option<String>,

    /// Path prefix to add to the reported paths (`output.path-prefix`). Not
    /// with `--path-mode abs`.
    #[arg(long, value_name = "PREFIX", allow_hyphen_values = true)]
    path_prefix: Option<String>,

    /// Print the `N issues:` / `0 issues.` summary after the report
    /// (`output.show-stats`, default true). `--show-stats=false` turns it off;
    /// like a Go bool flag, the value needs `=`.
    #[arg(
        long = "show-stats",
        value_name = "BOOL",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "true",
        value_parser = go_bool
    )]
    show_stats: Option<bool>,

    #[command(flatten)]
    output: OutputFormatArgs,

    #[command(flatten)]
    accepted: AcceptedArgs,

    /// Disable the persistent issues cache.
    #[arg(long = "no-cache")]
    no_cache: bool,

    /// Stay running and re-lint when `.go` / `go.mod` files change (C-2).
    /// Keeps the package graph and issue-cache hashes in memory; does not
    /// retain type/SSA arenas between passes (idle RSS stays warm-sized).
    #[arg(long)]
    watch: bool,
}

/// One value of a pflag `StringSlice`: a line of CSV, so `a,"b,c"` is two
/// strings and an empty value none.
#[derive(Clone, Debug, PartialEq, Eq)]
struct StringSlice(Vec<String>);

impl std::str::FromStr for StringSlice {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let mut out = Vec::new();
        let mut rest = match s.trim_start_matches(['\r', '\n']) {
            "" if s.is_empty() => return Ok(Self(out)),
            "" => return Err("EOF".to_string()),
            line => line,
        };
        loop {
            if let Some(quoted) = rest.strip_prefix('"') {
                let mut field = String::new();
                rest = quoted;
                loop {
                    let Some((text, after)) = rest.split_once('"') else {
                        return Err("extraneous or missing \" in quoted-field".to_string());
                    };
                    field.push_str(text);
                    rest = after;
                    match after.strip_prefix('"') {
                        Some(after) => {
                            field.push('"');
                            rest = after;
                        }
                        None => break,
                    }
                }
                out.push(field);
                if !rest.is_empty() && !rest.starts_with([',', '\n']) && !rest.starts_with("\r\n") {
                    return Err("extraneous or missing \" in quoted-field".to_string());
                }
            } else {
                let end = rest.find([',', '\n']).unwrap_or(rest.len());
                let mut field = &rest[..end];
                rest = &rest[end..];
                if !rest.starts_with(',') {
                    field = field.strip_suffix('\r').unwrap_or(field);
                }
                if field.contains('"') {
                    return Err("bare \" in non-quoted-field".to_string());
                }
                out.push(field.to_string());
            }
            match rest.strip_prefix(',') {
                Some(next) => rest = next,
                // Only the first record is read.
                None => return Ok(Self(out)),
            }
        }
    }
}

/// A [`StringSlice`] value as it was written, for passing on to another
/// command: refused here, it is not reported as that command's failure.
fn checked_string_slice(s: &str) -> Result<String, String> {
    s.parse::<StringSlice>().map(|_| s.to_string())
}

fn concat(values: &[StringSlice]) -> Vec<String> {
    values.iter().flat_map(|v| v.0.iter().cloned()).collect()
}

/// golangci-lint's `setupLintersFlagSet`.
#[derive(clap::Args, Default)]
struct LinterArgs {
    /// Preset linter set (`standard` = golangci-lint v2 default).
    #[arg(long, visible_alias = "default")]
    preset: Option<String>,

    /// Enable an additional linter by name (repeatable; `a,b` is two names).
    #[arg(short = 'E', long = "enable", value_name = "NAMES", allow_hyphen_values = true)]
    enable: Vec<StringSlice>,

    /// Disable a linter from the preset (repeatable).
    #[arg(short = 'D', long = "disable", value_name = "NAMES", allow_hyphen_values = true)]
    disable: Vec<StringSlice>,

    /// Run only these linters (repeatable): the config's `linters` lists and
    /// its `formatters` are ignored, as are `-E` and `-D`. Settings and
    /// exclusions stay.
    #[arg(long, value_name = "NAMES", allow_hyphen_values = true)]
    enable_only: Vec<StringSlice>,

    /// Of the enabled linters, run only the fast ones (those of the `fast` preset).
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    fast_only: Option<bool>,
}

impl LinterArgs {
    fn given(&self) -> LinterFlags {
        LinterFlags {
            default: self.preset.clone(),
            enable: concat(&self.enable),
            disable: concat(&self.disable),
            enable_only: concat(&self.enable_only),
            fast_only: self.fast_only,
        }
    }
}

/// golangci-lint flags with nothing to do in guff, so that a command line
/// written for golangci-lint runs.
#[derive(clap::Args)]
struct AcceptedArgs {
    /// Accepted for golangci-lint: guff takes no lock, so runs are always parallel.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    allow_parallel_runners: Option<bool>,
    /// Accepted for golangci-lint: guff takes no lock.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    allow_serial_runners: Option<bool>,
    /// Deprecated upstream in favour of `--verbose`, and printed only with it.
    #[arg(long, hide = true, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    print_resources_usage: Option<bool>,
    /// Upstream ignores these two since v2.
    #[arg(long, hide = true, allow_hyphen_values = true)]
    skip_files: Vec<StringSlice>,
    #[arg(long, hide = true, allow_hyphen_values = true)]
    skip_dirs: Vec<StringSlice>,
    /// Profiles of golangci-lint itself, which guff does not write.
    #[arg(long, hide = true, allow_hyphen_values = true)]
    cpu_profile_path: Option<String>,
    #[arg(long, hide = true, allow_hyphen_values = true)]
    mem_profile_path: Option<String>,
    #[arg(long, hide = true, allow_hyphen_values = true)]
    trace_path: Option<String>,
}

impl AcceptedArgs {
    /// Upstream prints pflag's deprecation lines on stdout, ahead of a report
    /// that may be JSON; here they go to stderr.
    fn warn(&self) {
        const SEE_DOCS: &str = "check the documentation for more information.";
        for (flag, given, instead) in [
            ("print-resources-usage", self.print_resources_usage.is_some(), "use --verbose instead"),
            ("skip-files", !self.skip_files.is_empty(), SEE_DOCS),
            ("skip-dirs", !self.skip_dirs.is_empty(), SEE_DOCS),
        ] {
            if given {
                eprintln!("guff: Flag --{flag} has been deprecated, {instead}");
            }
        }
        for (flag, path) in [
            ("--cpu-profile-path", &self.cpu_profile_path),
            ("--mem-profile-path", &self.mem_profile_path),
            ("--trace-path", &self.trace_path),
        ] {
            if path.as_deref().is_some_and(|p| !p.is_empty()) {
                eprintln!("guff: warning: {flag} is ignored, no profile is written");
            }
        }
    }
}

/// golangci-lint's `setupIssuesFlagSet`: the `issues` keys as flags. pflag's
/// precedence: a given flag wins over the config, with an empty or false value
/// too.
#[derive(clap::Args, Default)]
struct IssuesArgs {
    /// Maximum issues per linter; `0` means unlimited.
    #[arg(long, value_name = "N", allow_hyphen_values = true, value_parser = issue_limit)]
    max_issues_per_linter: Option<i32>,
    /// Maximum issues with the same text; `0` means unlimited.
    #[arg(long, value_name = "N", allow_hyphen_values = true, value_parser = issue_limit)]
    max_same_issues: Option<i32>,
    /// Report at most one issue per line.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    uniq_by_line: Option<bool>,
    /// Show only new issues: those in unstaged changes and untracked files, or
    /// without any, those in changes since HEAD~. In CI prefer
    /// `--new-from-rev=HEAD~`: a file generated before guff runs hides the
    /// commit from `--new`.
    #[arg(short = 'n', long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    new: Option<bool>,
    /// Show only new issues created after git revision `REV`.
    #[arg(long, value_name = "REV")]
    new_from_rev: Option<String>,
    /// Show only new issues created in the git patch at `PATH`.
    #[arg(long, value_name = "PATH")]
    new_from_patch: Option<String>,
    /// Show only new issues created after the merge base of `REV` and HEAD.
    #[arg(long, value_name = "REV")]
    new_from_merge_base: Option<String>,
    /// With a `--new*` option, show the issues in any part of a changed file.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    whole_files: Option<bool>,
    /// Apply suggested fixes to source files and omit fixed issues from output.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    fix: Option<bool>,
}

impl RunArgs {
    /// The config keys the given flags replace.
    fn replaced_keys(&self) -> Vec<&'static str> {
        let i = &self.issues;
        [
            ("run.timeout", self.timeout.is_some()),
            ("run.tests", self.tests.is_some()),
            ("run.concurrency", self.concurrency.is_some()),
            ("run.issues-exit-code", self.issues_exit_code.is_some()),
            ("run.modules-download-mode", self.modules_download_mode.is_some()),
            ("run.allow-parallel-runners", self.accepted.allow_parallel_runners.is_some()),
            ("run.allow-serial-runners", self.accepted.allow_serial_runners.is_some()),
            ("output.path-prefix", self.path_prefix.is_some()),
            ("output.path-mode", self.path_mode.is_some()),
            ("output.show-stats", self.show_stats.is_some()),
            ("issues.max-issues-per-linter", i.max_issues_per_linter.is_some()),
            ("issues.max-same-issues", i.max_same_issues.is_some()),
            ("issues.uniq-by-line", i.uniq_by_line.is_some()),
            ("issues.new", i.new.is_some()),
            ("issues.new-from-rev", i.new_from_rev.is_some()),
            ("issues.new-from-patch", i.new_from_patch.is_some()),
            ("issues.new-from-merge-base", i.new_from_merge_base.is_some()),
            ("issues.whole-files", i.whole_files.is_some()),
            ("issues.fix", i.fix.is_some()),
        ]
        .into_iter()
        .filter_map(|(key, given)| given.then_some(key))
        .collect()
    }
}

impl IssuesArgs {
    /// Put the given flags over `issues`.
    fn apply(&self, issues: &mut crate::config::IssuesConfig) {
        fn set<T: Clone>(to: &mut T, flag: &Option<T>) {
            if let Some(v) = flag {
                *to = v.clone();
            }
        }
        set(&mut issues.max_issues_per_linter, &self.max_issues_per_linter);
        set(&mut issues.max_same_issues, &self.max_same_issues);
        set(&mut issues.new, &self.new);
        set(&mut issues.whole_files, &self.whole_files);
        set(&mut issues.fix, &self.fix);
        for (to, flag) in [
            (&mut issues.new_from_rev, &self.new_from_rev),
            (&mut issues.new_from_patch, &self.new_from_patch),
            (&mut issues.new_from_merge_base, &self.new_from_merge_base),
        ] {
            *to = flag.clone().or(to.take());
        }
        issues.uniq_by_line = self.uniq_by_line.or(issues.uniq_by_line);
    }
}

/// golangci-lint's `setupOutputFormatsFlagSet`: `output.formats` on the command
/// line. A relative path is under the config file's directory, like the file's.
#[derive(clap::Args)]
struct OutputFormatArgs {
    /// Write the text report to `stdout`, `stderr` or a file.
    #[arg(long = "output.text.path", value_name = "PATH")]
    text_path: Option<String>,
    /// Print the linter name at the end of the issue text.
    #[arg(long = "output.text.print-linter-name", value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    text_print_linter_name: Option<bool>,
    /// Print the lines of code with the issue.
    #[arg(long = "output.text.print-issued-lines", value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    text_print_issued_lines: Option<bool>,
    /// Use colors.
    #[arg(long = "output.text.colors", value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    text_colors: Option<bool>,
    /// Write the json report to `stdout`, `stderr` or a file.
    #[arg(long = "output.json.path", value_name = "PATH")]
    json_path: Option<String>,
    /// Write the tab report to `stdout`, `stderr` or a file.
    #[arg(long = "output.tab.path", value_name = "PATH")]
    tab_path: Option<String>,
    /// Print the linter name before the issue text.
    #[arg(long = "output.tab.print-linter-name", value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    tab_print_linter_name: Option<bool>,
    /// Use colors.
    #[arg(long = "output.tab.colors", value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    tab_colors: Option<bool>,
    /// Write the html report to `stdout`, `stderr` or a file.
    #[arg(long = "output.html.path", value_name = "PATH")]
    html_path: Option<String>,
    /// Write the checkstyle report to `stdout`, `stderr` or a file.
    #[arg(long = "output.checkstyle.path", value_name = "PATH")]
    checkstyle_path: Option<String>,
    /// Write the code-climate report to `stdout`, `stderr` or a file.
    #[arg(long = "output.code-climate.path", value_name = "PATH")]
    code_climate_path: Option<String>,
    /// Write the junit-xml report to `stdout`, `stderr` or a file.
    #[arg(long = "output.junit-xml.path", value_name = "PATH")]
    junit_xml_path: Option<String>,
    /// Support extra JUnit XML fields.
    #[arg(long = "output.junit-xml.extended", value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    junit_xml_extended: Option<bool>,
    /// Write the teamcity report to `stdout`, `stderr` or a file.
    #[arg(long = "output.teamcity.path", value_name = "PATH")]
    teamcity_path: Option<String>,
    /// Write the sarif report to `stdout`, `stderr` or a file.
    #[arg(long = "output.sarif.path", value_name = "PATH")]
    sarif_path: Option<String>,
}

impl OutputFormatArgs {
    /// The flags that were given.
    fn given(&self) -> Vec<FormatFlag> {
        let all: [(&'static str, &'static str, Option<serde_yaml::Value>); 15] = [
            ("text", "path", self.text_path.as_deref().map(Into::into)),
            ("json", "path", self.json_path.as_deref().map(Into::into)),
            ("tab", "path", self.tab_path.as_deref().map(Into::into)),
            ("html", "path", self.html_path.as_deref().map(Into::into)),
            ("checkstyle", "path", self.checkstyle_path.as_deref().map(Into::into)),
            ("code-climate", "path", self.code_climate_path.as_deref().map(Into::into)),
            ("junit-xml", "path", self.junit_xml_path.as_deref().map(Into::into)),
            ("teamcity", "path", self.teamcity_path.as_deref().map(Into::into)),
            ("sarif", "path", self.sarif_path.as_deref().map(Into::into)),
            ("text", "print-linter-name", self.text_print_linter_name.map(Into::into)),
            ("text", "print-issued-lines", self.text_print_issued_lines.map(Into::into)),
            ("text", "colors", self.text_colors.map(Into::into)),
            ("tab", "print-linter-name", self.tab_print_linter_name.map(Into::into)),
            ("tab", "colors", self.tab_colors.map(Into::into)),
            ("junit-xml", "extended", self.junit_xml_extended.map(Into::into)),
        ];
        all.into_iter().filter_map(|(format, key, v)| Some((format, key, v?))).collect()
    }
}

/// A pflag bool (`strconv.ParseBool`).
fn go_bool(s: &str) -> Result<bool, String> {
    match s {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(false),
        _ => Err("must be true or false".to_string()),
    }
}

/// A pflag int (`strconv.ParseInt(s, 0, 64)`): `0x2`, `010` for 8, `1_000`.
fn go_int(s: &str) -> Result<i64, String> {
    guff_gostd::strconv::parse_int(s, 0, 64)
        .map_err(|e| guff_gostd::strconv::num_error("ParseInt", s, e))
}

/// `--max-issues-per-linter`, `--max-same-issues`: below 1 there is no limit,
/// and no run has as many issues as an `i32` counts.
fn issue_limit(s: &str) -> Result<i32, String> {
    go_int(s).map(|n| n.clamp(i32::MIN.into(), i32::MAX.into()) as i32)
}

/// `-j`: like `runtime.GOMAXPROCS`, anything below 1 leaves the default, which
/// is `0` here.
fn worker_count(s: &str) -> Result<usize, String> {
    go_int(s).map(|n| usize::try_from(n).unwrap_or(0))
}

#[derive(Parser)]
struct MigrateArgs {
    /// Config file to migrate (default: discover `.golangci.{json,toml,yaml,yml}` / `.guff.yml`).
    #[arg(short = 'c', long, value_parser = config_path_arg())]
    config: Option<PathBuf>,

    /// Skip validation (allow re-migrating or v2 files).
    #[arg(long)]
    skip_validation: bool,
}

#[derive(Parser)]
struct VersionArgs {
    /// Display only the version number.
    #[arg(long)]
    short: bool,
}

#[derive(Parser)]
#[command(args_override_self = true)]
struct LintersArgs {
    /// Read config from this path (default: discover `.golangci.{json,toml,yaml,yml}` / `.guff.yml`).
    #[arg(short = 'c', long, value_parser = config_path_arg())]
    config: Option<PathBuf>,

    /// Do not read a configuration file.
    #[arg(long, action = clap::ArgAction::Set, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_value = "false", default_missing_value = "true", hide_default_value = true, value_parser = go_bool)]
    no_config: bool,

    #[command(flatten)]
    linters: LinterArgs,

    /// Display as JSON.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    json: Option<bool>,
}

#[derive(Parser)]
#[command(args_override_self = true)]
struct FormattersArgs {
    /// Read config from this path (default: discover `.golangci.{json,toml,yaml,yml}` / `.guff.yml`).
    #[arg(short = 'c', long, value_parser = config_path_arg())]
    config: Option<PathBuf>,

    /// Do not read a configuration file.
    #[arg(long, action = clap::ArgAction::Set, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_value = "false", default_missing_value = "true", hide_default_value = true, value_parser = go_bool)]
    no_config: bool,

    #[command(flatten)]
    formatters: FormatterArgs,

    /// Display as JSON.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    json: Option<bool>,
}

#[derive(Parser)]
#[command(args_override_self = true)]
struct ConfigArgs {
    /// Read config from this path (default: discover `.golangci.{json,toml,yaml,yml}` / `.guff.yml`).
    #[arg(short = 'c', long, global = true, value_parser = config_path_arg())]
    config: Option<PathBuf>,

    /// Do not read a configuration file.
    #[arg(long, global = true, action = clap::ArgAction::Set, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_value = "false", default_missing_value = "true", hide_default_value = true, value_parser = go_bool)]
    no_config: bool,

    #[command(subcommand)]
    command: Option<ConfigCommand>,
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the path of the configuration file in use, on stderr as
    /// golangci-lint does. Exits with 6 when there is none.
    #[command(args_override_self = true)]
    Path {
        /// Display as JSON, on stdout.
        #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
        json: Option<bool>,
    },
}

#[derive(Parser)]
#[command(args_override_self = true)]
struct HelpArgs {
    /// `linters`, `formatters`, or a command.
    topic: Vec<String>,

    /// Display `linters` or `formatters` as JSON.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = go_bool)]
    json: Option<bool>,
}

#[derive(Parser)]
struct CacheArgs {
    #[command(subcommand)]
    command: CacheCommand,
}

#[derive(Subcommand)]
enum CacheCommand {
    /// Remove the cache directory.
    Clean,
    /// Show cache directory and size.
    Status,
}

/// Run the guff CLI (also used by binaries produced by `guff custom`).
pub fn main() -> ExitCode {
    // A-9: wall from process entry through config+registry, before run_linters.
    let startup = Instant::now();
    guff_runner::init_rayon_global_stack();
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => return clap_exit(err),
    };
    let verbose = cli.verbose.unwrap_or(false);
    match cli.command {
        Commands::Run(args) => match run_cmd(args, cli.color, verbose, startup) {
            Ok(code) => ExitCode::from(code as u8),
            Err(err @ RunError::Timeout) => {
                eprintln!("level=error msg=\"{err}\"");
                ExitCode::from(EXIT_TIMEOUT as u8)
            }
            Err(RunError::Failure(msg, code)) => {
                eprintln!("{}", RunError::failure_log_line(&msg));
                ExitCode::from(code as u8)
            }
            Err(RunError::Fatal(msg)) => {
                eprintln!("guff: {msg}");
                ExitCode::from(EXIT_LOG_FATAL as u8)
            }
            Err(err) => command_error(err),
        },
        Commands::Fmt(args) => match fmt_cmd(args) {
            Ok(code) => ExitCode::from(code as u8),
            Err(err) => command_error(err),
        },
        Commands::Migrate(args) => match migrate_cmd(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => command_error(err),
        },
        Commands::Version(args) => {
            if args.short {
                println!("{}", guff_version());
            } else {
                println!("{}", version_banner());
            }
            ExitCode::SUCCESS
        }
        Commands::Linters(args) => match linters_cmd(args, cli.color) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => command_error(err),
        },
        Commands::Formatters(args) => match formatters_cmd(args, cli.color) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => command_error(err),
        },
        Commands::Config(args) => match config_cmd(args) {
            Ok(code) => ExitCode::from(code as u8),
            Err(err) => command_error(err),
        },
        Commands::Help(args) => help_cmd(args, cli.color),
        Commands::Cache(args) => match cache_cmd(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => command_error(err),
        },
        Commands::Compare(args) => compare_cmd(args),
        Commands::Custom(args) => match custom_cmd(args, verbose) {
            Ok(path) => {
                println!("{}", path.display());
                ExitCode::SUCCESS
            }
            Err(err) => command_error(err),
        },
    }
}

/// `cmd/golangci-lint/main.go`: an error out of `Execute` exits with
/// `exitcodes.Failure`, whichever subcommand returned it.
fn command_error(err: impl std::fmt::Display) -> ExitCode {
    eprintln!("guff: {err}");
    ExitCode::from(EXIT_FAILURE as u8)
}

/// cobra's usage errors (unknown flag or command, a flag value that does not
/// parse, a missing flag value) come back out of `Execute` like any other
/// error, so golangci-lint exits with `exitcodes.Failure` where clap would
/// exit 2. A bare `golangci-lint` (or a bare `cache`) prints the help on
/// stdout and exits 0; `--help` stays clap's (0). guff has no top-level
/// `--version` flag (upstream does), so that one is still a usage error.
fn clap_exit(err: clap::Error) -> ExitCode {
    use clap::error::ErrorKind;
    match err.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            let _ = err.print();
            ExitCode::SUCCESS
        }
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            // The help clap renders here goes to stderr; cobra's goes to stdout.
            // The rendered help already ends with a newline, as `--help`'s does.
            let _ = write!(io::stdout(), "{}", err.render());
            ExitCode::SUCCESS
        }
        _ => {
            let _ = err.print();
            ExitCode::from(EXIT_FAILURE as u8)
        }
    }
}

fn compare_cmd(args: CompareArgs) -> ExitCode {
    let guff = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => return command_error(format!("cannot locate the guff binary: {e}")),
    };
    let opts = crate::compare::CompareOptions {
        golangci_lint: args.golangci_lint,
        guff,
        config: args.config,
        no_config: args.no_config,
        build_tags: args.build_tags,
        patterns: if args.patterns.is_empty() { vec!["./...".into()] } else { args.patterns },
        limit: args.limit,
    };
    match crate::compare::run_compare(&opts, crate::GOLANGCI_LINT_COMPAT, guff_version()) {
        Ok((code, report)) => {
            print!("{report}");
            ExitCode::from(code as u8)
        }
        Err(e) => command_error(e),
    }
}

fn custom_cmd(args: CustomArgs, verbose: bool) -> Result<PathBuf, CustomError> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let path = match args.config {
        Some(p) => p,
        None => discover_custom_config(&cwd).ok_or_else(|| {
            CustomError::Message(
                "no .custom-gcl.yml / .custom-guff.yml found (use -c)".into(),
            )
        })?,
    };
    let config = load_custom_config(&path)?;
    let config_dir = path
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    build_custom(BuildCustomOptions {
        config,
        config_dir,
        verbose,
        build_dir: None,
    })
}

fn run_cmd(args: RunArgs, color: ColorWhen, verbose: bool, startup: Instant) -> Result<i32, RunError> {
    args.accepted.warn();
    let loaded = load_run_config(&ConfigFlags {
        no_config: args.no_config,
        listing: false,
        config: args.config.as_ref(),
        first_arg: args.patterns.first().map(String::as_str),
        linters: args.linters.given(),
        formatters: None,
        modules_download_mode: args.modules_download_mode.as_deref(),
        formats: args.output.given(),
        issues: Some(&args.issues),
        replaced: args.replaced_keys(),
        bound: RUN_FLAG_KEYS,
    })?;
    if verbose {
        match &loaded.config_path {
            Some(path) => eprintln!("guff: used config file {}", path.display()),
            None => eprintln!("guff: no config file"),
        }
    }
    let selection = loaded.selection;
    let linter_names = selection.resolve_names();
    let settings = &loaded.linter_settings;

    // `lintersdb.NewLinterBuilder().Build` constructs *every* linter before
    // any name is validated, so the settings warnings those constructors log
    // (exhaustive's deprecated keys, gofumpt's `extra-rules`) come first —
    // also ahead of an `unknown linters` error. The gofumpt linter sees
    // `formatters.settings.gofumpt` only when gofumpt is in
    // `formatters.enable` (`handleFormatterOverrides`); otherwise its settings
    // are the zero value and it stays quiet.
    let mut bag = (*settings.to_bag()).clone();
    if linter_names.iter().any(|n| n == "unparam") {
        bag.insert("buildir_go_ssa_body", true);
    }
    // `go env GOMOD` and `os.Getwd()`, which gomodguard goes by.
    let work_dir = guff_build::getwd().ok();
    bag.insert("gomodguard", guff_import::GomodguardOptions { work_dir: work_dir.clone(), ..settings.gomodguard.clone() });
    bag.insert("gomodguard_v2", guff_import::GomodguardV2Options { work_dir, ..settings.gomodguard_v2.clone() });
    let gofumpt_enabled = loaded.formatters.enable.iter().any(|n| n == "gofumpt");
    let gofumpt_settings = gofumpt_enabled.then(|| loaded.formatters.gofumpt_options());
    if let Some(g) = &gofumpt_settings {
        crate::config::warn_gofumpt_deprecations(g);
    }

    // nolintlint enables no analyzer of its own: it reports on the `//nolint`
    // comments, which the issue filter is already parsing.
    // `settings.nolintlint.allow-unused` rides along inside the style.
    let is_plugin = |name: &str| selection.plugins.iter().any(|p| p.name == name);
    let nolintlint_enabled =
        linter_names.iter().any(|n| n == NOLINTLINT_NAME) && !is_plugin(NOLINTLINT_NAME);

    let mut unknown = Vec::new();
    let real: Vec<String> = linter_names
        .iter()
        .filter(|n| !is_meta_linter(n) || is_plugin(n))
        .cloned()
        .collect();
    let analyzers = resolve_linters_with_settings(&real, settings, &mut |n| unknown.push(n.to_string()));

    // Fail closed, like golangci-lint (`unknown linters: '...'`, exit 3).
    //
    // This used to warn and keep going, which meant a typo'd or not-yet-wired
    // linter degraded into "silently not checked": the run exits 0 with no
    // findings and nothing downstream can tell that apart from a clean tree.
    // The 2026-08-17 field report (issue G) called it out as the thing that
    // makes every other coverage gap hard to notice. guff resolves all 112
    // golangci-lint v2 linter names plus any linked module plugin — gated by
    // `cli_test::every_isolate_linter_name_resolves` — so a name that reaches
    // here is genuinely not a linter.
    //
    // The names as written are checked first (`LoadedRun::unknown_linters`, the
    // upstream check); what is left for the resolver to refuse comes from a v1
    // config, which that check skips.
    let unknown = if loaded.unknown_linters.is_empty() { unknown } else { loaded.unknown_linters.clone() };
    if !unknown.is_empty() {
        eprintln!("guff: {}", unknown_linters_message(&unknown));
        return Ok(crate::EXIT_CONFIG_ERROR);
    }
    if let Some(group) = &loaded.unknown_group {
        return Err(RunError::Message(format!("unknown group: {group}")));
    }
    if verbose {
        let mut active = linter_names.clone();
        active.extend(loaded.formatters.enable.iter().cloned());
        active.sort();
        eprintln!("guff: active {} linters: [{}]", active.len(), active.join(" "));
    }

    // `printDeprecatedLinterMessages`: a deprecated linter runs, with a
    // warning. Upstream walks a map, so its order is random; guff sorts.
    let mut deprecated: Vec<&String> = linter_names
        .iter()
        .filter(|n| crate::registry::deprecation(n).is_some())
        .collect();
    deprecated.sort();
    for name in deprecated {
        if let Some((since, message, replacement)) = crate::registry::deprecation(name) {
            eprintln!(
                "guff: The linter '{name}' is deprecated (since {since}) due to: \
                 {message} Replaced by {replacement}."
            );
        }
    }

    note_partial_linters_once(&linter_names);

    // An empty selection means the config asked for nothing — `default: none`
    // with no `enable`, or every default linter listed under `disable`. It used
    // to fall back to the standard preset, which turned "disable everything"
    // into "run everything"; golangci-lint answers
    // `Running error: no linters enabled` and exits 3. Formatters are counted
    // too: `linters.default: none` alongside `formatters.enable` is a valid
    // format-only config and must still run.
    let any_formatter = loaded
        .formatters
        .enable
        .iter()
        .any(|n| guff_fmt::is_formatter(n));
    if analyzers.is_empty() && !nolintlint_enabled && !any_formatter {
        eprintln!("guff: no linters enabled");
        return Ok(crate::EXIT_NO_LINTERS);
    }

    let mut build_tags = loaded.build_tags;
    build_tags.extend(concat(&args.build_tags));

    let mut filter = loaded.filter;
    filter.nolintlint = nolintlint_enabled.then(|| settings.nolintlint.to_style());
    filter.enabled_linters = linter_names.iter().cloned().collect();

    let timeout = resolve_timeout(args.timeout.as_deref(), loaded.timeout.as_deref())?;
    let concurrency = args.concurrency.or(loaded.concurrency);
    let sequential = args.sequential || concurrency == Some(1);

    let explicit = if args.out_format.is_empty() {
        loaded.v1_formats
    } else {
        resolve_out_formats(&args.out_format).map_err(RunError::Message)?
    };
    let out_formats = if explicit.is_empty() || (args.out_format.is_empty() && !loaded.formats.is_empty()) {
        let color = use_color(color, io::stdout().is_terminal(), |k| std::env::var_os(k));
        loaded.formats.specs(loaded.base_path.as_deref(), color)
    } else {
        // These name colored and plain formats apart; only `--color never`
        // overrides the name.
        explicit
            .into_iter()
            .map(|mut spec| {
                if color == ColorWhen::Never {
                    spec.kind = spec.kind.plain();
                }
                spec.printer = loaded.formats.printer_options(spec.kind);
                spec.extended |= loaded.formats.junit_xml.extended;
                spec
            })
            .collect()
    };

    // `preRunE`'s `cache.NewCache`, after the config and the printers: a
    // relative cache path or an unknown UserCacheDir stops the run instead of
    // linting uncached. `--no-cache` (guff only) needs no directory.
    if !args.no_cache {
        guff_runner::require_cache_dir().map_err(RunError::Fatal)?;
    }

    let fix = loaded.issues_fix;

    // `lint.NewRunner` → `goformatters.NewMetaFormatter` builds the gofumpt
    // formatter a second time for the fix/format processor, so a `run` with
    // gofumpt enabled logs the `extra-rules` warning twice (measured on
    // 2.15.0). Upstream builds the runner after loading packages, so a load
    // failure there leaves one warning; guff prints both up front.
    if let Some(g) = &gofumpt_settings {
        crate::config::warn_gofumpt_deprecations(g);
    }

    let tests = args.tests.unwrap_or(loaded.tests);
    let patterns = build_args(&args.patterns);
    let formatters = build_formatter_run_config(
        &loaded.formatters,
        loaded.base_path.clone(),
        &loaded.go_version,
        &patterns,
        !args.no_cache,
        tests,
        build_tags.clone(),
        loaded.linters_generated,
    );
    // An enabled formatter is a linter to upstream's `EnabledSet`: a directive
    // that names one and suppresses nothing is unused.
    if let Some(cfg) = &formatters {
        filter.enabled_linters.extend(cfg.enable.iter().cloned());
    }

    let mut path_mode = loaded.path_mode;
    if let Some(raw) = args.path_mode.as_deref() {
        match crate::PathMode::parse(raw) {
            Some(m) => path_mode = m,
            None => {
                return Err(RunError::Message(format!(
                    "invalid --path-mode {raw:?}; use rel or abs"
                )));
            }
        }
    }

    if crate::debug::enabled() {
        eprintln!(
            "guff: phase startup (config+registry) {:.2}s",
            startup.elapsed().as_secs_f64()
        );
    }

    // contextcheck needs (1) same-module fact typecheck, (2) methods in SrcFuncs,
    // (3) SSA on ill-typed packages. Each costs peak RSS on large corpora, so
    // enable only when that analyzer is in the run.
    //
    // `buildir_src_methods` is NOT merely a cost knob: turning it on globally
    // makes SA5011 report 6 false positives on prometheus, because guff-ssa is a
    // go/ssa port with no σ-nodes and SA5011 tests IR value identity (see
    // docs/COMPAT-HARDENING.md §7). Checks that need upstream's SrcFuncs and do
    // not have that gap call `BuildIrResult::src_funcs_with_methods()` instead —
    // same SSA program, different function list, no rebuild.
    let need_ctx = crate::analyzers_need_same_module_fact_packages(&analyzers);
    bag.insert("buildir_src_methods", need_ctx);
    bag.insert("buildir_despite_errors", need_ctx);
    let opts = LintOptions {
        patterns,
        analyzers,
        sequential,
        // `os.Exit` takes an int and the system keeps its low bits.
        issues_exit_code: args.issues_exit_code.or(loaded.issues_exit_code).unwrap_or(1) as i32,
        build_tags,
        modules_download_mode: loaded.modules_download_mode,
        tests,
        filter,
        settings: std::sync::Arc::new(bag),
        settings_fingerprint: loaded.settings_fingerprint.clone(),
        timeout,
        concurrency,
        out_formats,
        use_cache: !args.no_cache,
        cache_dir: None,
        fix,
        formatters,
        path_mode,
        path_prefix: args.path_prefix.or(loaded.path_prefix),
        // pflag: the flag, when given, wins over the config key.
        show_stats: args.show_stats.unwrap_or(loaded.show_stats),
    };
    if let Some(err) = loaded.exclusion_paths_error {
        // `lint.NewRunner` finds it once the packages are loaded, and what is
        // wrong with those is said first.
        crate::prepare_linter_run(&opts)?;
        return Err(RunError::Failure(err, crate::EXIT_RUN_FAILURE));
    }
    if args.watch {
        run_watch(&opts)
    } else {
        // One shot: the process exits as soon as this returns, so hand the
        // package graph and type arenas to the kernel instead of walking them.
        let result = run_and_write_with_teardown(&opts, &mut io::stdout(), Teardown::LeakOnProcessExit);
        if verbose {
            eprintln!("guff: execution took {:.3}s", startup.elapsed().as_secs_f64());
        }
        result
    }
}

/// On an interactive terminal, say once (per cache directory) which enabled
/// linters have known gaps against golangci-lint, and how to check a
/// repository. Never in CI or pipes: stderr must be a terminal.
fn note_partial_linters_once(linter_names: &[String]) {
    if !io::stderr().is_terminal() {
        return;
    }
    let mut partial: Vec<&str> = linter_names
        .iter()
        .map(String::as_str)
        .filter(|n| crate::registry::known_partial(n))
        .collect();
    if partial.is_empty() {
        return;
    }
    let Ok(dir) = default_cache_dir() else { return };
    let marker = dir.join("partial-linters-noted");
    if marker.exists() {
        return;
    }
    partial.sort_unstable();
    eprintln!(
        "guff: note: {} can differ from golangci-lint in some cases ({}). \
         `guff compare` runs both on your code and lists any difference. \
         (Shown once.)",
        partial.join(", "),
        crate::compare::COMPATIBILITY_URL
    );
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(&marker, b"");
}

/// Build the `guff run` formatter-diagnostics config from `formatters` config.
/// Returns `None` when no (implemented) formatter is enabled.
fn build_formatter_run_config(
    formatters: &FormattersV2,
    base_path: Option<PathBuf>,
    go_version: &str,
    patterns: &[String],
    use_format_cache: bool,
    include_tests: bool,
    build_tags: Vec<String>,
    linters_generated: guff_fmt::GeneratedMode,
) -> Option<crate::FormatterRunConfig> {
    let enable: Vec<String> = formatters
        .enable
        .iter()
        .filter(|n| guff_fmt::is_formatter(n))
        .cloned()
        .collect();
    if enable.is_empty() {
        return None;
    }

    let paths = resolve_format_paths(patterns);

    let mut gofumpt = formatters.gofumpt_options();
    if gofumpt.lang.is_none() {
        // golangci sets `GoFumpt.LangVersion` to `run.go`, which is never
        // empty after `handleGoVersion` (see `detect_run_go`). Empty must not
        // become "go1" (that disables the 0o octal rewrite — gin's
        // `//nolint:gofumpt` on time.Date(…, 07, 01, …)).
        gofumpt.lang = Some(go_version.to_string());
    }
    gofumpt.match_golangci = !std::env::var_os("GUFF_GOFUMPT_MATCH_GOLANGCI")
        .is_some_and(|v| v == "0");

    Some(crate::FormatterRunConfig {
        enable,
        gofmt: formatters.gofmt_options(),
        gofumpt,
        goimports: formatters.goimports_options(),
        gci: formatters.gci_options(),
        golines: formatters.golines_options(),
        // `formatters.exclusions.generated` does **not** apply here.
        // `handleFormatterExclusions` folds only `formatters.exclusions.paths`
        // into the linters rules, so in `golangci-lint run` a formatter's
        // findings are filtered by `linters.exclusions.generated` — which
        // `config.Loader.Load` defaults to *strict*, not lax. Measured over
        // three shapes and four configs: setting `linters.exclusions.generated:
        // disable` changes what `run` reports, setting
        // `formatters.exclusions.generated: disable` changes nothing.
        //
        // The formatters key is upstream's `golangci-lint fmt` default and is
        // still read there (`fmt_cmd`).
        generated: linters_generated,
        exclude: crate::exclude::formatter_path_exclusion(&formatters.exclusions.paths, base_path),
        paths,
        use_format_cache,
        cache_dir: None,
        include_tests,
        build_tags,
    })
}

/// golangci-lint's `buildArgs` (`pkg/lint/package.go`): no argument is
/// `./...`, and an argument that starts with neither `.` nor a path root is
/// made local — `q` is `./q`, `example.com/m/q` is `./example.com/m/q` (a
/// directory that is usually not there, so `go list` reports it). go/packages
/// never sees a bare import path, which is why `golangci-lint run q` lints the
/// directory `q` rather than asking for a standard-library package `q`.
///
/// The config search (`args[0]`) and `linters` read the arguments as given.
fn build_args(args: &[String]) -> Vec<String> {
    if args.is_empty() {
        return vec!["./...".to_string()];
    }
    args.iter()
        .map(|arg| {
            if arg.starts_with('.') || Path::new(arg).is_absolute() {
                arg.clone()
            } else {
                format!(".{}{arg}", std::path::MAIN_SEPARATOR)
            }
        })
        .collect()
}

/// Where the formatter checks may start before the packages are loaded:
/// `./...` is everything under `.`, `./pkg` the directory (or file) alone.
///
/// Only a guess ([`crate::FormatRoot`]), so a pattern that names no path is
/// left out: `./o...` (every package starting with `o`), `./nope`.
fn resolve_format_paths(patterns: &[String]) -> Vec<crate::FormatRoot> {
    let mut out: Vec<crate::FormatRoot> = Vec::new();
    for pat in patterns {
        let (path, recursive) = match pat.strip_suffix("...") {
            Some(dir) => (dir.trim_end_matches('/'), true),
            None => (pat.as_str(), false),
        };
        let path = match path {
            // `/...`: walking the whole disk is not worth a guess.
            "" if pat.starts_with('/') => continue,
            "" => PathBuf::from("."),
            path => PathBuf::from(path),
        };
        let root = crate::FormatRoot { path, recursive };
        if root.path.exists() && !out.contains(&root) {
            out.push(root);
        }
    }
    out
}

/// Resolve timeout: CLI > config > default (none). Zero and less disable it.
fn resolve_timeout(
    cli: Option<&str>,
    config: Option<&str>,
) -> Result<Option<Duration>, RunError> {
    // The flag replaces the config value before anything decodes that one.
    let d = match (cli, config) {
        (Some(raw), _) => parse_go_duration(raw).map_err(|_| {
            RunError::Message(format!(
                "invalid argument {} for \"--timeout\" flag: must be a duration like \"30s\" or \"5m\"",
                guff_gostd::strconv::quote(raw)
            ))
        })?,
        (None, raw) => parse_go_duration(raw.unwrap_or(DEFAULT_TIMEOUT)).map_err(|e| {
            RunError::Message(format!("invalid config: error decoding 'run.timeout': {e}"))
        })?,
    };
    if d.is_zero() {
        Ok(None)
    } else {
        Ok(Some(d))
    }
}

struct LoadedRun {
    selection: LinterSelection,
    /// [`LinterSelection::unknown_names`]; the command refuses to start on it.
    unknown_linters: Vec<String>,
    /// [`ConfigFile::unknown_linter_group`]; refused after `unknown_linters`.
    unknown_group: Option<String>,
    /// [`crate::exclude::exclusion_paths_error`]; only `run` builds the
    /// processor that refuses it, after it has loaded the packages.
    exclusion_paths_error: Option<String>,
    /// The file that was read.
    config_path: Option<PathBuf>,
    filter: IssueFilter,
    build_tags: Vec<String>,
    /// `run.modules-download-mode`, already overridden by the flag.
    modules_download_mode: Option<String>,
    tests: bool,
    linter_settings: LinterSettings,
    /// Canonical fingerprint of the raw linter-settings YAML (cache salt).
    settings_fingerprint: String,
    timeout: Option<String>,
    issues_exit_code: Option<i64>,
    concurrency: Option<usize>,
    /// `output.formats`, `--output.*` flags included.
    formats: Formats,
    /// The formats a v1 config selects; empty for v2.
    v1_formats: Vec<OutputSpec>,
    /// `GetBasePath`: what a relative report path is under.
    base_path: Option<PathBuf>,
    formatters: FormattersV2,
    /// `linters.exclusions.generated` after the v2 fold (strict when unset).
    ///
    /// The formatters that run inside `guff run` are filtered by *this*, not by
    /// `formatters.exclusions.generated` — see `build_formatter_run_config`.
    linters_generated: guff_fmt::GeneratedMode,
    go_version: String,
    path_mode: crate::PathMode,
    path_prefix: Option<String>,
    /// `output.show-stats` (golangci default true, also under `--no-config`).
    show_stats: bool,
    /// `issues.fix` — the config spelling of `--fix`.
    ///
    /// golangci-lint applies the fix and then omits the issue, so a config
    /// setting this rewrites the tree and reports less. guff parsed the key as
    /// known (it is in `V2_ISSUES_KEYS`) and then ignored it, which is how
    /// grafana/loki came out 10 findings apart from golangci-lint with no
    /// warning on either side.
    issues_fix: bool,
}

/// `PluginModuleBuilder.Build`, then `PluginGoBuilder.Build`: every plugin
/// `linters.settings.custom` declares is built, enabled or not, and the first
/// failure ends the process. A `type` neither of them knows is skipped.
///
/// guff cannot load a Go plugin (`.so`), and neither can the golangci-lint that
/// is released: it is built without cgo, where `plugin.Open` always answers
/// `plugin: not implemented`.
///
/// Upstream ranges over a Go map, so which of two failures it reports varies;
/// here it is the first by name.
fn build_plugins(settings: &LinterSettings) -> Result<Vec<ModulePlugin>, ConfigError> {
    use guff_gostd::strconv::quote;
    let error = |msg: String| ConfigError::LinterSettings(format!("build linters: {msg}"));
    let mut custom: Vec<_> = settings.custom.iter().collect();
    custom.sort_by_key(|(name, _)| *name);

    let mut plugins = Vec::new();
    for (name, cfg) in custom.iter().filter(|(_, cfg)| cfg.is_module()) {
        if !guff_plugin::is_registered(name) {
            return Err(error(format!("plugin({name}): plugin {} not found", quote(name))));
        }
        guff_plugin::instantiate_with_description(name, &cfg.settings, &cfg.description)
            .map_err(|e| error(format!("plugin({name}): {e}")))?;
        let fast = guff_plugin::instantiated_load_mode(name) == Some(guff_plugin::LoadMode::Syntax);
        plugins.push(ModulePlugin { name: name.to_string(), fast });
    }
    if let Some((name, cfg)) = custom.iter().find(|(_, cfg)| cfg.is_go_plugin()) {
        return Err(error(format!(
            "unable to load custom analyzer {}: {}, plugin: not implemented",
            quote(name),
            cfg.path.as_deref().unwrap_or("")
        )));
    }
    Ok(plugins)
}

/// `fsutils.GetBasePath(mode, cfgDir)`.
///
/// `cfg` (the default) is the config file's directory, or the working
/// directory when there is no config file; `wd` the working directory; `gomod`
/// the directory of the nearest `go.mod`; `gitroot` the git toplevel.
///
/// Kept lexical (`cwd.join(dir)`, no symlink resolution) because the issue
/// paths it is compared with are lexical too — `path_for_match` takes
/// `filepath.Rel` of the two, and resolving only one side would turn every
/// path under a symlinked checkout into `../..`.
fn relative_path_base(
    mode: Option<&str>,
    config_path: Option<&Path>,
) -> Result<Option<PathBuf>, ConfigError> {
    // `fsutils.Getwd` (the `wd` mode, and `cfg` without a config) evaluates
    // symlinks; the config directory is `filepath.Abs` and `go env GOMOD`
    // walks up from `os.Getwd`, both of which keep `$PWD`'s logical path
    // (`guff_build::wd`). Issue paths are logical too, so under a symlinked
    // checkout only `cfg`/`gomod` print them short — upstream's own quirk.
    let Ok(cwd) = std::env::current_dir() else {
        return Ok(None);
    };
    let logical = guff_build::getwd().unwrap_or_else(|_| cwd.clone());
    let base = match mode.unwrap_or("").trim() {
        "" | "cfg" => match config_path {
            Some(p) => config_dir(&cwd, &logical, p),
            None => cwd,
        },
        "gomod" => logical
            .ancestors()
            .find(|d| d.join("go.mod").is_file())
            .map(Path::to_path_buf)
            // `go env GOMOD` is `/dev/null` outside a module, and its
            // directory is the base (`NUL` on Windows, whose directory is `.`).
            .unwrap_or_else(|| if cfg!(windows) { cwd } else { PathBuf::from("/dev") }),
        "gitroot" => {
            let out = std::process::Command::new("git")
                .args(["rev-parse", "--show-toplevel"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .ok_or_else(|| {
                    ConfigError::Validation(
                        "get base path: get git root: git rev-parse --show-toplevel failed".into(),
                    )
                })?;
            PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
        }
        // `wd`; `ConfigFile::validate` has already refused anything else.
        _ => cwd,
    };
    Ok(Some(base))
}

/// `BaseLoader.setConfigDir`: the directory of `fsutils.ShortestRelPath` of the
/// config. That is the path from the resolved working directory (`cwd`) to the
/// *resolved* file, so a config that is a symlink has the directory of the
/// file it names; `filepath.Abs` then puts it under the logical one.
fn config_dir(cwd: &Path, logical: &Path, config: &Path) -> PathBuf {
    let relative = shortest_rel_path(cwd, config).unwrap_or_else(|| config.to_path_buf());
    guff_build::join_clean(logical, relative.parent().unwrap_or(Path::new("")))
}

/// `fsutils.ShortestRelPath`: from the resolved working directory to the
/// resolved file.
fn shortest_rel_path(cwd: &Path, path: &Path) -> Option<PathBuf> {
    // Both canonical: on Windows that form has a prefix of its own.
    let (from, to) = (cwd.canonicalize().ok()?, path.canonicalize().ok()?);
    let shared = from.components().zip(to.components()).take_while(|(a, b)| a == b).count();
    if shared == 0 {
        return None;
    }
    let up = from.components().skip(shared).map(|_| std::path::Component::ParentDir);
    Some(up.chain(to.components().skip(shared)).collect::<PathBuf>())
}

/// golangci-lint's `BaseLoader.evaluateOptions` refuses `--no-config` next to
/// a non-empty `--config` before it looks at the path (so a missing file is
/// reported the same way), on every command that loads a config (`run`,
/// `fmt`, `linters`). `-c ""` is "no `--config`" there (`Config != ""`).
/// Upstream wraps it as `can't load config: can't parse --config option: …`;
/// [`ConfigError::Validation`] supplies the outer prefix.
fn reject_config_with_no_config(
    no_config: bool,
    config: Option<&PathBuf>,
) -> Result<(), ConfigError> {
    if no_config && config.is_some_and(|p| !p.as_os_str().is_empty()) {
        return Err(ConfigError::Validation(
            "can't parse --config option: can't combine option --config and --no-config"
                .to_string(),
        ));
    }
    Ok(())
}

/// `-c`/`--config` value parser that, like golangci-lint's string flag,
/// accepts `-c ""` (clap's `PathBuf` parser refuses an empty value). An empty
/// path means "not given": see [`config_flag`].
fn config_path_arg() -> impl clap::builder::TypedValueParser<Value = PathBuf> {
    use clap::builder::TypedValueParser;
    clap::builder::OsStringValueParser::new().map(PathBuf::from)
}

/// `-c ""` is no `--config` upstream (`Config != ""`): the config is still
/// discovered. A given path goes through `homedir.Expand` first
/// (`BaseLoader.evaluateOptions`), so `-c ~/x.yml` reads the home directory.
fn config_flag(config: Option<&PathBuf>) -> Result<Option<PathBuf>, ConfigError> {
    config
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| expand_config_path(p))
        .transpose()
}

/// The keys `run` binds a flag to (`setup*FlagSet` in `commands/flagsets.go`).
const RUN_FLAG_KEYS: &[&str] = &[
    "linters.default",
    "linters.fast-only",
    "run.concurrency",
    "run.modules-download-mode",
    "run.issues-exit-code",
    "run.timeout",
    "run.tests",
    "run.allow-parallel-runners",
    "run.allow-serial-runners",
    "output.path-prefix",
    "output.path-mode",
    "output.show-stats",
    "output.formats.text.path",
    "output.formats.text.print-linter-name",
    "output.formats.text.print-issued-lines",
    "output.formats.text.colors",
    "output.formats.json.path",
    "output.formats.tab.path",
    "output.formats.tab.print-linter-name",
    "output.formats.tab.colors",
    "output.formats.html.path",
    "output.formats.checkstyle.path",
    "output.formats.code-climate.path",
    "output.formats.junit-xml.path",
    "output.formats.junit-xml.extended",
    "output.formats.teamcity.path",
    "output.formats.sarif.path",
    "issues.max-issues-per-linter",
    "issues.max-same-issues",
    "issues.uniq-by-line",
    "issues.new",
    "issues.new-from-rev",
    "issues.new-from-patch",
    "issues.new-from-merge-base",
    "issues.whole-files",
    "issues.fix",
];

/// The same for `linters`, and for `formatters` and `fmt`.
const LINTERS_FLAG_KEYS: &[&str] = &["linters.default", "linters.fast-only"];
const FORMATTERS_FLAG_KEYS: &[&str] = &["formatters.enable"];

/// What the command line says about the configuration.
#[derive(Default)]
struct ConfigFlags<'a> {
    no_config: bool,
    /// `linters` and `formatters`: nothing is going to run.
    listing: bool,
    config: Option<&'a PathBuf>,
    /// The first package pattern: the config search starts there.
    first_arg: Option<&'a str>,
    linters: LinterFlags,
    /// What `-E` replaces `formatters.enable` with.
    formatters: Option<Vec<String>>,
    modules_download_mode: Option<&'a str>,
    formats: Vec<FormatFlag>,
    issues: Option<&'a IssuesArgs>,
    /// The keys other given flags replace, see [`FlagKeys`].
    replaced: Vec<&'static str>,
    /// See [`FlagKeys::bound`].
    bound: &'static [&'static str],
}

fn load_run_config(flags: &ConfigFlags<'_>) -> Result<LoadedRun, ConfigError> {
    reject_config_with_no_config(flags.no_config, flags.config)?;
    let config_path = if flags.no_config {
        None
    } else {
        match config_flag(flags.config)? {
            Some(p) => Some(p),
            None => discover_config_for_args(flags.first_arg),
        }
    };
    let mut file = match &config_path {
        Some(p) => {
            let mut given: Vec<String> = flags.replaced.iter().map(|k| k.to_string()).collect();
            if flags.linters.fast_only.is_some() {
                given.push("linters.fast-only".to_string());
            }
            if flags.linters.default.is_some() {
                given.push("linters.default".to_string());
            }
            if flags.formatters.is_some() {
                given.push("formatters.enable".to_string());
            }
            given.extend(flags.formats.iter().map(|(name, key, _)| format!("output.formats.{name}.{key}")));
            load_config_under_flags(p, &FlagKeys { given, bound: flags.bound })?
        }
        // No config file found: golangci-lint v2 runs with its own defaults,
        // which are those of a config that says only `version: "2"` — no EXC*
        // default exclusions, no default excluded dirs, and generated files in
        // `strict` mode (`Loader.Load` fills that in whether or not a file was
        // read). `IssuesConfig::default()` is v1's meaning (`exclude-use-default:
        // true`), which hid errcheck's `os.Remove` / `Close` / `Setenv` here.
        //
        // `--no-config` is the same run: upstream's `BaseLoader` only skips the
        // file search (`errConfigDisabled`), the issues flags keep their
        // defaults (`max-issues-per-linter: 50` / `max-same-issues: 3`,
        // `commands/flagsets.go`) and `Loader.Load` still makes `generated`
        // strict.
        None => ConfigFile::empty_v2(),
    };
    if let (ConfigFile::V2(v2), Some(enable)) = (&mut file, &flags.formatters) {
        v2.formatters.enable = enable.clone();
    }
    let formats = file.output_formats(&flags.formats)?;
    file.apply_linter_flags(&flags.linters)?;
    let configured_go = file.run().go.clone().filter(|v| !v.is_empty());
    match &configured_go {
        Some(v) => check_run_go(v)?,
        // Let its `go env` run while the exclusion regexes compile.
        None => prefetch_run_go(),
    }
    // golangci-lint validates before it runs anything, so a config in this
    // family produces no findings there. Running it here with a silently
    // different enable set is not compatibility. The defaults are validated
    // too: a bad flag is refused without a config file.
    file.validate_with_flags(flags.modules_download_mode).map_err(|err| {
        // The detected version is checked before any of this.
        let version = configured_go.is_none().then(|| check_run_go(&detect_run_go()));
        version.and_then(Result::err).unwrap_or(err)
    })?;

    let is_v1 = file.is_v1();
    let mut selection = file.linter_selection();
    let mut issues = file.effective_issues();
    let severity = file.effective_severity();
    let run = file.run().clone();
    let output = file.output().clone();
    let mut linter_settings = LinterSettings::from_yaml(file.linter_settings_raw());
    let settings_fingerprint = file.linter_settings_fingerprint();

    if let Some(flags) = flags.issues {
        flags.apply(&mut issues);
    }

    let exclusion_paths_error =
        file.exclusions().and_then(crate::exclude::exclusion_paths_error);
    if exclusion_paths_error.is_some() {
        // `run` ends with this error; no need for the filter's warning too.
        issues.exclude_files.clear();
        issues.paths_except.clear();
    }

    // The generated-file mode the *linters* pipeline uses.
    let issues_generated: Option<String> = issues.generated.clone();

    let mut filter =
        IssueFilter::from_config(&issues, &severity).with_sort_order(output.sort_order.clone());
    let run_go = match configured_go {
        Some(v) => v,
        None => {
            let detected = detect_run_go();
            check_run_go(&detected)?;
            detected
        }
    };
    // golangci `run.relative-path-mode` (`fsutils.GetBasePath`): every issue's
    // `RelativePath` is taken against this directory, and both the exclusion
    // path regexes and the printed path use it.
    let base_path = relative_path_base(run.relative_path_mode.as_deref(), config_path.as_deref())?;
    if let Some(base) = base_path.clone() {
        filter = filter.with_path_base(base);
    }

    let v1_formats = if is_v1 {
        formats_from_output_config(&output.formats, output.format.as_deref())
    } else {
        Vec::new()
    };

    let formatters = file.formatters();

    // `NewManager` constructs its own linters before the plugins.
    let gomod = &linter_settings.gomoddirectives;
    crate::config::validate_gomoddirectives_patterns(&gomod.toolchain_pattern, &gomod.go_version_pattern)?;
    crate::config::validate_gomodguard_versions(&linter_settings.gomodguard_v2)?;

    // `build linters` constructs every module plugin declared under
    // `linters.settings.custom` before any linter name is validated, and a
    // plugin this binary was not built with ends the process:
    //
    //     build linters: plugin(requiredfield): plugin "requiredfield" not found
    //
    // Two things here were measured against upstream rather than assumed, both
    // on pulumi's config (the corpus target that carries two such plugins):
    //
    //  - it fires for a *declared* plugin, not an enabled one. A config that
    //    declares `requiredfield` under `custom` and never names it in `enable`
    //    still refuses upstream; guff ran it and linted with everything else,
    //    which is the failure the reject tier exists for — a run that looks
    //    clean while the config asked for a linter nobody has.
    //  - it beats the unknown-linter check. With a bogus name *and* a missing
    //    plugin in the same `enable` list, upstream names the plugin, because
    //    the set of valid linter names is not known until the plugins are
    //    built. So this has to run before `run_cmd`'s unknown-name check, which
    //    is why it lives here in the shared loader rather than there.
    //
    // Those that are there join the selection: a declared plugin is on unless
    // the config turns it off.
    selection.plugins = build_plugins(&linter_settings)?;

    // `lintersdb.NewManager` validates the names once the plugins are built
    // (above) and before any linter's context setter runs (gocritic, below).
    // The error itself is raised by the commands, after `run` has logged the
    // settings warnings the linter constructors print.
    //
    // A v1 file is not something upstream starts on at all; guff runs it as
    // `migrate` would rewrite it, and a v1 list legitimately names formatters
    // (`gofumpt`), aliases (`vet`) and linters v2 dropped (`golint`) — the
    // corpus's uber-go/fx config enables `gofumpt`. Those keep going through
    // the resolver's check in `run_cmd` only, as before.
    let unknown_linters = if is_v1 { Vec::new() } else { selection.unknown_names() };

    // gocritic validates its own option combinations from the linter's context
    // setter, so upstream only rejects them when gocritic is enabled — a stale
    // settings block under a disabled linter starts fine there and must here.
    // The listings never get to a context setter.
    if !flags.listing
        && unknown_linters.is_empty()
        && selection.resolve_names().iter().any(|n| n == "gocritic") {
        let gc = &linter_settings.gocritic;
        crate::config::validate_gocritic_options(
            gc.enable_all,
            gc.disable_all,
            &gc.enabled_tags,
            &gc.enabled_checks,
            &gc.disabled_tags,
            &gc.disabled_checks,
        )?;
    }

    // golangci `Loader.handleGoVersion`: `run.go` is a linter setting, not a
    // source property, and an unset one is *filled in* before anything reads
    // it — `detectGoVersion` over the main go.mod, whose `toolchain` line wins
    // over its `go` line (see `detect_run_go`). The result is what govet
    // (loopclosure is dropped from 1.22), revive, gocritic, gofumpt's `-lang`
    // and gosec's `GOSECGOVERSION` all see. guff used to pass only a
    // configured value and let each linter fall back to the package's module
    // version, which carries no toolchain line: a `go 1.21` + `toolchain
    // go1.22.0` module kept loopclosure and revive's range-val rules on.
    //
    // It also has to reach the cache key — two runs of the same tree that
    // differ only in `run.go` are two different analyses, and the raw
    // `linters.settings` fingerprint cannot see the difference.
    linter_settings.apply_go_version(Some(&run_go));
    linter_settings.gosec.go = Some(run_go.clone());
    let settings_fingerprint = format!("{settings_fingerprint}\nrun.go={run_go}");

    let mut path_mode = crate::PathMode::Rel;
    if let Some(raw) = output.path_mode.as_deref() {
        match crate::PathMode::parse(raw) {
            Some(m) => path_mode = m,
            None => eprintln!("guff: ignoring unknown output.path-mode {raw:?}"),
        }
    }

    Ok(LoadedRun {
        selection,
        unknown_linters,
        unknown_group: file.unknown_linter_group().map(str::to_string),
        exclusion_paths_error,
        config_path,
        filter,
        settings_fingerprint,
        build_tags: run.build_tags,
        modules_download_mode: flags
            .modules_download_mode
            .map(str::to_string)
            .or(run.modules_download_mode),
        // golangci-lint default for `run.tests` is true (analyze `*_test.go`).
        tests: run.tests.unwrap_or(true),
        linter_settings,
        timeout: run.timeout,
        issues_exit_code: run.issues_exit_code,
        // Below 1 is 0, every CPU, as in `runtime.GOMAXPROCS`.
        concurrency: run.concurrency.map(|n| n.max(0) as usize),
        formats,
        v1_formats,
        base_path,
        formatters,
        linters_generated: guff_fmt::GeneratedMode::parse(issues_generated.as_deref()),
        go_version: run_go,
        path_mode,
        path_prefix: output.path_prefix.clone(),
        show_stats: output.show_stats.unwrap_or(true),
        issues_fix: issues.fix,
    })
}

/// `validateLintersNames`'s error: upstream joins the names with a bare `,`
/// inside one pair of quotes (`'a,b'`), not one pair per name.
fn unknown_linters_message(names: &[String]) -> String {
    format!(
        "unknown linters: '{}', run 'guff linters' to see the list of supported linters",
        names.join(",")
    )
}

/// Whether the listings on stdout are colored.
fn listing_color(color: ColorWhen) -> bool {
    use_color(color, io::stdout().is_terminal(), |k| std::env::var_os(k))
}

/// `linters` and `formatters` build the same `lintersdb.Manager` as `run`,
/// validator included, so a name that would stop `run` stops the listing too.
fn check_linter_names(loaded: &LoadedRun, what: &str) -> Result<(), ConfigError> {
    if !loaded.unknown_linters.is_empty() {
        return Err(ConfigError::LinterSettings(unknown_linters_message(&loaded.unknown_linters)));
    }
    match &loaded.unknown_group {
        Some(group) => Err(ConfigError::LinterSettings(format!(
            "can't get enabled {what}: unknown group: {group}"
        ))),
        None => Ok(()),
    }
}

fn linters_cmd(args: LintersArgs, color: ColorWhen) -> Result<(), ConfigError> {
    // `linters` takes no arguments upstream: the config search starts at `./...`.
    let loaded = load_run_config(&ConfigFlags {
        no_config: args.no_config,
        listing: true,
        config: args.config.as_ref(),
        linters: args.linters.given(),
        bound: LINTERS_FLAG_KEYS,
        ..Default::default()
    })?;
    check_linter_names(&loaded, "linters")?;
    let (enabled, disabled) = listing::partition_linter_help(
        &loaded.selection.resolve_names(),
        &loaded.linter_settings,
    );
    let mut out = Vec::new();
    if args.json.unwrap_or(false) {
        listing::write_json(&enabled, &disabled, &mut out)?;
    } else {
        let color = listing_color(color);
        listing::enabled_heading(&mut out, color, "Enabled by your configuration linters")?;
        listing::write_linters(&enabled, color, &mut out)?;
        listing::disabled_heading(&mut out, color, "Disabled by your configuration linters")?;
        listing::write_linters(&disabled, color, &mut out)?;
    }
    io::stdout().write_all(&out)?;
    Ok(())
}

fn formatters_cmd(args: FormattersArgs, color: ColorWhen) -> Result<(), ConfigError> {
    let formatters = args.formatters.given();
    let loaded = load_run_config(&ConfigFlags {
        no_config: args.no_config,
        listing: true,
        config: args.config.as_ref(),
        formatters: formatters.clone(),
        bound: FORMATTERS_FLAG_KEYS,
        ..Default::default()
    })?;
    check_linter_names(&loaded, "formatters")?;
    let enable = formatters.unwrap_or(loaded.formatters.enable);
    let (enabled, disabled): (Vec<_>, Vec<_>) =
        listing::builtin_formatters().iter().cloned().partition(|f| enable.contains(&f.name));
    let mut out = Vec::new();
    if args.json.unwrap_or(false) {
        listing::write_json(&enabled, &disabled, &mut out)?;
    } else {
        let color = listing_color(color);
        listing::enabled_heading(&mut out, color, "Enabled by your configuration formatters")?;
        listing::write_formatters(&enabled, color, &mut out)?;
        listing::disabled_heading(&mut out, color, "Disabled by your configuration formatters")?;
        listing::write_formatters(&disabled, color, &mut out)?;
    }
    io::stdout().write_all(&out)?;
    Ok(())
}

/// `config` and `config path`. The file has to load, but is not validated.
fn config_cmd(args: ConfigArgs) -> Result<i32, ConfigError> {
    reject_config_with_no_config(args.no_config, args.config.as_ref())?;
    let config_path = if args.no_config {
        None
    } else {
        match config_flag(args.config.as_ref())? {
            Some(p) => Some(p),
            None => discover_config_for_args(None),
        }
    };
    let mut file = match &config_path {
        Some(path) => load_config(path)?,
        None => ConfigFile::empty_v2(),
    };
    file.output_formats(&[])?;
    file.apply_linter_flags(&LinterFlags::default())?;
    checked_run_go(file.run())?;
    crate::config::validate_relative_path_mode(file.run())?;
    relative_path_base(file.run().relative_path_mode.as_deref(), config_path.as_deref())?;

    let Some(ConfigCommand::Path { json }) = args.command else {
        print_usage(&["config"]);
        return Ok(0);
    };
    let cwd = std::env::current_dir()?;
    let used = config_path.map(|p| shortest_rel_path(&cwd, &p).unwrap_or(p));
    if json.unwrap_or(false) {
        let used = used.unwrap_or_default();
        // `filepath.Abs`: under the logical working directory.
        let absolute = guff_build::join_clean(&guff_build::getwd().unwrap_or(cwd), &used);
        let paths = std::collections::BTreeMap::from([
            ("absolutePath", absolute.display().to_string()),
            ("path", used.display().to_string()),
        ]);
        crate::format::gojson::encode(&mut io::stdout(), &paths)?;
        return Ok(0);
    }
    match used {
        Some(path) => {
            // `cmd.Println` is stderr.
            eprintln!("{}", path.display());
            Ok(0)
        }
        None => {
            eprintln!("level=warning msg=\"No config file detected\"");
            Ok(EXIT_NO_CONFIG_FILE)
        }
    }
}

/// `help linters` and `help formatters`; anything else is a command, as with
/// clap's own `help`.
fn help_cmd(args: HelpArgs, color: ColorWhen) -> ExitCode {
    let color = listing_color(color);
    let json = args.json.unwrap_or(false);
    let topic: Vec<&str> = args.topic.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    let written = match topic[..] {
        ["linters"] if json => listing::write_json_list(listing::builtin_linters(), &mut out),
        ["formatters"] if json => listing::write_json_list(listing::builtin_formatters(), &mut out),
        ["linters"] => write_linters_help(color, &mut out),
        ["formatters"] => listing::enabled_heading(&mut out, color, "Disabled by default formatters")
            .and_then(|()| listing::write_formatters(listing::builtin_formatters(), color, &mut out)),
        _ => return print_usage(&topic),
    };
    match written.and_then(|()| io::stdout().write_all(&out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => command_error(err),
    }
}

/// What `<command> --help` prints.
fn print_usage(command: &[&str]) -> ExitCode {
    let program = std::env::args_os().next().unwrap_or_else(|| "guff".into());
    let args = command.iter().chain(&["--help"]).map(std::ffi::OsString::from);
    match Cli::try_parse_from(std::iter::once(program).chain(args)) {
        Err(help) => clap_exit(help),
        // `--help` is always an error to clap.
        Ok(_) => ExitCode::SUCCESS,
    }
}

fn write_linters_help(color: bool, out: &mut dyn Write) -> io::Result<()> {
    let (enabled, disabled): (Vec<_>, Vec<_>) = listing::builtin_linters()
        .iter()
        .cloned()
        .partition(|l| l.groups.iter().any(|g| g == "standard"));
    listing::enabled_heading(out, color, "Enabled by default linters")?;
    listing::write_linters(&enabled, color, out)?;
    listing::disabled_heading(out, color, "Disabled by default linters")?;
    listing::write_linters(&disabled, color, out)
}

fn fmt_cmd(args: FmtArgs) -> Result<i32, RunError> {
    let LoadedFmt { formatters, go_version, base_path } = load_formatters_config(&args)?;
    let enable = validate_formatters(&formatters.enable)?;

    let mut gofumpt = formatters.gofumpt_options();
    // `NewMetaFormatter` constructs gofumpt only when it is enabled (`-E`
    // replaces `formatters.enable`), so `fmt` logs the warning once.
    if enable.iter().any(|n| n == "gofumpt") {
        crate::config::warn_gofumpt_deprecations(&gofumpt);
    }
    if gofumpt.lang.is_none() {
        gofumpt.lang = Some(go_version);
    }

    let meta = MetaFormatter::new(
        &enable,
        formatters.gofmt_options(),
        gofumpt,
        formatters.goimports_options(),
        formatters.gci_options(),
        formatters.golines_options(),
    )
    .map_err(|e| RunError::Message(e.to_string()))?;

    // `NewRunnerOptions`. With a formatter enabled the config was refused
    // before this, as an exclusion rule.
    for p in &formatters.exclusions.paths {
        if let Some(err) = crate::config::go_regexp_error(p) {
            return Err(RunError::Message(format!(
                "build walk options: compile path pattern {}: {err}",
                guff_gostd::strconv::quote(p)
            )));
        }
    }

    let diff_colored = args.diff_colored.unwrap_or(false);
    let diff = args.diff.unwrap_or(false) || diff_colored;
    let color = diff_colored || (diff && !args.no_color && io::stdout().is_terminal());
    let runner = Runner::new(
        meta,
        RunnerOptions {
            diff,
            stdin: args.stdin.unwrap_or(false),
            exclude: crate::exclude::formatter_path_exclusion(
                &formatters.exclusions.paths,
                base_path,
            ),
            generated: formatters.exclusion_generated(),
            color,
            format_cache: None,
            ..Default::default()
        },
    );

    let paths = guff_fmt::clean_args(&args.paths);
    let mut stdout = io::stdout();
    let stats = runner
        .run(&paths, &mut stdout)
        .map_err(|e| RunError::Message(e.to_string()))?;
    let _ = stdout.flush();
    Ok(stats.exit_code)
}

/// Validate formatter names (all listed formatters are implemented). Empty is OK
/// (MetaFormatter falls back to gofmt).
fn validate_formatters(enable: &[String]) -> Result<Vec<String>, RunError> {
    for name in enable {
        if !guff_fmt::is_formatter(name) {
            return Err(RunError::Message(format!("invalid formatter {name:?}")));
        }
    }
    Ok(enable.to_vec())
}

/// What `fmt` takes from the configuration.
struct LoadedFmt {
    /// `enable` is `-E`'s when that was given.
    formatters: FormattersV2,
    /// `run.go`, configured or detected, for gofumpt's `-lang`.
    go_version: String,
    /// `GetBasePath`: what `formatters.exclusions.paths` are matched under.
    base_path: Option<PathBuf>,
}

/// `config.NewFormattersLoader`. `fmt` uses little of the config, but
/// `Config.Validate` is over all of it, as in `run`.
fn load_formatters_config(args: &FmtArgs) -> Result<LoadedFmt, ConfigError> {
    reject_config_with_no_config(args.no_config, args.config.as_ref())?;
    let config_path = if args.no_config {
        None
    } else {
        match config_flag(args.config.as_ref())? {
            Some(p) => Some(p),
            None => discover_config_for_args(args.paths.first().map(String::as_str)),
        }
    };
    let enable = args.formatters.given();
    let given = enable.iter().map(|_| "formatters.enable".to_string()).collect();
    let flags = FlagKeys { given, bound: FORMATTERS_FLAG_KEYS };
    let mut file = match &config_path {
        Some(p) => load_config_under_flags(p, &flags)?,
        None => ConfigFile::empty_v2(),
    };
    if let (ConfigFile::V2(v2), Some(enable)) = (&mut file, &enable) {
        v2.formatters.enable = enable.clone();
    }
    file.output_formats(&[])?;
    file.apply_linter_flags(&LinterFlags::default())?;
    let go_version = checked_run_go(file.run())?;
    file.validate_with_flags(None)?;

    let mut formatters = file.formatters();
    if let Some(enable) = enable {
        formatters.enable = enable;
    }
    let run = file.run();
    Ok(LoadedFmt {
        formatters,
        go_version,
        base_path: relative_path_base(run.relative_path_mode.as_deref(), config_path.as_deref())?,
    })
}

fn migrate_cmd(args: MigrateArgs) -> Result<(), ConfigError> {
    let path = match args.config.filter(|p| !p.as_os_str().is_empty()) {
        Some(p) => expand_config_path(&p)?,
        // `migrate` takes no arguments upstream: the search starts at `./...`.
        None => discover_config_for_args(None).ok_or(ConfigError::NotFound)?,
    };

    let migrated = migrate_config_file(&path, args.skip_validation)?;
    let backup = crate::backup_path(&path);
    eprintln!(
        "guff: migrated {} -> v2 (backup: {})",
        path.display(),
        backup.display()
    );
    if !migrated.formatters.enable.is_empty() {
        let known: Vec<_> = migrated
            .formatters
            .enable
            .iter()
            .filter(|n| guff_fmt::is_formatter(n))
            .cloned()
            .collect();
        let unknown: Vec<_> = migrated
            .formatters
            .enable
            .iter()
            .filter(|n| !guff_fmt::is_formatter(n))
            .cloned()
            .collect();
        if !known.is_empty() {
            eprintln!(
                "guff: note: formatters ({}) available via `guff fmt`",
                known.join(", ")
            );
        }
        if !unknown.is_empty() {
            eprintln!(
                "guff: note: unknown formatters ({}) recorded",
                unknown.join(", ")
            );
        }
    }
    Ok(())
}

fn cache_cmd(args: CacheArgs) -> Result<(), RunError> {
    // `DefaultDir` returns "off" without an error for an explicit `=off`.
    let dir = match default_cache_dir() {
        Ok(dir) => Some(dir),
        Err(CacheError::Disabled(_)) => None,
        Err(e) => return Err(RunError::Message(e.to_string())),
    };
    match args.command {
        CacheCommand::Clean => {
            // Upstream removes a directory named `off` under the working
            // directory here; guff leaves it alone.
            let Some(dir) = dir else {
                return Ok(());
            };
            clean_cache(&dir).map_err(|e| RunError::Message(e.to_string()))?;
            eprintln!("guff: cleaned cache at {}", dir.display());
        }
        CacheCommand::Status => {
            match &dir {
                Some(dir) => {
                    println!("Dir: {}", dir.display());
                    // `dirSizeBytes` fails on a missing directory and the line is dropped.
                    if dir.exists() {
                        println!("Size: {}", prettify_bytes(cache_dir_size(dir)));
                    }
                }
                None => println!("Dir: off"),
            }
            match guff_runner::default_go_cache_dir() {
                Ok(gocache) => {
                    println!("GOCACHE: {}", gocache.display());
                    println!("GOCACHE size: {}", prettify_bytes(cache_dir_size(&gocache)));
                }
                Err(e) => println!("GOCACHE: ({e})"),
            }
        }
    }
    Ok(())
}

fn prettify_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let n = n as f64;
    if n >= GB {
        format!("{:.1} GB", n / GB)
    } else if n >= MB {
        format!("{:.1} MB", n / MB)
    } else if n >= KB {
        format!("{:.1} KB", n / KB)
    } else {
        format!("{n} B")
    }
}

/// `Loader.Load` refuses a `run.go` that [`check_go_version`] does, after
/// `typecheck` in the linter lists and before the base path and
/// `Config.Validate`.
///
/// [`check_go_version`]: crate::go_version::check_go_version
fn check_run_go(version: &str) -> Result<(), ConfigError> {
    crate::go_version::check_go_version(version).map_err(ConfigError::Validation)
}

/// `run.go`, detected when it is unset, and checked.
fn checked_run_go(run: &crate::config::RunConfig) -> Result<String, ConfigError> {
    let version = run.go.clone().filter(|v| !v.is_empty()).unwrap_or_else(detect_run_go);
    check_run_go(&version)?;
    Ok(version)
}

/// golangci-lint's `detectGoVersion` (`pkg/config/config.go`): what `run.go`
/// becomes when the config leaves it unset.
///
/// `go env GOMOD GOVERSION`; with a go.mod, its **`toolchain`** directive if it
/// has one, else its `go` directive; without one (or when it will not read),
/// `GOVERSION`; and `1.22` when all of that is empty. Toolchain names go
/// through `parseGoVersion`, which drops the `go` prefix and a prerelease
/// suffix (`go1.24rc1` → `1.24`); the `go` directive is returned as written.
///
/// The answer is computed once per process: `guff run` needs it for the
/// linters' settings and again for gofumpt's `-lang`, and upstream's
/// `handleGoVersion` likewise detects it once and hands the same `run.go` to
/// both. Each `go env` is a ~5 ms process spawn on the critical path of a run
/// that is otherwise served from the cache in ~70 ms (PERF V9-71).
pub(crate) fn detect_run_go() -> String {
    RUN_GO.get_or_init(detect_run_go_uncached).clone()
}

static RUN_GO: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Start [`detect_run_go`] on a helper thread so its `go env` overlaps the
/// rest of config loading (compiling the exclusion regexes is the bulk of
/// it). A later [`detect_run_go`] waits for this one rather than spawning a
/// second `go env` (`OnceLock::get_or_init` blocks while another thread is
/// initialising). Call it only when the run will need the value.
fn prefetch_run_go() {
    if RUN_GO.get().is_some() {
        return;
    }
    // Most runs never need the `go env`: the go.mod alone decides.
    if let Some(v) = run_go_without_go_command() {
        let _ = RUN_GO.set(v);
        return;
    }
    let _ = std::thread::Builder::new()
        .name("guff-run-go".into())
        .spawn(|| {
            detect_run_go();
        });
}

fn detect_run_go_uncached() -> String {
    if let Some(v) = run_go_without_go_command() {
        return v;
    }
    run_go_from_go_command(std::process::Command::new("go"))
}

/// The `go env GOMOD GOVERSION` half of [`detect_run_go`]; `go` is the
/// command to run (tests point it at a directory and an environment).
fn run_go_from_go_command(mut go: std::process::Command) -> String {
    let out = go
        .args(["env", "GOMOD", "GOVERSION"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let mut lines = out.lines();
    let gomod = lines.next().unwrap_or("").trim().to_string();
    let goversion = lines.next().unwrap_or("").trim().to_string();
    let detected = if gomod.is_empty() {
        parse_toolchain_version(&goversion)
    } else {
        match std::fs::read_to_string(&gomod) {
            Ok(text) => run_go_from_go_mod(&text).unwrap_or_else(|| parse_toolchain_version(&goversion)),
            Err(_) => parse_toolchain_version(&goversion),
        }
    };
    if detected.is_empty() {
        "1.22".to_string()
    } else {
        detected
    }
}

/// [`detect_run_go`] without starting `go`, for the case the files alone
/// decide; `None` sends the caller to `go env GOMOD GOVERSION` as before.
///
/// `GOVERSION` is only read when there is no go.mod or it names neither a
/// `go` nor a `toolchain` version, so a go.mod that does name one fixes the
/// answer once `GOMOD` is known. `go env GOMOD` (`modload.Init` →
/// `findModuleRoot(base.Cwd())`, go1.27.1) is the nearest `go.mod` that is not
/// a directory, walking up from `os.Getwd()` — unless one of these moves it,
/// and each of them sends us to `go` instead:
///
/// - `GO111MODULE=off` (no `GOMOD`) or `auto` (a `go.mod` in `$GOPATH` turns
///   module mode off): only unset, empty and `on` stay;
/// - `GOFLAGS` (`-modfile` replaces the path), in the environment, the
///   `go env -w` file or `$GOROOT/go.env`; likewise `GO111MODULE`, and a
///   `GOWORK` other than `off`/`auto` (a relative one is fatal). A `GOROOT`
///   in the `go env -w` file, or one we cannot find, bails too: it picks
///   which go.env `go` reads;
/// - a module root that is the system temp dir, which `go` ignores.
///
/// A `go.work` does not move it: `ExtraEnvVars` calls `modload.Init` before
/// `InitWorkfile`, so `go env GOMOD` inside a workspace is still the nearest
/// go.mod, listed in `use` or not (prometheus has one at its root).
///
/// The value is then [`run_go_from_go_mod`] over that file, the same call the
/// `go env` path makes. The one difference is a `go` that fails before it
/// prints anything (not on PATH, a toolchain switch that fails, a go.work it
/// cannot read): the old path fell back to `1.22`, this one keeps the go.mod's
/// version. Such a run cannot load packages either. A version that would be
/// refused is left to `go`, so that the refusal is the one upstream makes:
/// without a `go` that runs the go.mod, there it is `1.22` and passes.
///
/// `go env` costs about 5ms of wall and was on the critical path of every
/// cached run: the config is read in under 1ms, so the prefetch thread was
/// still waiting on it when the linter settings needed the value (V9-72).
fn run_go_without_go_command() -> Option<String> {
    let wd = guff_build::getwd().ok()?;
    run_go_from_files(&wd, &|k| std::env::var_os(k)).filter(|v| check_run_go(v).is_ok())
}

fn run_go_from_files(
    wd: &Path,
    env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<String> {
    if cfg!(windows) {
        return None;
    }
    match env("GO111MODULE") {
        None => {}
        Some(v) if v.is_empty() || v == "on" => {}
        _ => return None,
    }
    let gowork_moves = env("GOWORK").is_some_and(|v| !(v.is_empty() || v == "off" || v == "auto"));
    if env("GOFLAGS").is_some_and(|v| !v.is_empty()) || gowork_moves || go_env_file_moves_gomod(env)? {
        return None;
    }
    let goroot = match env("GOROOT").filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => guff_packages::go_root_from_path()?,
    };
    if env_file_sets(&goroot.join("go.env"), GOMOD_KEYS)? {
        return None;
    }
    let wd = guff_build::clean_path(wd);
    let not_dir = |p: &Path| std::fs::metadata(p).is_ok_and(|m| !m.is_dir());
    let root = wd.ancestors().find(|d| not_dir(&d.join("go.mod")))?;
    let tmp = env("TMPDIR")
        .filter(|v| !v.is_empty())
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    let tmp = guff_build::clean_path(&tmp);
    if root == tmp
        || matches!((root.canonicalize(), tmp.canonicalize()), (Ok(a), Ok(b)) if a == b)
    {
        return None;
    }
    let text = std::fs::read_to_string(root.join("go.mod")).ok()?;
    let v = run_go_from_go_mod(&text)?;
    // `detect_run_go_uncached`'s fallback for an empty answer.
    Some(if v.is_empty() { "1.22".to_string() } else { v })
}

/// Whether the `go env -w` file (`cfg.EnvFile`: `$GOENV`, else
/// `os.UserConfigDir()/go/env`) sets a key that moves `GOMOD`, or `GOROOT`
/// (which picks the go.env). `None` when it cannot be read for a reason other
/// than not existing.
fn go_env_file_moves_gomod(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Option<bool> {
    const KEYS: &[&str] = &["GO111MODULE", "GOFLAGS", "GOWORK", "GOROOT"];
    let file = match env("GOENV") {
        Some(v) if v == "off" => return Some(false),
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => match go_user_config_dir(env) {
            Some(dir) => dir.join("go").join("env"),
            // `EnvFile` errors and `go` reads no file.
            None => return Some(false),
        },
    };
    env_file_sets(&file, KEYS)
}

/// The settings that move `GOMOD` when a go env file sets them.
const GOMOD_KEYS: &[&str] = &["GO111MODULE", "GOFLAGS", "GOWORK"];

/// Whether a go env file (`KEY=VALUE` lines) sets one of `keys`; `None` when
/// it cannot be read for a reason other than not existing.
fn env_file_sets(file: &Path, keys: &[&str]) -> Option<bool> {
    let text = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(false),
        Err(_) => return None,
    };
    let text = String::from_utf8_lossy(&text);
    Some(text.lines().any(|line| {
        let key = line.split('=').next().unwrap_or("").trim();
        keys.contains(&key)
    }))
}

/// `os.UserConfigDir` on the unix targets guff ships for.
fn go_user_config_dir(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let home = || env("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return Some(home()?.join("Library").join("Application Support"));
    }
    match env("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            dir.is_absolute().then_some(dir)
        }
        None => Some(home()?.join(".config")),
    }
}

/// The go.mod half of [`detect_run_go`]: `toolchain` wins over `go`. `None`
/// when it names neither, or when `modfile.Parse` would refuse the file for
/// one of the two or for a directive it does not know; the arguments of the
/// other directives are not looked at.
fn run_go_from_go_mod(text: &str) -> Option<String> {
    let mut go = None;
    let mut toolchain = None;
    let mut in_block = false;
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if in_block {
            in_block = line != ")";
            continue;
        }
        // The characters that end a word in modfile's lexer (`isIdent`).
        let verb = line
            .split(|c: char| c.is_whitespace() || "()[]{},".contains(c))
            .next()
            .unwrap_or("");
        let args = line[verb.len()..].trim();
        match verb {
            "go" if go.is_none() && is_go_mod_version(args) => go = Some(args),
            "toolchain" if toolchain.is_none() && is_toolchain_name(args) => toolchain = Some(args),
            "module" | "godebug" | "require" | "exclude" | "replace" | "retract" | "tool"
            | "ignore" => in_block = args.ends_with('('),
            _ => return None,
        }
    }
    toolchain.map(parse_toolchain_version).or_else(|| go.map(str::to_string))
}

/// `modfile.GoVersionRE`.
fn is_go_mod_version(v: &str) -> bool {
    let number = |n: &str| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'))
    };
    let numbers = v.find(|c: char| c.is_ascii_lowercase()).unwrap_or(v.len());
    let (numbers, prerelease) = v.split_at(numbers);
    let digits = prerelease.trim_start_matches(|c: char| c.is_ascii_lowercase());
    let parts: Vec<&str> = numbers.split('.').collect();
    matches!(parts.len(), 2 | 3)
        && parts[0] != "0"
        && parts.iter().all(|n| number(n))
        && (prerelease.is_empty()
            || (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())))
}

/// `modfile.ToolchainRE`.
fn is_toolchain_name(name: &str) -> bool {
    name == "default"
        || name.split_whitespace().count() == 1
            && name.strip_prefix("go1").is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// golangci `parseGoVersion`: trim `go`, cut at the first rune that is neither
/// a digit nor a dot.
fn parse_toolchain_version(v: &str) -> String {
    let raw = v.strip_prefix("go").unwrap_or(v);
    let end = raw
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(raw.len());
    raw[..end].to_string()
}

#[cfg(test)]
mod concurrency_flag_tests {
    use super::*;

    /// What golangci-lint 2.16.0's `-j` takes: a pflag int, where anything
    /// below 1 means every CPU.
    #[test]
    fn concurrency_flag_is_a_go_int() {
        let parse = |args: &[&str]| {
            RunArgs::try_parse_from([&["run"], args].concat()).map(|a| a.concurrency).map_err(|e| e.to_string())
        };
        assert_eq!(parse(&[]), Ok(None));
        for (args, want) in [
            (&["-j", "0"][..], 0),
            (&["-j", "-1"][..], 0),
            (&["-j=-1"][..], 0),
            (&["-j-1"][..], 0),
            (&["--concurrency", "-2"][..], 0),
            (&["--concurrency=-2"][..], 0),
            (&["-j", "1"][..], 1),
            (&["-j4"][..], 4),
            (&["-j", "+2"][..], 2),
            (&["-j", "0x2"][..], 2),
            (&["-j", "010"][..], 8),
            (&["-j", "1_0"][..], 10),
        ] {
            assert_eq!(parse(args), Ok(Some(want)), "{args:?}");
        }
        for bad in ["x", "", "1.5", "99999999999999999999"] {
            assert!(parse(&["-j", bad]).is_err(), "{bad:?}");
        }
    }
}

#[cfg(test)]
mod detect_run_go_tests {
    use super::*;

    /// A prefetch racing the caller hands it the same answer the uncached
    /// detection gives, and every later call reuses it.
    #[test]
    fn prefetched_run_go_matches_uncached_detection() {
        prefetch_run_go();
        let first = detect_run_go();
        assert_eq!(first, detect_run_go_uncached());
        assert_eq!(detect_run_go(), first);
        assert!(!first.is_empty());
        // When the go.mod decided, `go env` would have said the same.
        if run_go_without_go_command().is_some() {
            assert_eq!(first, run_go_from_go_command(std::process::Command::new("go")));
        }
    }

    /// `run_go_from_files` against `go env GOMOD GOVERSION` run in the same
    /// directory with the same environment: where the files decide, both
    /// answer the same; where they do not, the file path steps aside.
    #[test]
    #[cfg(unix)]
    fn run_go_from_files_agrees_with_go_env() {
        use std::ffi::OsString;
        use std::fs;
        // Each case: the run's environment on top of a neutral one (no
        // GOFLAGS/GO111MODULE/GOWORK, `GOENV=off`, `GOTOOLCHAIN=local` so no
        // go.mod below can make `go` download a toolchain).
        fn both(wd: &Path, overrides: &[(&str, &str)]) -> (Option<String>, String) {
            const NEUTRAL: [&str; 4] = ["GO111MODULE", "GOFLAGS", "GOWORK", "GOTOOLCHAIN"];
            let env = |k: &str| -> Option<OsString> {
                if let Some((_, v)) = overrides.iter().find(|(o, _)| *o == k) {
                    return Some(OsString::from(v));
                }
                match k {
                    "GOENV" => Some(OsString::from("off")),
                    k if NEUTRAL.contains(&k) => None,
                    k => std::env::var_os(k),
                }
            };
            let files = run_go_from_files(wd, &env);
            let mut go = std::process::Command::new("go");
            go.current_dir(wd).env("PWD", wd);
            for k in NEUTRAL {
                go.env_remove(k);
            }
            go.env("GOENV", "off").env("GOTOOLCHAIN", "local");
            for (k, v) in overrides {
                go.env(k, v);
            }
            (files, run_go_from_go_command(go))
        }
        let agree = |wd: &Path, overrides: &[(&str, &str)], want: &str| {
            let (files, go) = both(wd, overrides);
            assert_eq!(files.as_deref(), Some(want), "{wd:?} {overrides:?}");
            assert_eq!(go, want, "go env in {wd:?} {overrides:?}");
        };
        let steps_aside = |wd: &Path, overrides: &[(&str, &str)]| {
            assert_eq!(both(wd, overrides).0, None, "{wd:?} {overrides:?}");
        };

        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        let m = t.join("m");
        fs::create_dir_all(m.join("a/b")).unwrap();
        fs::write(m.join("go.mod"), "module m\n\ngo 1.21\n").unwrap();
        agree(&m, &[], "1.21");
        agree(&m.join("a/b"), &[], "1.21");
        agree(&m, &[("GO111MODULE", "on")], "1.21");
        agree(&m, &[("GO111MODULE", "")], "1.21");
        agree(&m, &[("GOFLAGS", "")], "1.21");
        steps_aside(&m, &[("GO111MODULE", "off")]);
        steps_aside(&m, &[("GO111MODULE", "auto")]);
        steps_aside(&m, &[("GOFLAGS", "-mod=mod")]);
        agree(&m, &[("GOWORK", "off")], "1.21");
        steps_aside(&m, &[("GOWORK", "rel/go.work")]);
        // The module root is the temp dir `go` ignores.
        steps_aside(&m, &[("TMPDIR", m.to_str().unwrap())]);

        // `toolchain` wins; `toolchain default` names no version.
        let tc = t.join("tc");
        fs::create_dir_all(&tc).unwrap();
        fs::write(tc.join("go.mod"), "module tc\ngo 1.21\ntoolchain go1.22.0\n").unwrap();
        agree(&tc, &[], "1.22.0");
        let nogo = t.join("nogo");
        fs::create_dir_all(&nogo).unwrap();
        fs::write(nogo.join("go.mod"), "module nogo\n").unwrap();
        steps_aside(&nogo, &[]);

        // A directory named go.mod is not a module root.
        let dir_mod = m.join("d");
        fs::create_dir_all(dir_mod.join("go.mod")).unwrap();
        agree(&dir_mod, &[], "1.21");

        // A go.work above leaves GOMOD at the nearest go.mod, whether `use`
        // lists that module or not; with no go.mod `go` reads GOVERSION.
        let ws = t.join("ws");
        fs::create_dir_all(ws.join("inner/pkg")).unwrap();
        fs::create_dir_all(ws.join("other")).unwrap();
        fs::write(ws.join("go.work"), "go 1.21\n\nuse ./inner\n").unwrap();
        fs::write(ws.join("inner/go.mod"), "module inner\ngo 1.20\n").unwrap();
        fs::write(ws.join("other/go.mod"), "module other\ngo 1.19\n").unwrap();
        agree(&ws.join("inner"), &[], "1.20");
        agree(&ws.join("inner/pkg"), &[], "1.20");
        agree(&ws.join("other"), &[], "1.19");
        steps_aside(&ws.join("inner"), &[("GOWORK", ws.join("go.work").to_str().unwrap())]);
        steps_aside(&ws, &[]);

        // The `go env -w` file.
        let env_file = t.join("goenv");
        fs::write(&env_file, "GOPRIVATE=example.com\n").unwrap();
        let env_path = env_file.to_str().unwrap();
        agree(&m, &[("GOENV", env_path)], "1.21");
        fs::write(&env_file, "GOFLAGS=-modfile=alt.mod\n").unwrap();
        steps_aside(&m, &[("GOENV", env_path)]);
        fs::write(&env_file, "GOROOT=/elsewhere\n").unwrap();
        steps_aside(&m, &[("GOENV", env_path)]);

        // `$GOROOT/go.env`: a GOROOT with a go.env that sets GOFLAGS (only the
        // file path reads it; no `go` runs from this fake root).
        let fake_root = t.join("goroot");
        fs::create_dir_all(&fake_root).unwrap();
        fs::write(fake_root.join("go.env"), "GOFLAGS=-mod=mod\n").unwrap();
        let env = |k: &str| match k {
            "GOROOT" => Some(OsString::from(fake_root.as_os_str())),
            "GOENV" => Some(OsString::from("off")),
            "GO111MODULE" | "GOFLAGS" | "GOWORK" => None,
            k => std::env::var_os(k),
        };
        assert_eq!(run_go_from_files(&m, &env), None);
        fs::write(fake_root.join("go.env"), "GOPROXY=off\n").unwrap();
        assert_eq!(run_go_from_files(&m, &env).as_deref(), Some("1.21"));

        // The walk is lexical over the path it is given (`getwd` hands it
        // the logical $PWD, as `os.Getwd` does for `go`): through a link into
        // another module, the link's own parents decide.
        let outer = t.join("outer");
        fs::create_dir_all(&outer).unwrap();
        fs::write(outer.join("go.mod"), "module outer\ngo 1.20\n").unwrap();
        std::os::unix::fs::symlink(m.join("a"), outer.join("link")).unwrap();
        agree(&outer.join("link"), &[], "1.20");
    }

    #[test]
    fn toolchain_directive_wins_over_go() {
        assert_eq!(
            run_go_from_go_mod("module m\n\ngo 1.21\n\ntoolchain go1.22.0\n").as_deref(),
            Some("1.22.0")
        );
        assert_eq!(run_go_from_go_mod("module m\ngo 1.18\n").as_deref(), Some("1.18"));
        assert_eq!(
            run_go_from_go_mod("module m\ngo 1.21 // pinned\ntoolchain go1.24rc1\n").as_deref(),
            Some("1.24")
        );
        assert_eq!(run_go_from_go_mod("module m\n"), None);
        assert_eq!(run_go_from_go_mod("module m\ngo 1.21\ntoolchain default\n").as_deref(), Some(""));
        assert_eq!(run_go_from_go_mod("module m\ngo 1.28rc1\n").as_deref(), Some("1.28rc1"));
    }

    /// A line of a block is not a directive, and `require(` opens one.
    #[test]
    fn go_mod_blocks_are_skipped() {
        for require in ["require (", "require(", "require ( // go 1.30"] {
            let text = format!("module m\n{require}\n\tgo v1.99.0\n)\n\ngo 1.21\nretract[v1.0.0, v1.0.1]\n");
            assert_eq!(run_go_from_go_mod(&text).as_deref(), Some("1.21"), "{require}");
        }
    }

    /// golangci-lint takes `GOVERSION` when `modfile.Parse` fails.
    #[test]
    fn malformed_go_mod_has_no_version() {
        for rest in [
            "go abc", "go 2", "go v1.21", "go go1.21", "go 1.21.x", "go 01.21", "go 1.021",
            "go 1.21rc", "go \"1.21\"", "go 1.21 1.22", "go", "go (\n1.21\n)", "go 1.21\ngo 1.22",
            "go 1.21\ntoolchain local", "go 1.21\ntoolchain go2.0", "go 1.21\nfoo bar",
            "go 1.21\ntoolchain go1.22.0\ntoolchain go1.23.0",
        ] {
            assert_eq!(run_go_from_go_mod(&format!("module m\n{rest}\n")), None, "{rest:?}");
        }
    }

    #[test]
    fn toolchain_names_lose_prefix_and_prerelease() {
        assert_eq!(parse_toolchain_version("go1.26.5"), "1.26.5");
        assert_eq!(parse_toolchain_version("go1.24rc1"), "1.24");
        assert_eq!(parse_toolchain_version(""), "");
    }
}

#[cfg(test)]
mod string_slice_tests {
    use super::StringSlice;

    /// `pflag.readAsCSV`, i.e. the first record of `encoding/csv`.
    #[test]
    fn is_one_line_of_csv() {
        for (value, want) in [
            ("", &[] as &[&str]),
            ("a", &["a"]),
            ("a,b", &["a", "b"]),
            ("a, b", &["a", " b"]),
            ("a,", &["a", ""]),
            (",", &["", ""]),
            ("\"a,b\",c", &["a,b", "c"]),
            ("\"a\"\"b\"", &["a\"b"]),
            ("a\r\nb", &["a"]),
            ("\n\na,b\nc", &["a", "b"]),
        ] {
            assert_eq!(value.parse::<StringSlice>().unwrap().0, want, "{value:?}");
        }
        for value in ["a\"b", "\"a", "\"a\"b", "\n"] {
            assert!(value.parse::<StringSlice>().is_err(), "{value:?}");
        }
    }
}
