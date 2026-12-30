//! Typed `linters.settings` (golangci-lint `linters-settings` / v2 `linters.settings`).
//!
//! Parses YAML into per-linter structs, builds a [`SettingsBag`] for Pass-time
//! options (errcheck), and filters analyzer lists for selection-time options
//! (govet enable/disable, staticcheck checks).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use guff_analysis::{Analyzer, SettingsBag};
use serde::Deserialize;

/// All per-linter settings currently understood by guff.
#[derive(Debug, Clone, Default)]
pub struct LinterSettings {
    pub errcheck: ErrcheckSettings,
    pub govet: GovetSettings,
    pub staticcheck: StaticcheckSettings,
    pub revive: ReviveSettings,
    pub dupl: DuplSettings,
    pub misspell: MisspellSettings,
    pub unused: UnusedSettings,
    pub gocyclo: GocycloSettings,
    pub maintidx: MaintidxSettings,
    pub gocognit: GocognitSettings,
    pub nestif: NestifSettings,
    pub dogsled: DogsledSettings,
    pub funlen: FunlenSettings,
    pub cyclop: CyclopSettings,
    pub lll: LllSettings,
    pub nakedret: NakedretSettings,
    pub nlreturn: NlreturnSettings,
    pub predeclared: PredeclaredSettings,
    pub whitespace: WhitespaceSettings,
    pub mnd: MndSettings,
    pub prealloc: PreallocSettings,
    pub tagalign: TagalignSettings,
    pub wsl: WslSettings,
    pub perfsprint: PerfsprintSettings,
    pub spancheck: SpancheckSettings,
    pub goconst: GoconstSettings,
    pub copyloopvar: CopyloopvarSettings,
    pub usetesting: UsetestingSettings,
    pub usestdlibvars: UsestdlibvarsSettings,
    pub unconvert: UnconvertSettings,
    pub exhaustruct: ExhaustructSettings,
    pub exhaustruct_v5: ExhaustructV5Settings,
    pub canonicalheader: CanonicalheaderSettings,
    pub exhaustive: ExhaustiveSettings,
    pub musttag: MusttagSettings,
    pub loggercheck: LoggercheckSettings,
    pub sloglint: SloglintSettings,
    pub testifylint: TestifylintSettings,
    pub errchkjson: ErrchkjsonSettings,
    pub errorlint: ErrorlintSettings,
    pub wrapcheck: WrapcheckSettings,
    pub rowserrcheck: RowserrcheckSettings,
    pub bodyclose: BodycloseSettings,
    pub fatcontext: FatcontextSettings,
    pub makezero: MakezeroSettings,
    pub ineffassign: IneffassignSettings,
    pub nilnil: NilnilSettings,
    pub protogetter: ProtogetterSettings,
    pub godot: GodotSettings,
    pub godox: GodoxSettings,
    pub dupword: DupwordSettings,
    pub godoclint: GodoclintSettings,
    pub depguard: DepguardSettings,
    pub gomoddirectives: GomoddirectivesSettings,
    pub gomodguard: guff_import::GomodguardOptions,
    pub gomodguard_v2: guff_import::GomodguardV2Options,
    pub modernize: ModernizeSettings,
    pub gocritic: GocriticSettings,
    pub forbidigo: ForbidigoSettings,
    pub bidichk: BidichkSettings,
    pub gosmopolitan: GosmopolitanSettings,
    pub goheader: GoheaderSettings,
    pub asasalint: AsasalintSettings,
    pub importas: ImportasSettings,
    pub reassign: ReassignSettings,
    pub recvcheck: RecvcheckSettings,
    pub thelper: ThelperSettings,
    pub iface: IfaceSettings,
    pub interfacebloat: InterfacebloatSettings,
    pub embeddedstructfieldcheck: EmbeddedstructfieldcheckSettings,
    pub gochecksumtype: GochecksumtypeSettings,
    pub inamedparam: InamedparamSettings,
    pub nonamedreturns: NonamedreturnsSettings,
    pub paralleltest: ParalleltestSettings,
    pub testpackage: TestpackageSettings,
    pub tagliatelle: TagliatelleSettings,
    pub decorder: DecorderSettings,
    pub iotamixing: IotamixingSettings,
    pub grouper: GrouperSettings,
    pub ireturn: IreturnSettings,
    pub gosec: GosecSettings,
    pub nolintlint: NolintlintSettings,
    pub funcorder: FuncorderSettings,
    pub varnamelen: VarnamelenSettings,
    pub unparam: UnparamSettings,
    pub unqueryvet: UnqueryvetSettings,
    pub promlinter: PromlinterSettings,
    pub ginkgolinter: GinkgolinterSettings,
    pub wsl_v5: WslV5Settings,
    /// golangci `linters.settings.custom` (module plugins).
    pub custom: std::collections::HashMap<String, CustomLinterConfig>,
}

/// One entry under `linters.settings.custom.<name>`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct CustomLinterConfig {
    /// `"module"`, or `"goplugin"` (also when empty), which guff refuses. Any
    /// other value declares nothing, as upstream.
    #[serde(default, rename = "type")]
    pub type_: String,
    #[serde(default)]
    pub description: String,
    /// Nested settings passed to the plugin's `New` factory.
    #[serde(default)]
    pub settings: serde_yaml::Value,
    /// The `.so` of a goplugin.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default, rename = "original-url")]
    pub original_url: Option<String>,
}

impl CustomLinterConfig {
    pub fn is_module(&self) -> bool {
        self.type_ == "module"
    }

    pub fn is_go_plugin(&self) -> bool {
        self.type_.is_empty() || self.type_ == "goplugin"
    }
}

/// `linters.settings.errcheck` / `linters-settings.errcheck`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ErrcheckSettings {
    /// Report `_ = f()` / `x, _ := f()` when the ignored value is an error.
    #[serde(default, rename = "check-blank")]
    pub check_blank: bool,
    /// Report ignored type assertions `x := y.(T)` (no ok).
    #[serde(default, rename = "check-type-assertions")]
    pub check_type_assertions: bool,
    /// Skip the built-in default exclusion list (kisielk `-excludeonly`).
    #[serde(default, rename = "disable-default-exclusions")]
    pub disable_default_exclusions: bool,
    /// Additional function/method symbols to exclude (kisielk exclude file format).
    #[serde(default, rename = "exclude-functions", deserialize_with = "string_or_seq")]
    pub exclude_functions: Vec<String>,
    /// Print the receiver- and import-path-qualified name (`(*os.File).Close`)
    /// instead of the selector as written (`f.Close`).
    #[serde(default)]
    pub verbose: bool,
}

/// `linters.settings.govet` / `linters-settings.govet`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GovetSettings {
    #[serde(default, rename = "enable-all")]
    pub enable_all: bool,
    #[serde(default, rename = "disable-all")]
    pub disable_all: bool,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub enable: Vec<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub disable: Vec<String>,
    /// `settings`: `analyzer -> flag -> value`. golangci-lint hands this map
    /// to goanalysis, which `Flags.Set`s each value (`valueToString`) on the
    /// analyzer of that name before the run. Only the flags of ported
    /// analyzers are read (see [`GovetSettings::to_guff_findcall`]); others
    /// are ignored rather than rejected the way upstream rejects an unknown
    /// analyzer or flag name.
    #[serde(default)]
    pub settings: HashMap<String, HashMap<String, serde_yaml::Value>>,
    /// `run.go`, pushed here by [`LinterSettings::apply_go_version`]. Not a
    /// config key: upstream's field is `mapstructure:"-"` and only the loader
    /// writes it.
    #[serde(skip)]
    pub go: Option<String>,
}

impl GovetSettings {
    fn enables(&self, analyzer: &str) -> bool {
        let enable = self.enable.iter().map(String::as_str).collect();
        let disable = self.disable.iter().map(String::as_str).collect();
        govet_analyzer_enabled(analyzer, self, &enable, &disable)
    }

    /// The flag `analyzer.flag` as the analyzer would see it after
    /// `Flags.Set(valueToString(v))`, or `None` when it is not configured.
    /// Keys are matched case-insensitively: viper lowercases every key.
    fn analyzer_flag(&self, analyzer: &str, flag: &str) -> Option<String> {
        let flags = self
            .settings
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(analyzer))?
            .1;
        // `configureAnalyzer`: a key ending in `$` is a repeated flag,
        // `<flag>-<X>$`; the flag is the part before the last `-`.
        let flag_name = |k: &str| -> String {
            match k.rfind('-') {
                Some(i) if k.len() > 3 && k.ends_with('$') => k[..i].to_string(),
                _ => k.to_string(),
            }
        };
        // `range cfg` sets every matching key; the last one wins. Map order
        // is Go's random order there, so sort for a deterministic answer.
        let mut matches: Vec<_> = flags
            .iter()
            .filter(|(k, _)| flag_name(k).eq_ignore_ascii_case(flag))
            .collect();
        matches.sort_by(|a, b| a.0.cmp(b.0));
        let value = matches.last()?.1;
        Some(govet_flag_value_to_string(value))
    }

    /// `findcall`'s `-name` flag (`settings.findcall.name`).
    pub fn to_guff_findcall(&self) -> guff_govet::FindcallOptions {
        guff_govet::FindcallOptions {
            name: self.analyzer_flag("findcall", "name").unwrap_or_default(),
        }
    }

    /// `shadow`'s `-strict` flag (`settings.shadow.strict`). The flag is a
    /// `flag.BoolVar`, so the string goes through `strconv.ParseBool`; a value
    /// it rejects makes upstream fail the run, and guff keeps the default.
    pub fn to_guff_shadow(&self) -> guff_govet::ShadowOptions {
        let strict = self
            .analyzer_flag("shadow", "strict")
            .is_some_and(|v| matches!(v.as_str(), "1" | "t" | "T" | "TRUE" | "true" | "True"));
        guff_govet::ShadowOptions { strict }
    }
}

/// Port of goanalysis's `valueToString` (`pkg/goanalysis/linter.go`): a list
/// is joined with `,`, anything else is `fmt.Sprint`ed.
fn govet_flag_value_to_string(v: &serde_yaml::Value) -> String {
    fn sprint(v: &serde_yaml::Value) -> String {
        match v {
            serde_yaml::Value::Null => "<nil>".to_string(),
            serde_yaml::Value::Bool(b) => b.to_string(),
            serde_yaml::Value::Number(n) => crate::config_types::go_number(n),
            serde_yaml::Value::String(s) => s.clone(),
            serde_yaml::Value::Sequence(items) => {
                format!("[{}]", items.iter().map(sprint).collect::<Vec<_>>().join(" "))
            }
            serde_yaml::Value::Mapping(_) | serde_yaml::Value::Tagged(_) => {
                // DEFERRED: `fmt.Sprint` of a map (`map[k:v]`, sorted keys);
                // no ported analyzer flag takes one.
                String::new()
            }
        }
    }
    match v {
        serde_yaml::Value::Sequence(items) => {
            items.iter().map(sprint).collect::<Vec<_>>().join(",")
        }
        _ => sprint(v),
    }
}

/// `linters.settings.staticcheck` / `stylecheck` / `linters-settings.*`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct StaticcheckSettings {
    /// Check selectors (`all`, `SA1000`, `-SA1000`, …). `None` = keep registry default.
    #[serde(default)]
    pub checks: Option<Vec<String>>,
    /// ST1003 known initialisms (`initialisms`). Empty/`None` → upstream defaults.
    #[serde(default)]
    pub initialisms: Option<Vec<String>>,
    /// ST1001 packages allowed as dot imports (`dot-import-whitelist`).
    #[serde(default, rename = "dot-import-whitelist")]
    pub dot_import_whitelist: Option<Vec<String>>,
    /// ST1013 numeric codes that are not reported (`http-status-code-whitelist`).
    #[serde(default, rename = "http-status-code-whitelist")]
    pub http_status_code_whitelist: Option<Vec<String>>,
}

impl StaticcheckSettings {
    /// Merge another block (typically `stylecheck`) over this one.
    /// Non-`None` fields in `other` win.
    pub fn merge_stylecheck(&mut self, other: StaticcheckSettings) {
        if other.checks.is_some() {
            self.checks = other.checks;
        }
        if other.initialisms.is_some() {
            self.initialisms = other.initialisms;
        }
        if other.dot_import_whitelist.is_some() {
            self.dot_import_whitelist = other.dot_import_whitelist;
        }
        if other.http_status_code_whitelist.is_some() {
            self.http_status_code_whitelist = other.http_status_code_whitelist;
        }
    }

    pub fn to_guff_stylecheck(&self) -> guff_staticcheck::StylecheckOptions {
        guff_staticcheck::StylecheckOptions {
            initialisms: self.initialisms.clone(),
            dot_import_whitelist: self.dot_import_whitelist.clone(),
            http_status_code_whitelist: self.http_status_code_whitelist.clone(),
        }
    }
}

/// `linters.settings.revive` / `linters-settings.revive`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ReviveSettings {
    /// Default severity for revive failures (`warning`, `error`, …).
    #[serde(default)]
    pub severity: Option<String>,
    /// Per-rule enablement and arguments. `None` = golint-default rules only.
    #[serde(default)]
    pub rules: Option<Vec<ReviveRuleSetting>>,
    /// Minimum failure confidence to report (revive default: 0.8).
    #[serde(default)]
    pub confidence: Option<f64>,
    /// When true, skip diagnostics in generated files.
    #[serde(default, rename = "ignore-generated-header")]
    pub ignore_generated_header: bool,
    /// `run.go`, pushed here by [`LinterSettings::apply_go_version`] like
    /// upstream's `Settings.Revive.Go` (`mapstructure:"-"`, loader-written).
    #[serde(skip)]
    pub go: Option<String>,
    /// Merge golint-default rules when a `rules:` list is present (golangci).
    #[serde(default, rename = "enable-default-rules")]
    pub enable_default_rules: bool,
    /// Enable every known revive rule (golangci).
    #[serde(default, rename = "enable-all-rules")]
    pub enable_all_rules: bool,
    /// `directives`: revive's directive checks (`specify-disable-reason`,
    /// `specify-disable-rule`), each with an optional severity.
    #[serde(default)]
    pub directives: Vec<ReviveDirectiveSetting>,
}

/// One `linters.settings.revive.directives` entry.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct ReviveDirectiveSetting {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub severity: Option<String>,
}

/// One revive rule entry from golangci-lint YAML.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ReviveRuleSetting {
    /// Without a name the rule is one revive does not know, and refuses.
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "crate::weak::any_list")]
    pub arguments: Vec<serde_yaml::Value>,
    #[serde(default)]
    pub disabled: bool,
    /// Per-rule severity override (`warning`, `error`, …).
    #[serde(default)]
    pub severity: Option<String>,
    /// Per-rule file excludes. golangci passes this straight through to
    /// revive's `lint.RuleConfig.Exclude`, which skips the rule for any file
    /// the list matches.
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// `linters.settings.dupl` / `linters-settings.dupl`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct DuplSettings {
    /// Token-count threshold for clone detection (golangci default: 150).
    #[serde(default)]
    pub threshold: Option<i32>,
}

/// `linters.settings.misspell` / `linters-settings.misspell`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct MisspellSettings {
    #[serde(default)]
    pub locale: Option<String>,
    /// golangci v1 `ignore-words`; v2 renamed to `ignore-rules` (both accepted).
    #[serde(default, rename = "ignore-words", alias = "ignore-rules", deserialize_with = "string_or_seq")]
    pub ignore_words: Vec<String>,
    #[serde(default, rename = "extra-words")]
    pub extra_words: Vec<MisspellExtraWordSetting>,
    #[serde(default)]
    pub mode: Option<String>,
}

/// One `extra-words` entry from golangci-lint YAML.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct MisspellExtraWordSetting {
    pub typo: String,
    pub correction: String,
}

/// `linters.settings.unused` / `linters-settings.unused`.
///
/// Only the two keys guff honours are read. `exported-fields-are-used`,
/// `parameters-are-used`, `local-variables-are-used` and `generated-is-used`
/// select candidate sets guff's simplified port does not build (parameters and
/// locals are not candidates at all), so accepting them here would claim a
/// behaviour change that does not happen.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct UnusedSettings {
    /// Upstream default `true`: a write to a struct field keeps it alive.
    #[serde(default, rename = "field-writes-are-uses")]
    pub field_writes_are_uses: Option<bool>,
    /// Upstream default `false`: `x.n++` is a write only.
    #[serde(default, rename = "post-statements-are-reads")]
    pub post_statements_are_reads: Option<bool>,
}

/// `linters.settings.gocyclo` / `linters-settings.gocyclo`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GocycloSettings {
    #[serde(default, rename = "min-complexity")]
    pub min_complexity: Option<usize>,
}

/// `linters.settings.maintidx` / `linters-settings.maintidx`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct MaintidxSettings {
    /// Report functions with maintainability index < N (upstream default 20).
    #[serde(default = "default_maintidx_under")]
    pub under: usize,
}

fn default_maintidx_under() -> usize {
    20
}

impl Default for MaintidxSettings {
    fn default() -> Self {
        Self {
            under: default_maintidx_under(),
        }
    }
}

impl MaintidxSettings {
    pub fn to_guff_maintidx(&self) -> guff_style::MaintidxOptions {
        guff_style::MaintidxOptions { under: self.under }
    }
}

/// `linters.settings.gocognit` / `linters-settings.gocognit`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GocognitSettings {
    #[serde(default, rename = "min-complexity")]
    pub min_complexity: Option<usize>,
}

/// `linters.settings.nestif` / `linters-settings.nestif`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct NestifSettings {
    #[serde(default, rename = "min-complexity")]
    pub min_complexity: Option<usize>,
}

/// `linters.settings.dogsled` / `linters-settings.dogsled`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct DogsledSettings {
    #[serde(default, rename = "max-blank-identifiers")]
    pub max_blank_identifiers: Option<usize>,
}

/// `linters.settings.funlen` / `linters-settings.funlen`.
///
/// golangci accepts negative `lines` / `statements` (commonly `-1`) to disable
/// that half of the check. Deserialize as `i64` so a lone `-1` does not fail
/// the whole settings object (which previously silently fell back to defaults).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct FunlenSettings {
    #[serde(default)]
    pub lines: Option<i64>,
    #[serde(default)]
    pub statements: Option<i64>,
    #[serde(default, rename = "ignore-comments")]
    pub ignore_comments: Option<bool>,
}

/// `linters.settings.cyclop` / `linters-settings.cyclop`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct CyclopSettings {
    #[serde(default, rename = "max-complexity")]
    pub max_complexity: Option<usize>,
    #[serde(default, rename = "package-average")]
    pub package_average: Option<f64>,
    #[serde(default, rename = "skip-tests")]
    pub skip_tests: Option<bool>,
}

/// `linters.settings.lll` / `linters-settings.lll`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct LllSettings {
    #[serde(default, rename = "line-length")]
    pub line_length: Option<usize>,
    #[serde(default, rename = "tab-width")]
    pub tab_width: Option<usize>,
}

/// `linters.settings.nakedret` / `linters-settings.nakedret`.
///
/// golangci-lint's `NakedretSettings` has `max-func-lines` only. The
/// analyzer's `SkipTestFiles` is never set by the wrapper ("intentionally
/// ignored => should be managed with `linters.exclusions.rules`",
/// `pkg/golinters/nakedret/nakedret.go`), so a `skip-test-files:` key is
/// dropped like any unknown key and `_test.go` files are still checked.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct NakedretSettings {
    #[serde(default, rename = "max-func-lines")]
    pub max_func_lines: Option<usize>,
}

/// `linters.settings.nlreturn` / `linters-settings.nlreturn`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct NlreturnSettings {
    #[serde(default, rename = "block-size")]
    pub block_size: Option<i64>,
}

/// `linters.settings.predeclared` / `linters-settings.predeclared`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct PredeclaredSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub ignore: Vec<String>,
    #[serde(default, rename = "q", alias = "qualified-name")]
    pub qualified: Option<bool>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub mode: Vec<String>,
}

/// `linters.settings.whitespace` / `linters-settings.whitespace`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct WhitespaceSettings {
    #[serde(default, rename = "multi-if")]
    pub multi_if: Option<bool>,
    #[serde(default, rename = "multi-func")]
    pub multi_func: Option<bool>,
}

/// `linters.settings.mnd` / `linters-settings.mnd`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct MndSettings {
    #[serde(default)]
    pub checks: Option<Vec<String>>,
    #[serde(default, rename = "ignored-numbers", deserialize_with = "string_or_seq")]
    pub ignored_numbers: Vec<String>,
    #[serde(default, rename = "ignored-files", deserialize_with = "string_or_seq")]
    pub ignored_files: Vec<String>,
    #[serde(default, rename = "ignored-functions", deserialize_with = "string_or_seq")]
    pub ignored_functions: Vec<String>,
}

/// `linters.settings.prealloc` / `linters-settings.prealloc`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct PreallocSettings {
    #[serde(default)]
    pub simple: Option<bool>,
    #[serde(default, rename = "range-loops")]
    pub range_loops: Option<bool>,
    #[serde(default, rename = "for-loops")]
    pub for_loops: Option<bool>,
}

/// `linters.settings.tagalign` / `linters-settings.tagalign`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TagalignSettings {
    #[serde(default)]
    pub align: Option<bool>,
    #[serde(default)]
    pub sort: Option<bool>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub order: Vec<String>,
    #[serde(default)]
    pub strict: Option<bool>,
}

/// `linters.settings.wsl` / `linters-settings.wsl`.
///
/// The three lists have non-empty defaults and are decoded over them
/// ([`list_over_default`]).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct WslSettings {
    #[serde(default, rename = "strict-append")]
    pub strict_append: Option<bool>,
    #[serde(default, rename = "allow-assign-and-call")]
    pub allow_assign_and_call: Option<bool>,
    #[serde(default, rename = "allow-assign-and-anything")]
    pub allow_assign_and_anything: Option<bool>,
    #[serde(default, rename = "allow-multiline-assign")]
    pub allow_multiline_assign: Option<bool>,
    #[serde(default, rename = "force-case-trailing-whitespace")]
    pub force_case_trailing_whitespace: Option<i64>,
    #[serde(default, rename = "allow-trailing-comment")]
    pub allow_trailing_comment: Option<bool>,
    #[serde(default, rename = "allow-separated-leading-comment")]
    pub allow_separated_leading_comment: Option<bool>,
    #[serde(default, rename = "allow-cuddle-declarations")]
    pub allow_cuddle_declarations: Option<bool>,
    #[serde(default, rename = "allow-cuddle-with-calls")]
    pub allow_cuddle_with_calls: Option<Vec<Option<String>>>,
    #[serde(default, rename = "allow-cuddle-with-rhs")]
    pub allow_cuddle_with_rhs: Option<Vec<Option<String>>>,
    #[serde(default, rename = "allow-cuddle-used-in-block")]
    pub allow_cuddle_used_in_block: Option<bool>,
    #[serde(default, rename = "force-err-cuddling")]
    pub force_err_cuddling: Option<bool>,
    #[serde(default, rename = "error-variable-names")]
    pub error_variable_names: Option<Vec<Option<String>>>,
    #[serde(default, rename = "force-short-decl-cuddling")]
    pub force_short_decl_cuddling: Option<bool>,
}

/// `linters.settings.spancheck` (golangci `config.SpancheckSettings`). A
/// scalar is split on `,` first, as golangci's `StringToSliceHookFunc(",")`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct SpancheckSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub checks: Vec<String>,
    #[serde(default, rename = "ignore-check-signatures", deserialize_with = "string_or_seq")]
    pub ignore_check_signatures: Vec<String>,
    #[serde(default, rename = "extra-start-span-signatures", deserialize_with = "string_or_seq")]
    pub extra_start_span_signatures: Vec<String>,
}

impl SpancheckSettings {
    /// `pkg/golinters/spancheck.New`: each slice replaces (checks, ignore)
    /// or extends (start signatures) the default config only when non-empty,
    /// which is what an empty `Vec` means to `guff_style::SpancheckOptions`.
    pub fn to_guff_spancheck(&self) -> guff_style::SpancheckOptions {
        guff_style::SpancheckOptions {
            checks: self.checks.clone(),
            ignore_check_signatures: self.ignore_check_signatures.clone(),
            extra_start_span_signatures: self.extra_start_span_signatures.clone(),
        }
    }
}

/// `linters.settings.perfsprint` / `linters-settings.perfsprint`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct PerfsprintSettings {
    #[serde(default, rename = "integer-format")]
    pub integer_format: Option<bool>,
    #[serde(default, rename = "int-conversion")]
    pub int_conversion: Option<bool>,
    #[serde(default, rename = "error-format")]
    pub error_format: Option<bool>,
    #[serde(default, rename = "err-error")]
    pub err_error: Option<bool>,
    #[serde(default, rename = "errorf")]
    pub errorf: Option<bool>,
    #[serde(default, rename = "string-format")]
    pub string_format: Option<bool>,
    #[serde(default, rename = "sprintf1")]
    pub sprintf1: Option<bool>,
    #[serde(default, rename = "strconcat")]
    pub strconcat: Option<bool>,
    #[serde(default, rename = "bool-format")]
    pub bool_format: Option<bool>,
    #[serde(default, rename = "hex-format")]
    pub hex_format: Option<bool>,
    #[serde(default, rename = "concat-loop")]
    pub concat_loop: Option<bool>,
    #[serde(default, rename = "loop-other-ops")]
    pub loop_other_ops: Option<bool>,
}

/// `linters.settings.goconst` / `linters-settings.goconst`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GoconstSettings {
    #[serde(default, rename = "min-len")]
    pub min_len: Option<usize>,
    #[serde(default, rename = "min-occurrences")]
    pub min_occurrences: Option<usize>,
    #[serde(default, rename = "ignore-calls")]
    pub ignore_calls: Option<bool>,
    #[serde(default, rename = "ignore-tests")]
    pub ignore_tests: Option<bool>,
    #[serde(default, rename = "match-constant")]
    pub match_constant: Option<bool>,
    #[serde(default, rename = "find-duplicates")]
    pub find_duplicates: Option<bool>,
    pub numbers: Option<bool>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// Regex patterns for strings to ignore (golangci `ignore-string-values`).
    #[serde(default, rename = "ignore-string-values", deserialize_with = "string_or_seq")]
    pub ignore_string_values: Vec<String>,
    /// Deprecated single-pattern form; merged into [`Self::ignore_string_values`].
    #[serde(default, rename = "ignore-strings")]
    pub ignore_strings: Option<String>,
    /// `exclude-types`; absent means golangci's default `[Call]` (a set list
    /// replaces it, as viper does).
    #[serde(default, rename = "exclude-types", deserialize_with = "opt_string_or_seq")]
    pub exclude_types: Option<Vec<String>>,
    #[serde(default, rename = "ignore-functions", deserialize_with = "string_or_seq")]
    pub ignore_functions: Vec<String>,
    #[serde(default, rename = "ignore-map-keys")]
    pub ignore_map_keys: Option<bool>,
    #[serde(default, rename = "eval-const-expressions")]
    pub eval_const_expressions: Option<bool>,
}

/// `linters.settings.copyloopvar` / `linters-settings.copyloopvar`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct CopyloopvarSettings {
    #[serde(default, rename = "check-alias")]
    pub check_alias: Option<bool>,
}

/// `linters.settings.unconvert` / `linters-settings.unconvert`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct UnconvertSettings {
    #[serde(default, rename = "fast-math")]
    pub fast_math: Option<bool>,
    #[serde(default)]
    pub safe: Option<bool>,
}

