//! `output.formats` as golangci-lint v2 reads it
//! (`pkg/config/output_formats.go` and `printers.Printer.Print`).
//!
//! A format is printed when its `path` is set, and only then: `json: {}` or
//! `tab: {colors: false}` selects nothing, and with no path anywhere the
//! report is text on stdout, using whatever `text` options there are. The order
//! is the one `Print` has, not the file's.

use std::path::Path;

use serde::Deserialize;
use serde_yaml::{Mapping, Value};

use super::{OutputFormatKind, OutputSpec, PrinterOptions};

/// One `--output.<format>.<key>` flag that was given.
pub type FormatFlag = (&'static str, &'static str, Value);

/// `config.Formats`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Formats {
    pub text: TextFormat,
    pub json: SimpleFormat,
    pub tab: TabFormat,
    pub html: SimpleFormat,
    pub checkstyle: SimpleFormat,
    pub code_climate: SimpleFormat,
    pub junit_xml: JunitXmlFormat,
    pub teamcity: SimpleFormat,
    pub sarif: SimpleFormat,
}

/// `config.SimpleFormat`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SimpleFormat {
    pub path: String,
}

/// `config.Text`. The defaults are the flags' (`setupOutputFormatsFlagSet`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct TextFormat {
    pub path: String,
    pub print_linter_name: bool,
    pub print_issued_lines: bool,
    pub colors: bool,
}

impl Default for TextFormat {
    fn default() -> Self {
        Self {
            path: String::new(),
            print_linter_name: true,
            print_issued_lines: true,
            colors: true,
        }
    }
}

/// `config.Tab`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct TabFormat {
    pub path: String,
    pub print_linter_name: bool,
    pub colors: bool,
}

impl Default for TabFormat {
    fn default() -> Self {
        Self {
            path: String::new(),
            print_linter_name: true,
            colors: true,
        }
    }
}

/// `config.JUnitXML`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct JunitXmlFormat {
    pub path: String,
    pub extended: bool,
}

impl Formats {
    /// Decode the `output.formats` block. A flag replaces the key's value
    /// before anything decodes it, so a bad value under a flag is not an error.
    pub(crate) fn decode(mut raw: Value, flags: &[FormatFlag]) -> Result<Self, serde_yaml::Error> {
        for (format, key, value) in flags {
            if raw.is_null() {
                raw = Value::Mapping(Mapping::new());
            }
            // Anything else in the way of the flag is the decoder's to refuse.
            let Value::Mapping(formats) = &mut raw else { break };
            let entry = formats.entry(Value::from(*format)).or_insert(Value::Null);
            if entry.is_null() {
                *entry = Value::Mapping(Mapping::new());
            }
            if let Value::Mapping(options) = entry {
                options.insert(Value::from(*key), value.clone());
            }
        }
        crate::weak::from_value(raw)
    }

    /// `Formats.IsEmpty`: no format has a path.
    pub fn is_empty(&self) -> bool {
        self.in_print_order().iter().all(|(_, path)| path.is_empty())
    }

    fn in_print_order(&self) -> [(OutputFormatKind, &str); 9] {
        [
            (OutputFormatKind::Text, &self.text.path),
            (OutputFormatKind::Json, &self.json.path),
            (OutputFormatKind::Tab, &self.tab.path),
            (OutputFormatKind::Html, &self.html.path),
            (OutputFormatKind::Checkstyle, &self.checkstyle.path),
            (OutputFormatKind::CodeClimate, &self.code_climate.path),
            (OutputFormatKind::JunitXml, &self.junit_xml.path),
            (OutputFormatKind::TeamCity, &self.teamcity.path),
            (OutputFormatKind::Sarif, &self.sarif.path),
        ]
    }

    /// The `print-*` options a format is printed with.
    pub fn printer_options(&self, kind: OutputFormatKind) -> PrinterOptions {
        match kind {
            OutputFormatKind::Tab | OutputFormatKind::ColoredTab => PrinterOptions {
                print_linter_name: self.tab.print_linter_name,
                ..PrinterOptions::default()
            },
            _ => PrinterOptions {
                print_linter_name: self.text.print_linter_name,
                print_issued_lines: self.text.print_issued_lines,
            },
        }
    }

    /// What `Print` writes, in order. A relative path is under `base`
    /// (`GetBasePath`: by default the config file's directory). `colors: true`
    /// colors only when `color` does ([`super::use_color`]), which upstream
    /// decides from stdout even for a report that goes to a file.
    pub fn specs(&self, base: Option<&Path>, color: bool) -> Vec<OutputSpec> {
        let spec = |kind: OutputFormatKind, path: &str| {
            let path = match (path, base) {
                ("" | "stdout" | "stderr", _) | (_, None) => path.to_string(),
                (_, Some(base)) => under(base, path),
            };
            let shown = match kind {
                OutputFormatKind::Text if color && self.text.colors => OutputFormatKind::Colored,
                OutputFormatKind::Tab if color && self.tab.colors => OutputFormatKind::ColoredTab,
                other => other,
            };
            OutputSpec {
                extended: kind == OutputFormatKind::JunitXml && self.junit_xml.extended,
                printer: self.printer_options(kind),
                ..OutputSpec::with_path(shown, path)
            }
        };
        if self.is_empty() {
            return vec![spec(OutputFormatKind::Text, "stdout")];
        }
        self.in_print_order()
            .into_iter()
            .filter(|(_, path)| !path.is_empty())
            .map(|(kind, path)| spec(kind, path))
            .collect()
    }
}

