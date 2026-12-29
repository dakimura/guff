//! The errors revive refuses `linters.settings.revive` with.
//!
//! golangci-lint builds revive's configuration when the run starts, and a rule
//! that does not take its arguments fails it: `setup revive: …` is logged as an
//! error, revive reports nothing and every other linter carries on.
//!
//! [`error`] is `golinters/revive.getConfig` followed by
//! `reviveConfig.GetLintingRules` (golangci-lint 2.16.0, revive v1.17.1),
//! looking for the error only. Upstream ranges over Go maps, so which of
//! several bad rules it names changes from run to run; here it is the first in
//! the order of the config, and within a map argument in that of the keys.

use std::collections::BTreeMap;

use guff_gostd::regexp::{compile_bytes, CompileResult};
use guff_gostd::strconv::quote;
use guff_revive::{all_rules, is_rule_option, AHEAD_OF_PIN_RULES};
use serde_yaml::Value;

use crate::config::go_regexp_error;
use crate::config_types::go_float;
use crate::settings::ReviveRuleSetting;

/// An argument as a rule receives it. golangci-lint writes the settings as TOML
/// and has revive read them back, which makes every integer an `int64`.
#[derive(Debug, Clone, PartialEq)]
enum Arg {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    List(Vec<Arg>),
    /// A list of nothing but maps, unless it is inside a mixed list: TOML writes
    /// it as `[[tables]]` and reads it back as a `[]map[string]any`, which is
    /// not the `[]any` the rules ask for.
    Tables(Vec<Arg>),
    Map(BTreeMap<String, Arg>),
}

impl Arg {
    /// The TOML round trip of `value`; `inline` inside a value written on one line.
    fn new(value: &Value, inline: bool) -> Result<Self, String> {
        Ok(match value {
            // Only reached for the value of a tag: lists and maps look first.
            Value::Null => return Err(NIL_ELEMENT.to_string()),
            Value::Bool(b) => Self::Bool(*b),
            Value::String(s) => Self::Str(s.clone()),
            Value::Number(n) => match (n.as_i64(), n.as_f64()) {
                (Some(i), _) => Self::Int(i),
                (None, Some(f)) if n.is_f64() => Self::Float(f),
                _ => {
                    return Err(format!(
                        "failed to decode configuration: toml: {n} is out of range for int64"
                    ))
                }
            },
            Value::Sequence(items) => {
                if items.iter().any(Value::is_null) {
                    return Err(NIL_ELEMENT.to_string());
                }
                let tables = !inline && !items.is_empty() && items.iter().all(Value::is_mapping);
                let items =
                    items.iter().map(|v| Self::new(v, !tables)).collect::<Result<_, _>>()?;
                if tables {
                    Self::Tables(items)
                } else {
                    Self::List(items)
                }
            }
            Value::Mapping(map) => {
                let mut out = BTreeMap::new();
                for (key, value) in map {
                    let Some(key) = key.as_str() else {
                        return Err(NON_STRING_KEY.to_string());
                    };
                    if !value.is_null() {
                        out.insert(key.to_string(), Self::new(value, inline)?);
                    }
                }
                Self::Map(out)
            }
            Value::Tagged(tagged) => Self::new(&tagged.value, inline)?,
        })
    }

    /// `%T`.
    fn go_type(&self) -> &'static str {
        match self {
            Self::Str(_) => "string",
            Self::Int(_) => "int64",
            Self::Float(_) => "float64",
            Self::Bool(_) => "bool",
            Self::List(_) => "[]interface {}",
            Self::Tables(_) => "[]map[string]interface {}",
            Self::Map(_) => "map[string]interface {}",
        }
    }

    /// `%v`.
    fn go_value(&self) -> String {
        match self {
            Self::Str(s) => s.clone(),
            Self::Int(i) => i.to_string(),
            Self::Float(f) => go_float(*f),
            Self::Bool(b) => b.to_string(),
            Self::List(items) | Self::Tables(items) => go_values(items),
            Self::Map(map) => {
                let entries: Vec<_> =
                    map.iter().map(|(k, v)| format!("{k}:{}", v.go_value())).collect();
                format!("map[{}]", entries.join(" "))
            }
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    /// `.(int64)`. `serde_yaml` reads `1_000` as a string, where yaml.v3 reads
    /// an integer; it is let through, quoted or not.
    fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            Self::Str(s) => crate::weak::yaml_v3_number(s)?.as_i64(),
            _ => None,
        }
    }

    fn is_bool(&self) -> bool {
        matches!(self, Self::Bool(_))
    }

    fn as_list(&self) -> Option<&[Arg]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    fn as_map(&self) -> Option<&BTreeMap<String, Arg>> {
        match self {
            Self::Map(map) => Some(map),
            _ => None,
        }
    }
}