/// `linters.settings.exhaustruct` / `linters-settings.exhaustruct`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ExhaustructSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub include: Vec<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub exclude: Vec<String>,
    #[serde(default, rename = "allow-empty")]
    pub allow_empty: Option<bool>,
    #[serde(default, rename = "allow-empty-rx", deserialize_with = "string_or_seq")]
    pub allow_empty_rx: Vec<String>,
    #[serde(default, rename = "allow-empty-returns")]
    pub allow_empty_returns: Option<bool>,
    #[serde(default, rename = "allow-empty-declarations")]
    pub allow_empty_declarations: Option<bool>,
}

/// `linters.settings.exhaustruct_v5` (golangci-lint 2.13.0+): the keys
/// golangci-lint's `exhaustruct.NewV5` copies into go-exhaustruct v5's config.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ExhaustructV5Settings {
    #[serde(default, rename = "enforce-patterns", deserialize_with = "string_or_seq")]
    pub enforce_patterns: Vec<String>,
    #[serde(default, rename = "ignore-patterns", deserialize_with = "string_or_seq")]
    pub ignore_patterns: Vec<String>,
    #[serde(default, rename = "optional-patterns", deserialize_with = "string_or_seq")]
    pub optional_patterns: Vec<String>,
    #[serde(default, rename = "allow-empty")]
    pub allow_empty: Option<bool>,
    #[serde(default, rename = "allow-empty-patterns", deserialize_with = "string_or_seq")]
    pub allow_empty_patterns: Vec<String>,
    #[serde(default, rename = "allow-empty-returns")]
    pub allow_empty_returns: Option<bool>,
    #[serde(default, rename = "allow-empty-declarations")]
    pub allow_empty_declarations: Option<bool>,
    #[serde(default, rename = "allow-empty-blank-assignments")]
    pub allow_empty_blank_assignments: Option<bool>,
    #[serde(default, rename = "explicit-mode")]
    pub explicit_mode: Option<bool>,
}

/// `linters.settings.exhaustive` / `linters-settings.exhaustive`
/// (golangci-lint 2.16.0 `ExhaustiveSettings`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ExhaustiveSettings {
    /// Syntax elements to check: `switch`, `mapliteral`, `typeswitch` (and the
    /// deprecated `map`). Default `[switch]`.
    #[serde(default, deserialize_with = "exhaustive_check_seq")]
    pub check: Vec<String>,
    #[serde(default, rename = "explicit-exhaustive")]
    pub explicit_exhaustive: Option<bool>,
    #[serde(default, rename = "only-types", deserialize_with = "string_or_seq")]
    pub only_types: Vec<String>,
    #[serde(default, rename = "ignore-types", deserialize_with = "string_or_seq")]
    pub ignore_types: Vec<String>,
    #[serde(default, rename = "ignore-constants", deserialize_with = "string_or_seq")]
    pub ignore_constants: Vec<String>,
    #[serde(default, rename = "default-signifies-exhaustive")]
    pub default_signifies_exhaustive: Option<bool>,
    #[serde(default, rename = "default-case-required")]
    pub default_case_required: Option<bool>,
    /// `-casenil` (golangci 2.16.0). The reference yml and jsonschema spell it
    /// `nil-case-required`, but the mapstructure tag — what golangci actually
    /// reads — is `case-nil-required`.
    #[serde(default, rename = "case-nil-required")]
    pub case_nil_required: Option<bool>,
    #[serde(default, rename = "package-scope-only")]
    pub package_scope_only: Option<bool>,
    /// `-i` (golangci 2.16.0).
    #[serde(default, rename = "only-iota-constants")]
    pub only_iota_constants: Option<bool>,
    /// `-B` (golangci 2.16.0).
    #[serde(default, rename = "disregard-constants-bitwise")]
    pub disregard_constants_bitwise: Option<bool>,
    /// Deprecated: `ignore-constants`.
    #[serde(default, rename = "ignore-enum-members")]
    pub ignore_enum_members: Option<String>,
    /// Deprecated: `ignore-types`.
    #[serde(default, rename = "ignore-enum-types")]
    pub ignore_enum_types: Option<String>,
    /// Deprecated: `explicit-exhaustive`.
    #[serde(default, rename = "explicit-exhaustive-switch")]
    pub explicit_exhaustive_switch: Option<bool>,
    /// Deprecated: `explicit-exhaustive`.
    #[serde(default, rename = "explicit-exhaustive-map")]
    pub explicit_exhaustive_map: Option<bool>,
    // `check-generated` is gone from golangci's settings: the wrapper pins
    // the upstream `-g` flag to `true`, which is guff's behaviour already.
}

/// One entry in `linters.settings.musttag.functions`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct MusttagFuncSettings {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default, rename = "arg-pos")]
    pub arg_pos: usize,
}

/// `linters.settings.musttag` / `linters-settings.musttag`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct MusttagSettings {
    #[serde(default)]
    pub functions: Vec<MusttagFuncSettings>,
}

/// `linters.settings.loggercheck` / `linters-settings.loggercheck`.
///
/// Checker keys default to enabled when omitted (golangci-lint defaults).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct LoggercheckSettings {
    #[serde(default)]
    pub kitlog: Option<bool>,
    #[serde(default)]
    pub klog: Option<bool>,
    #[serde(default)]
    pub logr: Option<bool>,
    #[serde(default)]
    pub slog: Option<bool>,
    #[serde(default)]
    pub zap: Option<bool>,
    #[serde(default, rename = "require-string-key")]
    pub require_string_key: bool,
    #[serde(default, rename = "no-printf-like")]
    pub no_printf_like: bool,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub rules: Vec<String>,
}

fn default_true() -> bool {
    true
}

/// Custom function entry for `linters.settings.sloglint.custom-funcs`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct SloglintFuncSettings {
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "msg-pos")]
    pub msg_pos: i32,
    #[serde(default, rename = "args-pos")]
    pub args_pos: i32,
}

/// `linters.settings.sloglint` / `linters-settings.sloglint`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct SloglintSettings {
    #[serde(default = "default_true", rename = "no-mixed-args")]
    pub no_mixed_args: bool,
    #[serde(default, rename = "kv-only")]
    pub kv_only: bool,
    #[serde(default, rename = "attr-only")]
    pub attr_only: bool,
    #[serde(default, rename = "no-global")]
    pub no_global: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default, rename = "static-msg")]
    pub static_msg: bool,
    #[serde(default, rename = "msg-style")]
    pub msg_style: Option<String>,
    #[serde(default, rename = "no-raw-keys")]
    pub no_raw_keys: bool,
    #[serde(default, rename = "key-naming-case")]
    pub key_naming_case: Option<String>,
    #[serde(default, rename = "allowed-keys", deserialize_with = "string_or_seq")]
    pub allowed_keys: Vec<String>,
    #[serde(default, rename = "forbidden-keys", deserialize_with = "string_or_seq")]
    pub forbidden_keys: Vec<String>,
    #[serde(default, rename = "args-on-sep-lines")]
    pub args_on_sep_lines: bool,
    #[serde(default, rename = "custom-funcs")]
    pub custom_funcs: Vec<SloglintFuncSettings>,
}

impl Default for SloglintSettings {
    fn default() -> Self {
        Self {
            no_mixed_args: true,
            kv_only: false,
            attr_only: false,
            no_global: None,
            context: None,
            static_msg: false,
            msg_style: None,
            no_raw_keys: false,
            key_naming_case: None,
            allowed_keys: Vec::new(),
            forbidden_keys: Vec::new(),
            args_on_sep_lines: false,
            custom_funcs: Vec::new(),
        }
    }
}

/// Nested `bool-compare` settings for testifylint.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TestifylintBoolCompareSettings {
    #[serde(default, rename = "ignore-custom-types")]
    pub ignore_custom_types: bool,
}

/// Nested `expected-actual` settings for testifylint.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TestifylintExpectedActualSettings {
    #[serde(default)]
    pub pattern: Option<String>,
}

/// Nested `time-compare` settings for testifylint.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TestifylintTimeCompareSettings {
    #[serde(default, rename = "suppress-calls-pattern")]
    pub suppress_calls_pattern: Option<String>,
}

/// Nested `formatter` settings for testifylint.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct TestifylintFormatterSettings {
    #[serde(default = "default_true", rename = "check-format-string")]
    pub check_format_string: bool,
    #[serde(default, rename = "require-f-funcs")]
    pub require_f_funcs: bool,
    // golangci-lint always injects this flag into the analyzer config; the Go
    // zero value is false, which overrides testifylint's own default (true).
    // Match that effective default so unset YAML agrees with golangci 2.12.
    #[serde(default, rename = "require-string-msg")]
    pub require_string_msg: bool,
}

/// Nested `suite-extra-assert-call` settings for testifylint.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TestifylintSuiteExtraAssertCallSettings {
    /// `"remove"` (default) or `"require"`.
    #[serde(default)]
    pub mode: Option<String>,
}

/// Nested `require-error` settings for testifylint.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TestifylintRequireErrorSettings {
    /// Regex matching assertion function names (e.g. `^NoError(f)?$`).
    #[serde(default, rename = "fn-pattern")]
    pub fn_pattern: Option<String>,
}

/// Nested `go-require` settings for testifylint.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TestifylintGoRequireSettings {
    #[serde(default, rename = "ignore-http-handlers")]
    pub ignore_http_handlers: bool,
}

impl Default for TestifylintFormatterSettings {
    fn default() -> Self {
        Self {
            check_format_string: true,
            require_f_funcs: false,
            // Match golangci-lint's injected zero-value when YAML omits the key.
            require_string_msg: false,
        }
    }
}

/// `linters.settings.testifylint` / `linters-settings.testifylint`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TestifylintSettings {
    #[serde(default, rename = "enable-all")]
    pub enable_all: bool,
    #[serde(default, rename = "disable-all")]
    pub disable_all: bool,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub enable: Vec<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub disable: Vec<String>,
    #[serde(default, rename = "bool-compare")]
    pub bool_compare: TestifylintBoolCompareSettings,
    #[serde(default, rename = "expected-actual")]
    pub expected_actual: TestifylintExpectedActualSettings,
    #[serde(default, rename = "time-compare")]
    pub time_compare: TestifylintTimeCompareSettings,
    #[serde(default)]
    pub formatter: TestifylintFormatterSettings,
    #[serde(default, rename = "suite-extra-assert-call")]
    pub suite_extra_assert_call: TestifylintSuiteExtraAssertCallSettings,
    #[serde(default, rename = "require-error")]
    pub require_error: TestifylintRequireErrorSettings,
    #[serde(default, rename = "go-require")]
    pub go_require: TestifylintGoRequireSettings,
}

/// `linters.settings.usetesting` / `linters-settings.usetesting`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct UsetestingSettings {
    #[serde(default, rename = "os-create-temp")]
    pub os_create_temp: Option<bool>,
    #[serde(default, rename = "os-mkdir-temp")]
    pub os_mkdir_temp: Option<bool>,
    #[serde(default, rename = "os-setenv")]
    pub os_setenv: Option<bool>,
    #[serde(default, rename = "os-temp-dir")]
    pub os_temp_dir: Option<bool>,
    #[serde(default, rename = "os-chdir")]
    pub os_chdir: Option<bool>,
    #[serde(default, rename = "context-background")]
    pub context_background: Option<bool>,
    #[serde(default, rename = "context-todo")]
    pub context_todo: Option<bool>,
}

/// `linters.settings.usestdlibvars` / `linters-settings.usestdlibvars`.
///
/// HTTP checks default on; optional tables default off (golangci / upstream).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct UsestdlibvarsSettings {
    #[serde(default, rename = "http-method")]
    pub http_method: Option<bool>,
    #[serde(default, rename = "http-status-code")]
    pub http_status_code: Option<bool>,
    #[serde(default, rename = "time-weekday")]
    pub time_weekday: Option<bool>,
    #[serde(default, rename = "time-month")]
    pub time_month: Option<bool>,
    #[serde(default, rename = "time-layout")]
    pub time_layout: Option<bool>,
    #[serde(default, rename = "crypto-hash")]
    pub crypto_hash: Option<bool>,
    #[serde(default, rename = "default-rpc-path")]
    pub default_rpc_path: Option<bool>,
    #[serde(default, rename = "sql-isolation-level")]
    pub sql_isolation_level: Option<bool>,
    #[serde(default, rename = "tls-signature-scheme")]
    pub tls_signature_scheme: Option<bool>,
    #[serde(default, rename = "constant-kind")]
    pub constant_kind: Option<bool>,
    #[serde(default, rename = "time-date-month")]
    pub time_date_month: Option<bool>,
}

/// `linters.settings.errchkjson` / `linters-settings.errchkjson`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ErrchkjsonSettings {
    /// When true, report checked errors on safe encodings (`omit-safe: false`).
    /// golangci-lint default: false.
    #[serde(default, rename = "check-error-free-encoding")]
    pub check_error_free_encoding: bool,
    /// When true, report structs with no exported JSON fields.
    /// golangci-lint default: false.
    #[serde(default, rename = "report-no-exported")]
    pub report_no_exported: bool,
}

/// `linters.settings.errorlint` / `linters-settings.errorlint`.
///
/// Every field is an `Option<bool>` because an absent key is not `false`: it is
/// golangci-lint's own default, and for all four of these that default is
/// **true**. errorlint's analyzer ships `errorf` off; golangci-lint seeds
/// `ErrorLint{Errorf: true, ErrorfMulti: true, Asserts: true, Comparison: true}`
/// in `pkg/config/linters_settings.go` and forwards all four unconditionally,
/// so the analyzer's own default is never the one that runs.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ErrorlintSettings {
    #[serde(default)]
    pub errorf: Option<bool>,
    #[serde(default, rename = "errorf-multi")]
    pub errorf_multi: Option<bool>,
    #[serde(default)]
    pub asserts: Option<bool>,
    #[serde(default)]
    pub comparison: Option<bool>,
    /// golangci-lint turns each list into an analyzer option
    /// (`errorlint.WithAllowedErrors` / `WithAllowedWildcard`) that appends to
    /// upstream's built-in tables; an empty list passes no option at all.
    #[serde(default, rename = "allowed-errors")]
    pub allowed_errors: Vec<ErrorlintAllowPair>,
    #[serde(default, rename = "allowed-errors-wildcard")]
    pub allowed_errors_wildcard: Vec<ErrorlintAllowPair>,
}

/// One entry of `errorlint.allowed-errors` / `allowed-errors-wildcard`. A
/// missing key is `""` (mapstructure's zero value), which as a wildcard
/// prefix matches everything.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ErrorlintAllowPair {
    #[serde(default)]
    pub err: String,
    #[serde(default)]
    pub fun: String,
}

impl ErrorlintSettings {
    pub fn to_guff_errorlint(&self) -> guff_error::ErrorlintOptions {
        fn pairs(v: &[ErrorlintAllowPair]) -> Vec<(String, String)> {
            v.iter().map(|p| (p.err.clone(), p.fun.clone())).collect()
        }
        let d = guff_error::ErrorlintOptions::default();
        guff_error::ErrorlintOptions {
            comparison: self.comparison.unwrap_or(d.comparison),
            asserts: self.asserts.unwrap_or(d.asserts),
            errorf: self.errorf.unwrap_or(d.errorf),
            errorf_multi: self.errorf_multi.unwrap_or(d.errorf_multi),
            allowed_errors: pairs(&self.allowed_errors),
            allowed_wildcards: pairs(&self.allowed_errors_wildcard),
        }
    }
}

/// `linters.settings.wrapcheck` / `linters-settings.wrapcheck`.
///
/// `None` for `ignore-sigs` keeps upstream default ignore substrings.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct WrapcheckSettings {
    #[serde(default, rename = "ignore-sigs")]
    pub ignore_sigs: Option<Vec<String>>,
    #[serde(default, rename = "extra-ignore-sigs", deserialize_with = "string_or_seq")]
    pub extra_ignore_sigs: Vec<String>,
    #[serde(default, rename = "ignore-sig-regexps", deserialize_with = "string_or_seq")]
    pub ignore_sig_regexps: Vec<String>,
    #[serde(default, rename = "ignore-package-globs", deserialize_with = "string_or_seq")]
    pub ignore_package_globs: Vec<String>,
    #[serde(default, rename = "ignore-interface-regexps", deserialize_with = "string_or_seq")]
    pub ignore_interface_regexps: Vec<String>,
    #[serde(default, rename = "report-internal-errors")]
    pub report_internal_errors: bool,
}

/// `linters.settings.rowserrcheck` / `linters-settings.rowserrcheck`.
///
/// `database/sql` is always checked; `packages` lists additional import paths.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct RowserrcheckSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub packages: Vec<String>,
}

/// `linters.settings.bodyclose` / `linters-settings.bodyclose`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct BodycloseSettings {
    /// Also require a known consumption call on the response body.
    /// Default: false (golangci-lint parity).
    #[serde(default, rename = "check-consumption")]
    pub check_consumption: bool,
}

/// `linters.settings.ineffassign` / `linters-settings.ineffassign`.
///
/// golangci-lint passes `check-escaping-errors` to the analyzer's flag of the
/// same name (`pkg/golinters/ineffassign`). Default: false.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct IneffassignSettings {
    #[serde(default, rename = "check-escaping-errors")]
    pub check_escaping_errors: bool,
}

impl IneffassignSettings {
    pub fn to_guff_ineffassign(&self) -> guff_ineffassign::Options {
        guff_ineffassign::Options {
            check_escaping_errors: self.check_escaping_errors,
        }
    }
}

/// `linters.settings.makezero` / `linters-settings.makezero`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct MakezeroSettings {
    /// Upstream `-always`: report every non-empty slice initialization, not
    /// only those a later `append` reaches. Default: false.
    #[serde(default)]
    pub always: bool,
}

impl MakezeroSettings {
    pub fn to_guff_makezero(&self) -> guff_gostaticanalysis::MakezeroOptions {
        guff_gostaticanalysis::MakezeroOptions {
            always: self.always,
        }
    }
}

/// `linters.settings.nilnil` / `linters-settings.nilnil`.
///
/// golangci-lint copies the three keys into the analyzer's flags
/// (`pkg/golinters/nilnil`): `detect-opposite` always, `only-two` only when
/// set, `checked-types` only when non-empty. Absent keys keep the analyzer's
/// own defaults (`only-two: true`, every checked type).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct NilnilSettings {
    #[serde(default, rename = "only-two")]
    pub only_two: Option<bool>,
    #[serde(default, rename = "detect-opposite")]
    pub detect_opposite: bool,
    /// A scalar is split on `,` first (golangci-lint's decode hook
    /// `StringToSliceHookFunc(",")`), which only shows in the error text.
    #[serde(default, rename = "checked-types", deserialize_with = "string_or_seq")]
    pub checked_types: Vec<String>,
}

impl NilnilSettings {
    pub fn to_guff_nilnil(&self) -> guff_gostaticanalysis::NilnilOptions {
        let mut opts = guff_gostaticanalysis::NilnilOptions {
            detect_opposite: self.detect_opposite,
            ..Default::default()
        };
        if let Some(b) = self.only_two {
            opts.only_two = b;
        }
        if !self.checked_types.is_empty() {
            match guff_gostaticanalysis::NilnilCheckedTypes::parse(&self.checked_types) {
                Ok(Some(c)) => opts.checked_types = c,
                Ok(None) => {}
                Err(e) => {
                    // `configureAnalyzer` prints the value with `%q`.
                    let value = self
                        .checked_types
                        .iter()
                        .map(|s| guff_gostd::strconv::quote(s))
                        .collect::<Vec<_>>()
                        .join(" ");
                    opts.config_error = Some(format!(
                        "failed to configure analyzer nilnil: failed to set analyzer \
                         setting \"checked-types\" with value [{value}]: {e}"
                    ));
                }
            }
        }
        opts
    }
}

/// `linters.settings.protogetter` / `linters-settings.protogetter`.
///
/// golangci-lint copies all four keys into protogetter's `Config`
/// (`pkg/golinters/protogetter`). `skip-any-generated` is read so it is not a
/// silently unknown key, and still has no effect: protogetter's `NewAnalyzer`
/// resets it to `false` when it declares its flags (see the analyzer's doc).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ProtogetterSettings {
    /// A scalar is split on `,` (golangci-lint's `StringToSliceHookFunc(",")`).
    #[serde(default, rename = "skip-generated-by", deserialize_with = "string_or_seq")]
    pub skip_generated_by: Vec<String>,
    #[serde(default, rename = "skip-files", deserialize_with = "string_or_seq")]
    pub skip_files: Vec<String>,
    #[serde(default, rename = "skip-any-generated")]
    pub skip_any_generated: bool,
    #[serde(default, rename = "replace-first-arg-in-append")]
    pub replace_first_arg_in_append: bool,
}

impl ProtogetterSettings {
    pub fn to_guff_protogetter(&self) -> guff_style::ProtogetterOptions {
        guff_style::ProtogetterOptions {
            skip_generated_by: self.skip_generated_by.clone(),
            skip_files: self.skip_files.clone(),
            replace_first_arg_in_append: self.replace_first_arg_in_append,
        }
    }
}

/// `linters.settings.fatcontext` / `linters-settings.fatcontext`.
///
/// Three flags, one per reportable category. `check-struct-pointers` is the one
/// that is off by default, so the "potential nested context in struct pointer"
/// message is unreachable until someone asks for it.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct FatcontextSettings {
    #[serde(default, rename = "check-struct-pointers")]
    pub check_struct_pointers: bool,
    #[serde(default = "default_true", rename = "check-loops")]
    pub check_loops: bool,
    #[serde(default = "default_true", rename = "check-function-literals")]
    pub check_function_literals: bool,
}

impl Default for FatcontextSettings {
    fn default() -> Self {
        Self {
            check_struct_pointers: false,
            check_loops: true,
            check_function_literals: true,
        }
    }
}

/// `linters.settings.godot` / `linters-settings.godot`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GodotSettings {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub period: Option<bool>,
    #[serde(default)]
    pub capital: Option<bool>,
}

/// `linters.settings.godox` / `linters-settings.godox`.
///
/// Empty `keywords` → golangci defaults (`TODO` / `BUG` / `FIXME`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GodoxSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub keywords: Vec<String>,
}

/// `linters.settings.dupword` / `linters-settings.dupword`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct DupwordSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub keywords: Vec<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub ignore: Vec<String>,
    #[serde(default, rename = "comments-only")]
    pub comments_only: Option<bool>,
    #[serde(default, rename = "skip-raw-strings")]
    pub skip_raw_strings: Option<bool>,
}

/// `linters.settings.canonicalheader` (golangci-lint 2.14.0).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct CanonicalheaderSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub exclusions: Vec<String>,
    #[serde(default, rename = "use-default-exclusions")]
    pub use_default_exclusions: Option<bool>,
}

impl CanonicalheaderSettings {
    pub fn to_guff_canonicalheader(&self) -> guff_style::CanonicalheaderOptions {
        guff_style::CanonicalheaderOptions {
            exclusions: self.exclusions.clone(),
            use_default_exclusions: self.use_default_exclusions.unwrap_or(true),
        }
    }
}

/// `linters.settings.godoclint` / `linters-settings.godoclint`.
///
/// `default` is `basic` | `all` | `none` (golangci default: `basic`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GodoclintSettings {
    #[serde(default, rename = "default")]
    pub default_set: Option<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub enable: Vec<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub disable: Vec<String>,
    #[serde(default)]
    pub options: GodoclintRuleOptions,
}

/// `godoclint.options` — the three sub-tables golangci-lint forwards.
///
/// Every field is an `Option` because upstream's merge is `transferIfNotNil`
/// against godoc-lint's own `default.yaml`: an absent key is not "false", it is
/// "keep the upstream default", and for `require-doc.ignore-unexported` that
/// default is `true`.
///
/// The `*/include-tests` options are absent on purpose — golangci-lint
/// overwrites them with fixed values after reading the user's config, so
/// accepting them here would let a config appear to take effect when it cannot.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GodoclintRuleOptions {
    #[serde(default, rename = "max-len")]
    pub max_len: GodoclintMaxLenOptions,
    #[serde(default, rename = "require-doc")]
    pub require_doc: GodoclintRequireDocOptions,
    #[serde(default, rename = "start-with-name")]
    pub start_with_name: GodoclintStartWithNameOptions,
}

/// `godoclint.options.max-len`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GodoclintMaxLenOptions {
    #[serde(default)]
    pub length: Option<u32>,
}

/// `godoclint.options.require-doc`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GodoclintRequireDocOptions {
    #[serde(default, rename = "ignore-exported")]
    pub ignore_exported: Option<bool>,
    #[serde(default, rename = "ignore-unexported")]
    pub ignore_unexported: Option<bool>,
}

/// `godoclint.options.start-with-name`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GodoclintStartWithNameOptions {
    #[serde(default, rename = "include-unexported")]
    pub include_unexported: Option<bool>,
}

/// `linters.settings.modernize` / `linters-settings.modernize`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ModernizeSettings {
    /// Checker names to disable (golangci-lint compatible).
    #[serde(default, deserialize_with = "string_or_seq")]
    pub disable: Vec<String>,
}

/// `linters.settings.gocritic` / `linters-settings.gocritic`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GocriticSettings {
    #[serde(default, rename = "enable-all")]
    pub enable_all: bool,
    #[serde(default, rename = "disable-all")]
    pub disable_all: bool,
    #[serde(default, rename = "enabled-checks", deserialize_with = "string_or_seq")]
    pub enabled_checks: Vec<String>,
    #[serde(default, rename = "disabled-checks", deserialize_with = "string_or_seq")]
    pub disabled_checks: Vec<String>,
    #[serde(default, rename = "enabled-tags", deserialize_with = "string_or_seq")]
    pub enabled_tags: Vec<String>,
    #[serde(default, rename = "disabled-tags", deserialize_with = "string_or_seq")]
    pub disabled_tags: Vec<String>,
    /// Per-check parameters (`gocritic.settings.<check>.<param>`). Kept raw
    /// because each check declares its own param names and types.
    #[serde(default)]
    pub settings: Option<serde_yaml::Value>,
    /// `run.go`, pushed here by [`LinterSettings::apply_go_version`] like
    /// upstream's `Settings.Gocritic.Go` (`linterCtx.SetGoVersion`).
    #[serde(skip)]
    pub go: Option<String>,
}

/// One `forbidigo.forbid` entry (string or `{pattern,msg,pkg}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForbidigoForbidEntry {
    Pattern(String),
    Struct(ForbidigoPatternSettings),
}

/// Not a `[]string`, so one pattern is not split at its commas.
fn forbidigo_entries<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ForbidigoForbidEntry>, D::Error> {
    let list = crate::weak::any_list(deserializer)?;
    list.into_iter().map(crate::weak::from_value).collect::<Result<_, _>>().map_err(serde::de::Error::custom)
}

impl<'de> Deserialize<'de> for ForbidigoForbidEntry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match serde_yaml::Value::deserialize(deserializer)? {
            serde_yaml::Value::String(s) => Self::Pattern(s),
            other => Self::Struct(
                crate::weak::from_value(other).map_err(serde::de::Error::custom)?,
            ),
        })
    }
}

/// `linters.settings.forbidigo.forbid[]` struct form.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ForbidigoPatternSettings {
    #[serde(default, alias = "p")]
    pub pattern: String,
    #[serde(default, alias = "pkg")]
    pub pkg: String,
    #[serde(default)]
    pub msg: String,
}

/// `linters.settings.forbidigo` / `linters-settings.forbidigo`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct ForbidigoSettings {
    #[serde(default, deserialize_with = "forbidigo_entries")]
    pub forbid: Vec<ForbidigoForbidEntry>,
    /// When absent, golangci default is `true`.
    #[serde(default, rename = "exclude-godoc-examples")]
    pub exclude_godoc_examples: Option<bool>,
    #[serde(default, rename = "analyze-types")]
    pub analyze_types: bool,
}

