//! `guff linters`, `guff formatters` and their `help` forms: golangci-lint's
//! `printLinters` / `printFormatters` and the `--json` documents.

use std::io::{self, Write};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::format::gojson;
use crate::settings::LinterSettings;

/// `linterHelp`: one linter of `linters --json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinterHelp {
    pub name: String,
    pub description: String,
    pub groups: Vec<String>,
    pub fast: bool,
    #[serde(rename = "autoFix")]
    pub auto_fix: bool,
    pub deprecated: bool,
    pub since: String,
    #[serde(rename = "originalURL", default, skip_serializing_if = "String::is_empty")]
    pub original_url: String,
}

/// `formatterHelp`: one formatter of `formatters --json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatterHelp {
    pub name: String,
    pub description: String,
    pub deprecated: bool,
    pub since: String,
    #[serde(rename = "originalURL", default, skip_serializing_if = "String::is_empty")]
    pub original_url: String,
}

/// `lintersHelp` / `formattersHelp`. An empty list is Go's nil slice: `null`.
#[derive(Serialize)]
struct Listing<'a, T> {
    #[serde(rename = "Enabled")]
    enabled: Option<&'a [T]>,
    #[serde(rename = "Disabled")]
    disabled: Option<&'a [T]>,
}

/// What golangci-lint says about its linters, in the order it registers them.
/// To refresh at a pin bump:
/// `golangci-lint help linters --json | jq -c '.[]'`.
pub fn builtin_linters() -> &'static [LinterHelp] {
    static LINTERS: OnceLock<Vec<LinterHelp>> = OnceLock::new();
    LINTERS.get_or_init(|| parse(include_str!("golangci-linters.jsonl")))
}

/// [`builtin_linters`] for the formatters: `help formatters --json`.
pub fn builtin_formatters() -> &'static [FormatterHelp] {
    static FORMATTERS: OnceLock<Vec<FormatterHelp>> = OnceLock::new();
    FORMATTERS.get_or_init(|| parse(include_str!("golangci-formatters.jsonl")))
}

fn parse<T: for<'de> Deserialize<'de>>(lines: &str) -> Vec<T> {
    lines.lines().map(|l| serde_json::from_str(l).expect("an embedded JSON line")).collect()
}

/// Splits the linters by whether `enabled` names them, in registration order.
/// Then come the module plugins the config declares — listed beside a built-in
/// linter of the same name, as upstream — and what only a v1 config can still
/// enable.
pub fn partition_linter_help(
    enabled: &[String],
    settings: &LinterSettings,
) -> (Vec<LinterHelp>, Vec<LinterHelp>) {
    let mut all = builtin_linters().to_vec();
    let mut plugins: Vec<&String> =
        settings.custom.iter().filter(|(_, c)| c.is_module()).map(|(name, _)| name).collect();
    // `linters` leaves out what is named like a formatter.
    plugins.retain(|name| !guff_fmt::is_formatter(name));
    plugins.sort_unstable();
    all.extend(plugins.into_iter().map(|name| other_linter(name, settings)));
    let mut others: Vec<&String> = enabled.iter().collect();
    others.sort_unstable();
    for name in others {
        if !all.iter().any(|l| l.name == *name) {
            all.push(other_linter(name, settings));
        }
    }
    all.into_iter().partition(|l| enabled.contains(&l.name))
}

/// `PluginModuleBuilder.Build`'s `linter.Config`.
fn other_linter(name: &str, settings: &LinterSettings) -> LinterHelp {
    let custom = settings.custom.get(name).filter(|c| c.is_module());
    let description = custom
        .map(|c| format_description(&c.description))
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| linter_description(name));
    let fast = custom.is_some()
        && guff_plugin::instantiated_load_mode(name) == Some(guff_plugin::LoadMode::Syntax);
    let mut groups = vec!["all"];
    if fast {
        groups.push("fast");
    }
    if custom.is_some() {
        groups.push("standard");
    }
    LinterHelp {
        name: name.to_string(),
        description,
        groups: groups.into_iter().map(str::to_string).collect(),
        fast,
        auto_fix: false,
        deprecated: false,
        since: String::new(),
        original_url: custom.and_then(|c| c.original_url.clone()).unwrap_or_default(),
    }
}

/// What `guff linters` says a linter does; empty for one it knows nothing about.
pub fn linter_description(name: &str) -> String {
    match builtin_linters().iter().find(|l| l.name == name) {
        Some(l) => l.description.clone(),
        None => guff_plugin::instantiated_description(name)
            .map(|d| format_description(&d))
            .unwrap_or_default(),
    }
}

