//! Pass-time options for import linters (`linters.settings.*`).

use std::path::PathBuf;

/// `linters.settings.depguard` / `linters-settings.depguard`.
///
/// Empty `rules` → golangci default: one `Main` rule allowing only `$gostd`.
///
/// DEFERRED: path placeholders `${base-path}` / `${config-path}`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DepguardOptions {
    pub rules: Vec<DepguardRule>,
}

/// One named depguard rule (YAML map key under `rules:`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepguardRule {
    pub name: String,
    /// `original` (default) / `strict` / `lax`.
    pub list_mode: ListMode,
    /// File matchers (`$all`, `$test`, `!$test`, gobwas globs). Empty →
    /// every file.
    pub files: Vec<String>,
    pub allow: Vec<String>,
    pub deny: Vec<DenyEntry>,
}

impl Default for DepguardRule {
    fn default() -> Self {
        Self {
            name: "Main".into(),
            list_mode: ListMode::Original,
            files: vec!["$all".into()],
            allow: vec!["$gostd".into()],
            deny: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ListMode {
    #[default]
    Original,
    Strict,
    Lax,
    /// A value depguard v2.3.0's `List.compile` rejects (`<value> is not a
    /// known list mode`), kept as written so the error can quote it.
    Unknown(String),
}

impl ListMode {
    /// `switch strings.ToLower(l.ListMode)` in depguard v2.3.0's
    /// `List.compile`: case-insensitive, and an absent key (`""`) is
    /// `original`.
    pub fn parse(s: &str) -> Self {
        // Go maps U+0130 (`İ`) to a plain `i`; Rust adds a combining dot.
        let lower: String = s
            .chars()
            .flat_map(|c| if c == '\u{130}' { 'i'.to_lowercase() } else { c.to_lowercase() })
            .collect();
        match lower.as_str() {
            "" | "original" => Self::Original,
            "strict" => Self::Strict,
            "lax" => Self::Lax,
            _ => Self::Unknown(s.to_string()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DenyEntry {
    pub pkg: String,
    pub desc: String,
}

/// `linters.settings.gomoddirectives` / `linters-settings.gomoddirectives`.
///
/// Defaults match golangci-lint (all forbid flags false; empty allow-list).
#[derive(Debug, Clone, Default)]
pub struct GomoddirectivesOptions {
    /// When true, every `replace` directive is allowed (gomoddirectives v0.9.0,
    /// golangci-lint 2.13.0). Identical and duplicate replaces are still
    /// reported: the option short-circuits only the allow / local decision.
    pub replace_allow_all: bool,
    /// When true, local `replace` directives are allowed.
    pub replace_local: bool,
    /// Module paths that may be replaced by another module. A local `replace` of
    /// one still needs `replace_local`.
    pub replace_allow_list: Vec<String>,
    /// When true, `retract` without a rationale comment is allowed.
    pub retract_allow_no_explanation: bool,
    pub exclude_forbidden: bool,
    pub toolchain_forbidden: bool,
    pub tool_forbidden: bool,
    pub go_debug_forbidden: bool,
    /// golangci-lint 2.13.0 passes `ignore-forbidden` through; 2.12 had the
    /// key in its config struct and dropped it on the way to the analyzer.
    pub ignore_forbidden: bool,
    /// What the `toolchain` name has to match (Go syntax); empty for anything.
    pub toolchain_pattern: String,
    /// What the version of the `go` line has to match (Go syntax); empty for
    /// anything.
    pub go_version_pattern: String,
    /// Report a module path `module.CheckPath` refuses.
    pub check_module_path: bool,
}

/// `linters.settings.gomodguard`. The defaults report nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GomodguardOptions {
    /// With one of these two set, every other module is blocked.
    pub allowed_modules: Vec<String>,
    /// Prefixes, in any case.
    pub allowed_domains: Vec<String>,
    pub blocked_modules: Vec<BlockedModule>,
    pub blocked_versions: Vec<BlockedVersion>,
    /// When true, imports of modules with a local `replace` are blocked.
    pub local_replace_directives: bool,
    /// The directory the run was started in: its `go.mod` is the one that
    /// counts. `None` takes the one of each package.
    pub work_dir: Option<PathBuf>,
}

/// `linters.settings.gomodguard_v2`. The defaults report nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GomodguardV2Options {
    /// With one of these, every module that matches none is blocked.
    pub allowed: Vec<ModuleRule>,
    pub blocked: Vec<BlockedRule>,
    /// Like [`GomodguardOptions::local_replace_directives`], except for a
    /// module replaced by a directory that is that module.
    pub local_replace_directives: bool,
    /// Like [`GomodguardOptions::work_dir`].
    pub work_dir: Option<PathBuf>,
}

/// Which modules an entry of `gomodguard_v2` is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleRule {
    pub module: String,
    /// `exact` (also if empty), `prefix` or `regex`.
    pub match_type: String,
    /// A constraint, or empty for every version.
    pub version: String,
}

/// One entry of `gomodguard_v2.blocked`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockedRule {
    pub rule: ModuleRule,
    pub module: BlockedModule,
}

/// One entry of `gomodguard.blocked.modules`.
///
/// `recommendations` and `reason` both feed `BlockedModule.BlockReason`, which
/// spells them as separate sentences; see `gomodguard::block_reason`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockedModule {
    pub module: String,
    /// Modules to use instead.
    pub recommendations: Vec<String>,
    /// Free text appended as its own sentence.
    pub reason: String,
}

/// One entry of `gomodguard.blocked.versions`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockedVersion {
    pub module: String,
    pub version: String,
    pub reason: String,
}

/// `linters.settings.importas` / `linters-settings.importas`.
///
/// Defaults (empty alias, flags false) report nothing until aliases are
/// configured. Package patterns are compiled as `^pkg$` and may use capture
/// groups with `$1`-style replacements in `alias`.
///
/// DEFERRED: use-site renames in SuggestedFix (`types.Info.Uses`).
#[derive(Clone, Debug, Default)]
pub struct ImportasOptions {
    /// Required `(pkg pattern, alias)` pairs (order matters for first match).
    pub alias: Vec<ImportasAlias>,
    /// Report imports that match a rule but have no alias (`no-unaliased`).
    pub no_unaliased: bool,
    /// Report aliases that are not covered by any rule (`no-extra-aliases`).
    pub no_extra_aliases: bool,
}

/// One `importas.alias[]` entry.
#[derive(Clone, Debug, Default)]
pub struct ImportasAlias {
    pub pkg: String,
    pub alias: String,
}