/// `linters.settings.importas` / `linters-settings.importas`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ImportasSettings {
    #[serde(default)]
    pub alias: Vec<ImportasAliasSetting>,
    #[serde(default, rename = "no-unaliased")]
    pub no_unaliased: bool,
    #[serde(default, rename = "no-extra-aliases")]
    pub no_extra_aliases: bool,
}

/// One `importas.alias[]` entry (`pkg` + `alias`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ImportasAliasSetting {
    #[serde(default)]
    pub pkg: String,
    #[serde(default)]
    pub alias: String,
}

/// `linters.settings.gosmopolitan` / `linters-settings.gosmopolitan`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GosmopolitanSettings {
    #[serde(default, rename = "allow-time-local")]
    pub allow_time_local: bool,
    #[serde(default, rename = "escape-hatches", deserialize_with = "string_or_seq")]
    pub escape_hatches: Vec<String>,
    #[serde(default, rename = "watch-for-scripts", deserialize_with = "string_or_seq")]
    pub watch_for_scripts: Vec<String>,
}

impl GosmopolitanSettings {
    pub fn to_guff_gosmopolitan(&self) -> guff_style::GosmopolitanOptions {
        let defaults = guff_style::GosmopolitanOptions::default();
        guff_style::GosmopolitanOptions {
            allow_time_local: self.allow_time_local,
            escape_hatches: self.escape_hatches.clone(),
            watch_for_scripts: if self.watch_for_scripts.is_empty() {
                defaults.watch_for_scripts
            } else {
                self.watch_for_scripts.clone()
            },
        }
    }
}

/// `linters.settings.goheader` / `linters-settings.goheader`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GoheaderSettings {
    #[serde(default)]
    pub template: String,
    #[serde(default, rename = "template-path")]
    pub template_path: String,
    #[serde(default)]
    pub values: GoheaderValues,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GoheaderValues {
    #[serde(default, rename = "const")]
    pub const_values: std::collections::HashMap<String, String>,
    #[serde(default, rename = "regexp")]
    pub regexp_values: std::collections::HashMap<String, String>,
}

impl GoheaderSettings {
    pub fn to_guff_goheader(&self) -> guff_style::GoheaderOptions {
        guff_style::GoheaderOptions {
            template: self.template.clone(),
            template_path: self.template_path.clone(),
            const_values: self.values.const_values.clone(),
            regexp_values: self.values.regexp_values.clone(),
        }
    }
}

/// `linters.settings.asasalint` / `linters-settings.asasalint`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct AsasalintSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub exclude: Vec<String>,
    /// golangci default `true`. When false, only `exclude` patterns apply.
    #[serde(default = "default_true", rename = "use-builtin-exclusions")]
    pub use_builtin_exclusions: bool,
}

impl Default for AsasalintSettings {
    fn default() -> Self {
        Self {
            exclude: Vec::new(),
            use_builtin_exclusions: true,
        }
    }
}

/// `linters.settings.reassign` / `linters-settings.reassign`.
///
/// Empty `patterns` → upstream default `^(Err.*|EOF)$`.
/// Non-empty → joined as `^(p1|p2|…)$` (golangci-lint compat).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ReassignSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub patterns: Vec<String>,
}

/// `linters.settings.recvcheck` / `linters-settings.recvcheck`.
///
/// `disable-builtin` false (default) keeps Unmarshal*/GobDecode excludes.
/// `exclusions` format: `Struct.Method` or `*.Method`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct RecvcheckSettings {
    #[serde(default, rename = "disable-builtin")]
    pub disable_builtin: bool,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub exclusions: Vec<String>,
}

/// `linters.settings.interfacebloat` / `linters-settings.interfacebloat`.
///
/// `max` is the maximum number of methods allowed inside an interface
/// (upstream default 10).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct InterfacebloatSettings {
    #[serde(default = "default_interfacebloat_max")]
    pub max: usize,
}

fn default_interfacebloat_max() -> usize {
    10
}

impl Default for InterfacebloatSettings {
    fn default() -> Self {
        Self {
            max: default_interfacebloat_max(),
        }
    }
}

impl InterfacebloatSettings {
    pub fn to_guff_interfacebloat(&self) -> guff_style::InterfacebloatOptions {
        guff_style::InterfacebloatOptions { max: self.max }
    }
}

/// `linters.settings.embeddedstructfieldcheck` /
/// `linters-settings.embeddedstructfieldcheck`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct EmbeddedstructfieldcheckSettings {
    /// Require a blank line between embedded and regular fields (default true).
    #[serde(default = "default_true", rename = "empty-line")]
    pub empty_line: bool,
    /// Forbid embedding `sync.Mutex` / `sync.RWMutex` (default false).
    #[serde(default, rename = "forbid-mutex")]
    pub forbid_mutex: bool,
}

impl Default for EmbeddedstructfieldcheckSettings {
    fn default() -> Self {
        Self {
            empty_line: true,
            forbid_mutex: false,
        }
    }
}

impl EmbeddedstructfieldcheckSettings {
    pub fn to_guff_embeddedstructfieldcheck(
        &self,
    ) -> guff_style::EmbeddedstructfieldcheckOptions {
        guff_style::EmbeddedstructfieldcheckOptions {
            empty_line: self.empty_line,
            forbid_mutex: self.forbid_mutex,
        }
    }
}

/// `linters.settings.gochecksumtype` / `linters-settings.gochecksumtype`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct GochecksumtypeSettings {
    /// Presence of a non-panicking `default` satisfies exhaustiveness.
    /// Upstream / golangci default: true.
    #[serde(default = "default_true", rename = "default-signifies-exhaustive")]
    pub default_signifies_exhaustive: bool,
    /// Include shared interfaces in the exhaustiveness check.
    /// Upstream / golangci default: false.
    #[serde(default, rename = "include-shared-interfaces")]
    pub include_shared_interfaces: bool,
}

impl Default for GochecksumtypeSettings {
    fn default() -> Self {
        Self {
            default_signifies_exhaustive: true,
            include_shared_interfaces: false,
        }
    }
}

impl GochecksumtypeSettings {
    pub fn to_guff_gochecksumtype(&self) -> guff_style::GochecksumtypeOptions {
        guff_style::GochecksumtypeOptions {
            default_signifies_exhaustive: self.default_signifies_exhaustive,
            include_shared_interfaces: self.include_shared_interfaces,
        }
    }
}

/// `linters.settings.inamedparam` / `linters-settings.inamedparam`.
///
/// `skip-single-param` skips methods with exactly one parameter field
/// (upstream default false).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct InamedparamSettings {
    #[serde(default, rename = "skip-single-param")]
    pub skip_single_param: bool,
}

impl InamedparamSettings {
    pub fn to_guff_inamedparam(&self) -> guff_style::InamedparamOptions {
        guff_style::InamedparamOptions {
            skip_single_param: self.skip_single_param,
        }
    }
}

/// `linters.settings.nonamedreturns` / `linters-settings.nonamedreturns`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct NonamedreturnsSettings {
    /// Report named `error` returns even when used in defer (upstream default false).
    #[serde(default, rename = "report-error-in-defer")]
    pub report_error_in_defer: bool,
    /// Allow unused named returns; report only if referenced or used by naked return.
    #[serde(default, rename = "allow-unused-named-returns")]
    pub allow_unused_named_returns: bool,
}

impl NonamedreturnsSettings {
    pub fn to_guff_nonamedreturns(&self) -> guff_style::NonamedreturnsOptions {
        guff_style::NonamedreturnsOptions {
            report_error_in_defer: self.report_error_in_defer,
            allow_unused_named_returns: self.allow_unused_named_returns,
        }
    }
}

/// `linters.settings.funcorder` / `linters-settings.funcorder`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct FuncorderSettings {
    /// Check constructors are placed after the struct declaration (default true).
    #[serde(default = "default_true")]
    pub constructor: bool,
    /// Check exported methods precede unexported methods (default true).
    #[serde(default = "default_true", rename = "struct-method")]
    pub struct_method: bool,
    /// Check constructors / methods are sorted alphabetically (default false).
    #[serde(default)]
    pub alphabetical: bool,
    /// Check exported functions precede unexported functions (default false).
    #[serde(default)]
    pub function: bool,
}

impl Default for FuncorderSettings {
    fn default() -> Self {
        Self {
            constructor: true,
            struct_method: true,
            alphabetical: false,
            function: false,
        }
    }
}

impl FuncorderSettings {
    pub fn to_guff_funcorder(&self) -> guff_style::FuncorderOptions {
        guff_style::FuncorderOptions {
            constructor: self.constructor,
            struct_method: self.struct_method,
            alphabetical: self.alphabetical,
            function: self.function,
        }
    }
}

/// `linters.settings.varnamelen` / `linters-settings.varnamelen`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct VarnamelenSettings {
    #[serde(default = "default_varnamelen_max_distance", rename = "max-distance")]
    pub max_distance: usize,
    #[serde(
        default = "default_varnamelen_min_name_length",
        rename = "min-name-length"
    )]
    pub min_name_length: usize,
    #[serde(default, rename = "check-receiver")]
    pub check_receiver: bool,
    #[serde(default, rename = "check-return")]
    pub check_return: bool,
    #[serde(default, rename = "check-type-param")]
    pub check_type_param: bool,
    #[serde(default, rename = "ignore-type-assert-ok")]
    pub ignore_type_assert_ok: bool,
    #[serde(default, rename = "ignore-map-index-ok")]
    pub ignore_map_index_ok: bool,
    #[serde(default, rename = "ignore-chan-recv-ok")]
    pub ignore_chan_recv_ok: bool,
    #[serde(default, rename = "ignore-names", deserialize_with = "string_or_seq")]
    pub ignore_names: Vec<String>,
    #[serde(default, rename = "ignore-decls", deserialize_with = "string_or_seq")]
    pub ignore_decls: Vec<String>,
}

fn default_varnamelen_max_distance() -> usize {
    5
}

fn default_varnamelen_min_name_length() -> usize {
    3
}

impl Default for VarnamelenSettings {
    fn default() -> Self {
        Self {
            max_distance: default_varnamelen_max_distance(),
            min_name_length: default_varnamelen_min_name_length(),
            check_receiver: false,
            check_return: false,
            check_type_param: false,
            ignore_type_assert_ok: false,
            ignore_map_index_ok: false,
            ignore_chan_recv_ok: false,
            ignore_names: Vec::new(),
            ignore_decls: Vec::new(),
        }
    }
}

impl VarnamelenSettings {
    pub fn to_guff_varnamelen(&self) -> guff_style::VarnamelenOptions {
        guff_style::VarnamelenOptions {
            max_distance: if self.max_distance > 0 {
                self.max_distance
            } else {
                default_varnamelen_max_distance()
            },
            min_name_length: if self.min_name_length > 0 {
                self.min_name_length
            } else {
                default_varnamelen_min_name_length()
            },
            check_receiver: self.check_receiver,
            check_return: self.check_return,
            check_type_param: self.check_type_param,
            ignore_type_assert_ok: self.ignore_type_assert_ok,
            ignore_map_index_ok: self.ignore_map_index_ok,
            ignore_chan_recv_ok: self.ignore_chan_recv_ok,
            ignore_names: self.ignore_names.clone(),
            ignore_decls: self.ignore_decls.clone(),
        }
    }
}

/// `linters.settings.unparam` / `linters-settings.unparam`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct UnparamSettings {
    #[serde(default, rename = "check-exported")]
    pub check_exported: bool,
}

impl UnparamSettings {
    pub fn to_guff_unparam(&self) -> guff_style::UnparamOptions {
        guff_style::UnparamOptions {
            check_exported: self.check_exported,
        }
    }
}

/// `linters.settings.unqueryvet.sql-builders`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct UnqueryvetSqlBuildersSettings {
    #[serde(default = "default_true")]
    pub squirrel: bool,
    #[serde(default = "default_true")]
    pub gorm: bool,
    #[serde(default = "default_true")]
    pub sqlx: bool,
    #[serde(default = "default_true")]
    pub ent: bool,
    #[serde(default = "default_true")]
    pub pgx: bool,
    #[serde(default = "default_true")]
    pub bun: bool,
    #[serde(default = "default_true")]
    pub sqlboiler: bool,
    #[serde(default = "default_true")]
    pub jet: bool,
}

impl Default for UnqueryvetSqlBuildersSettings {
    fn default() -> Self {
        Self {
            squirrel: true,
            gorm: true,
            sqlx: true,
            ent: true,
            pgx: true,
            bun: true,
            sqlboiler: true,
            jet: true,
        }
    }
}

/// `linters.settings.unqueryvet` / `linters-settings.unqueryvet`.
///
/// N+1 / injection / tx-leak are DEFERRED.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct UnqueryvetSettings {
    #[serde(default = "default_true", rename = "check-aliased-wildcard")]
    pub check_aliased_wildcard: bool,
    #[serde(default = "default_true", rename = "check-subqueries")]
    pub check_subqueries: bool,
    #[serde(default = "default_true", rename = "check-string-concat")]
    pub check_string_concat: bool,
    #[serde(default = "default_true", rename = "check-format-strings")]
    pub check_format_strings: bool,
    #[serde(default = "default_true", rename = "check-sql-builders")]
    pub check_sql_builders: bool,
    #[serde(default, rename = "sql-builders")]
    pub sql_builders: UnqueryvetSqlBuildersSettings,
    /// Empty → upstream defaults (`COUNT(*)`, system catalogs, …).
    #[serde(default, rename = "allowed-patterns", deserialize_with = "string_or_seq")]
    pub allowed_patterns: Vec<String>,
    #[serde(default, rename = "ignored-functions", deserialize_with = "string_or_seq")]
    pub ignored_functions: Vec<String>,
}

impl Default for UnqueryvetSettings {
    fn default() -> Self {
        Self {
            check_aliased_wildcard: true,
            check_subqueries: true,
            check_string_concat: true,
            check_format_strings: true,
            check_sql_builders: true,
            sql_builders: UnqueryvetSqlBuildersSettings::default(),
            allowed_patterns: Vec::new(),
            ignored_functions: Vec::new(),
        }
    }
}

impl UnqueryvetSettings {
    pub fn to_guff_unqueryvet(&self) -> guff_style::UnqueryvetOptions {
        guff_style::UnqueryvetOptions {
            check_aliased_wildcard: self.check_aliased_wildcard,
            check_subqueries: self.check_subqueries,
            check_string_concat: self.check_string_concat,
            check_format_strings: self.check_format_strings,
            check_sql_builders: self.check_sql_builders,
            sql_builders: guff_style::UnqueryvetSqlBuilders {
                squirrel: self.sql_builders.squirrel,
                gorm: self.sql_builders.gorm,
                sqlx: self.sql_builders.sqlx,
                ent: self.sql_builders.ent,
                pgx: self.sql_builders.pgx,
                bun: self.sql_builders.bun,
                sqlboiler: self.sql_builders.sqlboiler,
                jet: self.sql_builders.jet,
            },
            allowed_patterns: self.allowed_patterns.clone(),
            ignored_functions: self.ignored_functions.clone(),
        }
    }
}

/// `linters.settings.promlinter` / `linters-settings.promlinter`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct PromlinterSettings {
    /// Report parse failures (DEFERRED; accepted for config compat).
    #[serde(default)]
    pub strict: bool,
    /// Disable named promlint checks (`Help`, `Counter`, `CamelCase`, …).
    #[serde(default, rename = "disabled-linters", deserialize_with = "string_or_seq")]
    pub disabled_linters: Vec<String>,
}

impl PromlinterSettings {
    pub fn to_guff_promlinter(&self) -> guff_style::PromlinterOptions {
        guff_style::PromlinterOptions {
            strict: self.strict,
            disabled_linters: self.disabled_linters.clone(),
        }
    }
}

/// `linters.settings.ginkgolinter` / `linters-settings.ginkgolinter`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GinkgolinterSettings {
    #[serde(default, rename = "suppress-len-assertion")]
    pub suppress_len_assertion: bool,
    #[serde(default, rename = "suppress-nil-assertion")]
    pub suppress_nil_assertion: bool,
    #[serde(default, rename = "suppress-err-assertion")]
    pub suppress_err_assertion: bool,
    #[serde(default, rename = "suppress-compare-assertion")]
    pub suppress_compare_assertion: bool,
    #[serde(default, rename = "suppress-async-assertion")]
    pub suppress_async_assertion: bool,
    #[serde(default, rename = "suppress-type-compare-assertion")]
    pub suppress_type_compare_assertion: bool,
    #[serde(default, rename = "forbid-focus-container")]
    pub forbid_focus_container: bool,
    #[serde(default, rename = "allow-havelen-zero")]
    pub allow_havelen_zero: bool,
    #[serde(default, rename = "force-expect-to")]
    pub force_expect_to: bool,
    #[serde(default, rename = "validate-async-intervals")]
    pub validate_async_intervals: bool,
    #[serde(default, rename = "forbid-spec-pollution")]
    pub forbid_spec_pollution: bool,
    #[serde(default, rename = "force-succeed")]
    pub force_succeed: bool,
    #[serde(default, rename = "force-assertion-description")]
    pub force_assertion_description: bool,
    #[serde(default, rename = "force-tonot")]
    pub force_tonot: bool,
}

impl GinkgolinterSettings {
    pub fn to_guff_ginkgolinter(&self) -> guff_style::GinkgolinterOptions {
        guff_style::GinkgolinterOptions {
            suppress_len_assertion: self.suppress_len_assertion,
            suppress_nil_assertion: self.suppress_nil_assertion,
            suppress_err_assertion: self.suppress_err_assertion,
            suppress_compare_assertion: self.suppress_compare_assertion,
            suppress_async_assertion: self.suppress_async_assertion,
            suppress_type_compare_assertion: self.suppress_type_compare_assertion,
            forbid_focus_container: self.forbid_focus_container,
            allow_havelen_zero: self.allow_havelen_zero,
            force_expect_to: self.force_expect_to,
            validate_async_intervals: self.validate_async_intervals,
            forbid_spec_pollution: self.forbid_spec_pollution,
            force_succeed: self.force_succeed,
            force_assertion_description: self.force_assertion_description,
            force_tonot: self.force_tonot,
        }
    }
}

/// `linters.settings.wsl_v5` / `linters-settings.wsl_v5`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct WslV5Settings {
    #[serde(default, rename = "allow-first-in-block")]
    pub allow_first_in_block: Option<bool>,
    #[serde(default, rename = "allow-whole-block")]
    pub allow_whole_block: Option<bool>,
    #[serde(default, rename = "branch-max-lines")]
    pub branch_max_lines: Option<usize>,
    #[serde(default, rename = "case-max-lines")]
    pub case_max_lines: Option<usize>,
    #[serde(default, rename = "cuddle-max-statements")]
    pub cuddle_max_statements: Option<usize>,
    /// Preset: `all` / `none` / `default` / empty.
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub enable: Vec<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub disable: Vec<String>,
}

impl WslV5Settings {
    pub fn to_guff_wsl_v5(&self) -> guff_style::WslV5Options {
        let defaults = guff_style::WslV5Options::default();
        let preset = self.default.as_deref().unwrap_or("");
        guff_style::WslV5Options {
            allow_first_in_block: self
                .allow_first_in_block
                .unwrap_or(defaults.allow_first_in_block),
            allow_whole_block: self
                .allow_whole_block
                .unwrap_or(defaults.allow_whole_block),
            branch_max_lines: self.branch_max_lines.unwrap_or(defaults.branch_max_lines),
            case_max_lines: self.case_max_lines.unwrap_or(defaults.case_max_lines),
            cuddle_max_statements: self
                .cuddle_max_statements
                .unwrap_or(defaults.cuddle_max_statements),
            checks: guff_style::WslV5Options::resolve_checks(
                preset,
                &self.enable,
                &self.disable,
            ),
        }
    }
}

/// `linters.settings.paralleltest` / `linters-settings.paralleltest`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ParalleltestSettings {
    #[serde(default, rename = "ignore-missing")]
    pub ignore_missing: bool,
    #[serde(default, rename = "ignore-missing-subtests")]
    pub ignore_missing_subtests: bool,
    #[serde(default, rename = "check-cleanup")]
    pub check_cleanup: bool,
    /// `run.go`, pushed here by [`LinterSettings::apply_go_version`]
    /// (`ParallelTestSettings.Go`, `mapstructure:"-"`).
    #[serde(skip)]
    pub go: Option<String>,
}

impl ParalleltestSettings {
    pub fn to_guff_paralleltest(&self) -> guff_style::ParalleltestOptions {
        guff_style::ParalleltestOptions {
            ignore_missing: self.ignore_missing,
            ignore_missing_subtests: self.ignore_missing_subtests,
            check_cleanup: self.check_cleanup,
            // `paralleltest.go`: `if config.IsGoGreaterThanOrEqual(settings.Go,
            // "1.22") { cfg["ignoreloopVar"] = true }`.
            ignore_loop_var: self.go.as_deref().is_some_and(|go| go_at_least(go, 1, 22)),
        }
    }
}

/// `linters.settings.testpackage` / `linters-settings.testpackage`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct TestpackageSettings {
    /// Regexp matched against the test file path; matches are skipped.
    #[serde(default = "default_testpackage_skip_regexp", rename = "skip-regexp")]
    pub skip_regexp: String,
    /// Package names that may appear in `*_test.go` without a `_test` suffix.
    #[serde(default = "default_testpackage_allow_packages", rename = "allow-packages", deserialize_with = "string_or_seq")]
    pub allow_packages: Vec<String>,
}

fn default_testpackage_skip_regexp() -> String {
    r"(export|internal)_test\.go".into()
}

fn default_testpackage_allow_packages() -> Vec<String> {
    vec!["main".into()]
}

impl Default for TestpackageSettings {
    fn default() -> Self {
        Self {
            skip_regexp: default_testpackage_skip_regexp(),
            allow_packages: default_testpackage_allow_packages(),
        }
    }
}

impl TestpackageSettings {
    pub fn to_guff_testpackage(&self) -> guff_style::TestpackageOptions {
        guff_style::TestpackageOptions {
            skip_regexp: self.skip_regexp.clone(),
            allow_packages: self.allow_packages.clone(),
        }
    }
}

/// `linters.settings.tagliatelle` / `linters-settings.tagliatelle`.
///
/// User `case.rules` are merged onto golangci defaults
/// (`json`/`yaml` → `camel`, `header` → `header`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TagliatelleSettings {
    #[serde(default)]
    pub case: TagliatelleCaseSettings,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TagliatelleCaseSettings {
    #[serde(default)]
    pub rules: std::collections::HashMap<String, String>,
    #[serde(default, rename = "extended-rules")]
    pub extended_rules: std::collections::HashMap<String, TagliatelleExtendedRuleSettings>,
    #[serde(default, rename = "use-field-name")]
    pub use_field_name: bool,
    #[serde(default, rename = "ignored-fields", deserialize_with = "string_or_seq")]
    pub ignored_fields: Vec<String>,
    // DEFERRED: overrides (package radix tree).
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct TagliatelleExtendedRuleSettings {
    #[serde(default, rename = "case")]
    pub case_name: String,
    // DEFERRED: extra-initialisms / initialism-overrides.
}

impl TagliatelleSettings {
    pub fn to_guff_tagliatelle(&self) -> guff_style::TagliatelleOptions {
        let mut extended = std::collections::HashMap::new();
        for (k, v) in &self.case.extended_rules {
            if !v.case_name.is_empty() {
                extended.insert(k.clone(), v.case_name.clone());
            }
        }
        guff_style::TagliatelleOptions {
            rules: self.case.rules.clone(),
            extended_rules: extended,
            use_field_name: self.case.use_field_name,
            ignored_fields: self.case.ignored_fields.clone(),
            ignore: false,
        }
    }
}

/// `linters.settings.decorder` / `linters-settings.decorder`.
///
/// Golangci-lint defaults disable the three check families.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct DecorderSettings {
    #[serde(default = "default_dec_order", rename = "dec-order", deserialize_with = "string_or_seq")]
    pub dec_order: Vec<String>,
    #[serde(default, rename = "ignore-underscore-vars")]
    pub ignore_underscore_vars: bool,
    #[serde(default = "default_true", rename = "disable-dec-num-check")]
    pub disable_dec_num_check: bool,
    #[serde(default, rename = "disable-type-dec-num-check")]
    pub disable_type_dec_num_check: bool,
    #[serde(default, rename = "disable-const-dec-num-check")]
    pub disable_const_dec_num_check: bool,
    #[serde(default, rename = "disable-var-dec-num-check")]
    pub disable_var_dec_num_check: bool,
    #[serde(default = "default_true", rename = "disable-dec-order-check")]
    pub disable_dec_order_check: bool,
    #[serde(default = "default_true", rename = "disable-init-func-first-check")]
    pub disable_init_func_first_check: bool,
}

fn default_dec_order() -> Vec<String> {
    vec![
        "type".into(),
        "const".into(),
        "var".into(),
        "func".into(),
    ]
}

impl Default for DecorderSettings {
    fn default() -> Self {
        Self {
            dec_order: default_dec_order(),
            ignore_underscore_vars: false,
            disable_dec_num_check: true,
            disable_type_dec_num_check: false,
            disable_const_dec_num_check: false,
            disable_var_dec_num_check: false,
            disable_dec_order_check: true,
            disable_init_func_first_check: true,
        }
    }
}

impl DecorderSettings {
    pub fn to_guff_decorder(&self) -> guff_style::DecorderOptions {
        guff_style::DecorderOptions {
            dec_order: if self.dec_order.is_empty() {
                default_dec_order()
            } else {
                self.dec_order.clone()
            },
            ignore_underscore_vars: self.ignore_underscore_vars,
            disable_dec_num_check: self.disable_dec_num_check,
            disable_type_dec_num_check: self.disable_type_dec_num_check,
            disable_const_dec_num_check: self.disable_const_dec_num_check,
            disable_var_dec_num_check: self.disable_var_dec_num_check,
            disable_dec_order_check: self.disable_dec_order_check,
            disable_init_func_first_check: self.disable_init_func_first_check,
        }
    }
}

/// `linters.settings.iotamixing` / `linters-settings.iotamixing`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct IotamixingSettings {
    /// Report each valued const instead of the whole block (default false).
    #[serde(default, rename = "report-individual")]
    pub report_individual: bool,
}

impl IotamixingSettings {
    pub fn to_guff_iotamixing(&self) -> guff_style::IotamixingOptions {
        guff_style::IotamixingOptions {
            report_individual: self.report_individual,
        }
    }
}

/// `linters.settings.grouper` / `linters-settings.grouper`.
///
/// All flags default to false (golangci / upstream).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GrouperSettings {
    #[serde(default, rename = "const-require-single-const")]
    pub const_require_single_const: bool,
    #[serde(default, rename = "const-require-grouping")]
    pub const_require_grouping: bool,
    #[serde(default, rename = "import-require-single-import")]
    pub import_require_single_import: bool,
    #[serde(default, rename = "import-require-grouping")]
    pub import_require_grouping: bool,
    #[serde(default, rename = "type-require-single-type")]
    pub type_require_single_type: bool,
    #[serde(default, rename = "type-require-grouping")]
    pub type_require_grouping: bool,
    #[serde(default, rename = "var-require-single-var")]
    pub var_require_single_var: bool,
    #[serde(default, rename = "var-require-grouping")]
    pub var_require_grouping: bool,
}

impl GrouperSettings {
    pub fn to_guff_grouper(&self) -> guff_style::GrouperOptions {
        guff_style::GrouperOptions {
            const_require_single_const: self.const_require_single_const,
            const_require_grouping: self.const_require_grouping,
            import_require_single_import: self.import_require_single_import,
            import_require_grouping: self.import_require_grouping,
            type_require_single_type: self.type_require_single_type,
            type_require_grouping: self.type_require_grouping,
            var_require_single_var: self.var_require_single_var,
            var_require_grouping: self.var_require_grouping,
        }
    }
}

