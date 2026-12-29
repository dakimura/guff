//! Revive linter configuration (`linters.settings.revive`).

use std::collections::HashMap;

/// Per-rule configuration entry (mirrors golangci-lint / revive `rules` list items).
#[derive(Debug, Clone, Default)]
pub struct RuleSetting {
    pub name: String,
    pub arguments: Vec<RuleArgument>,
    pub disabled: bool,
    /// Per-rule severity override (`warning`, `error`, …).
    pub severity: Option<String>,
    /// Per-rule file excludes (`lint.RuleConfig.Exclude`). A file the list
    /// matches is skipped **for this rule only**:
    ///
    /// ```go
    /// ruleConfig := rulesConfig[currentRule.Name()]
    /// if ruleConfig.MustExclude(f.Name) { continue }
    /// ```
    ///
    /// See [`crate::filefilter`] for the four pattern forms.
    pub exclude: Vec<String>,
}

/// A single rule argument (string, int, list, or map).
#[derive(Debug, Clone)]
pub enum RuleArgument {
    Integer(i64),
    String(String),
    List(Vec<RuleArgument>),
    Map(HashMap<String, RuleArgument>),
}

/// Revive settings passed through [`guff_analysis::Pass`] or test hooks.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Default severity for failures when a rule does not set one.
    pub severity: Option<String>,
    /// When `None`, only [`super::config::DEFAULT_RULES`] run (golint behaviour).
    /// When `Some`, listed rules (minus `disabled`) run; combined with
    /// [`Self::enable_default_rules`] / [`Self::enable_all_rules`] like golangci-lint.
    pub rules: Option<Vec<RuleSetting>>,
    /// Minimum failure confidence to report (revive default: 0.8).
    pub confidence: Option<f64>,
    /// Accepted and without effect, as in golangci-lint: revive always leaves
    /// generated files out.
    pub ignore_generated_header: bool,
    /// When true, also enable golint-default rules (golangci `enable-default-rules`).
    pub enable_default_rules: bool,
    /// When true, enable all known revive rules (golangci `enable-all-rules`).
    pub enable_all_rules: bool,
    /// Go version the rules are configured with (golangci `run.go`, pushed into
    /// `Settings.Revive.Go` by the loader). `None` = use the module's own
    /// directive. Not a user-settable revive key: upstream tags it
    /// `mapstructure:"-"` and the loader is the only writer.
    pub go: Option<String>,
    /// `directives`: `(name, severity)` of each enabled directive check —
    /// `specify-disable-reason`, `specify-disable-rule`.
    pub directives: Vec<(String, Option<String>)>,
    /// Why upstream does not set revive up with these settings. The linter
    /// reports nothing then; whoever runs it logs the error.
    pub config_error: Option<String>,
}

impl Settings {
    /// Whether the directive check `name` is configured.
    pub fn directive_enabled(&self, name: &str) -> bool {
        self.directives.iter().any(|(n, _)| n == name)
    }

    /// `Failure.SeverityFor`'s directive arm: `error` only when the
    /// directive's own config says so (revive does not normalize directive
    /// severities to the global one).
    pub fn directive_severity(&self, name: &str) -> Option<&str> {
        self.directives
            .iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, s)| s.as_deref())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            severity: None,
            rules: None,
            confidence: None,
            ignore_generated_header: false,
            enable_default_rules: false,
            enable_all_rules: false,
            go: None,
            directives: Vec::new(),
            config_error: None,
        }
    }
}

impl Settings {
    /// Effective confidence threshold (golangci-lint / revive default: 0.8).
    pub fn confidence_threshold(&self) -> f64 {
        self.confidence.unwrap_or(0.8)
    }
    pub fn rule(&self, name: &str) -> Option<&RuleSetting> {
        let rules = self.rules.as_ref()?;
        rules.iter().find(|r| r.name == name)
    }

    pub fn rule_enabled(&self, name: &str, default_rules: &[&str], all_rules: &[&str]) -> bool {
        if let Some(rule) = self.rule(name) {
            return !rule.disabled;
        }
        if self.enable_all_rules {
            return all_rules.contains(&name);
        }
        if self.enable_default_rules {
            return default_rules.contains(&name);
        }
        match &self.rules {
            None => default_rules.contains(&name),
            Some(_) => false,
        }
    }

    pub fn rule_arguments<'a>(&'a self, name: &str) -> &'a [RuleArgument] {
        self.rule(name)
            .map(|r| r.arguments.as_slice())
            .unwrap_or(&[])
    }

    /// Effective severity for `name`: per-rule override, else global default.
    pub fn rule_severity(&self, name: &str) -> Option<&str> {
        if let Some(rule) = self.rule(name) {
            if let Some(sev) = rule.severity.as_deref() {
                if !sev.is_empty() {
                    return Some(sev);
                }
            }
        }
        self.severity.as_deref().filter(|s| !s.is_empty())
    }
}