/// `formatDescription`: the first line, as a sentence.
fn format_description(desc: &str) -> String {
    let desc = desc.trim();
    let line = desc.split('\n').next().unwrap_or("");
    let mut chars = line.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    // `unicode.ToUpper` maps one rune to one rune.
    let mut upper = first.to_uppercase();
    let first = match (upper.next(), upper.next()) {
        (Some(u), None) => u,
        _ => first,
    };
    let mut out: String = std::iter::once(first).chain(chars).collect();
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

/// `json.NewEncoder(out).Encode(…)` of both lists.
pub fn write_json<T: Serialize>(enabled: &[T], disabled: &[T], out: &mut dyn Write) -> io::Result<()> {
    let some = |list: &[T]| !list.is_empty();
    let listing = Listing {
        enabled: some(enabled).then_some(enabled),
        disabled: some(disabled).then_some(disabled),
    };
    gojson::encode(out, &listing)
}

/// `help … --json`: the bare list.
pub fn write_json_list<T: Serialize>(list: &[T], out: &mut dyn Write) -> io::Result<()> {
    gojson::encode(out, list)
}

/// fatih/color's `Color.Sprint`.
fn paint(color: bool, code: u8, text: &str) -> String {
    if color {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

const RED: u8 = 31;
const GREEN: u8 = 32;
const YELLOW: u8 = 33;
const BLUE: u8 = 34;

/// `color.Green` over the enabled ones.
pub fn enabled_heading(out: &mut dyn Write, color: bool, text: &str) -> io::Result<()> {
    write!(out, "{}", paint(color, GREEN, &format!("{text}:\n")))
}

/// `color.Red` over the disabled ones.
pub fn disabled_heading(out: &mut dyn Write, color: bool, text: &str) -> io::Result<()> {
    write!(out, "{}", paint(color, RED, &format!("\n{text}:\n")))
}

/// `printLinters`: by name, the deprecated ones last.
pub fn write_linters(linters: &[LinterHelp], color: bool, out: &mut dyn Write) -> io::Result<()> {
    let mut sorted: Vec<&LinterHelp> = linters.iter().collect();
    sorted.sort_by(|a, b| (a.deprecated, &a.name).cmp(&(b.deprecated, &b.name)));
    for l in sorted {
        let mut capabilities = Vec::new();
        if l.fast {
            capabilities.push(paint(color, BLUE, "fast"));
        }
        if l.auto_fix {
            capabilities.push(paint(color, GREEN, "auto-fix"));
        }
        let capabilities = if capabilities.is_empty() {
            String::new()
        } else {
            format!(" [{}]", capabilities.join(", "))
        };
        write_entry(out, color, &l.name, l.deprecated, &format!("{}{capabilities}", l.description))?;
    }
    Ok(())
}

/// `printFormatters`.
pub fn write_formatters(formatters: &[FormatterHelp], color: bool, out: &mut dyn Write) -> io::Result<()> {
    let mut sorted: Vec<&FormatterHelp> = formatters.iter().collect();
    sorted.sort_by(|a, b| (a.deprecated, &a.name).cmp(&(b.deprecated, &b.name)));
    for f in sorted {
        write_entry(out, color, &f.name, f.deprecated, &f.description)?;
    }
    Ok(())
}

fn write_entry(out: &mut dyn Write, color: bool, name: &str, deprecated: bool, rest: &str) -> io::Result<()> {
    let mark = if deprecated {
        format!(" [{}]", paint(color, RED, "deprecated"))
    } else {
        String::new()
    };
    writeln!(out, "{}{mark}: {rest}", paint(color, YELLOW, name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{
        deprecation, FAST_LINTER_NAMES, KNOWN_LINTER_NAMES, STANDARD_LINTER_NAMES,
    };
    use crate::settings::CustomLinterConfig;

    fn names<'a>(linters: impl Iterator<Item = &'a LinterHelp>) -> Vec<&'a str> {
        let mut names: Vec<&str> = linters.map(|l| l.name.as_str()).collect();
        names.sort_unstable();
        names
    }

    fn sorted<'a>(names: &[&'a str]) -> Vec<&'a str> {
        let mut names = names.to_vec();
        names.sort_unstable();
        names
    }

    /// guff's own lists say the same as the embedded document.
    #[test]
    fn the_registry_agrees_with_golangci_lint() {
        let all = builtin_linters();
        let in_group = |group: &str| names(all.iter().filter(|l| l.groups.iter().any(|g| g == group)));
        assert_eq!(names(all.iter()), sorted(KNOWN_LINTER_NAMES));
        assert_eq!(in_group("standard"), sorted(STANDARD_LINTER_NAMES));
        assert_eq!(in_group("fast"), sorted(FAST_LINTER_NAMES));
        assert_eq!(names(all.iter().filter(|l| l.fast)), sorted(FAST_LINTER_NAMES));
        for l in all {
            assert_eq!(l.deprecated, deprecation(&l.name).is_some(), "{}", l.name);
        }
        assert!(builtin_formatters().iter().all(|f| guff_fmt::is_formatter(&f.name)));
        assert_eq!(builtin_formatters().len(), 6);
    }

    #[test]
    fn descriptions_are_sentences() {
        for (desc, want) in [
            ("", ""),
            (" \n ", ""),
            ("one", "One."),
            ("One.", "One."),
            ("  first line\nsecond.", "First line."),
            ("élan vital", "Élan vital."),
            ("ßharp", "ßharp."),
        ] {
            assert_eq!(format_description(desc), want, "{desc:?}");
        }
    }

    #[test]
    fn a_module_plugin_follows_the_builtin_linters() {
        let mut settings = LinterSettings::default();
        let custom = CustomLinterConfig {
            type_: "module".into(),
            description: "says <hi>".into(),
            original_url: Some("https://example.com/p".into()),
            ..Default::default()
        };
        settings.custom.insert("plug".into(), custom);
        let (on, off) = partition_linter_help(&["plug".into()], &settings);
        assert_eq!(off.len(), KNOWN_LINTER_NAMES.len());
        let mut out = Vec::new();
        write_json(&on, &[], &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "{\"Enabled\":[{\"name\":\"plug\",\"description\":\"Says \\u003chi\\u003e.\",\
             \"groups\":[\"all\",\"standard\"],\"fast\":false,\"autoFix\":false,\
             \"deprecated\":false,\"since\":\"\",\"originalURL\":\"https://example.com/p\"}],\
             \"Disabled\":null}\n"
        );
    }
}