/// `linters.settings.ireturn` / `linters-settings.ireturn`.
///
/// Default (both empty): allow `anon` / `error` / `empty` / `stdlib`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct IreturnSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub allow: Vec<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub reject: Vec<String>,
}

impl IreturnSettings {
    pub fn to_guff_ireturn(&self) -> guff_style::IreturnOptions {
        guff_style::IreturnOptions {
            allow: self.allow.clone(),
            reject: self.reject.clone(),
        }
    }
}

/// `linters.settings.gosec` / `linters-settings.gosec`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct GosecSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub includes: Vec<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub excludes: Vec<String>,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub confidence: String,
    /// Per-rule `config` map. `G101` / `G111` / `G117` sub-maps, the `G301` /
    /// `G302` / `G306` scalars, the `G104` call list and the `global` options
    /// are interpreted.
    #[serde(default)]
    pub config: Option<serde_yaml::Value>,
    /// What golangci-lint puts in `GOSECGOVERSION`: `run.go`, or when that is
    /// unset, [`crate::cli::detect_run_go`]. Not a config key — the loader
    /// writes the environment variable. G601 reads it.
    #[serde(skip)]
    pub go: Option<String>,
    // DEFERRED: concurrency.
}

/// What viper v1.12.0's `AllSettings` makes of a mapping — the form in which
/// golangci-lint's own decoder sees every setting.
///
/// Keys are lower-cased, and `.` in a key is a path separator: `G104.fmt: [F]`
/// is `G104: {fmt: [F]}`, and both spellings can be mixed. Each value is then
/// looked up by its whole path, so when two entries name the same path the one
/// with the longest dotted key wins, unless it is null. A null or `{}` that no
/// other entry backs disappears.
///
/// Upstream walks Go maps, so two shapes come out differently from run to run
/// there: a path that is both a value and the parent of another
/// (`G104.fmt: [F]` beside `G104.fmt.x: [G]`), and keys that differ only in
/// case when none of them is lower-case. Here the parent and the last one win.
pub(crate) fn viper_settings(map: &serde_yaml::Mapping) -> serde_yaml::Mapping {
    viper_settings_with_flags(map, &[])
}

/// [`viper_settings`] of a viper with a flag bound to each key of `bound`. Such
/// a key is always looked up, so a `{}` under it does not disappear, and a
/// mapping under it is one value.
pub(crate) fn viper_settings_with_flags(
    map: &serde_yaml::Mapping,
    bound: &[&str],
) -> serde_yaml::Mapping {
    let source = viper_lower_keys(map);
    let mut keys: std::collections::BTreeSet<String> = bound.iter().map(|k| k.to_string()).collect();
    viper_leaf_keys(&source, "", bound, &mut keys);
    let mut out = serde_yaml::Mapping::new();
    for key in &keys {
        let path: Vec<&str> = key.split('.').collect();
        if let Some(value) = viper_get(&source, &path) {
            viper_set(&mut out, &path, value.clone());
        }
    }
    out
}

/// `insensitiviseMap`: a key that had to be lower-cased replaces one that was
/// lower-case already. Mappings inside a list are left alone.
fn viper_lower_keys(map: &serde_yaml::Mapping) -> serde_yaml::Mapping {
    let mut out = serde_yaml::Mapping::new();
    for (key, value) in map {
        // `cast.ToStringMap`, which unlike the decoder spells a bool out.
        let key = match key {
            serde_yaml::Value::Bool(b) => b.to_string(),
            other => match crate::weak::from_value::<String>(other.clone()) {
                Ok(key) => key,
                Err(_) => continue,
            },
        };
        let lower = key.to_lowercase();
        if lower == key && out.contains_key(key.as_str()) {
            continue;
        }
        let value = match value {
            serde_yaml::Value::Mapping(m) => serde_yaml::Value::Mapping(viper_lower_keys(m)),
            other => other.clone(),
        };
        out.insert(serde_yaml::Value::String(lower), value);
    }
    out
}

/// `flattenAndMergeMap`: the dotted path of everything that is not a mapping,
/// except below a key of `bound`.
fn viper_leaf_keys(
    map: &serde_yaml::Mapping,
    prefix: &str,
    bound: &[&str],
    out: &mut std::collections::BTreeSet<String>,
) {
    for (key, value) in map {
        let Some(key) = key.as_str() else {
            continue;
        };
        let full = format!("{prefix}{key}");
        match value {
            serde_yaml::Value::Mapping(_) if bound.contains(&full.as_str()) => {}
            serde_yaml::Value::Mapping(m) => viper_leaf_keys(m, &format!("{full}."), bound, out),
            _ => {
                out.insert(full);
            }
        }
    }
}

/// `searchIndexableWithPathPrefixes`: the longest key first, backing out of one
/// that leads nowhere. Upstream also indexes lists by number, which no gosec
/// option name is.
fn viper_get<'a>(map: &'a serde_yaml::Mapping, path: &[&str]) -> Option<&'a serde_yaml::Value> {
    (1..=path.len()).rev().find_map(|n| {
        let next = map.get(path[..n].join(".").as_str())?;
        if n == path.len() {
            return (!next.is_null()).then_some(next);
        }
        viper_get(next.as_mapping()?, &path[n..])
    })
}

/// `deepSearch` and the store: a parent that is not a mapping becomes one.
fn viper_set(map: &mut serde_yaml::Mapping, path: &[&str], value: serde_yaml::Value) {
    let Some((first, rest)) = path.split_first() else {
        return;
    };
    let key = serde_yaml::Value::String((*first).to_string());
    if rest.is_empty() {
        map.insert(key, value);
        return;
    }
    let slot = map.entry(key).or_insert(serde_yaml::Value::Null);
    if !slot.is_mapping() {
        *slot = serde_yaml::Value::Mapping(serde_yaml::Mapping::new());
    }
    if let Some(next) = slot.as_mapping_mut() {
        viper_set(next, rest, value);
    }
}

/// `config.<rule>.<key>`, both lower-case as [`viper_settings`] leaves them.
/// (`toGosecConfig` upper-cases the rule again, so `g306:` and `G306:` are one
/// key upstream too.)
fn gosec_config_key<'a>(
    config: &'a serde_yaml::Mapping,
    rule: &str,
    key: &str,
) -> Option<&'a serde_yaml::Value> {
    config.get(rule)?.get(key)
}

/// The numeric options are **strings** to gosec: it type-asserts `.(string)`
/// before `strconv`, so an unquoted `entropy_threshold: 60` is ignored, and so
/// is a string `strconv` rejects (a leading blank is enough).
///
/// What this cannot see is a number only YAML 1.1 knows: a bare `0644` or `1_0`
/// is an integer to yaml.v3 and a string to serde_yaml. See
/// `gosec_file_perm_config_matches_upstream`.
fn gosec_config_str<'a>(
    config: &'a serde_yaml::Mapping,
    rule: &str,
    key: &str,
) -> Option<&'a str> {
    gosec_config_key(config, rule, key)?.as_str()
}

/// `strconv.ParseFloat(s, 64)`.
fn gosec_config_f64(config: &serde_yaml::Mapping, rule: &str, key: &str) -> Option<f64> {
    guff_gostd::strconv::parse_float(gosec_config_str(config, rule, key)?).ok()
}

/// `strconv.Atoi`, for the two lengths. A negative `min_entropy_length` is no
/// minimum at all; a negative `truncate` makes gosec slice out of range.
fn gosec_config_len(config: &serde_yaml::Mapping, rule: &str, key: &str) -> Option<usize> {
    let n = guff_gostd::strconv::parse_int(gosec_config_str(config, rule, key)?, 10, 64).ok()?;
    Some(usize::try_from(n).unwrap_or(0))
}

/// `rules.getConfiguredMode`: the file-permission threshold for one rule.
///
/// Upstream takes **only** an `int64` or a `string`, and the string goes
/// through `strconv.ParseInt(value, 0, 64)` — base 0, so a leading `0` means
/// octal and a bare `644` is decimal 644 (which prints as `01204`). Anything
/// else, and any string `ParseInt` rejects, leaves the default in place.
///
/// The `int64` arm is unreachable from a config file: golangci decodes YAML
/// scalars into `int`, which the type switch does not match. Measured —
/// `G306: 0644` unquoted changes nothing upstream, so guff must ignore it too.
/// Being "more forgiving" here would invent a divergence rather than remove
/// one.
fn gosec_mode(config: &serde_yaml::Mapping, rule: &str, default: i64) -> i64 {
    config
        .get(rule)
        .and_then(|v| parse_go_int_base0(v.as_str()?))
        .unwrap_or(default)
}

/// `strconv.ParseInt(s, 0, 64)`: base from the prefix, `_` separators allowed.
fn parse_go_int_base0(s: &str) -> Option<i64> {
    guff_gostd::strconv::parse_int(s, 0, 64).ok()
}

impl GosecSettings {
    pub fn to_guff_gosec(&self) -> guff_style::GosecOptions {
        let config = self
            .config
            .as_ref()
            .and_then(|c| c.as_mapping())
            .map(viper_settings)
            .unwrap_or_default();
        let mut g101 = guff_style::G101Options::default();
        if let Some(p) = gosec_config_str(&config, "g101", "pattern") {
            g101.pattern = p.to_string();
        }
        if let Some(b) =
            gosec_config_key(&config, "g101", "ignore_entropy").and_then(|v| v.as_bool())
        {
            g101.ignore_entropy = b;
        }
        if let Some(n) = gosec_config_f64(&config, "g101", "entropy_threshold") {
            g101.entropy_threshold = n;
        }
        if let Some(n) = gosec_config_f64(&config, "g101", "per_char_threshold") {
            g101.per_char_threshold = n;
        }
        if let Some(n) = gosec_config_len(&config, "g101", "truncate") {
            g101.truncate = n;
        }
        if let Some(n) = gosec_config_len(&config, "g101", "min_entropy_length") {
            g101.min_entropy_length = n;
        }
        let mut g111 = guff_style::G111Options::default();
        if let Some(p) = gosec_config_str(&config, "g111", "pattern") {
            g111.pattern = p.to_string();
        }
        let mut g117 = guff_style::G117Options::default();
        if let Some(p) = gosec_config_str(&config, "g117", "pattern").filter(|p| !p.is_empty()) {
            g117.pattern = p.to_string();
        }
        let mut file_perms = guff_style::FilePermOptions::default();
        file_perms.g301 = gosec_mode(&config, "g301", file_perms.g301);
        file_perms.g302 = gosec_mode(&config, "g302", file_perms.g302);
        file_perms.g306 = gosec_mode(&config, "g306", file_perms.g306);
        guff_style::GosecOptions {
            includes: self.includes.clone(),
            excludes: self.excludes.clone(),
            severity: self.severity.clone(),
            confidence: self.confidence.clone(),
            g101,
            g104: gosec_g104(&config),
            g111,
            g117,
            file_perms,
            go: self.go.clone(),
            nosec: gosec_globals(&config),
        }
    }
}

/// `NewNoErrorCheck`'s configured call list, and `config.global.audit`.
///
/// A type selector such as `bytes.Buffer` arrives as a nested map (see
/// [`viper_settings`]) and gosec skips it: only package names and identifiers
/// can be configured. A value that is not a list is skipped too, and so is a
/// list element that is not a string.
fn gosec_g104(config: &serde_yaml::Mapping) -> guff_style::G104Options {
    let mut out = guff_style::G104Options::default();
    for (k, v) in config
        .get("g104")
        .and_then(|v| v.as_mapping())
        .into_iter()
        .flatten()
    {
        let (Some(selector), Some(funcs)) = (k.as_str(), v.as_sequence()) else {
            continue;
        };
        let funcs = funcs.iter().filter_map(|f| f.as_str().map(str::to_string));
        out.allow.push((selector.to_string(), funcs.collect()));
    }
    out.audit = gosec_global_values(config)
        .iter()
        .any(|(k, v)| *k == "audit" && gosec_global_enabled(&v.1));
    out
}

/// `IsGlobalEnabled`.
fn gosec_global_enabled(value: &str) -> bool {
    value == "true" || value == "enabled"
}

/// `convertGosecGlobals`: `config.global`, each value beside what
/// `fmt.Sprintf("%v")` renders it as.
fn gosec_global_values(config: &serde_yaml::Mapping) -> Vec<(&str, (&serde_yaml::Value, String))> {
    config
        .get("global")
        .and_then(|v| v.as_mapping())
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| {
            let value = match v {
                serde_yaml::Value::Bool(b) => b.to_string(),
                serde_yaml::Value::Number(n) => crate::config_types::go_number(n),
                serde_yaml::Value::String(s) => s.clone(),
                _ => return None,
            };
            Some((k.as_str()?, (v, value)))
        })
        .collect()
}

/// The `config.global` options about `#nosec`, with `nosec: false` dropped as
/// golangci-lint drops it.
fn gosec_globals(config: &serde_yaml::Mapping) -> guff_style::GosecNosecOptions {
    let mut out = guff_style::GosecNosecOptions::default();
    for (k, (v, value)) in gosec_global_values(config) {
        let enabled = gosec_global_enabled(&value);
        match k {
            "nosec" if v.as_bool() == Some(false) => {}
            "nosec" => out.nosec = Some(value),
            "#nosec" => out.alternative = Some(value),
            "show-ignored" => out.show_ignored = enabled,
            "nosec-require-rules" => out.require_rules = enabled,
            "nosec-require-justification" => out.require_justification = enabled,
            _ => {}
        }
    }
    out
}

/// `linters.settings.nolintlint` / `linters-settings.nolintlint`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct NolintlintSettings {
    /// When true, do not report unused `//nolint` directives (golangci default: false).
    #[serde(default, rename = "allow-unused")]
    pub allow_unused: bool,
    /// Require `//nolint:linter // why` rather than a bare directive.
    #[serde(default, rename = "require-explanation")]
    pub require_explanation: bool,
    /// Require the directive to name the linters it silences.
    #[serde(default, rename = "require-specific")]
    pub require_specific: bool,
    /// Linters exempt from `require-explanation`.
    #[serde(default, rename = "allow-no-explanation", deserialize_with = "string_or_seq")]
    pub allow_no_explanation: Vec<String>,
}

impl NolintlintSettings {
    /// The shape the nolint filter needs.
    pub fn to_style(&self) -> crate::nolintlint::NolintlintStyle {
        crate::nolintlint::NolintlintStyle {
            require_explanation: self.require_explanation,
            require_specific: self.require_specific,
            allow_no_explanation: self.allow_no_explanation.clone(),
            report_unused: !self.allow_unused,
        }
    }
}

/// One of `thelper.{test,fuzz,benchmark,tb}` option groups.
///
/// `None` fields keep upstream defaults (all checks enabled).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ThelperKindSettings {
    #[serde(default)]
    pub first: Option<bool>,
    #[serde(default)]
    pub name: Option<bool>,
    #[serde(default)]
    pub begin: Option<bool>,
}

/// `linters.settings.thelper` / `linters-settings.thelper`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ThelperSettings {
    #[serde(default)]
    pub test: ThelperKindSettings,
    #[serde(default)]
    pub fuzz: ThelperKindSettings,
    #[serde(default)]
    pub benchmark: ThelperKindSettings,
    #[serde(default)]
    pub tb: ThelperKindSettings,
}

/// Nested `linters.settings.iface.settings.unused` / `.unusedmethod`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct IfaceExcludeSettings {
    /// Package paths to skip (the analyzer's `exclude` flag). golangci's
    /// `valueToString` joins a list with commas and passes a string through;
    /// the analyzer splits on commas either way.
    #[serde(default, deserialize_with = "string_or_seq")]
    pub exclude: Vec<String>,
}

impl IfaceExcludeSettings {
    fn flag(&self) -> String {
        self.exclude.join(",")
    }
}

/// Nested `linters.settings.iface.settings`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct IfaceNestedSettings {
    #[serde(default)]
    pub unused: IfaceExcludeSettings,
    /// Since golangci-lint 2.14.0 (iface v1.5.1).
    #[serde(default)]
    pub unusedmethod: IfaceExcludeSettings,
}

/// `linters.settings.iface` / `linters-settings.iface`.
///
/// Empty `enable` → golangci default (`identical` only).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct IfaceSettings {
    #[serde(default, deserialize_with = "string_or_seq")]
    pub enable: Vec<String>,
    #[serde(default)]
    pub settings: IfaceNestedSettings,
}

/// `linters.settings.bidichk` / `linters-settings.bidichk`.
///
/// Each bool enables checking for that rune. When all are false (golangci
/// default), all nine dangerous runes are checked — matching upstream
/// `disallowed-runes` empty-string behavior.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct BidichkSettings {
    #[serde(default, rename = "left-to-right-embedding")]
    pub left_to_right_embedding: bool,
    #[serde(default, rename = "right-to-left-embedding")]
    pub right_to_left_embedding: bool,
    #[serde(default, rename = "pop-directional-formatting")]
    pub pop_directional_formatting: bool,
    #[serde(default, rename = "left-to-right-override")]
    pub left_to_right_override: bool,
    #[serde(default, rename = "right-to-left-override")]
    pub right_to_left_override: bool,
    #[serde(default, rename = "left-to-right-isolate")]
    pub left_to_right_isolate: bool,
    #[serde(default, rename = "right-to-left-isolate")]
    pub right_to_left_isolate: bool,
    #[serde(default, rename = "first-strong-isolate")]
    pub first_strong_isolate: bool,
    #[serde(default, rename = "pop-directional-isolate")]
    pub pop_directional_isolate: bool,
}

/// `linters.settings.depguard` / `linters-settings.depguard`.
///
/// Empty `rules` → analyzer default (`Main` / `$gostd` only).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct DepguardSettings {
    #[serde(default, deserialize_with = "depguard_rules")]
    pub rules: std::collections::BTreeMap<String, DepguardRuleSetting>,
}

/// `rules` as golangci reads it through viper: map keys are lowercased (a
/// rule `MyRule` reports as list `myrule`, and sorts as such), and a rule
/// whose value is null or an empty mapping is dropped — viper forgets empty
/// maps — instead of failing with "must have an Allow and/or Deny package
/// list". A rule with any key, even `files: []`, stays. Measured with
/// golangci-lint 2.16.0.
fn depguard_rules<'de, D>(
    deserializer: D,
) -> Result<std::collections::BTreeMap<String, DepguardRuleSetting>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;
    let raw: Option<std::collections::BTreeMap<String, serde_yaml::Value>> =
        Option::deserialize(deserializer)?;
    let mut out = std::collections::BTreeMap::new();
    for (name, value) in raw.unwrap_or_default() {
        let empty = match &value {
            serde_yaml::Value::Null => true,
            serde_yaml::Value::Mapping(m) => m.is_empty(),
            _ => false,
        };
        if empty {
            continue;
        }
        let rule: DepguardRuleSetting = crate::weak::from_value(value).map_err(D::Error::custom)?;
        out.insert(name.to_lowercase(), rule);
    }
    Ok(out)
}

/// One depguard rule entry (YAML value under `rules.<name>`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct DepguardRuleSetting {
    #[serde(default, rename = "list-mode")]
    pub list_mode: Option<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub files: Vec<String>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub allow: Vec<String>,
    #[serde(default)]
    pub deny: Vec<DepguardDenySetting>,
}

/// One `deny` entry (`pkg` + optional `desc`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct DepguardDenySetting {
    #[serde(default)]
    pub pkg: String,
    #[serde(default)]
    pub desc: String,
}

/// `linters.settings.gomoddirectives` / `linters-settings.gomoddirectives`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct GomoddirectivesSettings {
    #[serde(default, rename = "replace-allow-all")]
    pub replace_allow_all: bool,
    #[serde(default, rename = "replace-local")]
    pub replace_local: bool,
    #[serde(default, rename = "replace-allow-list", deserialize_with = "string_or_seq")]
    pub replace_allow_list: Vec<String>,
    #[serde(default, rename = "retract-allow-no-explanation")]
    pub retract_allow_no_explanation: bool,
    #[serde(default, rename = "exclude-forbidden")]
    pub exclude_forbidden: bool,
    #[serde(default, rename = "toolchain-forbidden")]
    pub toolchain_forbidden: bool,
    #[serde(default, rename = "tool-forbidden")]
    pub tool_forbidden: bool,
    #[serde(default, rename = "go-debug-forbidden")]
    pub go_debug_forbidden: bool,
    #[serde(default, rename = "ignore-forbidden")]
    pub ignore_forbidden: bool,
    #[serde(default, rename = "toolchain-pattern")]
    pub toolchain_pattern: String,
    #[serde(default, rename = "go-version-pattern")]
    pub go_version_pattern: String,
    #[serde(default, rename = "check-module-path")]
    pub check_module_path: bool,
}

/// `config.GoModGuardSettings`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct GomodguardSettings {
    allowed: GomodguardAllowed,
    blocked: GomodguardBlocked,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GomodguardAllowed {
    modules: Vec<String>,
    domains: Vec<String>,
}

/// The lists are of maps from the module to the rest of the entry.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct GomodguardBlocked {
    modules: Vec<serde_yaml::Mapping>,
    versions: Vec<serde_yaml::Mapping>,
    local_replace_directives: bool,
}

/// `config.GoModGuardModule` and `config.GoModGuardVersion`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct GomodguardEntry {
    recommendations: Vec<String>,
    reason: String,
    version: String,
}

/// `config.GoModGuardv2Settings`.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct GomodguardV2Settings {
    allowed: Vec<GomodguardV2Entry>,
    blocked: Vec<GomodguardV2Entry>,
    local_replace_directives: bool,
}

/// `config.GoModGuardv2Base` and `config.GoModGuardv2Blocked`.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct GomodguardV2Entry {
    module: String,
    version: String,
    match_type: String,
    recommendations: Vec<String>,
    reason: String,
}

impl From<GomodguardSettings> for guff_import::GomodguardOptions {
    fn from(s: GomodguardSettings) -> Self {
        // Of an entry with several modules upstream takes one, at random.
        let entries = |list: Vec<serde_yaml::Mapping>| {
            list.into_iter().filter_map(|entry| entry.into_iter().next()).filter_map(|(module, body)| {
                let module = crate::weak::from_value::<String>(module).ok()?;
                let entry = if body.is_null() { Ok(GomodguardEntry::default()) } else { crate::weak::from_value(body) };
                match entry {
                    Ok(entry) => Some((module, entry)),
                    Err(e) => {
                        eprintln!("guff: ignoring the gomodguard entry for {module} ({e})");
                        None
                    }
                }
            })
        };
        Self {
            allowed_modules: s.allowed.modules,
            allowed_domains: s.allowed.domains,
            blocked_modules: entries(s.blocked.modules)
                .map(|(module, GomodguardEntry { recommendations, reason, .. })| guff_import::BlockedModule {
                    module,
                    recommendations,
                    reason,
                })
                .collect(),
            blocked_versions: entries(s.blocked.versions)
                .map(|(module, GomodguardEntry { version, reason, .. })| guff_import::BlockedVersion {
                    module,
                    version,
                    reason,
                })
                .collect(),
            local_replace_directives: s.blocked.local_replace_directives,
            work_dir: None,
        }
    }
}

impl From<GomodguardV2Settings> for guff_import::GomodguardV2Options {
    fn from(s: GomodguardV2Settings) -> Self {
        let split = |e: GomodguardV2Entry| guff_import::BlockedRule {
            module: guff_import::BlockedModule {
                module: e.module.clone(),
                recommendations: e.recommendations,
                reason: e.reason,
            },
            rule: guff_import::ModuleRule { module: e.module, match_type: e.match_type, version: e.version },
        };
        Self {
            allowed: s.allowed.into_iter().map(|e| split(e).rule).collect(),
            blocked: s.blocked.into_iter().map(split).collect(),
            local_replace_directives: s.local_replace_directives,
            work_dir: None,
        }
    }
}

/// Deserialize one `linters.settings.<name>` block, reporting failures.
///
/// A malformed block used to fall back to defaults silently, which is the
/// worst outcome available: guff lints with settings the user did not ask for
/// and reports findings they cannot explain from their config. golangci-lint
/// fails the run outright; guff keeps going so one bad block cannot take down
/// the whole lint, but the fallback is never silent.
fn parse_settings<T: serde::de::DeserializeOwned>(
    name: &str,
    value: &serde_yaml::Value,
) -> Option<T> {
    match crate::weak::from_value::<T>(value.clone()) {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            eprintln!(
                "guff: ignoring linters.settings.{name} ({err}); \
                 falling back to that linter's defaults"
            );
            None
        }
    }
}

/// Read one `gocritic.settings.<check>.<param>` value.
///
/// go-critic parses params through `linter.CheckerParams`, which coerces
/// strings, so both `maxResults: 10` and `maxResults: "10"` are accepted.
/// golangci-lint matches both keys case-insensitively: viper lowercases the
/// config, and the wrapper looks each checker's params up by
/// `strings.ToLower(info.Name)` / `strings.ToLower(k)`.
fn gocritic_param<'a>(
    settings: &'a serde_yaml::Value,
    check: &str,
    param: &str,
) -> Option<&'a serde_yaml::Value> {
    fn get_ci<'a>(map: &'a serde_yaml::Value, key: &str) -> Option<&'a serde_yaml::Value> {
        map.as_mapping()?
            .iter()
            .find(|(k, _)| k.as_str().is_some_and(|k| k.eq_ignore_ascii_case(key)))
            .map(|(_, v)| v)
    }
    get_ci(get_ci(settings, check)?, param)
}

/// An integer where upstream wants an `int` in an `any`. Every number of a JSON
/// config is a `float64` there: go-critic panics on it, and revive refuses it
/// (see [`crate::revive_config`]). guff takes the number as it was written.
fn whole_number(v: &serde_yaml::Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 1e15).map(|f| f as i64))
}

fn gocritic_param_usize(settings: &serde_yaml::Value, check: &str, param: &str) -> Option<usize> {
    let v = gocritic_param(settings, check, param)?;
    whole_number(v)
        .and_then(|n| usize::try_from(n).ok())
        .or_else(|| v.as_str()?.trim().parse().ok())
}

fn gocritic_param_i64(settings: &serde_yaml::Value, check: &str, param: &str) -> Option<i64> {
    let v = gocritic_param(settings, check, param)?;
    whole_number(v).or_else(|| v.as_str()?.trim().parse().ok())
}

fn gocritic_param_bool(settings: &serde_yaml::Value, check: &str, param: &str) -> Option<bool> {
    let v = gocritic_param(settings, check, param)?;
    v.as_bool().or_else(|| v.as_str()?.trim().parse().ok())
}

/// [`string_or_seq`] for a key whose absence means something (a default
/// list the value replaces).
pub(crate) fn opt_string_or_seq<'de, D>(deserializer: D) -> Result<Option<Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    string_or_seq(deserializer).map(Some)
}

/// A `[]string` as mapstructure decodes it ([`crate::weak`]), also for a caller
/// that deserializes the block with plain serde.
///
/// `ignore-string-values: foo.+` and `ignore-string-values: [foo.+]` are the
/// same config, a scalar is split at `,`, and a list item written as a bare
/// `-` is `""` (cosmos-sdk v0.55.0 has one under `gosec.excludes`).
pub(crate) fn string_or_seq<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_yaml::Value::deserialize(deserializer)?;
    crate::weak::from_value(value).map_err(serde::de::Error::custom)
}