/// `filepath.Join(base, path)` unless `path` is absolute, which is kept as it is
/// written. On Windows `/out/r.json` is not absolute, and goes under `base` too.
fn under(base: &Path, path: &str) -> String {
    let p = Path::new(path);
    if p.is_absolute() {
        return path.to_string();
    }
    let rel = if p.has_root() { path.trim_start_matches(['/', '\\']) } else { path };
    guff_build::join_clean(base, Path::new(rel)).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(yaml: &str, flags: &[FormatFlag]) -> Result<Formats, String> {
        Formats::decode(serde_yaml::from_str(yaml).unwrap(), flags).map_err(|e| e.to_string())
    }

    fn kinds(yaml: &str, color: bool) -> Vec<OutputFormatKind> {
        let specs = decode(yaml, &[]).unwrap().specs(None, color);
        specs.iter().map(|s| s.kind).collect()
    }

    #[test]
    fn a_format_without_a_path_selects_nothing() {
        use OutputFormatKind::*;
        for yaml in ["~", "{}", "json: {}", "json: ~", "json: {path: ''}", "tab: {colors: false}"] {
            assert_eq!(kinds(yaml, false), [Text], "{yaml}");
        }
        assert_eq!(kinds("{text: {colors: false}, json: {path: stdout}}", false), [Json]);
    }

    #[test]
    fn the_order_is_upstreams() {
        use OutputFormatKind::*;
        let yaml = "{sarif: {path: a}, teamcity: {path: a}, junit-xml: {path: a}, code-climate: {path: a}, \
                    checkstyle: {path: a}, html: {path: a}, tab: {path: a}, json: {path: a}, text: {path: a}}";
        let want = [Text, Json, Tab, Html, Checkstyle, CodeClimate, JunitXml, TeamCity, Sarif];
        assert_eq!(kinds(yaml, false), want);
    }

    #[test]
    fn colors_need_both_the_option_and_the_terminal() {
        use OutputFormatKind::*;
        assert_eq!(kinds("~", true), [Colored]);
        assert_eq!(kinds("text: {colors: false}", true), [Text]);
        assert_eq!(kinds("{text: {path: r.txt}, tab: {path: stdout}}", true), [Colored, ColoredTab]);
        assert_eq!(kinds("tab: {path: stdout, colors: false}", true), [Tab]);
        assert_eq!(kinds("tab: {path: stdout, colors: true}", false), [Tab]);
    }

    #[test]
    fn text_and_tab_have_their_own_options() {
        let f = decode(
            "{text: {path: stdout, print-linter-name: 'false', print-issued-lines: 0}, tab: {path: stdout}}",
            &[],
        )
        .unwrap();
        let specs = f.specs(None, false);
        assert_eq!(specs[0].printer, PrinterOptions { print_issued_lines: false, print_linter_name: false });
        assert_eq!(specs[1].printer, PrinterOptions::default());
    }

    #[test]
    fn a_relative_path_is_under_the_base() {
        let base = std::env::temp_dir();
        let f = decode("{text: {path: out/../r.txt}, json: {path: stderr}, tab: {path: stdout}}", &[]).unwrap();
        let paths: Vec<_> = f.specs(Some(&base), false).into_iter().map(|s| s.path).collect();
        let want = base.join("r.txt").to_string_lossy().into_owned();
        assert_eq!(paths, [Some(want), Some("stderr".to_string()), None]);
        // An absolute one is not cleaned: `link/..` is where the link points.
        let abs = base.join("link/../r.txt").to_string_lossy().into_owned();
        assert_eq!(under(Path::new("elsewhere"), &abs), abs);
    }

    #[test]
    fn a_flag_replaces_the_value_before_it_is_decoded() {
        let name = ("text", "print-linter-name", Value::from(false));
        assert!(decode("text: {print-linter-name: nope}", &[]).is_err());
        let f = decode("text: {print-linter-name: nope}", &[name.clone()]).unwrap();
        assert!(!f.text.print_linter_name);
        assert!(!decode("~", &[name.clone()]).unwrap().text.print_linter_name);
        assert!(!decode("text: ~", &[name]).unwrap().text.print_linter_name);
        // `--output.json.path=` unselects what the file selected.
        let off = ("json", "path", Value::from(""));
        assert!(decode("json: {path: stdout}", &[off]).unwrap().is_empty());
    }

    #[test]
    fn what_is_not_a_map_is_refused() {
        for yaml in ["json", "''", "[]", "[json]", "[{format: json}]", "json: stdout", "json: []", "json: {path: [a]}",
            "junit-xml: {path: a, extended: 'yes'}"]
        {
            assert!(decode(yaml, &[]).is_err(), "{yaml}");
        }
        assert!(decode("json: stdout", &[("json", "path", Value::from("a"))]).is_err());
        assert_eq!(decode("json: {path: 5}", &[]).unwrap().json.path, "5");
    }
}