const NIL_ELEMENT: &str =
    "failed to encode configuration: toml: cannot encode array with nil element";
const NON_STRING_KEY: &str =
    "failed to encode configuration: toml: cannot encode a map with non-string key type";

/// `%v` of a `[]any`.
fn go_values(items: &[Arg]) -> String {
    format!("[{}]", items.iter().map(Arg::go_value).collect::<Vec<_>>().join(" "))
}

/// The error that keeps revive from running with `rules`, as it follows
/// `setup revive: `.
pub(crate) fn error(rules: &[ReviveRuleSetting]) -> Option<String> {
    check(rules).err()
}

fn check(rules: &[ReviveRuleSetting]) -> Result<(), String> {
    let mut configs = Vec::with_capacity(rules.len());
    for (i, rule) in rules.iter().enumerate() {
        // `rawRules` is a map: of two entries with one name the last counts.
        if rules[i + 1..].iter().any(|r| r.name == rule.name) {
            continue;
        }
        let arguments = match Arg::new(&Value::Sequence(rule.arguments.clone()), false)? {
            Arg::List(items) | Arg::Tables(items) => items,
            _ => Vec::new(),
        };
        configs.push((rule, arguments));
    }
    // `RuleConfig.Initialize`
    for (rule, _) in &configs {
        for filter in &rule.exclude {
            if let Some(err) = file_filter_error(filter) {
                return Err(format!("error in config of rule {}: {err}", quote(&rule.name)));
            }
        }
    }
    // `GetLintingRules`
    for (rule, arguments) in &configs {
        let name = match rule.name.as_str() {
            "imports-blacklist" => "imports-blocklist",
            name => name,
        };
        if !all_rules().contains(&name) && !AHEAD_OF_PIN_RULES.contains(&name) {
            return Err(format!("cannot find rule: {}", rule.name));
        }
        if rule.disabled {
            continue;
        }
        configure(name, arguments)
            .map_err(|e| format!("cannot configure rule: {}: {e}", quote(&rule.name)))?;
    }
    Ok(())
}

/// `ParseFileFilter`.
fn file_filter_error(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw == "*" || raw == "~" {
        return None;
    }
    if let Some(pattern) = raw.strip_prefix('~') {
        let err = go_regexp_error(pattern)?;
        return Some(format!("invalid file filter [{raw}], regexp compile error: [{err}]"));
    }
    guff_revive::filefilter::invalid_glob(&raw.replace('\\', "/"))
        .then(|| format!("invalid file filter [{raw}], invalid glob pattern"))
}