impl LinterSettings {
    /// Parse from v2 `linters.settings` or v1 `linters-settings` YAML mapping.
    pub fn from_yaml(value: &serde_yaml::Value) -> Self {
        let Some(map) = value.as_mapping() else {
            return Self::default();
        };
        let mut out = Self::default();
        if let Some(v) = map.get(serde_yaml::Value::String("errcheck".into())) {
            if let Some(s) = parse_settings::<ErrcheckSettings>("errcheck", v) {
                out.errcheck = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("govet".into())) {
            if let Some(s) = parse_settings::<GovetSettings>("govet", v) {
                out.govet = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("staticcheck".into())) {
            if let Some(s) = parse_settings::<StaticcheckSettings>("staticcheck", v) {
                out.staticcheck = s;
            }
        }
        // golangci v1 / many OSS configs put ST* keys under `stylecheck`.
        if let Some(v) = map.get(serde_yaml::Value::String("stylecheck".into())) {
            if let Some(s) = parse_settings::<StaticcheckSettings>("stylecheck", v) {
                out.staticcheck.merge_stylecheck(s);
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("revive".into())) {
            if let Some(s) = parse_settings::<ReviveSettings>("revive", v) {
                out.revive = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("dupl".into())) {
            if let Some(s) = parse_settings::<DuplSettings>("dupl", v) {
                out.dupl = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("unused".into())) {
            if let Some(s) = parse_settings::<UnusedSettings>("unused", v) {
                out.unused = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("misspell".into())) {
            if let Some(s) = parse_settings::<MisspellSettings>("misspell", v) {
                out.misspell = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("gocyclo".into())) {
            if let Some(s) = parse_settings::<GocycloSettings>("gocyclo", v) {
                out.gocyclo = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("maintidx".into())) {
            if let Some(s) = parse_settings::<MaintidxSettings>("maintidx", v) {
                out.maintidx = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("gocognit".into())) {
            if let Some(s) = parse_settings::<GocognitSettings>("gocognit", v) {
                out.gocognit = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("nestif".into())) {
            if let Some(s) = parse_settings::<NestifSettings>("nestif", v) {
                out.nestif = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("dogsled".into())) {
            if let Some(s) = parse_settings::<DogsledSettings>("dogsled", v) {
                out.dogsled = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("funlen".into())) {
            if let Some(s) = parse_settings::<FunlenSettings>("funlen", v) {
                out.funlen = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("cyclop".into())) {
            if let Some(s) = parse_settings::<CyclopSettings>("cyclop", v) {
                out.cyclop = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("lll".into())) {
            if let Some(s) = parse_settings::<LllSettings>("lll", v) {
                out.lll = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("nakedret".into())) {
            if let Some(s) = parse_settings::<NakedretSettings>("nakedret", v) {
                out.nakedret = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("nlreturn".into())) {
            if let Some(s) = parse_settings::<NlreturnSettings>("nlreturn", v) {
                out.nlreturn = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("predeclared".into())) {
            if let Some(s) = parse_settings::<PredeclaredSettings>("predeclared", v) {
                out.predeclared = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("whitespace".into())) {
            if let Some(s) = parse_settings::<WhitespaceSettings>("whitespace", v) {
                out.whitespace = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("mnd".into())) {
            if let Some(s) = parse_settings::<MndSettings>("mnd", v) {
                out.mnd = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("prealloc".into())) {
            if let Some(s) = parse_settings::<PreallocSettings>("prealloc", v) {
                out.prealloc = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("tagalign".into())) {
            if let Some(s) = parse_settings::<TagalignSettings>("tagalign", v) {
                out.tagalign = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("wsl".into())) {
            if let Some(s) = parse_settings::<WslSettings>("wsl", v) {
                out.wsl = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("spancheck".into())) {
            if let Some(s) = parse_settings::<SpancheckSettings>("spancheck", v) {
                out.spancheck = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("perfsprint".into())) {
            if let Some(s) = parse_settings::<PerfsprintSettings>("perfsprint", v) {
                out.perfsprint = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("goconst".into())) {
            if let Some(s) = parse_settings::<GoconstSettings>("goconst", v) {
                out.goconst = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("copyloopvar".into())) {
            if let Some(s) = parse_settings::<CopyloopvarSettings>("copyloopvar", v) {
                out.copyloopvar = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("usetesting".into())) {
            if let Some(s) = parse_settings::<UsetestingSettings>("usetesting", v) {
                out.usetesting = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("usestdlibvars".into())) {
            if let Some(s) = parse_settings::<UsestdlibvarsSettings>("usestdlibvars", v) {
                out.usestdlibvars = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("unconvert".into())) {
            if let Some(s) = parse_settings::<UnconvertSettings>("unconvert", v) {
                out.unconvert = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("canonicalheader".into())) {
            if let Some(s) = parse_settings::<CanonicalheaderSettings>("canonicalheader", v) {
                out.canonicalheader = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("exhaustruct".into())) {
            if let Some(s) = parse_settings::<ExhaustructSettings>("exhaustruct", v) {
                out.exhaustruct = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("exhaustruct_v5".into())) {
            if let Some(s) = parse_settings::<ExhaustructV5Settings>("exhaustruct_v5", v) {
                out.exhaustruct_v5 = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("exhaustive".into())) {
            if let Some(s) = parse_settings::<ExhaustiveSettings>("exhaustive", v) {
                out.exhaustive = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("musttag".into())) {
            if let Some(s) = parse_settings::<MusttagSettings>("musttag", v) {
                out.musttag = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("loggercheck".into())) {
            if let Some(s) = parse_settings::<LoggercheckSettings>("loggercheck", v) {
                out.loggercheck = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("sloglint".into())) {
            if let Some(s) = parse_settings::<SloglintSettings>("sloglint", v) {
                out.sloglint = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("testifylint".into())) {
            if let Some(s) = parse_settings::<TestifylintSettings>("testifylint", v) {
                out.testifylint = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("errchkjson".into())) {
            if let Some(s) = parse_settings::<ErrchkjsonSettings>("errchkjson", v) {
                out.errchkjson = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("errorlint".into())) {
            if let Some(s) = parse_settings::<ErrorlintSettings>("errorlint", v) {
                out.errorlint = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("wrapcheck".into())) {
            if let Some(s) = parse_settings::<WrapcheckSettings>("wrapcheck", v) {
                out.wrapcheck = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("rowserrcheck".into())) {
            if let Some(s) = parse_settings::<RowserrcheckSettings>("rowserrcheck", v) {
                out.rowserrcheck = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("ineffassign".into())) {
            if let Some(s) = parse_settings::<IneffassignSettings>("ineffassign", v) {
                out.ineffassign = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("makezero".into())) {
            if let Some(s) = parse_settings::<MakezeroSettings>("makezero", v) {
                out.makezero = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("nilnil".into())) {
            if let Some(s) = parse_settings::<NilnilSettings>("nilnil", v) {
                out.nilnil = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("protogetter".into())) {
            if let Some(s) = parse_settings::<ProtogetterSettings>("protogetter", v) {
                out.protogetter = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("fatcontext".into())) {
            if let Some(s) = parse_settings::<FatcontextSettings>("fatcontext", v) {
                out.fatcontext = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("bodyclose".into())) {
            if let Some(s) = parse_settings::<BodycloseSettings>("bodyclose", v) {
                out.bodyclose = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("godot".into())) {
            if let Some(s) = parse_settings::<GodotSettings>("godot", v) {
                out.godot = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("godox".into())) {
            if let Some(s) = parse_settings::<GodoxSettings>("godox", v) {
                out.godox = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("dupword".into())) {
            if let Some(s) = parse_settings::<DupwordSettings>("dupword", v) {
                out.dupword = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("godoclint".into())) {
            if let Some(s) = parse_settings::<GodoclintSettings>("godoclint", v) {
                out.godoclint = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("depguard".into())) {
            if let Some(s) = parse_settings::<DepguardSettings>("depguard", v) {
                out.depguard = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("gomoddirectives".into())) {
            if let Some(s) = parse_settings::<GomoddirectivesSettings>("gomoddirectives", v) {
                out.gomoddirectives = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("gomodguard".into())) {
            out.gomodguard = parse_settings::<GomodguardSettings>("gomodguard", v).unwrap_or_default().into();
        }
        if let Some(v) = map.get(serde_yaml::Value::String("gomodguard_v2".into())) {
            out.gomodguard_v2 = parse_settings::<GomodguardV2Settings>("gomodguard_v2", v).unwrap_or_default().into();
        }
        if let Some(v) = map.get(serde_yaml::Value::String("modernize".into())) {
            if let Some(s) = parse_settings::<ModernizeSettings>("modernize", v) {
                // golangci-lint 2.14.0's wrapper warns about the two names
                // x/tools v0.50 took out of the suite, and matches `disable`
                // as written: `waitgroup` no longer disables `waitgroupgo`.
                for name in &s.disable {
                    match name.as_str() {
                        "fmtappendf" => eprintln!(
                            "guff: modernize: fmtappendf has been removed from the modernize suite"
                        ),
                        "waitgroup" => eprintln!(
                            "guff: modernize: waitgroup has been renamed to 'waitgroupgo'"
                        ),
                        _ => {}
                    }
                }
                out.modernize = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("gocritic".into())) {
            if let Some(s) = parse_settings::<GocriticSettings>("gocritic", v) {
                out.gocritic = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("forbidigo".into())) {
            if let Some(s) = parse_settings::<ForbidigoSettings>("forbidigo", v) {
                out.forbidigo = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("bidichk".into())) {
            if let Some(s) = parse_settings::<BidichkSettings>("bidichk", v) {
                out.bidichk = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("gosmopolitan".into())) {
            if let Some(s) = parse_settings::<GosmopolitanSettings>("gosmopolitan", v) {
                out.gosmopolitan = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("goheader".into())) {
            if let Some(s) = parse_settings::<GoheaderSettings>("goheader", v) {
                out.goheader = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("asasalint".into())) {
            if let Some(s) = parse_settings::<AsasalintSettings>("asasalint", v) {
                out.asasalint = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("reassign".into())) {
            if let Some(s) = parse_settings::<ReassignSettings>("reassign", v) {
                out.reassign = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("recvcheck".into())) {
            if let Some(s) = parse_settings::<RecvcheckSettings>("recvcheck", v) {
                out.recvcheck = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("thelper".into())) {
            if let Some(s) = parse_settings::<ThelperSettings>("thelper", v) {
                out.thelper = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("iface".into())) {
            if let Some(s) = parse_settings::<IfaceSettings>("iface", v) {
                out.iface = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("importas".into())) {
            if let Some(s) = parse_settings::<ImportasSettings>("importas", v) {
                out.importas = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("interfacebloat".into())) {
            if let Some(s) = parse_settings::<InterfacebloatSettings>("interfacebloat", v) {
                out.interfacebloat = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("embeddedstructfieldcheck".into())) {
            if let Some(s) = parse_settings::<EmbeddedstructfieldcheckSettings>("embeddedstructfieldcheck", v) {
                out.embeddedstructfieldcheck = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("gochecksumtype".into())) {
            if let Some(s) = parse_settings::<GochecksumtypeSettings>("gochecksumtype", v) {
                out.gochecksumtype = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("inamedparam".into())) {
            if let Some(s) = parse_settings::<InamedparamSettings>("inamedparam", v) {
                out.inamedparam = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("nonamedreturns".into())) {
            if let Some(s) = parse_settings::<NonamedreturnsSettings>("nonamedreturns", v) {
                out.nonamedreturns = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("funcorder".into())) {
            if let Some(s) = parse_settings::<FuncorderSettings>("funcorder", v) {
                out.funcorder = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("varnamelen".into())) {
            if let Some(s) = parse_settings::<VarnamelenSettings>("varnamelen", v) {
                out.varnamelen = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("unparam".into())) {
            if let Some(s) = parse_settings::<UnparamSettings>("unparam", v) {
                out.unparam = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("unqueryvet".into())) {
            if let Some(s) = parse_settings::<UnqueryvetSettings>("unqueryvet", v) {
                out.unqueryvet = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("promlinter".into())) {
            if let Some(s) = parse_settings::<PromlinterSettings>("promlinter", v) {
                out.promlinter = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("ginkgolinter".into())) {
            if let Some(s) = parse_settings::<GinkgolinterSettings>("ginkgolinter", v) {
                out.ginkgolinter = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("wsl_v5".into())) {
            if let Some(s) = parse_settings::<WslV5Settings>("wsl_v5", v) {
                out.wsl_v5 = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("paralleltest".into())) {
            if let Some(s) = parse_settings::<ParalleltestSettings>("paralleltest", v) {
                out.paralleltest = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("testpackage".into())) {
            if let Some(s) = parse_settings::<TestpackageSettings>("testpackage", v) {
                out.testpackage = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("tagliatelle".into())) {
            if let Some(s) = parse_settings::<TagliatelleSettings>("tagliatelle", v) {
                out.tagliatelle = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("decorder".into())) {
            if let Some(s) = parse_settings::<DecorderSettings>("decorder", v) {
                out.decorder = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("iotamixing".into())) {
            if let Some(s) = parse_settings::<IotamixingSettings>("iotamixing", v) {
                out.iotamixing = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("grouper".into())) {
            if let Some(s) = parse_settings::<GrouperSettings>("grouper", v) {
                out.grouper = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("ireturn".into())) {
            if let Some(s) = parse_settings::<IreturnSettings>("ireturn", v) {
                out.ireturn = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("gosec".into())) {
            if let Some(s) = parse_settings::<GosecSettings>("gosec", v) {
                out.gosec = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("nolintlint".into())) {
            if let Some(s) = parse_settings::<NolintlintSettings>("nolintlint", v) {
                out.nolintlint = s;
            }
        }
        if let Some(v) = map.get(serde_yaml::Value::String("custom".into())) {
            if let Some(cmap) = v.as_mapping() {
                for (key, val) in cmap {
                    let Some(name) = key.as_str() else {
                        continue;
                    };
                    match crate::weak::from_value::<CustomLinterConfig>(val.clone()) {
                        Ok(cfg) => {
                            out.custom.insert(name.to_string(), cfg);
                        }
                        Err(e) => {
                            eprintln!("guff: ignoring linters.settings.custom.{name}: {e}");
                        }
                    }
                }
            }
        }
        // Unknown linter keys are intentionally ignored (forward-compat with
        // golangci configs that mention linters guff does not have yet).
        out
    }

    /// Build a [`SettingsBag`] for Pass-time options.
    pub fn to_bag(&self) -> Arc<SettingsBag> {
        let mut bag = SettingsBag::new();
        bag.insert(
            "errcheck",
            guff_errcheck::Options {
                check_blank: self.errcheck.check_blank,
                check_asserts: self.errcheck.check_type_assertions,
                disable_default_exclusions: self.errcheck.disable_default_exclusions,
                exclude_functions: self.errcheck.exclude_functions.clone(),
                verbose: self.errcheck.verbose,
            },
        );
        bag.insert("staticcheck", self.staticcheck.to_guff_stylecheck());
        // These need SSA DebugRefs (`BuilderMode::GLOBAL_DEBUG`): to find the
        // value of an expression, or, like honnef's IR always has them, for
        // blank stores and the φs they keep (`guff_ssa::irview`; SA5009 for
        // the former).
        bag.insert(
            "buildir_global_debug",
            [
                "SA4006", "SA4009", "SA4010", "SA4017", "SA4023", "SA4031", "SA5009", "SA6001",
                "SA9007", "SA9008",
            ]
            .iter()
            .any(|c| staticcheck_check_enabled(&self.staticcheck, c)),
        );
        // The readers of `LiftNotes::go_ssa_body` are unusedwrite and unparam;
        // `run_cmd`, which knows the enabled linters, adds the latter.
        bag.insert("buildir_go_ssa_body", self.govet.enables("unusedwrite"));
        bag.insert("revive", self.revive.to_guff_revive());
        bag.insert("dupl", self.dupl.to_guff_dupl());
        bag.insert("misspell", self.misspell.to_guff_misspell());
        bag.insert("unused", self.unused.to_guff_unused());
        bag.insert("gocyclo", self.gocyclo.to_guff_gocyclo());
        bag.insert("maintidx", self.maintidx.to_guff_maintidx());
        bag.insert("gocognit", self.gocognit.to_guff_gocognit());
        bag.insert("nestif", self.nestif.to_guff_nestif());
        bag.insert("dogsled", self.dogsled.to_guff_dogsled());
        bag.insert("funlen", self.funlen.to_guff_funlen());
        bag.insert("cyclop", self.cyclop.to_guff_cyclop());
        bag.insert("lll", self.lll.to_guff_lll());
        bag.insert("nakedret", self.nakedret.to_guff_nakedret());
        bag.insert("nlreturn", self.nlreturn.to_guff_nlreturn());
        bag.insert("predeclared", self.predeclared.to_guff_predeclared());
        bag.insert("whitespace", self.whitespace.to_guff_whitespace());
        bag.insert("mnd", self.mnd.to_guff_mnd());
        bag.insert("prealloc", self.prealloc.to_guff_prealloc());
        bag.insert("tagalign", self.tagalign.to_guff_tagalign());
        bag.insert("wsl", self.wsl.to_guff_wsl());
        bag.insert("perfsprint", self.perfsprint.to_guff_perfsprint());
        bag.insert("spancheck", self.spancheck.to_guff_spancheck());
        bag.insert("goconst", self.goconst.to_guff_goconst());
        bag.insert("copyloopvar", self.copyloopvar.to_guff_copyloopvar());
        bag.insert("usetesting", self.usetesting.to_guff_usetesting());
        bag.insert("usestdlibvars", self.usestdlibvars.to_guff_usestdlibvars());
        bag.insert("unconvert", self.unconvert.to_guff_unconvert());
        bag.insert("exhaustruct", self.exhaustruct.to_guff_exhaustruct());
        bag.insert("exhaustruct_v5", self.exhaustruct_v5.to_guff_exhaustruct_v5());
        bag.insert("canonicalheader", self.canonicalheader.to_guff_canonicalheader());
        bag.insert("exhaustive", self.exhaustive.to_guff_exhaustive());
        bag.insert("musttag", self.musttag.to_guff_musttag());
        bag.insert("loggercheck", self.loggercheck.to_guff_loggercheck());
        bag.insert("sloglint", self.sloglint.to_guff_sloglint());
        bag.insert("testifylint", self.testifylint.to_guff_testifylint());
        bag.insert("errchkjson", self.errchkjson.to_guff_errchkjson());
        bag.insert("errorlint", self.errorlint.to_guff_errorlint());
        bag.insert("wrapcheck", self.wrapcheck.to_guff_wrapcheck());
        bag.insert("rowserrcheck", self.rowserrcheck.to_guff_rowserrcheck());
        bag.insert("bodyclose", self.bodyclose.to_guff_bodyclose());
        bag.insert("fatcontext", self.fatcontext.to_guff_fatcontext());
        bag.insert("makezero", self.makezero.to_guff_makezero());
        bag.insert("ineffassign", self.ineffassign.to_guff_ineffassign());
        bag.insert("nilnil", self.nilnil.to_guff_nilnil());
        bag.insert("protogetter", self.protogetter.to_guff_protogetter());
        bag.insert("godot", self.godot.to_guff_godot());
        bag.insert("godox", self.godox.to_guff_godox());
        bag.insert("dupword", self.dupword.to_guff_dupword());
        bag.insert("godoclint", self.godoclint.to_guff_godoclint());
        bag.insert("depguard", self.depguard.to_guff_depguard());
        bag.insert(
            "gomoddirectives",
            self.gomoddirectives.to_guff_gomoddirectives(),
        );
        bag.insert("gomodguard", self.gomodguard.clone());
        bag.insert("gomodguard_v2", self.gomodguard_v2.clone());
        {
            let modernize = self.modernize.to_guff_modernize();
            // Runner uses this to skip modernize's import-fact fan-out when `newexpr`
            // is disabled (the only check that imports/exports NewLikeFact). Without
            // it, modernize still schedules on every imported package (~1000+ actions
            // on prometheus) even though those facts are never consumed.
            bag.insert(
                "modernize_schedule_facts",
                !modernize.disable.iter().any(|d| d == "newexpr"),
            );
            bag.insert("modernize", modernize);
        }
        bag.insert("gocritic", self.gocritic.to_guff_gocritic());
        bag.insert("forbidigo", self.forbidigo.to_guff_forbidigo());
        bag.insert("bidichk", self.bidichk.to_guff_bidichk());
        bag.insert("gosmopolitan", self.gosmopolitan.to_guff_gosmopolitan());
        bag.insert("goheader", self.goheader.to_guff_goheader());
        bag.insert("asasalint", self.asasalint.to_guff_asasalint());
        bag.insert("reassign", self.reassign.to_guff_reassign());
        bag.insert("recvcheck", self.recvcheck.to_guff_recvcheck());
        bag.insert("thelper", self.thelper.to_guff_thelper());
        bag.insert("iface", self.iface.to_guff_iface());
        bag.insert("importas", self.importas.to_guff_importas());
        bag.insert(
            "interfacebloat",
            self.interfacebloat.to_guff_interfacebloat(),
        );
        bag.insert(
            "embeddedstructfieldcheck",
            self.embeddedstructfieldcheck
                .to_guff_embeddedstructfieldcheck(),
        );
        bag.insert(
            "gochecksumtype",
            self.gochecksumtype.to_guff_gochecksumtype(),
        );
        bag.insert("inamedparam", self.inamedparam.to_guff_inamedparam());
        bag.insert(
            "nonamedreturns",
            self.nonamedreturns.to_guff_nonamedreturns(),
        );
        bag.insert("funcorder", self.funcorder.to_guff_funcorder());
        bag.insert("varnamelen", self.varnamelen.to_guff_varnamelen());
        bag.insert("unparam", self.unparam.to_guff_unparam());
        bag.insert("unqueryvet", self.unqueryvet.to_guff_unqueryvet());
        bag.insert("promlinter", self.promlinter.to_guff_promlinter());
        bag.insert("ginkgolinter", self.ginkgolinter.to_guff_ginkgolinter());
        bag.insert("wsl_v5", self.wsl_v5.to_guff_wsl_v5());
        bag.insert("paralleltest", self.paralleltest.to_guff_paralleltest());
        bag.insert(guff_govet::FINDCALL_SETTINGS_KEY, self.govet.to_guff_findcall());
        bag.insert(guff_govet::SHADOW_SETTINGS_KEY, self.govet.to_guff_shadow());
        bag.insert("testpackage", self.testpackage.to_guff_testpackage());
        bag.insert("tagliatelle", self.tagliatelle.to_guff_tagliatelle());
        bag.insert("decorder", self.decorder.to_guff_decorder());
        bag.insert("iotamixing", self.iotamixing.to_guff_iotamixing());
        bag.insert("grouper", self.grouper.to_guff_grouper());
        bag.insert("ireturn", self.ireturn.to_guff_ireturn());
        bag.insert("gosec", self.gosec.to_guff_gosec());
        for (name, cfg) in self.custom.iter().filter(|(_, cfg)| cfg.is_module()) {
            // Nested settings for Pass-time `pass.settings::<Value>(name)`.
            bag.insert(name.clone(), cfg.settings.clone());
        }
        Arc::new(bag)
    }

    /// Filter / select analyzers for a single golangci linter name.
    pub fn apply_to_analyzers(
        &self,
        linter: &str,
        analyzers: Vec<&'static Analyzer>,
    ) -> Vec<&'static Analyzer> {
        match linter {
            "govet" => filter_govet(&self.govet, analyzers),
            "staticcheck" => filter_staticcheck(&self.staticcheck, analyzers),
            _ => analyzers,
        }
    }

    /// Push `run.go` into the linters that take a Go version, the way
    /// golangci-lint's `Loader.handleGoVersion` does.
    ///
    /// `run.go` is not a property of the source: it is a value the loader
    /// copies into `Settings.Govet.Go`, `Settings.Revive.Go`,
    /// `Settings.Gocritic.Go`, gofumpt's `-lang` and `GOSECGOVERSION`. Those
    /// linters then answer version questions from it instead of from the go
    /// directive, so a module can be compiled as 1.21 and linted as 1.22.
    ///
    /// Unset means "detect", and what upstream detects is the module's own
    /// version — which is what these linters fall back to when the field is
    /// `None`, so there is nothing to fill in here.
    pub fn apply_go_version(&mut self, go: Option<&str>) {
        let go = go.map(str::trim).filter(|s| !s.is_empty());
        self.govet.go = go.map(str::to_string);
        self.revive.go = go.map(str::to_string);
        self.gocritic.go = go.map(str::to_string);
        self.paralleltest.go = go.map(str::to_string);
    }
}

/// golangci-lint's `config.IsGoGreaterThanOrEqual(version, "major.minor")`:
/// `hashicorp/go-version` on `version` with a leading `go` trimmed.
///
/// That parser takes an optional `v`, dot-separated numbers, and an optional
/// pre-release (`-rc1`, or `rc1` straight after the numbers) and `+build`
/// suffix. A pre-release sorts **below** its release, so `1.22rc1` is not at
/// least 1.22 while `1.23rc1` is. Anything it rejects compares as false.
fn go_at_least(version: &str, major: u32, minor: u32) -> bool {
    let v = version.trim();
    let v = v.strip_prefix("go").unwrap_or(v);
    let v = v.strip_prefix('v').unwrap_or(v);
    let (core, meta) = match v.split_once('+') {
        Some((core, meta)) => (core, Some(meta)),
        None => (v, None),
    };
    let ident_ok = |s: &str| {
        !s.is_empty()
            && s.split('.').all(|part| {
                !part.is_empty()
                    && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '~')
            })
    };
    if meta.is_some_and(|m| !ident_ok(m)) {
        return false;
    }
    let num_end = core
        .char_indices()
        .find(|&(_, c)| !(c.is_ascii_digit() || c == '.'))
        .map_or(core.len(), |(i, _)| i);
    let (nums, pre) = core.split_at(num_end);
    let mut segments: Vec<u64> = Vec::new();
    for part in nums.split('.') {
        match part.parse() {
            Ok(n) => segments.push(n),
            Err(_) => return false,
        }
    }
    let pre = pre.strip_prefix('-').unwrap_or(pre);
    if !pre.is_empty() && !ident_ok(pre) {
        return false;
    }
    let at = |i: usize| segments.get(i).copied().unwrap_or(0);
    let have = (at(0), at(1), at(2));
    let want = (u64::from(major), u64::from(minor), 0);
    have > want || (have == want && pre.is_empty())
}

fn filter_govet(
    settings: &GovetSettings,
    analyzers: Vec<&'static Analyzer>,
) -> Vec<&'static Analyzer> {
    // golangci-lint drops loopclosure from the analyzer set when the configured
    // Go version is 1.22 or later (`govet.go`: the analyzer is skipped, not
    // silenced), because per-iteration loop variables make the check moot. The
    // version is `run.go` — which need not be the module's own: a `go 1.21`
    // module with `run.go: "1.22"` still compiles as 1.21 and still has the
    // capture, and upstream still reports nothing.
    let analyzers = match settings.go.as_deref() {
        Some(go) if go_at_least(go, 1, 22) => analyzers
            .into_iter()
            .filter(|a| a.name != "loopclosure")
            .collect(),
        _ => analyzers,
    };

    let enable: HashSet<&str> = settings.enable.iter().map(String::as_str).collect();
    let disable: HashSet<&str> = settings.disable.iter().map(String::as_str).collect();

    analyzers
        .into_iter()
        .filter(|a| govet_analyzer_enabled(a.name, settings, &enable, &disable))
        .collect()
}

impl LinterSettings {
    /// Settings that filter nothing, for questions about **ownership** rather
    /// than about what this run should execute.
    ///
    /// `Default` is not that: for govet it means `cmd/vet`'s default set, so
    /// the ten passes outside it look like they belong to no linter. See
    /// [`crate::registry::linter_name_for_analyzer`].
    pub fn unfiltered() -> Self {
        Self {
            govet: GovetSettings {
                enable_all: true,
                ..GovetSettings::default()
            },
            staticcheck: StaticcheckSettings {
                checks: Some(vec!["all".to_string()]),
                ..StaticcheckSettings::default()
            },
            ..Self::default()
        }
    }
}

/// Port of golangci-lint's `isAnalyzerEnabled` (`golinters/govet/govet.go`).
///
/// The order of the arms is the whole content of the function, and two of them
/// are easy to get backwards:
///
/// * **`enable` is checked before `disable`**, so an analyzer named in *both*
///   lists is enabled. Filtering "the registry minus `disable`" says the
///   opposite.
/// * **`disable-all` is checked last**, so `enable` still turns things back on
///   under it — but `disable-all` alone, with no `enable`, is empty rather than
///   "the default set".
///
/// The default arm is why [`GOVET_DEFAULT_ANALYZERS`] exists: `fieldalignment`
/// is ported and is *not* on it, so a config with no `settings.govet` block
/// must not fire it. Note that this filter answers "what should run", not
/// "who owns this analyzer" — attribution goes through
/// [`LinterSettings::unfiltered`], because `fieldalignment` belongs to `govet`
/// whether or not this run enables it.
fn govet_analyzer_enabled(
    name: &str,
    settings: &GovetSettings,
    enable: &HashSet<&str>,
    disable: &HashSet<&str>,
) -> bool {
    if settings.enable_all {
        return !disable.contains(name);
    }
    if enable.contains(name) {
        return true;
    }
    if disable.contains(name) {
        return false;
    }
    if settings.disable_all {
        return false;
    }
    GOVET_DEFAULT_ANALYZERS.contains(&name)
}

/// golangci-lint's `defaultAnalyzers`, by name — `cmd/vet`'s own set.
///
/// Ten of `allAnalyzers` are **not** here (atomicalign, deepequalerrors,
/// fieldalignment, findcall, httpmux, nilness, reflectvaluecompare, shadow,
/// sortslice, unusedwrite) and only ever run under `enable-all` or an explicit
/// `enable`.
const GOVET_DEFAULT_ANALYZERS: &[&str] = &[
    "appends",
    "asmdecl",
    "assign",
    "atomic",
    "bools",
    "buildtag",
    "cgocall",
    "composites",
    "copylocks",
    "defers",
    "directive",
    "errorsas",
    "framepointer",
    "hostport",
    "httpresponse",
    "ifaceassert",
    "inline",
    "loopclosure",
    "lostcancel",
    "nilfunc",
    "printf",
    "shift",
    "sigchanyzer",
    "slog",
    "stdmethods",
    "stdversion",
    "stringintconv",
    "structtag",
    "testinggoroutine",
    "tests",
    "timeformat",
    "unmarshal",
    "unreachable",
    "unsafeptr",
    "unusedresult",
    "waitgroup",
];

fn filter_staticcheck(
    settings: &StaticcheckSettings,
    analyzers: Vec<&'static Analyzer>,
) -> Vec<&'static Analyzer> {
    let names: Vec<&str> = analyzers.iter().map(|a| a.name).collect();
    let allowed = allowed_staticcheck_checks(&names, settings.checks.as_deref());
    analyzers
        .into_iter()
        .filter(|a| allowed.get(a.name).copied().unwrap_or(false))
        .collect()
}

/// Port of honnef's `filterAnalyzerNames` (via golangci's copy of it), plus
/// golangci's substitution of the default list for an unset `checks`.
///
/// The three things a hand-rolled version gets wrong, all of which the
/// `staticcheck-checks-*` golden cases caught:
///
/// * **Last write wins.** The result is a map built by walking the list in
///   order, so `["-ST1000", "all"]` enables ST1000 and `["all", "-ST1000"]`
///   does not. Collecting "enabled" and "disabled" into two sets loses that.
/// * **A glob is category-aware, not a prefix.** The name is split at its first
///   digit: `S*` matches S1002 and **not** SA1000 or ST1017, because the
///   category of `SA1000` is `SA`. A glob that already contains a digit
///   (`S1*`) is a plain prefix match instead.
/// * **A list without `all` starts from nothing**, and a positive glob is the
///   only thing that then turns anything on.
///
/// The default list itself is the fourth: it is `all` minus six **ST** checks
/// and nothing else. SA9003 ("empty branch") reads like one of the opinionated
/// ones and is not on it, so it is on by default — which is what every config
/// that leaves `checks` unset gets.
fn allowed_staticcheck_checks(names: &[&str], checks: Option<&[String]>) -> HashMap<String, bool> {
    const DEFAULT_CHECKS: &[&str] = &[
        "all", "-ST1000", "-ST1003", "-ST1016", "-ST1020", "-ST1021", "-ST1022",
    ];

    let owned: Vec<String>;
    // An empty list is not "no configuration": `cfg.Checks` is non-nil, so
    // upstream keeps it and the allow-map comes out empty.
    let checks: &[String] = match checks {
        Some(list) => list,
        None => {
            owned = DEFAULT_CHECKS.iter().map(|s| (*s).to_string()).collect();
            &owned
        }
    };

    let mut allowed: HashMap<String, bool> = HashMap::new();
    for raw in checks {
        let mut enable = true;
        let mut check = raw.as_str();
        if check.len() > 1 && check.starts_with('-') {
            enable = false;
            check = &check[1..];
        }

        if check == "*" || check == "all" {
            for name in names {
                allowed.insert((*name).to_string(), enable);
            }
        } else if let Some(prefix) = check.strip_suffix('*') {
            let is_cat = !prefix.chars().any(|c| c.is_ascii_digit());
            for name in names {
                if is_cat {
                    let cat = match name.find(|c: char| c.is_ascii_digit()) {
                        Some(idx) => &name[..idx],
                        None => continue,
                    };
                    if prefix == cat {
                        allowed.insert((*name).to_string(), enable);
                    }
                } else if name.starts_with(prefix) {
                    allowed.insert((*name).to_string(), enable);
                }
            }
        } else {
            allowed.insert(check.to_string(), enable);
        }
    }
    allowed
}

/// Whether a named staticcheck analyzer would survive [`filter_staticcheck`].
///
/// Answers from the same allow-map the filter builds, so the two cannot drift:
/// a second hand-rolled reading of the selector list is how `-S*` came to mean
/// "starts with S" in one place and a category in the other.
fn staticcheck_check_enabled(settings: &StaticcheckSettings, name: &str) -> bool {
    allowed_staticcheck_checks(&[name], settings.checks.as_deref())
        .get(name)
        .copied()
        .unwrap_or(false)
}

impl ReviveSettings {
    /// True when no revive settings were customized — matches golangci-lint's
    /// `reflect.DeepEqual(cfg, zero)` path that keeps revive's default rule set.
    fn is_zero_like(&self) -> bool {
        self.severity.is_none()
            && self.rules.is_none()
            && self.confidence().is_none()
            && !self.ignore_generated_header
            && !self.enable_default_rules
            && !self.enable_all_rules
            && self.directives.is_empty()
    }

    /// `confidence`, with an explicit `0` read as unset: golangci-lint compares
    /// the settings with their zero value (`reflect.DeepEqual`) and then fills
    /// the threshold with `cmp.Or(cfg.Confidence, 0.8)`, so `confidence: 0` is
    /// the default all over again — not "report everything".
    fn confidence(&self) -> Option<f64> {
        self.confidence.filter(|c| *c != 0.0)
    }

    pub fn to_guff_revive(&self) -> guff_revive::Settings {
        let mapped_rules = self.rules.as_ref().map(|rules| {
            // Upstream copies the list into a map: the last entry of a name wins.
            let rules: Vec<_> = rules
                .iter()
                .enumerate()
                .filter(|(i, rule)| rules[i + 1..].iter().all(|r| r.name != rule.name))
                .map(|(_, rule)| guff_revive::RuleSetting {
                    name: rule.name.clone(),
                    arguments: rule
                        .arguments
                        .iter()
                        .map(convert_revive_argument)
                        .collect(),
                    disabled: rule.disabled,
                    severity: rule.severity.clone(),
                    exclude: rule.exclude.clone(),
                })
                .collect();
            resolve_imports_blacklist(rules, self.enable_all_rules)
        });
        // golangci-lint: any non-zero revive settings without
        // `enable-default-rules` / `enable-all-rules` / explicit `rules`
        // starts from an empty rule set (see golinters/revive getConfig).
        // guff previously treated `rules: None` as "golint defaults" even when
        // confidence/severity were set, which flooded findings vs golangci.
        let rules = match mapped_rules {
            Some(rules) => Some(rules),
            None if self.enable_default_rules || self.enable_all_rules || self.is_zero_like() => {
                None
            }
            None => Some(Vec::new()),
        };
        guff_revive::Settings {
            severity: self.severity.clone(),
            rules,
            confidence: self.confidence(),
            ignore_generated_header: self.ignore_generated_header,
            enable_default_rules: self.enable_default_rules,
            enable_all_rules: self.enable_all_rules,
            go: self.go.clone(),
            directives: self
                .directives
                .iter()
                .map(|d| (d.name.clone(), d.severity.clone()))
                .collect(),
            config_error: self.rules.as_deref().and_then(crate::revive_config::error),
        }
    }
}

impl DuplSettings {
    pub fn to_guff_dupl(&self) -> guff_dupl::Options {
        guff_dupl::Options {
            threshold: self.threshold.unwrap_or(guff_dupl::DEFAULT_THRESHOLD),
        }
    }
}

impl UnusedSettings {
    pub fn to_guff_unused(&self) -> guff_unused::Options {
        let defaults = guff_unused::Options::default();
        guff_unused::Options {
            field_writes_are_uses: self
                .field_writes_are_uses
                .unwrap_or(defaults.field_writes_are_uses),
            post_statements_are_reads: self
                .post_statements_are_reads
                .unwrap_or(defaults.post_statements_are_reads),
        }
    }
}

impl MisspellSettings {
    pub fn to_guff_misspell(&self) -> guff_misspell::Options {
        guff_misspell::Options {
            locale: self.locale.clone().unwrap_or_default(),
            ignore_words: self.ignore_words.clone(),
            extra_words: self
                .extra_words
                .iter()
                .map(|w| guff_misspell::ExtraWord {
                    typo: w.typo.clone(),
                    correction: w.correction.clone(),
                })
                .collect(),
            mode: self.mode.clone().unwrap_or_default(),
        }
    }
}

impl GocycloSettings {
    pub fn to_guff_gocyclo(&self) -> guff_style::GocycloOptions {
        let defaults = guff_style::GocycloOptions::default();
        guff_style::GocycloOptions {
            min_complexity: self.min_complexity.unwrap_or(defaults.min_complexity),
        }
    }
}

impl GocognitSettings {
    pub fn to_guff_gocognit(&self) -> guff_style::GocognitOptions {
        let defaults = guff_style::GocognitOptions::default();
        guff_style::GocognitOptions {
            min_complexity: self.min_complexity.unwrap_or(defaults.min_complexity),
        }
    }
}

impl NestifSettings {
    pub fn to_guff_nestif(&self) -> guff_style::NestifOptions {
        let defaults = guff_style::NestifOptions::default();
        guff_style::NestifOptions {
            min_complexity: self.min_complexity.unwrap_or(defaults.min_complexity),
        }
    }
}

impl DogsledSettings {
    pub fn to_guff_dogsled(&self) -> guff_style::DogsledOptions {
        let defaults = guff_style::DogsledOptions::default();
        guff_style::DogsledOptions {
            max_blank_identifiers: self
                .max_blank_identifiers
                .unwrap_or(defaults.max_blank_identifiers),
        }
    }
}

impl FunlenSettings {
    pub fn to_guff_funlen(&self) -> guff_style::FunlenOptions {
        let defaults = guff_style::FunlenOptions::default();
        guff_style::FunlenOptions {
            // ≤0 disables that limit (ultraware/funlen + golangci convention).
            lines: match self.lines {
                Some(n) if n <= 0 => usize::MAX,
                Some(n) => n as usize,
                None => defaults.lines,
            },
            statements: match self.statements {
                Some(n) if n <= 0 => usize::MAX,
                Some(n) => n as usize,
                None => defaults.statements,
            },
            ignore_comments: self.ignore_comments.unwrap_or(defaults.ignore_comments),
        }
    }
}

impl CyclopSettings {
    pub fn to_guff_cyclop(&self) -> guff_style::CyclopOptions {
        let defaults = guff_style::CyclopOptions::default();
        guff_style::CyclopOptions {
            max_complexity: self.max_complexity.unwrap_or(defaults.max_complexity),
            package_average: self.package_average.unwrap_or(defaults.package_average),
            skip_tests: self.skip_tests.unwrap_or(defaults.skip_tests),
        }
    }
}

impl LllSettings {
    pub fn to_guff_lll(&self) -> guff_style::LllOptions {
        let defaults = guff_style::LllOptions::default();
        guff_style::LllOptions {
            line_length: self.line_length.unwrap_or(defaults.line_length),
            tab_width: self.tab_width.unwrap_or(defaults.tab_width),
        }
    }
}

impl NakedretSettings {
    pub fn to_guff_nakedret(&self) -> guff_style::NakedretOptions {
        let defaults = guff_style::NakedretOptions::default();
        guff_style::NakedretOptions {
            max_func_lines: self.max_func_lines.unwrap_or(defaults.max_func_lines),
            ..defaults
        }
    }
}

impl NlreturnSettings {
    pub fn to_guff_nlreturn(&self) -> guff_style::NlreturnOptions {
        let defaults = guff_style::NlreturnOptions::default();
        guff_style::NlreturnOptions {
            block_size: self.block_size.unwrap_or(defaults.block_size),
        }
    }
}

impl PredeclaredSettings {
    pub fn to_guff_predeclared(&self) -> guff_style::PredeclaredOptions {
        let defaults = guff_style::PredeclaredOptions::default();
        guff_style::PredeclaredOptions {
            ignore: if self.ignore.is_empty() {
                defaults.ignore
            } else {
                self.ignore.clone()
            },
            qualified: self.qualified.unwrap_or(defaults.qualified),
            mode: predeclared_mode(&self.mode),
        }
    }
}

/// golangci `modeToString`: `declare` → `d`, `shadow` → `s`, anything else is
/// warned about and dropped; nothing left (or no `mode:`) means `s`.
fn predeclared_mode(modes: &[String]) -> String {
    let mut out = String::new();
    for m in modes {
        match m.as_str() {
            "declare" => out.push('d'),
            "shadow" => out.push('s'),
            _ => eprintln!("level=warning msg=\"[linter] predeclared: unsupported mode {m:?}\""),
        }
    }
    if out.is_empty() {
        "s".to_string()
    } else {
        out
    }
}

impl WhitespaceSettings {
    pub fn to_guff_whitespace(&self) -> guff_style::WhitespaceOptions {
        let defaults = guff_style::WhitespaceOptions::default();
        guff_style::WhitespaceOptions {
            multi_if: self.multi_if.unwrap_or(defaults.multi_if),
            multi_func: self.multi_func.unwrap_or(defaults.multi_func),
        }
    }
}

impl MndSettings {
    pub fn to_guff_mnd(&self) -> guff_style::MndOptions {
        // `valueToString`: a list reaches the analyzer as a comma-separated flag.
        let split = |list: &[String]| -> Vec<String> {
            let flag = list.join(",");
            flag.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect()
        };
        guff_style::MndOptions {
            // An empty list leaves the flag at its default.
            checks: match self.checks.as_deref() {
                None | Some([]) => guff_style::MndOptions::default().checks,
                Some(checks) => split(checks),
            },
            ignored_numbers: split(&self.ignored_numbers),
            ignored_files: split(&self.ignored_files),
            ignored_functions: split(&self.ignored_functions),
        }
    }
}

impl PreallocSettings {
    pub fn to_guff_prealloc(&self) -> guff_style::PreallocOptions {
        let defaults = guff_style::PreallocOptions::default();
        guff_style::PreallocOptions {
            simple: self.simple.unwrap_or(defaults.simple),
            range_loops: self.range_loops.unwrap_or(defaults.range_loops),
            for_loops: self.for_loops.unwrap_or(defaults.for_loops),
        }
    }
}

impl TagalignSettings {
    pub fn to_guff_tagalign(&self) -> guff_style::TagalignOptions {
        let defaults = guff_style::TagalignOptions::default();
        guff_style::TagalignOptions {
            align: self.align.unwrap_or(defaults.align),
            sort: self.sort.unwrap_or(defaults.sort),
            order: if self.order.is_empty() {
                defaults.order
            } else {
                self.order.clone()
            },
            strict: self.strict.unwrap_or(defaults.strict),
        }
    }
}

/// What golangci-lint 2.16.0 makes of a `[]string` whose default is `default`:
/// the elements are decoded over the default's, one by one. A null element
/// keeps the default's at its index, and so does every index past the end of
/// the list: `[Foo]` over `[Lock, RLock]` is `[Foo, RLock]`, and `[]` changes
/// nothing. Past the default's end a null is `""`.
fn list_over_default(value: &Option<Vec<Option<String>>>, default: Vec<String>) -> Vec<String> {
    let mut out = default;
    for (i, v) in value.iter().flatten().enumerate() {
        if i == out.len() {
            out.push(String::new());
        }
        if let Some(v) = v {
            out[i].clone_from(v);
        }
    }
    out
}

impl WslSettings {
    pub fn to_guff_wsl(&self) -> guff_style::WslOptions {
        let d = guff_style::WslOptions::default();
        guff_style::WslOptions {
            strict_append: self.strict_append.unwrap_or(d.strict_append),
            allow_assign_and_call: self.allow_assign_and_call.unwrap_or(d.allow_assign_and_call),
            allow_assign_and_anything: self.allow_assign_and_anything.unwrap_or(d.allow_assign_and_anything),
            allow_multiline_assign: self.allow_multiline_assign.unwrap_or(d.allow_multiline_assign),
            force_case_trailing_whitespace: self.force_case_trailing_whitespace.unwrap_or(d.force_case_trailing_whitespace),
            allow_trailing_comment: self.allow_trailing_comment.unwrap_or(d.allow_trailing_comment),
            allow_separated_leading_comment: self.allow_separated_leading_comment.unwrap_or(d.allow_separated_leading_comment),
            allow_cuddle_declarations: self.allow_cuddle_declarations.unwrap_or(d.allow_cuddle_declarations),
            allow_cuddle_with_calls: list_over_default(
                &self.allow_cuddle_with_calls,
                d.allow_cuddle_with_calls,
            ),
            allow_cuddle_with_rhs: list_over_default(
                &self.allow_cuddle_with_rhs,
                d.allow_cuddle_with_rhs,
            ),
            allow_cuddle_used_in_block: self.allow_cuddle_used_in_block.unwrap_or(d.allow_cuddle_used_in_block),
            force_err_cuddling: self.force_err_cuddling.unwrap_or(d.force_err_cuddling),
            error_variable_names: list_over_default(
                &self.error_variable_names,
                d.error_variable_names,
            ),
            force_short_decl_cuddling: self.force_short_decl_cuddling.unwrap_or(d.force_short_decl_cuddling),
        }
    }
}

impl PerfsprintSettings {
    pub fn to_guff_perfsprint(&self) -> guff_style::PerfsprintOptions {
        let defaults = guff_style::PerfsprintOptions::default();
        guff_style::PerfsprintOptions {
            integer_format: self.integer_format.unwrap_or(defaults.integer_format),
            int_conversion: self.int_conversion.unwrap_or(defaults.int_conversion),
            error_format: self.error_format.unwrap_or(defaults.error_format),
            err_error: self.err_error.unwrap_or(defaults.err_error),
            errorf: self.errorf.unwrap_or(defaults.errorf),
            string_format: self.string_format.unwrap_or(defaults.string_format),
            sprintf1: self.sprintf1.unwrap_or(defaults.sprintf1),
            strconcat: self.strconcat.unwrap_or(defaults.strconcat),
            bool_format: self.bool_format.unwrap_or(defaults.bool_format),
            hex_format: self.hex_format.unwrap_or(defaults.hex_format),
            concat_loop: self.concat_loop.unwrap_or(defaults.concat_loop),
            loop_other_ops: self.loop_other_ops.unwrap_or(defaults.loop_other_ops),
        }
    }
}

impl GoconstSettings {
    pub fn to_guff_goconst(&self) -> guff_style::GoconstOptions {
        let defaults = guff_style::GoconstOptions::default();
        let mut ignore_strings = self.ignore_string_values.clone();
        // golangci migrates deprecated `ignore-strings` into the list form.
        if let Some(legacy) = self.ignore_strings.as_ref() {
            if !legacy.is_empty() && !ignore_strings.iter().any(|p| p == legacy) {
                ignore_strings.push(legacy.clone());
            }
        }
        // `runGoconst`: `ignore-calls` (deprecated, default true) only
        // matters as the way to *un*-exclude calls — false with exclude-types
        // exactly `[call]` empties the list. Any other combination is
        // exclude-types alone.
        let mut exclude: Vec<String> = self
            .exclude_types
            .clone()
            .unwrap_or_else(|| vec!["Call".to_string()]);
        if !self.ignore_calls.unwrap_or(true)
            && exclude.len() == 1
            && exclude[0].eq_ignore_ascii_case("call")
        {
            exclude.clear();
        }
        let mut exclude_types = Vec::new();
        let mut exclude_types_error = None;
        for k in &exclude {
            match guff_style::GoconstExcludeType::parse(k) {
                Some(t) => exclude_types.push(t),
                None => {
                    exclude_types_error.get_or_insert_with(|| k.clone());
                }
            }
        }
        guff_style::GoconstOptions {
            min_len: self.min_len.unwrap_or(defaults.min_len),
            min_occurrences: self.min_occurrences.unwrap_or(defaults.min_occurrences),
            exclude_types,
            exclude_types_error,
            ignore_functions: self.ignore_functions.clone(),
            ignore_map_keys: self.ignore_map_keys.unwrap_or(defaults.ignore_map_keys),
            eval_const_expressions: self
                .eval_const_expressions
                .unwrap_or(defaults.eval_const_expressions),
            ignore_tests: self.ignore_tests.unwrap_or(defaults.ignore_tests),
            match_constant: self.match_constant.unwrap_or(defaults.match_constant),
            find_duplicates: self.find_duplicates.unwrap_or(defaults.find_duplicates),
            numbers: self.numbers.unwrap_or(defaults.numbers),
            number_min: self.min.unwrap_or(defaults.number_min),
            number_max: self.max.unwrap_or(defaults.number_max),
            ignore_strings,
        }
    }
}

impl CopyloopvarSettings {
    pub fn to_guff_copyloopvar(&self) -> guff_style::CopyloopvarOptions {
        let defaults = guff_style::CopyloopvarOptions::default();
        guff_style::CopyloopvarOptions {
            check_alias: self.check_alias.unwrap_or(defaults.check_alias),
        }
    }
}

impl UnconvertSettings {
    pub fn to_guff_unconvert(&self) -> guff_style::UnconvertOptions {
        let defaults = guff_style::UnconvertOptions::default();
        guff_style::UnconvertOptions {
            fast_math: self.fast_math.unwrap_or(defaults.fast_math),
            safe: self.safe.unwrap_or(defaults.safe),
        }
    }
}

impl ExhaustructSettings {
    pub fn to_guff_exhaustruct(&self) -> guff_style::ExhaustructOptions {
        let defaults = guff_style::ExhaustructOptions::default();
        guff_style::ExhaustructOptions {
            include: self.include.clone(),
            exclude: self.exclude.clone(),
            allow_empty: self.allow_empty.unwrap_or(defaults.allow_empty),
            allow_empty_rx: self.allow_empty_rx.clone(),
            allow_empty_returns: self
                .allow_empty_returns
                .unwrap_or(defaults.allow_empty_returns),
            allow_empty_declarations: self
                .allow_empty_declarations
                .unwrap_or(defaults.allow_empty_declarations),
        }
    }
}

impl ExhaustructV5Settings {
    pub fn to_guff_exhaustruct_v5(&self) -> guff_style::ExhaustructV5Options {
        guff_style::ExhaustructV5Options {
            enforce_patterns: self.enforce_patterns.clone(),
            ignore_patterns: self.ignore_patterns.clone(),
            optional_patterns: self.optional_patterns.clone(),
            allow_empty: self.allow_empty.unwrap_or(false),
            allow_empty_patterns: self.allow_empty_patterns.clone(),
            allow_empty_returns: self.allow_empty_returns.unwrap_or(false),
            allow_empty_declarations: self.allow_empty_declarations.unwrap_or(false),
            allow_empty_blank_assignments: self.allow_empty_blank_assignments.unwrap_or(false),
            explicit_mode: self.explicit_mode.unwrap_or(false),
        }
    }
}

/// `linters.settings.exhaustive.check` as golangci-lint 2.16.0 decodes it.
/// A scalar is split at `,` (viper). A list is decoded by mapstructure *into*
/// the default `[switch]` without zeroing it first, so a `null` entry keeps
/// whatever the default holds at that index: `switch` at index 0, `""` after
/// it. That makes `[~]` and `[~, switch]` valid, and `[switch, ~]` an
/// `unknown element ""`.
fn exhaustive_check_seq<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_yaml::Value::deserialize(deserializer)?;
    let list: Vec<Option<String>> =
        crate::weak::from_value(value).map_err(serde::de::Error::custom)?;
    Ok(list
        .into_iter()
        .enumerate()
        .map(|(i, s)| match s {
            Some(s) => s,
            None if i == 0 => "switch".to_owned(),
            None => String::new(),
        })
        .collect())
}

/// exhaustive v0.18.0 `parseSyntaxElements`: the `-check` flag value as
/// `syntaxElementsFlag.Set` receives it (golangci joins the list with `,`).
fn exhaustive_parse_syntax_elements(arg: &str) -> Result<Vec<&str>, String> {
    if arg.is_empty() {
        return Err("empty string".to_owned());
    }
    let mut ret = Vec::new();
    for v in arg.split(',') {
        match v {
            "switch" | "mapliteral" | "typeswitch" => {
                if !ret.contains(&v) {
                    ret.push(v);
                }
            }
            _ => {
                return Err(format!(
                    "unknown element {}",
                    guff_gostd::strconv::quote(v)
                ))
            }
        }
    }
    Ok(ret)
}

impl ExhaustiveSettings {
    /// golangci-lint 2.16.0 `exhaustive.New`: the deprecated keys are warned
    /// about and folded into their replacements, `map` in `check` is read as
    /// `mapliteral`, and a deprecated pattern string is passed on only when
    /// non-empty (an empty regexp would match every name). A `check` value
    /// the flag rejects becomes `config_error` (the linter's pre-run
    /// failure). A pattern that does not compile is upstream's flag error;
    /// guff drops that pattern.
    pub fn to_guff_exhaustive(&self) -> guff_style::ExhaustiveOptions {
        fn warn(msg: &str) {
            eprintln!("level=warning msg=\"[linter] exhaustive: {msg}\"");
        }
        let defaults = guff_style::ExhaustiveOptions::default();
        let explicit_switch = self.explicit_exhaustive_switch.unwrap_or(false);
        let explicit_map = self.explicit_exhaustive_map.unwrap_or(false);
        if explicit_switch {
            warn("the option 'explicit-exhaustive-switch' has been replaced by 'explicit-exhaustive'.");
        }
        if explicit_map {
            warn("the option 'explicit-exhaustive-map' has been replaced by 'explicit-exhaustive'.");
        }
        let (mut check_switch, mut check_map, mut check_type_switch) = (
            defaults.check_switch,
            defaults.check_map,
            defaults.check_type_switch,
        );
        let mut config_error = None;
        if !self.check.is_empty() {
            let checks: Vec<&str> = self
                .check
                .iter()
                .map(|c| {
                    if c == "map" {
                        warn("the value 'map' has been replaced by 'mapliteral'.");
                        "mapliteral"
                    } else {
                        c.as_str()
                    }
                })
                .collect();
            match exhaustive_parse_syntax_elements(&checks.join(",")) {
                Ok(elements) => {
                    check_switch = elements.contains(&"switch");
                    check_map = elements.contains(&"mapliteral");
                    check_type_switch = elements.contains(&"typeswitch");
                }
                Err(e) => {
                    // `configureAnalyzer` prints the value with `%q`.
                    let value = checks
                        .iter()
                        .map(|s| guff_gostd::strconv::quote(s))
                        .collect::<Vec<_>>()
                        .join(" ");
                    config_error = Some(format!(
                        "failed to configure analyzer exhaustive: failed to set analyzer \
                         setting \"check\" with value [{value}]: {e}"
                    ));
                }
            }
        }
        let mut ignore_constants = Vec::new();
        if let Some(s) = self.ignore_enum_members.as_deref().filter(|s| !s.is_empty()) {
            warn("the option 'ignore-enum-members' has been replaced by 'ignore-constants'.");
            ignore_constants.push(s.to_string());
        }
        ignore_constants.extend(self.ignore_constants.iter().cloned());
        let mut ignore_types = Vec::new();
        if let Some(s) = self.ignore_enum_types.as_deref().filter(|s| !s.is_empty()) {
            warn("the option 'ignore-enum-types' has been replaced by 'ignore-types'.");
            ignore_types.push(s.to_string());
        }
        ignore_types.extend(self.ignore_types.iter().cloned());
        guff_style::ExhaustiveOptions {
            check_switch,
            check_map,
            check_type_switch,
            default_signifies_exhaustive: self
                .default_signifies_exhaustive
                .unwrap_or(defaults.default_signifies_exhaustive),
            default_case_required: self
                .default_case_required
                .unwrap_or(defaults.default_case_required),
            case_nil_required: self
                .case_nil_required
                .unwrap_or(defaults.case_nil_required),
            explicit_exhaustive: self.explicit_exhaustive.unwrap_or(false)
                || explicit_switch
                || explicit_map,
            package_scope_only: self
                .package_scope_only
                .unwrap_or(defaults.package_scope_only),
            only_iota_constants: self
                .only_iota_constants
                .unwrap_or(defaults.only_iota_constants),
            disregard_constants_bitwise: self
                .disregard_constants_bitwise
                .unwrap_or(defaults.disregard_constants_bitwise),
            only_types: self.only_types.clone(),
            ignore_types,
            ignore_constants,
            config_error,
        }
    }
}

impl MusttagSettings {
    pub fn to_guff_musttag(&self) -> guff_style::MusttagOptions {
        guff_style::MusttagOptions {
            functions: self
                .functions
                .iter()
                .filter(|f| !f.name.is_empty() && !f.tag.is_empty())
                .map(|f| guff_style::MusttagFunc {
                    name: f.name.clone(),
                    tag: f.tag.clone(),
                    arg_pos: f.arg_pos,
                })
                .collect(),
        }
    }
}

impl LoggercheckSettings {
    pub fn to_guff_loggercheck(&self) -> guff_style::LoggercheckOptions {
        let defaults = guff_style::LoggercheckOptions::default();
        guff_style::LoggercheckOptions {
            kitlog: self.kitlog.unwrap_or(defaults.kitlog),
            klog: self.klog.unwrap_or(defaults.klog),
            logr: self.logr.unwrap_or(defaults.logr),
            slog: self.slog.unwrap_or(defaults.slog),
            zap: self.zap.unwrap_or(defaults.zap),
            require_string_key: self.require_string_key,
            no_printf_like: self.no_printf_like,
            rules: self.rules.clone(),
        }
    }
}

impl SloglintSettings {
    pub fn to_guff_sloglint(&self) -> guff_style::SloglintOptions {
        guff_style::SloglintOptions {
            no_mixed_args: self.no_mixed_args,
            kv_only: self.kv_only,
            attr_only: self.attr_only,
            no_global: self.no_global.clone().filter(|s| !s.is_empty()),
            context: self.context.clone().filter(|s| !s.is_empty()),
            static_msg: self.static_msg,
            msg_style: self.msg_style.clone().filter(|s| !s.is_empty()),
            no_raw_keys: self.no_raw_keys,
            key_naming_case: self.key_naming_case.clone().filter(|s| !s.is_empty()),
            allowed_keys: self.allowed_keys.clone(),
            forbidden_keys: self.forbidden_keys.clone(),
            args_on_sep_lines: self.args_on_sep_lines,
            custom_funcs: self
                .custom_funcs
                .iter()
                .map(|f| guff_style::SloglintFunc {
                    name: f.name.clone(),
                    msg_pos: f.msg_pos,
                    args_pos: f.args_pos,
                })
                .collect(),
        }
    }
}

impl TestifylintSettings {
    pub fn to_guff_testifylint(&self) -> guff_style::TestifylintOptions {
        let suite_mode = match self
            .suite_extra_assert_call
            .mode
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("require") => guff_style::SuiteExtraAssertCallMode::Require,
            _ => guff_style::SuiteExtraAssertCallMode::Remove,
        };
        guff_style::TestifylintOptions {
            enable_all: self.enable_all,
            disable_all: self.disable_all,
            enable: self.enable.clone(),
            disable: self.disable.clone(),
            bool_compare_ignore_custom_types: self.bool_compare.ignore_custom_types,
            expected_actual_pattern: self.expected_actual.pattern.clone(),
            time_compare_suppress_calls_pattern: self.time_compare.suppress_calls_pattern.clone(),
            formatter_check_format_string: self.formatter.check_format_string,
            formatter_require_f_funcs: self.formatter.require_f_funcs,
            formatter_require_string_msg: self.formatter.require_string_msg,
            suite_extra_assert_call_mode: suite_mode,
            require_error_fn_pattern: self.require_error.fn_pattern.clone(),
            go_require_ignore_http_handlers: self.go_require.ignore_http_handlers,
        }
    }
}

impl UsetestingSettings {
    pub fn to_guff_usetesting(&self) -> guff_style::UsetestingOptions {
        let defaults = guff_style::UsetestingOptions::default();
        guff_style::UsetestingOptions {
            os_create_temp: self.os_create_temp.unwrap_or(defaults.os_create_temp),
            os_mkdir_temp: self.os_mkdir_temp.unwrap_or(defaults.os_mkdir_temp),
            os_setenv: self.os_setenv.unwrap_or(defaults.os_setenv),
            os_temp_dir: self.os_temp_dir.unwrap_or(defaults.os_temp_dir),
            os_chdir: self.os_chdir.unwrap_or(defaults.os_chdir),
            context_background: self
                .context_background
                .unwrap_or(defaults.context_background),
            context_todo: self.context_todo.unwrap_or(defaults.context_todo),
        }
    }
}

impl UsestdlibvarsSettings {
    pub fn to_guff_usestdlibvars(&self) -> guff_style::UsestdlibvarsOptions {
        let defaults = guff_style::UsestdlibvarsOptions::default();
        guff_style::UsestdlibvarsOptions {
            http_method: self.http_method.unwrap_or(defaults.http_method),
            http_status_code: self
                .http_status_code
                .unwrap_or(defaults.http_status_code),
            time_weekday: self.time_weekday.unwrap_or(defaults.time_weekday),
            time_month: self.time_month.unwrap_or(defaults.time_month),
            time_layout: self.time_layout.unwrap_or(defaults.time_layout),
            crypto_hash: self.crypto_hash.unwrap_or(defaults.crypto_hash),
            default_rpc_path: self
                .default_rpc_path
                .unwrap_or(defaults.default_rpc_path),
            sql_isolation_level: self
                .sql_isolation_level
                .unwrap_or(defaults.sql_isolation_level),
            tls_signature_scheme: self
                .tls_signature_scheme
                .unwrap_or(defaults.tls_signature_scheme),
            constant_kind: self.constant_kind.unwrap_or(defaults.constant_kind),
            time_date_month: self
                .time_date_month
                .unwrap_or(defaults.time_date_month),
        }
    }
}

impl ErrchkjsonSettings {
    pub fn to_guff_errchkjson(&self) -> guff_error::ErrchkjsonOptions {
        // golangci: omit-safe = !check-error-free-encoding
        guff_error::ErrchkjsonOptions {
            omit_safe: !self.check_error_free_encoding,
            report_no_exported: self.report_no_exported,
        }
    }
}

impl WrapcheckSettings {
    pub fn to_guff_wrapcheck(&self) -> guff_error::WrapcheckOptions {
        guff_error::WrapcheckOptions {
            ignore_sigs: self.ignore_sigs.clone(),
            extra_ignore_sigs: self.extra_ignore_sigs.clone(),
            ignore_sig_regexps: self.ignore_sig_regexps.clone(),
            ignore_package_globs: self.ignore_package_globs.clone(),
            ignore_interface_regexps: self.ignore_interface_regexps.clone(),
            report_internal_errors: self.report_internal_errors,
        }
    }
}

impl RowserrcheckSettings {
    pub fn to_guff_rowserrcheck(&self) -> guff_error::RowserrcheckOptions {
        guff_error::RowserrcheckOptions {
            packages: self.packages.clone(),
        }
    }
}

impl FatcontextSettings {
    pub fn to_guff_fatcontext(&self) -> guff_context::FatcontextOptions {
        guff_context::FatcontextOptions {
            check_struct_pointers: self.check_struct_pointers,
            check_loops: self.check_loops,
            check_function_literals: self.check_function_literals,
        }
    }
}

impl BodycloseSettings {
    pub fn to_guff_bodyclose(&self) -> guff_context::BodycloseOptions {
        guff_context::BodycloseOptions {
            check_consumption: self.check_consumption,
        }
    }
}

impl GodotSettings {
    pub fn to_guff_godot(&self) -> guff_comment::GodotOptions {
        let defaults = guff_comment::GodotOptions::default();
        guff_comment::GodotOptions {
            scope: self.scope.clone().unwrap_or(defaults.scope),
            exclude: self.exclude.clone(),
            period: self.period.unwrap_or(defaults.period),
            capital: self.capital.unwrap_or(defaults.capital),
        }
    }
}

impl GodoxSettings {
    pub fn to_guff_godox(&self) -> guff_comment::GodoxOptions {
        guff_comment::GodoxOptions {
            keywords: self.keywords.clone(),
        }
    }
}

impl DupwordSettings {
    pub fn to_guff_dupword(&self) -> guff_comment::DupwordOptions {
        guff_comment::DupwordOptions {
            keywords: self.keywords.clone(),
            ignore: self.ignore.clone(),
            comments_only: self.comments_only.unwrap_or(false),
            skip_raw_strings: self.skip_raw_strings.unwrap_or(false),
        }
    }
}

impl GodoclintSettings {
    pub fn to_guff_godoclint(&self) -> guff_comment::GodoclintOptions {
        let defaults = guff_comment::GodoclintOptions::default();
        guff_comment::GodoclintOptions {
            default: self
                .default_set
                .clone()
                .unwrap_or(defaults.default),
            enable: self.enable.clone(),
            disable: self.disable.clone(),
            max_len_length: self
                .options
                .max_len
                .length
                .unwrap_or(defaults.max_len_length),
            require_doc_ignore_exported: self
                .options
                .require_doc
                .ignore_exported
                .unwrap_or(defaults.require_doc_ignore_exported),
            require_doc_ignore_unexported: self
                .options
                .require_doc
                .ignore_unexported
                .unwrap_or(defaults.require_doc_ignore_unexported),
            start_with_name_include_unexported: self
                .options
                .start_with_name
                .include_unexported
                .unwrap_or(defaults.start_with_name_include_unexported),
        }
    }
}

impl DepguardSettings {
    pub fn to_guff_depguard(&self) -> guff_import::DepguardOptions {
        let mut rules = Vec::new();
        for (name, rule) in &self.rules {
            rules.push(guff_import::DepguardRule {
                name: name.clone(),
                list_mode: guff_import::ListMode::parse(rule.list_mode.as_deref().unwrap_or("")),
                files: rule.files.clone(),
                allow: rule.allow.clone(),
                deny: rule
                    .deny
                    .iter()
                    .map(|d| guff_import::DenyEntry {
                        pkg: d.pkg.clone(),
                        desc: d.desc.clone(),
                    })
                    .collect(),
            });
        }
        guff_import::DepguardOptions { rules }
    }
}

impl GomoddirectivesSettings {
    pub fn to_guff_gomoddirectives(&self) -> guff_import::GomoddirectivesOptions {
        guff_import::GomoddirectivesOptions {
            replace_allow_all: self.replace_allow_all,
            replace_local: self.replace_local,
            replace_allow_list: self.replace_allow_list.clone(),
            retract_allow_no_explanation: self.retract_allow_no_explanation,
            exclude_forbidden: self.exclude_forbidden,
            toolchain_forbidden: self.toolchain_forbidden,
            tool_forbidden: self.tool_forbidden,
            go_debug_forbidden: self.go_debug_forbidden,
            ignore_forbidden: self.ignore_forbidden,
            toolchain_pattern: self.toolchain_pattern.clone(),
            go_version_pattern: self.go_version_pattern.clone(),
            check_module_path: self.check_module_path,
        }
    }
}

impl ModernizeSettings {
    pub fn to_guff_modernize(&self) -> guff_style::ModernizeOptions {
        // Checkers guff implements that golangci-lint's vendored x/tools Suite
        // (v0.50 as of golangci-lint 2.14) does not enable. Disable them by
        // default so finding sets match golangci under the same config.
        // User `disable:` entries remain additive; there is no Suite-extra
        // re-enable knob yet (golangci only exposes `disable`).
        //
        // v0.50 took fmtappendf out ("makes code less clear", golang/go#77581)
        // and put errorsastype, importcomment and reflecttypeassert in.
        const SUITE_EXTRA_OFF: &[&str] = &[
            "slicesdelete", // commented out upstream (not nil-preserving)
            "bloop",        // commented out upstream (may skew benchmarks)
            "fmtappendf",   // commented out upstream since x/tools v0.50
        ];
        let mut disable = self.disable.clone();
        for name in SUITE_EXTRA_OFF {
            if !disable.iter().any(|d| d == *name) {
                disable.push((*name).to_string());
            }
        }
        guff_style::ModernizeOptions { disable }
    }
}

impl GocriticSettings {
    pub fn to_guff_gocritic(&self) -> guff_style::GocriticOptions {
        let mut check_settings = guff_style::GocriticCheckSettings::default();
        if let Some(settings) = &self.settings {
            if let Some(n) = gocritic_param_usize(settings, "tooManyResultsChecker", "maxResults") {
                check_settings.too_many_results_max = n;
            }
            if let Some(n) = gocritic_param_usize(settings, "ifElseChain", "minThreshold") {
                check_settings.if_else_chain_min_threshold = n;
            }
            if let Some(b) = gocritic_param_bool(settings, "unnamedResult", "checkExported") {
                check_settings.unnamed_result_check_exported = b;
            }
            // The three size thresholds are what telegraf moves — `hugeParam`
            // and `rangeValCopy` both to 512 — and guff had all five of these
            // baked in as constants.
            if let Some(n) = gocritic_param_i64(settings, "hugeParam", "sizeThreshold") {
                check_settings.huge_param_size_threshold = n;
            }
            if let Some(n) = gocritic_param_i64(settings, "rangeValCopy", "sizeThreshold") {
                check_settings.range_val_copy_size_threshold = n;
            }
            if let Some(n) = gocritic_param_i64(settings, "rangeExprCopy", "sizeThreshold") {
                check_settings.range_expr_copy_size_threshold = n;
            }
            if let Some(n) = gocritic_param_usize(settings, "nestingReduce", "bodyWidth") {
                check_settings.nesting_reduce_body_width = n;
            }
            if let Some(b) = gocritic_param_bool(settings, "truncateCmp", "skipArchDependent") {
                check_settings.truncate_cmp_skip_arch_dependent = b;
            }
            if let Some(n) = gocritic_param_usize(settings, "commentedOutCode", "minLength") {
                check_settings.commented_out_code_min_length = n;
            }
            if let Some(b) = gocritic_param_bool(settings, "captLocal", "paramsOnly") {
                check_settings.capt_local_params_only = b;
            }
            if let Some(b) = gocritic_param_bool(settings, "elseif", "skipBalanced") {
                check_settings.elseif_skip_balanced = b;
            }
            if let Some(b) = gocritic_param_bool(settings, "rangeValCopy", "skipTestFuncs") {
                check_settings.range_val_copy_skip_test_funcs = b;
            }
            if let Some(b) = gocritic_param_bool(settings, "rangeExprCopy", "skipTestFuncs") {
                check_settings.range_expr_copy_skip_test_funcs = b;
            }
            if let Some(b) = gocritic_param_bool(settings, "underef", "skipRecvDeref") {
                check_settings.underef_skip_recv_deref = b;
            }
        }
        guff_style::GocriticOptions {
            enable_all: self.enable_all,
            disable_all: self.disable_all,
            enabled_checks: self.enabled_checks.clone(),
            disabled_checks: self.disabled_checks.clone(),
            enabled_tags: self.enabled_tags.clone(),
            disabled_tags: self.disabled_tags.clone(),
            check_settings,
            go: self.go.clone(),
        }
    }
}

impl ForbidigoSettings {
    pub fn to_guff_forbidigo(&self) -> guff_style::ForbidigoOptions {
        let defaults = guff_style::ForbidigoOptions::default();
        let forbid = self
            .forbid
            .iter()
            .map(|e| match e {
                ForbidigoForbidEntry::Pattern(p) => guff_style::ForbidigoPattern {
                    pattern: p.clone(),
                    pkg: String::new(),
                    msg: String::new(),
                },
                ForbidigoForbidEntry::Struct(s) => guff_style::ForbidigoPattern {
                    pattern: s.pattern.clone(),
                    pkg: s.pkg.clone(),
                    msg: s.msg.clone(),
                },
            })
            .collect();
        guff_style::ForbidigoOptions {
            forbid,
            exclude_godoc_examples: self
                .exclude_godoc_examples
                .unwrap_or(defaults.exclude_godoc_examples),
            analyze_types: self.analyze_types,
        }
    }
}

impl ImportasSettings {
    pub fn to_guff_importas(&self) -> guff_import::ImportasOptions {
        guff_import::ImportasOptions {
            alias: self
                .alias
                .iter()
                .map(|a| guff_import::ImportasAlias {
                    pkg: a.pkg.clone(),
                    alias: a.alias.clone(),
                })
                .collect(),
            no_unaliased: self.no_unaliased,
            no_extra_aliases: self.no_extra_aliases,
        }
    }
}

impl AsasalintSettings {
    pub fn to_guff_asasalint(&self) -> guff_style::AsasalintOptions {
        guff_style::AsasalintOptions {
            exclude: self.exclude.clone(),
            use_builtin_exclusions: self.use_builtin_exclusions,
        }
    }
}

impl ReassignSettings {
    pub fn to_guff_reassign(&self) -> guff_style::ReassignOptions {
        guff_style::ReassignOptions {
            patterns: self.patterns.clone(),
        }
    }
}

impl RecvcheckSettings {
    pub fn to_guff_recvcheck(&self) -> guff_style::RecvcheckOptions {
        guff_style::RecvcheckOptions {
            disable_builtin: self.disable_builtin,
            exclusions: self.exclusions.clone(),
        }
    }
}

impl ThelperKindSettings {
    fn to_guff(&self) -> guff_style::ThelperKindOptions {
        let defaults = guff_style::ThelperKindOptions::default();
        guff_style::ThelperKindOptions {
            first: self.first.unwrap_or(defaults.first),
            name: self.name.unwrap_or(defaults.name),
            begin: self.begin.unwrap_or(defaults.begin),
        }
    }
}

impl ThelperSettings {
    pub fn to_guff_thelper(&self) -> guff_style::ThelperOptions {
        guff_style::ThelperOptions {
            test: self.test.to_guff(),
            fuzz: self.fuzz.to_guff(),
            benchmark: self.benchmark.to_guff(),
            tb: self.tb.to_guff(),
        }
    }
}

impl IfaceSettings {
    pub fn to_guff_iface(&self) -> guff_style::IfaceOptions {
        guff_style::IfaceOptions {
            enable: self.enable.clone(),
            unused_exclude: self.settings.unused.flag(),
            unusedmethod_exclude: self.settings.unusedmethod.flag(),
        }
    }
}

impl BidichkSettings {
    pub fn to_guff_bidichk(&self) -> guff_style::BidichkOptions {
        let mut names = Vec::new();
        if self.left_to_right_embedding {
            names.push("LEFT-TO-RIGHT-EMBEDDING".into());
        }
        if self.right_to_left_embedding {
            names.push("RIGHT-TO-LEFT-EMBEDDING".into());
        }
        if self.pop_directional_formatting {
            names.push("POP-DIRECTIONAL-FORMATTING".into());
        }
        if self.left_to_right_override {
            names.push("LEFT-TO-RIGHT-OVERRIDE".into());
        }
        if self.right_to_left_override {
            names.push("RIGHT-TO-LEFT-OVERRIDE".into());
        }
        if self.left_to_right_isolate {
            names.push("LEFT-TO-RIGHT-ISOLATE".into());
        }
        if self.right_to_left_isolate {
            names.push("RIGHT-TO-LEFT-ISOLATE".into());
        }
        if self.first_strong_isolate {
            names.push("FIRST-STRONG-ISOLATE".into());
        }
        if self.pop_directional_isolate {
            names.push("POP-DIRECTIONAL-ISOLATE".into());
        }
        guff_style::BidichkOptions {
            disallowed_runes: names,
        }
    }
}

/// `actualRuleName`: `imports-blacklist` runs `imports-blocklist`, with its own
/// arguments. The severity and the excludes are looked up by the rule's real
/// name, so the ones next to the old name have no effect.
fn resolve_imports_blacklist(
    mut rules: Vec<guff_revive::RuleSetting>,
    enable_all_rules: bool,
) -> Vec<guff_revive::RuleSetting> {
    let Some(i) = rules.iter().position(|r| r.name == "imports-blacklist") else {
        return rules;
    };
    let old = rules.remove(i);
    if old.disabled {
        return rules;
    }
    match rules.iter_mut().find(|r| r.name == "imports-blocklist") {
        // With both enabled, upstream leaves it to the order of a map which
        // arguments count.
        Some(rule) if !rule.disabled => {}
        Some(rule) => {
            rule.disabled = false;
            rule.arguments = old.arguments;
        }
        None => rules.push(guff_revive::RuleSetting {
            name: "imports-blocklist".to_string(),
            arguments: old.arguments,
            disabled: false,
            // Not even `revive.severity` reaches it, unless `enable-all-rules`
            // adds an entry under the real name.
            severity: (!enable_all_rules).then(|| "warning".to_string()),
            exclude: Vec::new(),
        }),
    }
    rules
}

fn convert_revive_argument(value: &serde_yaml::Value) -> guff_revive::RuleArgument {
    match value {
        serde_yaml::Value::Number(n) => {
            if let Some(i) = whole_number(value) {
                guff_revive::RuleArgument::Integer(i)
            } else {
                guff_revive::RuleArgument::String(n.to_string())
            }
        }
        serde_yaml::Value::String(s) => guff_revive::RuleArgument::String(s.clone()),
        serde_yaml::Value::Sequence(seq) => {
            guff_revive::RuleArgument::List(seq.iter().map(convert_revive_argument).collect())
        }
        serde_yaml::Value::Mapping(map) => {
            let mut out = std::collections::HashMap::new();
            // Upstream writes the arguments as TOML, where a null sets nothing.
            for (k, v) in map.iter().filter(|(_, v)| !v.is_null()) {
                let key = match k {
                    serde_yaml::Value::String(s) => s.clone(),
                    serde_yaml::Value::Number(n) => n.to_string(),
                    other => format!("{other:?}"),
                };
                out.insert(key, convert_revive_argument(v));
            }
            guff_revive::RuleArgument::Map(out)
        }
        serde_yaml::Value::Bool(b) => guff_revive::RuleArgument::String(b.to_string()),
        serde_yaml::Value::Null => guff_revive::RuleArgument::String(String::new()),
        serde_yaml::Value::Tagged(tagged) => convert_revive_argument(&tagged.value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gosec_perms(yaml: &str) -> guff_style::FilePermOptions {
        let v: serde_yaml::Value = serde_yaml::from_str(yaml).expect("yaml");
        let g: GosecSettings =
            serde_yaml::from_value(v.get("gosec").cloned().expect("gosec")).expect("gosec settings");
        g.to_guff_gosec().file_perms
    }

    /// The `gosec-g104-config` golden measures the first config upstream.
    #[test]
    fn gosec_g104_config_drops_what_the_loader_drops() {
        let opts = |yaml: &str| {
            let g: GosecSettings = serde_yaml::from_str(yaml).expect("gosec settings");
            g.to_guff_gosec().g104
        };
        let got = opts(
            "config:\n  global: {audit: true}\n  g104:\n    fmt: [Fscanf, 3]\n    os: Setenv\n    \
             MR: [Read]\n    bytes.Buffer: [WriteTo]\n",
        );
        assert_eq!(
            got.allow,
            [
                ("fmt".to_string(), vec!["Fscanf".to_string()]),
                ("mr".to_string(), vec!["Read".to_string()]),
            ]
        );
        assert!(got.audit);
        assert!(opts("config: {global: {audit: enabled}}").audit);
        assert!(!opts("config: {global: {audit: \"yes\"}}").audit);
        assert_eq!(opts("config: {global: {nosec: true}}"), Default::default());
    }

    /// The shapes `gosec-config-dotted` and `gosec-config-case` measure upstream.
    #[test]
    fn viper_settings_splits_and_merges_dotted_keys() {
        let got = |yaml: &str| {
            let v: serde_yaml::Mapping = serde_yaml::from_str(yaml).expect("yaml");
            serde_yaml::Value::Mapping(viper_settings(&v))
        };
        let want = |yaml: &str| serde_yaml::from_str::<serde_yaml::Value>(yaml).expect("yaml");
        for (input, expected) in [
            ("G104.fmt: [F]", "g104: {fmt: [F]}"),
            ("{G104: {os: [S]}, G104.fmt: [F]}", "g104: {os: [S], fmt: [F]}"),
            ("G104.bytes.Buffer: [W]", "g104: {bytes: {buffer: [W]}}"),
            // Both spellings of one path: the dotted key, whatever the order.
            ("{global: {audit: false}, global.audit: true}", "global: {audit: true}"),
            ("{global.audit: true, global: {audit: false}}", "global: {audit: true}"),
            // Null leaves the other spelling alone; an empty mapping does not.
            ("{global: {audit: true}, global.audit: null}", "global: {audit: true}"),
            ("{global: {audit: true}, global.audit: {}}", "global: {audit: {}}"),
            ("{G104.fmt: {x: [G]}, G104: {fmt: [F]}}", "g104: {fmt: {x: [G]}}"),
            // Nothing backs these.
            ("{a: null, b: {}, c: {d: null}, e.f: null, g: 1}", "g: 1"),
            // A key that is not lower-case replaces its lower-case twin.
            ("{G104: {fmt: [F]}, g104: {os: [S]}}", "g104: {fmt: [F]}"),
            ("{g104: {os: [S]}, G104: {fmt: [F]}}", "g104: {fmt: [F]}"),
            // Lists are values: their contents keep case and dots.
            ("A: [{B.C: 1}]", "a: [{B.C: 1}]"),
        ] {
            assert_eq!(got(input), want(expected), "{input}");
        }
    }

    /// `gosec-config-types` measures the rejected values upstream.
    #[test]
    fn gosec_g101_numbers_are_strings() {
        let g101 = |yaml: &str| {
            let g: GosecSettings = serde_yaml::from_str(yaml).expect("gosec settings");
            g.to_guff_gosec().g101
        };
        let d = guff_style::G101Options::default();
        for value in ["10", "10.5", "\" 10\"", "\"1__0\"", "\"1e999\"", "\"\"", "[\"10\"]"] {
            assert_eq!(
                g101(&format!("config: {{G101: {{entropy_threshold: {value}}}}}")),
                d,
                "{value}"
            );
        }
        for (value, want) in [("\"10\"", 10.0), ("\"0\"", 0.0), ("\"1_0\"", 10.0), ("\"0x1p3\"", 8.0)] {
            let got = g101(&format!("config: {{G101: {{entropy_threshold: {value}}}}}"));
            assert_eq!(got.entropy_threshold, want, "{value}");
        }
        assert_eq!(g101("config: {G101: {truncate: 40, min_entropy_length: 4}}"), d);
        assert_eq!(g101("config: {G101: {truncate: \"1_0\", min_entropy_length: \" 4\"}}"), d);
        let got = g101("config: {G101: {truncate: \"+40\", min_entropy_length: \"-1\"}}");
        assert_eq!((got.truncate, got.min_entropy_length), (40, 0));
    }

    /// Every row here was read off `golangci-lint run` on the same three
    /// `os.WriteFile` / `os.Mkdir` / `os.Chmod` calls, not from the source.
    #[test]
    fn gosec_file_perm_config_matches_upstream() {
        let d = guff_style::FilePermOptions::default();
        assert_eq!((d.g301, d.g302, d.g306), (0o750, 0o600, 0o600));

        // No config at all: the rule defaults stand.
        assert_eq!(gosec_perms("gosec: {}"), d);

        // A leading zero is octal, because `ParseInt(v, 0, 64)` takes the base
        // from the prefix.
        assert_eq!(
            gosec_perms("gosec:\n  config:\n    G306: \"0644\"\n").g306,
            0o644
        );

        // The key is case-insensitive: golangci lower-cases every mapping key
        // and `toGosecConfig` upper-cases it back.
        assert_eq!(
            gosec_perms("gosec:\n  config:\n    g306: \"0644\"\n").g306,
            0o644
        );

        // No leading zero means decimal — 644, which prints as 01204 and is a
        // *wider* mask than 0644, so it reports strictly more.
        assert_eq!(
            gosec_perms("gosec:\n  config:\n    G306: \"644\"\n").g306,
            644
        );

        // Unquoted spellings that YAML 1.2 calls numbers reach us as
        // `Value::Number`, which is not a string, so the default stands — and
        // that is also what upstream does, because viper hands gosec an `int`
        // and its type switch takes only `int64` or `string`.
        assert_eq!(gosec_perms("gosec:\n  config:\n    G306: 644\n").g306, 0o600);
        assert_eq!(gosec_perms("gosec:\n  config:\n    G306: 0o644\n").g306, 0o600);

        // The one spelling the two YAML layers disagree about: a bare `0644`.
        // YAML 1.2 (serde_yaml) says String("0644"); Go's yaml.v3 says the
        // integer 420, which gosec then ignores. Measured: upstream keeps 0600
        // here and guff applies 0644, so guff reports *fewer* findings for a
        // config written this way. It is indistinguishable from the quoted
        // form once parsed — `"0644"` and `0644` are the same `Value` — and
        // refusing both would break the common, working spelling that
        // buildkit and everyone else uses. Recorded rather than guessed at.
        assert_eq!(
            gosec_perms("gosec:\n  config:\n    G306: 0644\n").g306,
            0o644,
            "known boundary: serde_yaml cannot tell 0644 from \"0644\""
        );

        // A string ParseInt rejects leaves the default.
        assert_eq!(
            gosec_perms("gosec:\n  config:\n    G306: \"bogus\"\n").g306,
            0o600
        );

        // All three rules read their own key, and each keeps its own default.
        let p = gosec_perms("gosec:\n  config:\n    G301: \"0777\"\n    G302: \"0644\"\n");
        assert_eq!((p.g301, p.g302, p.g306), (0o777, 0o644, 0o600));
    }

    #[test]
    fn parse_go_int_base0_follows_strconv() {
        assert_eq!(parse_go_int_base0("0644"), Some(0o644));
        assert_eq!(parse_go_int_base0("644"), Some(644));
        assert_eq!(parse_go_int_base0("0o644"), Some(0o644));
        assert_eq!(parse_go_int_base0("0x1ff"), Some(0x1ff));
        assert_eq!(parse_go_int_base0("0b110"), Some(0b110));
        assert_eq!(parse_go_int_base0("0"), Some(0));
        assert_eq!(parse_go_int_base0("-0644"), Some(-0o644));
        // `_` is a legal separator in Go integer literals.
        assert_eq!(parse_go_int_base0("0o6_44"), Some(0o644));
        // Rejected, so the caller keeps its default.
        assert_eq!(parse_go_int_base0("bogus"), None);
        assert_eq!(parse_go_int_base0("0999"), None); // 9 is not an octal digit
        assert_eq!(parse_go_int_base0(""), None);
        assert_eq!(parse_go_int_base0("0x"), None);
    }

    #[test]
    fn parse_errcheck_check_blank() {
        let yaml: serde_yaml::Value = serde_yaml::from_str(
            r#"
errcheck:
  check-blank: true
  check-type-assertions: true
  disable-default-exclusions: true
  exclude-functions:
    - io.Copy
    - (net/http.ResponseWriter).Write
"#,
        )
        .unwrap();
        let s = LinterSettings::from_yaml(&yaml);
        assert!(s.errcheck.check_blank);
        assert!(s.errcheck.check_type_assertions);
        assert!(s.errcheck.disable_default_exclusions);
        assert_eq!(
            s.errcheck.exclude_functions,
            vec![
                "io.Copy".to_string(),
                "(net/http.ResponseWriter).Write".to_string(),
            ]
        );
    }

    #[test]
    fn staticcheck_checks_disable_one() {
        let settings = StaticcheckSettings {
            checks: Some(vec!["all".into(), "-SA1004".into()]),
            ..StaticcheckSettings::default()
        };
        let names = ["SA1004", "SA1000", "S1000"];
        let analyzers: Vec<&'static Analyzer> = names
            .iter()
            .map(|n| leak_name(n))
            .collect();
        let filtered = filter_staticcheck(&settings, analyzers);
        let kept: Vec<&str> = filtered.iter().map(|a| a.name).collect();
        assert!(!kept.contains(&"SA1004"));
        assert!(kept.contains(&"SA1000"));
        assert!(kept.contains(&"S1000"));
    }

    #[test]
    fn staticcheck_checks_glob_is_a_category_not_a_prefix() {
        // honnef splits a name at its first digit and compares the category, so
        // `S*` is S and not SA / ST. Read as a prefix, `S*` alone would enable
        // everything and `-S*` would empty the linter out.
        let names = ["S1002", "SA1006", "ST1017", "QF1003"];
        let analyzers = || -> Vec<&'static Analyzer> {
            names.iter().map(|n| leak_name(n)).collect()
        };
        let kept = |checks: Vec<&str>| -> Vec<&'static str> {
            let settings = StaticcheckSettings {
                checks: Some(checks.into_iter().map(String::from).collect()),
                ..StaticcheckSettings::default()
            };
            let mut out: Vec<&'static str> =
                filter_staticcheck(&settings, analyzers()).iter().map(|a| a.name).collect();
            out.sort_unstable();
            out
        };

        assert_eq!(kept(vec!["S*"]), vec!["S1002"]);
        assert_eq!(kept(vec!["all", "-S*"]), vec!["QF1003", "SA1006", "ST1017"]);
        // A glob with a digit in it is a plain prefix match instead.
        assert_eq!(kept(vec!["S1*"]), vec!["S1002"]);
        assert_eq!(kept(vec!["SA1*"]), vec!["SA1006"]);
        // `*` is a spelling of `all`.
        assert_eq!(kept(vec!["*"]).len(), 4);
        // Last write wins: the list is a map, not two sets.
        assert_eq!(kept(vec!["-ST1017", "all"]).len(), 4);
        assert_eq!(kept(vec!["all", "-ST1017"]), vec!["QF1003", "S1002", "SA1006"]);
        // A list with no `all` starts from nothing.
        assert_eq!(kept(vec!["SA1006"]), vec!["SA1006"]);
    }

    #[test]
    fn staticcheck_default_checks_turn_off_six_st_checks_and_nothing_else() {
        // golangci's `defaultChecks` is `all` minus ST1000/1003/1016/1020/1021/
        // 1022. SA9003 is *not* on that list, however opinionated "empty
        // branch" reads — and `checks` unset is what most real configs have.
        let names = ["SA9003", "ST1000", "ST1017", "S1002"];
        let analyzers: Vec<&'static Analyzer> = names.iter().map(|n| leak_name(n)).collect();
        let mut kept: Vec<&str> =
            filter_staticcheck(&StaticcheckSettings::default(), analyzers)
                .iter()
                .map(|a| a.name)
                .collect();
        kept.sort_unstable();
        assert_eq!(kept, vec!["S1002", "SA9003", "ST1017"]);
    }

    #[test]
    fn staticcheck_checks_disable_qf_glob() {
        // nats-server OSS hunt: checks: [all, -QF*, -ST1003, -ST1016]
        let settings = StaticcheckSettings {
            checks: Some(vec![
                "all".into(),
                "-QF*".into(),
                "-ST1003".into(),
                "-ST1016".into(),
            ]),
            ..StaticcheckSettings::default()
        };
        let names = ["QF1001", "QF1003", "S1000", "SA1000", "ST1003", "ST1005"];
        let analyzers: Vec<&'static Analyzer> = names.iter().map(|n| leak_name(n)).collect();
        let filtered = filter_staticcheck(&settings, analyzers);
        let kept: Vec<&str> = filtered.iter().map(|a| a.name).collect();
        assert!(!kept.contains(&"QF1001"));
        assert!(!kept.contains(&"QF1003"));
        assert!(!kept.contains(&"ST1003"));
        assert!(kept.contains(&"S1000"));
        assert!(kept.contains(&"SA1000"));
        assert!(kept.contains(&"ST1005"));
    }

    #[test]
    fn parse_revive_rules_settings() {
        let yaml: serde_yaml::Value = serde_yaml::from_str(
            r#"
revive:
  severity: warning
  rules:
    - name: enforce-map-style
      arguments: ["make"]
    - name: comments-density
      arguments: [15]
      severity: error
"#,
        )
        .unwrap();
        let s = LinterSettings::from_yaml(&yaml);
        assert_eq!(s.revive.severity.as_deref(), Some("warning"));
        assert_eq!(s.revive.rules.as_ref().map(|r| r.len()), Some(2));
        assert_eq!(s.revive.rules.as_ref().unwrap()[0].name, "enforce-map-style");
        assert_eq!(
            s.revive.rules.as_ref().unwrap()[1].severity.as_deref(),
            Some("error")
        );
        let bag = s.to_bag();
        let revive = bag
            .get::<guff_revive::Settings>("revive")
            .expect("revive settings");
        assert_eq!(revive.severity.as_deref(), Some("warning"));
        assert!(revive.rule("enforce-map-style").is_some());
        assert_eq!(revive.rule_severity("comments-density"), Some("error"));
        assert_eq!(revive.rule_severity("enforce-map-style"), Some("warning"));
    }

    /// `imports-blacklist` is looked up as `imports-blocklist`, which has the
    /// severity of the block only where `Normalize` gave it an entry.
    #[test]
    fn revive_imports_blacklist_severity() {
        for (block, want) in [
            ("severity: error", "warning"),
            ("severity: error, enable-all-rules: true", "error"),
        ] {
            let yaml = format!(
                "revive: {{{block}, rules: [{{name: imports-blacklist, severity: error, arguments: [os]}}]}}"
            );
            let settings = LinterSettings::from_yaml(&serde_yaml::from_str(&yaml).unwrap());
            let revive = settings.revive.to_guff_revive();
            assert_eq!(revive.rule_severity("imports-blocklist"), Some(want), "{block}");
            assert_eq!(revive.rule_arguments("imports-blocklist").len(), 1, "{block}");
        }
    }

    #[test]
    fn parse_revive_map_arguments() {
        // `arguments: [{allowRegex: "^_"}]` is the shape coredns uses for
        // unused-parameter; it has to survive as a Map, not collapse to a
        // string, or the rule silently runs with its default `^_$`.
        let yaml: serde_yaml::Value = serde_yaml::from_str(
            r#"
revive:
  rules:
    - name: unused-parameter
      arguments:
        - allowRegex: "^_"
"#,
        )
        .unwrap();
        let bag = LinterSettings::from_yaml(&yaml).to_bag();
        let revive = bag
            .get::<guff_revive::Settings>("revive")
            .expect("revive settings");
        let args = revive.rule_arguments("unused-parameter");
        assert_eq!(args.len(), 1, "{args:?}");
        let guff_revive::RuleArgument::Map(map) = &args[0] else {
            panic!("expected a map argument, got {args:?}");
        };
        assert!(
            matches!(map.get("allowRegex"), Some(guff_revive::RuleArgument::String(s)) if s == "^_"),
            "{map:?}"
        );
    }

    /// golangci-lint 2.16.0 + exhaustive v0.18.0: a `check` value
    /// `syntaxElementsFlag.Set` rejects is the linter's pre-run error, with
    /// the value as golangci passes it (`map` already read as `mapliteral`)
    /// printed with `%q`. Every row measured against 2.16.0.
    #[test]
    fn exhaustive_check_values_measured_against_golangci_2_16_0() {
        const PRE: &str = "failed to configure analyzer exhaustive: failed to set analyzer setting \"check\" with value ";
        let cases: &[(&str, Result<(bool, bool, bool), &str>)] = &[
            ("[switch, bogus]", Err(r#"["switch" "bogus"]: unknown element "bogus""#)),
            ("[bogus]", Err(r#"["bogus"]: unknown element "bogus""#)),
            ("[bogus, nope]", Err(r#"["bogus" "nope"]: unknown element "bogus""#)),
            ("[\"\"]", Err(r#"[""]: empty string"#)),
            ("[switch, \"\"]", Err(r#"["switch" ""]: unknown element """#)),
            ("[Switch]", Err(r#"["Switch"]: unknown element "Switch""#)),
            ("[map, bogus]", Err(r#"["mapliteral" "bogus"]: unknown element "bogus""#)),
            ("[\"switch,bogus\"]", Err(r#"["switch,bogus"]: unknown element "bogus""#)),
            ("switch,bogus", Err(r#"["switch" "bogus"]: unknown element "bogus""#)),
            ("\"switch, typeswitch\"", Err(r#"["switch" " typeswitch"]: unknown element " typeswitch""#)),
            ("[switch, ~]", Err(r#"["switch" ""]: unknown element """#)),
            ("[~, ~]", Err(r#"["switch" ""]: unknown element """#)),
            ("[\"switch,typeswitch\"]", Ok((true, false, true))),
            ("[switch, switch]", Ok((true, false, false))),
            ("[map]", Ok((false, true, false))),
            ("[switch, typeswitch, mapliteral]", Ok((true, true, true))),
            ("switch", Ok((true, false, false))),
            ("\"\"", Ok((true, false, false))),
            ("[~]", Ok((true, false, false))),
            ("[~, typeswitch]", Ok((true, false, true))),
            ("[]", Ok((true, false, false))),
        ];
        for (value, want) in cases {
            let yaml: serde_yaml::Value =
                serde_yaml::from_str(&format!("exhaustive:\n  check: {value}\n")).unwrap();
            let o = LinterSettings::from_yaml(&yaml).exhaustive.to_guff_exhaustive();
            match want {
                Err(msg) => assert_eq!(
                    o.config_error.as_deref(),
                    Some(format!("{PRE}{msg}").as_str()),
                    "{value}"
                ),
                Ok((sw, map, ts)) => {
                    assert_eq!(o.config_error, None, "{value}");
                    assert_eq!(
                        (o.check_switch, o.check_map, o.check_type_switch),
                        (*sw, *map, *ts),
                        "{value}"
                    );
                }
            }
        }
    }

    /// golangci-lint 2.15.0 `exhaustive.New`: `map` reads as `mapliteral`,
    /// the three explicit keys are ORed, a deprecated pattern string goes
    /// first and only when non-empty.
    #[test]
    fn exhaustive_settings_fold_deprecated_keys() {
        let yaml: serde_yaml::Value = serde_yaml::from_str(
            r#"
exhaustive:
  check: [map, typeswitch]
  explicit-exhaustive-map: true
  ignore-enum-members: "Old$"
  ignore-constants: ["West$", "Zero$"]
  ignore-enum-types: ""
  ignore-types: ["T$"]
  only-types: ["U$"]
"#,
        )
        .unwrap();
        let o = LinterSettings::from_yaml(&yaml).exhaustive.to_guff_exhaustive();
        assert!(!o.check_switch && o.check_map && o.check_type_switch);
        assert!(o.explicit_exhaustive);
        assert_eq!(o.ignore_constants, vec!["Old$", "West$", "Zero$"]);
        assert_eq!(o.ignore_types, vec!["T$"]);
        assert_eq!(o.only_types, vec!["U$"]);

        let o = LinterSettings::from_yaml(&serde_yaml::from_str("exhaustive: {}").unwrap())
            .exhaustive
            .to_guff_exhaustive();
        assert!(o.check_switch && !o.check_map && !o.check_type_switch);
        assert!(!o.explicit_exhaustive);
        assert!(!o.case_nil_required);

        // golangci 2.16.0 reads `case-nil-required` (its mapstructure tag); the
        // reference yml's `nil-case-required` spelling is not a key it knows.
        let o = LinterSettings::from_yaml(
            &serde_yaml::from_str("exhaustive: {case-nil-required: true}").unwrap(),
        )
        .exhaustive
        .to_guff_exhaustive();
        assert!(o.case_nil_required);
        let o = LinterSettings::from_yaml(
            &serde_yaml::from_str("exhaustive: {nil-case-required: true}").unwrap(),
        )
        .exhaustive
        .to_guff_exhaustive();
        assert!(!o.case_nil_required);
    }

    #[test]
    fn revive_settings_without_rules_match_golangci_empty_set() {
        // golangci-lint: any non-zero revive settings (e.g. confidence) without
        // enable-default-rules / rules list → empty rule set.
        let yaml: serde_yaml::Value = serde_yaml::from_str(
            r#"
revive:
  confidence: 0.8
  severity: error
  enable-all-rules: false
"#,
        )
        .unwrap();
        let s = LinterSettings::from_yaml(&yaml);
        let bag = s.to_bag();
        let revive = bag
            .get::<guff_revive::Settings>("revive")
            .expect("revive settings");
        assert!(
            !revive.rule_enabled(
                "unused-parameter",
                guff_revive::DEFAULT_RULES,
                &[]
            ),
            "customized revive settings must not imply default rules"
        );
        assert!(
            !revive.rule_enabled("exported", guff_revive::DEFAULT_RULES, &[]),
            "customized revive settings must not imply default rules"
        );
    }

    #[test]
    fn revive_settings_absent_keep_default_rules() {
        let yaml: serde_yaml::Value = serde_yaml::from_str("{}",).unwrap();
        let s = LinterSettings::from_yaml(&yaml);
        let bag = s.to_bag();
        let revive = bag
            .get::<guff_revive::Settings>("revive")
            .expect("revive settings");
        assert!(revive.rule_enabled(
            "exported",
            guff_revive::DEFAULT_RULES,
            &[]
        ));
    }

    #[test]
    fn parse_custom_module_settings() {
        let yaml: serde_yaml::Value = serde_yaml::from_str(
            r#"
custom:
  example:
    type: module
    description: find TODOs without an author
    settings:
      one: yes
"#,
        )
        .unwrap();
        let s = LinterSettings::from_yaml(&yaml);
        let cfg = s.custom.get("example").expect("example custom");
        assert_eq!(cfg.type_, "module");
        assert_eq!(cfg.description, "find TODOs without an author");
        let bag = s.to_bag();
        let nested = bag
            .get::<serde_yaml::Value>("example")
            .expect("example settings in bag");
        assert_eq!(
            nested
                .as_mapping()
                .unwrap()
                .get(serde_yaml::Value::String("one".into()))
                .and_then(|v| v.as_str()),
            Some("yes")
        );
    }

    #[test]
    fn govet_disable_all_plus_enable() {
        let settings = GovetSettings {
            disable_all: true,
            enable: vec!["printf".into()],
            ..GovetSettings::default()
        };
        let analyzers: Vec<&'static Analyzer> =
            ["printf", "assign", "shadow"].iter().map(|n| leak_name(n)).collect();
        let filtered = filter_govet(&settings, analyzers);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].name, "printf");
    }

    #[test]
    fn govet_enable_is_checked_before_disable() {
        // `isAnalyzerEnabled` returns true on the `enable` arm before it ever
        // looks at `disable`, so naming an analyzer in both keeps it. Reading
        // the pair as "the set minus the disabled ones" inverts this, and no
        // config in corpus/ names an analyzer twice — cases/govet-enable-wins
        // is the only place it shows.
        let settings = GovetSettings {
            enable: vec!["assign".into()],
            disable: vec!["assign".into(), "shift".into()],
            ..GovetSettings::default()
        };
        let analyzers: Vec<&'static Analyzer> = ["assign", "shift", "printf"]
            .iter()
            .map(|n| leak_name(n))
            .collect();
        let kept: Vec<&str> = filter_govet(&settings, analyzers)
            .iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(kept, vec!["assign", "printf"]);
    }

    #[test]
    fn govet_default_set_is_not_every_analyzer() {
        // guff implements none of the ten non-default passes today, so this is
        // the assertion that stops the first one arriving on by default.
        let analyzers: Vec<&'static Analyzer> = ["printf", "nilness", "shadow", "fieldalignment"]
            .iter()
            .map(|n| leak_name(n))
            .collect();
        let kept: Vec<&str> = filter_govet(&GovetSettings::default(), analyzers)
            .iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(kept, vec!["printf"]);

        // …and that `enable-all` is what turns them on, `enable` naming one
        // being the other way.
        let analyzers: Vec<&'static Analyzer> = ["printf", "nilness", "shadow"]
            .iter()
            .map(|n| leak_name(n))
            .collect();
        let settings = GovetSettings {
            enable_all: true,
            disable: vec!["shadow".into()],
            enable: vec!["shadow".into()],
            ..GovetSettings::default()
        };
        let kept: Vec<&str> = filter_govet(&settings, analyzers)
            .iter()
            .map(|a| a.name)
            .collect();
        // `enable-all` is the first arm: only `disable` survives it, and
        // `enable` is not consulted at all — so `shadow` stays off.
        assert_eq!(kept, vec!["printf", "nilness"]);
    }

    #[test]
    fn run_go_at_least_122_drops_loopclosure() {
        // golangci-lint removes the analyzer from the set (govet.go), so this
        // is not "the check reports nothing": it does not run. The distinction
        // matters because the file's own version can still be below 1.22 — a
        // `go 1.21` module with `run.go: "1.22"` keeps the capture and loses
        // the finding.
        let names = || -> Vec<&'static Analyzer> {
            ["printf", "loopclosure"].iter().map(|n| leak_name(n)).collect()
        };
        let mut settings = LinterSettings::default();

        settings.apply_go_version(Some("1.21"));
        let kept: Vec<&str> = filter_govet(&settings.govet, names())
            .iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(kept, vec!["printf", "loopclosure"]);

        settings.apply_go_version(Some("1.22"));
        let kept: Vec<&str> = filter_govet(&settings.govet, names())
            .iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(kept, vec!["printf"]);

        // Unset means "detect", and what upstream detects is the module's own
        // version — which the analyzer already reads for itself.
        settings.apply_go_version(None);
        assert_eq!(filter_govet(&settings.govet, names()).len(), 2);
    }

    #[test]
    fn go_at_least_follows_hashicorp_go_version() {
        for (v, want) in [
            ("1.22", true),
            ("go1.22", true),
            ("1.22.3", true),
            ("1.23rc1", true),
            ("1.22rc1", false),
            ("1.22-rc.1", false),
            ("1.22.0+meta", true),
            ("v1.23", true),
            ("1.21.13", false),
            ("2", true),
            ("1", false),
            ("", false),
            ("abc", false),
            ("1..22", false),
        ] {
            assert_eq!(go_at_least(v, 1, 22), want, "{v}");
        }
    }

    #[test]
    fn apply_go_version_reaches_every_linter_the_loader_writes() {
        let mut settings = LinterSettings::default();
        settings.apply_go_version(Some("  1.23  "));
        assert_eq!(settings.govet.go.as_deref(), Some("1.23"));
        assert_eq!(settings.revive.go.as_deref(), Some("1.23"));
        assert_eq!(settings.gocritic.go.as_deref(), Some("1.23"));
        assert_eq!(settings.paralleltest.go.as_deref(), Some("1.23"));
        assert!(settings.paralleltest.to_guff_paralleltest().ignore_loop_var);
        settings.apply_go_version(Some("1.21"));
        assert!(!settings.paralleltest.to_guff_paralleltest().ignore_loop_var);
        settings.apply_go_version(Some(""));
        assert_eq!(settings.govet.go, None);
    }

    #[test]
    fn govet_settings_reach_the_findcall_name_flag() {
        let name = |yaml: &str| {
            serde_yaml::from_str::<GovetSettings>(yaml)
                .unwrap()
                .to_guff_findcall()
                .name
        };
        // Unset: the flag keeps its default, the empty string.
        assert_eq!(name("enable: [findcall]"), "");
        assert_eq!(name("settings: {printf: {funcs: [x]}}"), "");
        assert_eq!(name("settings: {findcall: {name: Foo}}"), "Foo");
        // viper lowercases keys, not values.
        assert_eq!(name("settings: {FindCall: {NAME: Foo}}"), "Foo");
        // goanalysis `valueToString`: lists join with `,`, the rest is fmt.Sprint.
        assert_eq!(name("settings: {findcall: {name: [a, 1, true]}}"), "a,1,true");
        assert_eq!(name("settings: {findcall: {name: 12}}"), "12");
        assert_eq!(name("settings: {findcall: {name: false}}"), "false");
        assert_eq!(name("settings: {findcall: {name: ~}}"), "<nil>");
        assert_eq!(name("settings: {findcall: {name: [[a, b], c]}}"), "[a b],c");
        // A repeated-flag key (`<flag>-<X>$`) names the flag before the `-`.
        assert_eq!(name("settings: {findcall: {name-1$: Bar}}"), "Bar");
        assert_eq!(name("settings: {findcall: {name-1: Bar}}"), "");
    }

    #[test]
    fn govet_settings_reach_the_shadow_strict_flag() {
        let strict = |yaml: &str| {
            serde_yaml::from_str::<GovetSettings>(yaml)
                .unwrap()
                .to_guff_shadow()
                .strict
        };
        assert!(!strict("enable: [shadow]"));
        assert!(strict("settings: {shadow: {strict: true}}"));
        assert!(!strict("settings: {shadow: {strict: false}}"));
        assert!(strict("settings: {Shadow: {STRICT: true}}"));
        // `flag.BoolVar` parses with `strconv.ParseBool`.
        assert!(strict("settings: {shadow: {strict: \"1\"}}"));
        assert!(strict("settings: {shadow: {strict: T}}"));
        assert!(!strict("settings: {shadow: {strict: \"0\"}}"));
        // ParseBool rejects these (upstream errors out); guff keeps the default.
        assert!(!strict("settings: {shadow: {strict: yes}}"));
        // `valueToString` joins a list with `,` first: `[true]` is "true".
        assert!(strict("settings: {shadow: {strict: [true]}}"));
        assert!(!strict("settings: {shadow: {strict: [true, false]}}"));
        // Another analyzer's flag of the same name does not leak.
        assert!(!strict("settings: {printf: {strict: true}}"));
    }

    fn leak_name(name: &'static str) -> &'static Analyzer {
        Box::leak(Box::new(Analyzer {
            name,
            doc: "",
            url: "",
            run: noop,
            run_despite_errors: false,
            requires: vec![],
            fact_types: vec![],
        }))
    }

    fn noop(_: &mut guff_analysis::Pass<'_>) -> Result<Option<guff_analysis::AnalysisResult>, guff_analysis::RunError> {
        Ok(None)
    }
}