/// The `Configure` of the rule `name`. A rule that is not listed takes any
/// arguments, or ignores the ones it does not know.
fn configure(name: &str, args: &[Arg]) -> Result<(), String> {
    let Some(first) = args.first() else { return Ok(()) };
    let ty = first.go_type();
    let value = first.go_value();
    match name {
        "add-constant" => {
            let map = first.as_map().ok_or_else(|| {
                format!("invalid argument to the add-constant rule, expecting a k,v map. Got {ty}")
            })?;
            for (k, v) in map {
                add_constant_option(k, v)?;
            }
        }
        "argument-limit" | "max-control-nesting" | "max-public-structs" => {
            first.as_int().ok_or_else(|| {
                format!("invalid value passed as argument number to the {} rule", quote(name))
            })?;
        }
        "banned-characters" => {
            for arg in args {
                arg.as_str().ok_or_else(|| {
                    format!(
                        "invalid argument for the {name} rule: expecting a string, got {}",
                        arg.go_type()
                    )
                })?;
            }
        }
        "cognitive-complexity" => {
            first.as_int().ok_or_else(|| {
                format!("invalid argument type for cognitive-complexity, expected int64, got {ty}")
            })?;
        }
        "comment-spacings" => {
            for arg in args {
                arg.as_str().ok_or_else(|| {
                    format!(
                        "invalid argument {} for {name}; expected string but got {}",
                        arg.go_value(),
                        arg.go_type()
                    )
                })?;
            }
        }
        "comments-density" => {
            first.as_int().ok_or_else(|| {
                format!("invalid argument for {} rule: argument should be an int, got {ty}", quote(name))
            })?;
        }
        "context-as-argument" => {
            let map = first.as_map().ok_or_else(|| {
                format!("invalid argument to the context-as-argument rule. Expecting a k,v map, got {ty}")
            })?;
            for (k, v) in map {
                if !is_rule_option(k, "allowTypesBefore") {
                    return Err(format!(
                        "invalid argument to the context-as-argument rule. Unrecognized key {k}"
                    ));
                }
                v.as_str().ok_or_else(|| {
                    format!(
                        "invalid argument to the context-as-argument.allowTypesBefore rule. Expecting a string, got {}",
                        v.go_type()
                    )
                })?;
            }
        }
        "cyclomatic" => {
            first.as_int().ok_or_else(|| {
                format!("invalid argument for cyclomatic complexity; expected int but got {ty}")
            })?;
        }
        "defer" => {
            let list = first.as_list().ok_or_else(|| {
                format!("invalid argument '{value}' for 'defer' rule. Expecting []string, got {ty}")
            })?;
            for item in list {
                item.as_str().ok_or_else(|| {
                    format!(
                        "invalid argument '{}' for 'defer' rule. Expecting string, got {}",
                        item.go_value(),
                        item.go_type()
                    )
                })?;
            }
        }
        "dot-imports" => {
            let map = first.as_map().ok_or_else(|| {
                format!("invalid argument to the dot-imports rule. Expecting a k,v map, got {ty}")
            })?;
            for (_, v) in map.iter().filter(|(k, _)| is_rule_option(k, "allowedPackages")) {
                let expected = |kind: &str, v: &Arg| {
                    format!(
                        "invalid argument to the dot-imports rule, {kind} expected. Got '{}' ({})",
                        v.go_value(),
                        v.go_type()
                    )
                };
                for p in v.as_list().ok_or_else(|| expected("[]string", v))? {
                    p.as_str().ok_or_else(|| expected("string", p))?;
                }
            }
        }
        "enforce-map-style" | "enforce-slice-style" => {
            let style = first.as_str().ok_or_else(|| {
                format!("invalid argument '{value}' for '{name}' rule. Expecting string, got {ty}")
            })?;
            let (kind, styles): (_, &[&str]) = if name == "enforce-map-style" {
                ("map", &["any", "make", "literal"])
            } else {
                ("slice", &["any", "make", "literal", "nil"])
            };
            check_style(kind, style, styles)
                .map_err(|e| format!("invalid argument to the {name} rule: {e}"))?;
        }
        "enforce-repeated-arg-type-style" => repeated_arg_type_style(first)?,
        "enforce-switch-style" => {
            for arg in args {
                let option = arg.as_str().ok_or_else(|| {
                    format!(
                        "invalid argument for rule {name}; expected string but got {}",
                        arg.go_type()
                    )
                })?;
                if !is_rule_option(option, "allowNoDefault")
                    && !is_rule_option(option, "allowDefaultNotLast")
                {
                    return Err(format!(
                        r#"invalid argument {} for rule {name}; expected "allowNoDefault" or "allowDefaultNotLast""#,
                        quote(option)
                    ));
                }
            }
        }
        "error-strings" => {
            let invalid: Vec<_> = args
                .iter()
                .filter_map(Arg::as_str)
                .filter(|f| {
                    !f.trim().split_once('.').is_some_and(|(pkg, func)| !pkg.is_empty() && !func.is_empty())
                })
                .collect();
            if !invalid.is_empty() {
                return Err(format!("found invalid custom function: {}", invalid.join(",")));
            }
        }
        "exported" => {
            const FLAGS: &[&str] = &[
                "checkPrivateReceivers",
                "disableStutteringCheck",
                "sayRepetitiveInsteadOfStutters",
                "checkPublicInterface",
                "disableChecksOnConstants",
                "disableChecksOnFunctions",
                "disableChecksOnMethods",
                "disableChecksOnTypes",
                "disableChecksOnVariables",
            ];
            for arg in args {
                let flag = arg.as_str().ok_or_else(|| {
                    format!(
                        "invalid argument for the {name} rule: expecting a string, got {}",
                        arg.go_type()
                    )
                })?;
                if !FLAGS.iter().any(|f| is_rule_option(flag, f)) {
                    return Err(format!("unknown configuration flag {flag} for {name} rule"));
                }
            }
        }
        "file-header" => {
            // The regular expression is compiled per file, not here.
            first.as_str().ok_or_else(|| {
                format!(
                    r#"invalid argument for "file-header" rule: argument should be a string, got {ty}"#
                )
            })?;
        }
        "file-length-limit" => {
            let map = first.as_map().ok_or_else(|| {
                format!(r#"invalid argument to the "file-length-limit" rule. Expecting a k,v map, got {ty}"#)
            })?;
            for (k, v) in map {
                let (what, need, ok) = if is_rule_option(k, "max") {
                    ("max lines", "positive int64", v.as_int().is_some_and(|n| n >= 0))
                } else if is_rule_option(k, "skipComments") {
                    ("skip comments", "bool", v.is_bool())
                } else if is_rule_option(k, "skipBlankLines") {
                    ("skip blank lines", "bool", v.is_bool())
                } else {
                    continue;
                };
                if !ok {
                    return Err(format!(
                        r#"invalid configuration value for {what} in "file-length-limit" rule; need {need} but got {}"#,
                        v.go_type()
                    ));
                }
            }
        }
        "filename-format" => {
            if args.len() > 1 {
                return Err(format!(
                    "rule {} expects only one argument, got {} {}",
                    quote(name),
                    args.len(),
                    go_values(args)
                ));
            }
            let format = first.as_str().ok_or_else(|| {
                format!("rule {} expects a string argument, got {value} of type {ty}", quote(name))
            })?;
            if let Some(err) = go_regexp_error(format) {
                return Err(format!(
                    "rule {} expects a valid regexp argument, got error for {format}: {err}",
                    quote(name)
                ));
            }
        }
        "function-length" => {
            let [statements, lines] = args else {
                return Err(format!(
                    r#"invalid configuration for "function-length" rule, expected 2 arguments but got {}"#,
                    args.len()
                ));
            };
            for (what, arg) in [("statements", statements), ("lines", lines)] {
                let n = arg.as_int().ok_or_else(|| {
                    format!(
                        r#"invalid configuration value for max {what} in "function-length" rule; need int64 but got {}"#,
                        arg.go_type()
                    )
                })?;
                if n < 0 {
                    // Both say "statements".
                    return Err(format!(
                        r#"the configuration value for max statements in "function-length" rule cannot be negative, got {n}"#
                    ));
                }
            }
        }
        "function-result-limit" => {
            let n = first.as_int().ok_or_else(|| {
                format!(r#"invalid value passed as return results number to the "function-result-limit" rule; need int64 but got {ty}"#)
            })?;
            if n < 0 {
                return Err(r#"the value passed as return results number to the "function-result-limit" rule cannot be negative"#.to_string());
            }
        }
        "identical-switch-branches" => {
            let map = first.as_map().ok_or_else(|| {
                format!("invalid argument to the {name} rule. Expecting a k,v map, got {ty}")
            })?;
            for (k, v) in map {
                if !is_rule_option(k, "allowIdenticalDefault") {
                    return Err(format!(
                        r#"invalid argument {} for rule {name}; expected "allow-identical-default""#,
                        quote(k)
                    ));
                }
                if !v.is_bool() {
                    return Err(format!(
                        "invalid configuration value for {} in {name} rule; need bool but got {}",
                        quote(k),
                        v.go_type()
                    ));
                }
            }
        }
        "import-alias-naming" => match first {
            Arg::Str(_) => import_alias_regex("allowRegexp", first)?,
            Arg::Map(map) => {
                for (k, v) in map {
                    if is_rule_option(k, "allowRegex") {
                        import_alias_regex("allowRegexp", v)?;
                    } else if is_rule_option(k, "denyRegex") {
                        import_alias_regex("denyRegexp", v)?;
                    } else {
                        return Err(format!("invalid map key for 'import-alias-naming' rule. Expecting 'allowRegex' or 'denyRegex', got {k}"));
                    }
                }
            }
            _ => {
                return Err(format!("invalid argument '{value}' for 'import-alias-naming' rule. Expecting string or map[string]string, got {ty}"));
            }
        },
        "imports-blocklist" => {
            for arg in args {
                let path = arg.as_str().ok_or_else(|| {
                    format!(
                        "invalid argument to the imports-blocklist rule. Expecting a string, got {}",
                        arg.go_type()
                    )
                })?;
                let double_star = guff_analysis::regex_cache::cached_regex(r"/?\*\*/?").expect("valid regex");
                let pattern = double_star.replace_all(path, regex::NoExpand(r"(\W|\w)*"));
                if let Some(err) = go_regexp_error(&format!("(?m)\"{pattern}\"$")) {
                    return Err(format!("invalid argument to the imports-blocklist rule. Expecting {} to be a valid regular expression, got: {err}", quote(path)));
                }
            }
        }
        "line-length-limit" => line_length_limit(first)?,
        "package-directory-mismatch" => {
            let map = first.as_map().ok_or_else(|| {
                format!("invalid argument type: expected map[string]any, got {ty}")
            })?;
            for (k, v) in map {
                if !is_rule_option(k, "ignoreDirectories") {
                    return Err(format!("unknown argument {k} for {name} rule"));
                }
                let dirs = v.as_list().ok_or_else(|| {
                    format!(
                        "invalid value {} for argument {k} of rule {name}, expected []string got {}",
                        v.go_value(),
                        v.go_type()
                    )
                })?;
                for dir in dirs {
                    dir.as_str().ok_or_else(|| {
                        format!(
                            "invalid value in {k} argument of rule {name}: expected string, got {}",
                            dir.go_type()
                        )
                    })?;
                }
            }
        }
        "package-naming" => package_naming(args)?,
        "receiver-naming" => {
            let map = first.as_map().ok_or_else(|| {
                format!("unable to get arguments for rule {name}. Expected object of key-value-pairs")
            })?;
            for (k, v) in map {
                if !is_rule_option(k, "maxLength") {
                    return Err(format!("unknown argument {k} for {name} rule"));
                }
                v.as_int().ok_or_else(|| {
                    format!(
                        "invalid value {} for argument {k} of rule {name}, expected integer value got {}",
                        v.go_value(),
                        v.go_type()
                    )
                })?;
            }
        }
        "string-format" => {
            for (i, arg) in args.iter().enumerate() {
                string_format(arg, i)?;
            }
        }
        "struct-tag" => {
            for arg in args {
                arg.as_str().ok_or_else(|| {
                    format!(
                        "invalid argument to the {name} rule. Expecting a string, got {} (of type {})",
                        arg.go_value(),
                        arg.go_type()
                    )
                })?;
            }
        }
        "unchecked-type-assertion" => {
            let map = first.as_map().ok_or_else(|| {
                "unable to get arguments. Expected object of key-value-pairs".to_string()
            })?;
            for (k, v) in map {
                if !is_rule_option(k, "acceptIgnoredAssertionResult") {
                    return Err(format!("unknown argument: {k}"));
                }
                if !v.is_bool() {
                    return Err(format!("unable to parse argument '{k}'. Expected boolean"));
                }
            }
        }
        "unhandled-error" => {
            for arg in args {
                let pattern = arg
                    .as_str()
                    .ok_or_else(|| {
                        format!(
                            "invalid argument to the unhandled-error rule. Expecting a string, got {}",
                            arg.go_type()
                        )
                    })?
                    .trim_matches(' ');
                if pattern.is_empty() {
                    return Err("invalid argument to the unhandled-error rule, expected regular expression must not be empty".to_string());
                }
                if let Some(err) = go_regexp_error(pattern) {
                    return Err(format!(
                        "invalid argument to the unhandled-error rule: regexp {} does not compile: {err}",
                        quote(pattern)
                    ));
                }
            }
        }
        "unused-parameter" => allow_regex(first, "unused-parameter")?,
        "unused-receiver" => allow_regex(first, "[unused-receiver]")?,
        "var-naming" => var_naming(args)?,
        _ => {}
    }
    Ok(())
}

fn add_constant_option(k: &str, v: &Arg) -> Result<(), String> {
    let (ty, value) = (v.go_type(), v.go_value());
    if ["allowFloats", "allowInts", "allowStrs"].iter().any(|o| is_rule_option(k, o)) {
        v.as_str().ok_or_else(|| {
            format!("invalid argument to the add-constant rule, string expected. Got '{value}' ({ty})")
        })?;
    } else if is_rule_option(k, "maxLitCount") {
        const EXPECTING: &str = "invalid argument to the add-constant rule, expecting string representation of an integer. Got";
        let count = v.as_str().ok_or_else(|| format!("{EXPECTING} '{value}' ({ty})"))?;
        count.parse::<i64>().map_err(|_| format!("{EXPECTING} '{value}'"))?;
    } else if is_rule_option(k, "ignoreFuncs") {
        const WHERE: &str = "invalid argument to the ignoreFuncs parameter of add-constant rule";
        let funcs = v
            .as_str()
            .ok_or_else(|| format!("{WHERE}, string expected. Got '{value}' ({ty})"))?;
        for func in funcs.split(',').map(|f| f.trim_matches(' ')) {
            if func.is_empty() {
                return Err(format!("{WHERE}, expected regular expression must not be empty"));
            }
            if let Some(err) = go_regexp_error(func) {
                return Err(format!("{WHERE}: regexp {} does not compile: {err}", quote(func)));
            }
        }
    }
    Ok(())
}

/// `mapStyleFromString` and its siblings; an empty style is `any`.
fn check_style(kind: &str, style: &str, styles: &[&str]) -> Result<(), String> {
    if style.is_empty() || styles.contains(&style) {
        return Ok(());
    }
    Err(format!("invalid {kind} style: {style} (expecting one of [{}])", styles.join(" ")))
}

fn repeated_arg_type_style(arg: &Arg) -> Result<(), String> {
    const RULE: &str = "enforce-repeated-arg-type-style";
    let check = |style: &str| {
        check_style("repeated arg type", style, &["any", "short", "full"])
            .map_err(|e| format!("invalid argument to the {RULE} rule: {e}"))
    };
    match arg {
        Arg::Str(style) => check(style),
        Arg::Map(map) => {
            for (k, v) in map {
                let ty = v.go_type();
                if is_rule_option(k, "funcArgStyle") {
                    check(v.as_str().ok_or_else(|| {
                        format!("invalid map value type for '{RULE}' rule. Expecting string, got {ty}")
                    })?)?;
                } else if is_rule_option(k, "funcRetValStyle") {
                    check(v.as_str().ok_or_else(|| {
                        format!(
                            "invalid map value '{}' for '{RULE}' rule. Expecting string, got {ty}",
                            v.go_value()
                        )
                    })?)?;
                } else {
                    return Err(format!("invalid map key for '{RULE}' rule. Expecting 'funcArgStyle' or 'funcRetValStyle', got {k}"));
                }
            }
            Ok(())
        }
        _ => Err(format!(
            "invalid argument '{}' for '{RULE}' rule. Expecting string or map[string]string, got {}",
            arg.go_value(),
            arg.go_type()
        )),
    }
}

fn import_alias_regex(which: &str, value: &Arg) -> Result<(), String> {
    let pattern = value.as_str().ok_or_else(|| {
        format!(
            "invalid argument '{}' for import-alias-naming {which} rule. Expecting string, got {}",
            value.go_value(),
            value.go_type()
        )
    })?;
    match go_regexp_error(pattern) {
        Some(err) => Err(format!("invalid argument to the import-alias-naming {which} rule. Expecting {} to be a valid regular expression, got: {err}", quote(pattern))),
        None => Ok(()),
    }
}

fn line_length_limit(arg: &Arg) -> Result<(), String> {
    let check_max = |n: i64| {
        if n < 0 {
            return Err(
                r#"invalid value passed as argument number to the "line-length-limit" rule"#.to_string(),
            );
        }
        Ok(())
    };
    if let Some(n) = arg.as_int() {
        return check_max(n);
    }
    let map = arg.as_map().ok_or_else(|| {
        format!(
            r#"invalid argument to the "line-length-limit" rule: expecting an integer or an options map, got {}"#,
            arg.go_type()
        )
    })?;
    for (k, v) in map {
        if is_rule_option(k, "max") {
            check_max(v.as_int().ok_or_else(|| {
                format!(
                    r#"invalid value for the "max" option of the "line-length-limit" rule: expecting an integer, got {}"#,
                    v.go_type()
                )
            })?)?;
        } else if is_rule_option(k, "excludes") {
            const WHERE: &str = r#"invalid value in the "excludes" option of the "line-length-limit" rule"#;
            let excludes = v.as_list().ok_or_else(|| {
                format!(
                    r#"invalid value for the "excludes" option of the "line-length-limit" rule: expecting a slice of strings, got {}"#,
                    v.go_type()
                )
            })?;
            for exclude in excludes {
                let pattern = exclude
                    .as_str()
                    .ok_or_else(|| format!("{WHERE}: expecting a string, got {}", exclude.go_type()))?;
                if pattern.is_empty() {
                    return Err(format!("{WHERE}: regular expression must not be empty"));
                }
                if let Some(err) = go_regexp_error(pattern) {
                    return Err(format!("{WHERE}: regexp {} does not compile: {err}", quote(pattern)));
                }
            }
        }
    }
    Ok(())
}

fn package_naming(args: &[Arg]) -> Result<(), String> {
    const WHERE: &str = "invalid argument to the package-naming rule";
    let [arg] = args else {
        return Err(format!(
            "invalid arguments to the package-naming rule: expected at most 1 argument, but got {}",
            args.len()
        ));
    };
    let map = arg
        .as_map()
        .ok_or_else(|| format!("{WHERE}: expecting a k,v map, but got {}", arg.go_type()))?;
    // Which of the options that exclude each other are set.
    let (mut skip_convention, mut convention_regex) = (false, false);
    let (mut skip_common_std, mut check_all_std) = (false, false);
    for (k, v) in map {
        let ty = v.go_type();
        let boolean = |option: &str| match v {
            Arg::Bool(b) => Ok(*b),
            _ => Err(format!("{WHERE}: expecting {option} to be a boolean, but got {ty}")),
        };
        if is_rule_option(k, "skipConventionNameCheck") {
            skip_convention = boolean("skipConventionNameCheck")?;
        } else if is_rule_option(k, "conventionNameCheckRegex") {
            let pattern = v.as_str().ok_or_else(|| {
                format!("{WHERE}: expecting conventionNameCheckRegex to be a string, but got {ty}")
            })?;
            if pattern.is_empty() {
                return Err(format!("{WHERE}: conventionNameCheckRegex cannot be an empty string"));
            }
            if let Some(err) = go_regexp_error(pattern) {
                return Err(format!("{WHERE}: invalid regex for conventionNameCheckRegex: {err}"));
            }
            convention_regex = true;
        } else if is_rule_option(k, "skipTopLevelCheck") {
            boolean("skipTopLevelCheck")?;
        } else if is_rule_option(k, "skipDefaultBadNameCheck") {
            boolean("skipDefaultBadNameCheck")?;
        } else if is_rule_option(k, "checkExtraBadName") {
            boolean("checkExtraBadName")?;
        } else if is_rule_option(k, "userDefinedBadNames") {
            let names = v.as_list().ok_or_else(|| {
                format!("{WHERE}: expecting userDefinedBadNames of type slice of strings, but got {ty}")
            })?;
            for (i, name) in names.iter().enumerate() {
                let name = name.as_str().ok_or_else(|| {
                    format!(
                        "{WHERE}: expecting element {i} of userDefinedBadNames to be a string, but got {}({})",
                        name.go_value(),
                        name.go_type()
                    )
                })?;
                if name.is_empty() {
                    return Err(format!(
                        "{WHERE}: userDefinedBadNames cannot contain empty string (index {i})"
                    ));
                }
            }
        } else if is_rule_option(k, "skipCollisionWithCommonStd") {
            skip_common_std = boolean("skipCollisionWithCommonStd")?;
        } else if is_rule_option(k, "checkCollisionWithAllStd") {
            check_all_std = boolean("checkCollisionWithAllStd")?;
        }
    }
    const BOTH: &str = "invalid configuration for package-naming rule";
    if skip_convention && convention_regex {
        return Err(format!(
            "{BOTH}: skipConventionNameCheck and conventionNameCheckRegex cannot be both set"
        ));
    }
    if skip_common_std && check_all_std {
        return Err(format!(
            "{BOTH}: skipCollisionWithCommonStd and checkCollisionWithAllStd cannot be both set"
        ));
    }
    Ok(())
}

/// `StringFormatRule.parseArgument`.
fn string_format(arg: &Arg, rule: usize) -> Result<(), String> {
    let config_error = |msg: &str, option: i64| {
        Err(format!(
            "invalid configuration for string-format: {msg} [argument {rule}, option {option}]"
        ))
    };
    let Some(items) = arg.as_list() else {
        return config_error("argument is not a slice", 0);
    };
    if items.len() < 2 {
        return config_error(
            "less than two slices found in argument, scope and regex are required",
            items.len() as i64 - 1,
        );
    }
    let mut strings = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let Some(s) = item.as_str() else {
            return config_error("unexpected value, string was expected", i as i64);
        };
        strings.push(s);
    }
    let (scopes, pattern) = (strings[0], strings[1]);
    if scopes.is_empty() {
        return config_error("empty scope provided", 0);
    }
    if pattern.len() < 2 {
        return config_error("regex is too small (regexes should begin and end with '/')", 1);
    }
    for (i, scope) in scopes.split(',').map(str::trim).enumerate() {
        let scope_error = |msg: &str| {
            Err(format!("failed to parse configuration for string-format: {msg} [argument {rule}, option 0, scope index {i}]"))
        };
        if scope.is_empty() {
            return scope_error("empty scope in rule scopes:");
        }
        let syntax = guff_analysis::regex_cache::cached_regex(
            r"^([_A-Za-z][_A-Za-z0-9]*(?:\.[_A-Za-z][_A-Za-z0-9]*)?)(?:\[([0-9]+)\](?:\.([_A-Za-z][_A-Za-z0-9]*))?)?$",
        )
        .expect("valid regex");
        let Some(parts) = syntax.captures(scope) else {
            return scope_error("unable to parse rule scope");
        };
        if parts.get(2).is_some_and(|n| n.as_str().parse::<i64>().is_err()) {
            return scope_error("unable to parse argument number in rule scope");
        }
    }
    // The first and the last byte are taken for slashes, whatever they are.
    // (Upstream crashes on `!/`.)
    let start = if pattern.starts_with('!') { 2 } else { 1 };
    let body = pattern.as_bytes().get(start..pattern.len() - 1).unwrap_or_default();
    if matches!(compile_bytes(body), CompileResult::Invalid(_)) {
        return Err(format!("failed to parse configuration for string-format: unable to compile {pattern} as regexp [argument {rule}, option 1]"));
    }
    Ok(())
}

/// `unused-parameter` and `unused-receiver`: a map with any other key counts as
/// no configuration, whenever that key comes up.
fn allow_regex(arg: &Arg, rule: &str) -> Result<(), String> {
    let Some(map) = arg.as_map() else { return Ok(()) };
    if !map.keys().all(|k| is_rule_option(k, "allowRegex")) {
        return Ok(());
    }
    for v in map.values() {
        let pattern = v.as_str().ok_or_else(|| {
            format!("error configuring {rule} rule: allowRegex is not string but [{}]", v.go_type())
        })?;
        if let Some(err) = go_regexp_error(pattern) {
            return Err(format!(
                "error configuring {rule} rule: allowRegex is not valid regex [{pattern}]: {err}"
            ));
        }
    }
    Ok(())
}

fn var_naming(args: &[Arg]) -> Result<(), String> {
    for (arg, name) in args.iter().zip(["allowlist", "blocklist"]) {
        let ty = arg.go_type();
        let list = arg.as_list().ok_or_else(|| {
            format!("invalid argument to the var-naming rule. Expecting a {name} of type slice with initialisms, got {ty}")
        })?;
        for item in list {
            item.as_str().ok_or_else(|| {
                // The type is the list's.
                format!(
                    "invalid {} values of the var-naming rule. Expecting slice of strings but got element of type {ty}",
                    item.go_value()
                )
            })?;
        }
    }
    let Some(options) = args.get(2) else { return Ok(()) };
    const WHERE: &str =
        "invalid third argument to the var-naming rule. Expecting a options of type slice";
    let list = options.as_list().ok_or_else(|| format!("{WHERE}, got {}", options.go_type()))?;
    let [option] = list else {
        return Err(format!("{WHERE}, of len==1, but {}", list.len()));
    };
    option
        .as_map()
        .ok_or_else(|| format!("{WHERE}, of len==1, with map, but {}", option.go_type()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(yaml: &str) -> Vec<ReviveRuleSetting> {
        serde_yaml::from_str(yaml).expect("rules")
    }

    /// Every rule with every kind of argument, and what golangci-lint said.
    #[test]
    fn arguments_are_refused_like_upstream() {
        let table = include_str!("../tests/testdata/revive-config-errors.txt");
        let mut checked = 0;
        for line in table.lines().filter(|l| !l.starts_with('#')) {
            let fields: Vec<_> = line.split('\t').collect();
            let [name, arguments, want] = fields[..] else { panic!("{line}") };
            let got = error(&rules(&format!("- name: {name}\n  arguments: {arguments}\n")));
            assert_eq!(got.as_deref().unwrap_or("ok"), want, "{name}: {arguments}");
            checked += 1;
        }
        assert!(checked > 500, "{checked}");
    }

    #[test]
    fn the_whole_list_counts() {
        let limit = |args: &str| format!("- {{name: argument-limit, arguments: {args}}}\n");
        let refused = Some(
            r#"cannot configure rule: "argument-limit": invalid value passed as argument number to the "argument-limit" rule"#
                .to_string(),
        );
        // The last entry of a name wins.
        assert_eq!(error(&rules(&(limit("[2]") + &limit("['3']")))), refused);
        assert_eq!(error(&rules(&(limit("['3']") + &limit("[2]")))), None);
        // A disabled rule is not configured, but it has to exist, and its
        // settings are written as TOML with the others.
        let disabled = |rule: &str| error(&rules(&format!("- {{{rule}, disabled: true}}")));
        assert_eq!(disabled("name: argument-limit, arguments: ['3']"), None);
        assert_eq!(disabled("name: argument-limit, arguments: [~]"), Some(NIL_ELEMENT.to_string()));
        assert_eq!(disabled("name: nope"), Some("cannot find rule: nope".to_string()));
        assert_eq!(disabled("arguments: [1]"), Some("cannot find rule: ".to_string()));
        assert_eq!(
            disabled("name: exported, exclude: ['a**b']"),
            Some(r#"error in config of rule "exported": invalid file filter [a**b], invalid glob pattern"#.to_string())
        );
        assert_eq!(
            disabled("name: exported, exclude: [' ~( ']"),
            Some(r#"error in config of rule "exported": invalid file filter [~(], regexp compile error: [error parsing regexp: missing closing ): `(`]"#.to_string())
        );
        assert_eq!(disabled("name: exported, exclude: ['**/a', '*', '~', '', TEST, '(']"), None);
    }
}
