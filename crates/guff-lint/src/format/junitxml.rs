//! JUnit XML output — golangci-lint `pkg/printers/junitxml.go`.
//!
//! One `<testsuite>` per file (sorted by path), one failing `<testcase>` per
//! issue in report order. Rendered the way Go's `encoding/xml` encoder with
//! `Indent("", "  ")` writes upstream's structs: attribute values through
//! `EscapeString`, the details as CDATA, and no newline after the root.

use std::collections::BTreeMap;
use std::io::{self, Write};

use crate::exclude::Issue;

use super::Formatter;

/// JUnit XML formatter. `extended` adds `file` / `line` attributes to each
/// `<testcase>` (`output.formats.junit-xml.extended`).
#[derive(Debug, Default, Clone)]
pub struct JunitXmlFormatter {
    extended: bool,
}

impl JunitXmlFormatter {
    pub fn new(extended: bool) -> Self {
        Self { extended }
    }
}

impl Formatter for JunitXmlFormatter {
    fn name(&self) -> &'static str {
        "junit-xml"
    }

    fn print(&self, issues: &[Issue], w: &mut dyn Write) -> io::Result<()> {
        // Upstream groups in a map and sorts the suites with `strings.Compare`,
        // i.e. by bytes — the order of a `BTreeMap<&str, _>`.
        let mut suites: BTreeMap<&str, Vec<&Issue>> = BTreeMap::new();
        for issue in issues {
            suites.entry(issue.filename.as_str()).or_default().push(issue);
        }

        if suites.is_empty() {
            return w.write_all(b"<testsuites></testsuites>");
        }

        let mut out = String::new();
        out.push_str("<testsuites>");
        for (name, cases) in suites {
            out.push_str("\n  <testsuite name=\"");
            escape_string(&mut out, name);
            // `Errors` is never set upstream; every issue is a failure.
            out.push_str(&format!(
                "\" tests=\"{n}\" errors=\"0\" failures=\"{n}\">",
                n = cases.len()
            ));
            for issue in cases {
                let pos = position_string(issue);
                out.push_str("\n    <testcase name=\"");
                escape_string(&mut out, &issue.from_linter);
                out.push_str("\" classname=\"");
                escape_string(&mut out, &pos);
                out.push('"');
                // `omitempty`: an empty file name or a zero line is left out.
                if self.extended {
                    if !issue.filename.is_empty() {
                        out.push_str(" file=\"");
                        escape_string(&mut out, &issue.filename);
                        out.push('"');
                    }
                    if issue.line != 0 {
                        out.push_str(&format!(" line=\"{}\"", issue.line));
                    }
                }
                out.push_str(">\n      <failure message=\"");
                escape_string(&mut out, &format!("{pos}: {}", issue.text));
                out.push_str("\" type=\"");
                escape_string(&mut out, &issue.severity);
                out.push_str("\">");
                let details = format!(
                    "{}: {}\nCategory: {}\nFile: {}\nLine: {}\nDetails: {}",
                    issue.severity,
                    issue.text,
                    issue.from_linter,
                    issue.filename,
                    issue.line,
                    // `strings.Join(issue.SourceLines, "\n")`.
                    issue.source_lines.as_deref().map(|l| l.join("\n")).unwrap_or_default(),
                );
                emit_cdata(&mut out, &details);
                out.push_str("</failure>\n    </testcase>");
            }
            out.push_str("\n  </testsuite>");
        }
        out.push_str("\n</testsuites>");
        w.write_all(out.as_bytes())
    }
}

/// Go `token.Position.String`: `file:line:col`, `:col` only when non-zero,
/// the location only when the line is valid, `-` when nothing is left.
fn position_string(issue: &Issue) -> String {
    let mut s = issue.filename.clone();
    if issue.line > 0 {
        if !s.is_empty() {
            s.push(':');
        }
        s.push_str(&issue.line.to_string());
        if issue.column != 0 {
            s.push_str(&format!(":{}", issue.column));
        }
    }
    if s.is_empty() {
        s.push('-');
    }
    s
}

/// Go `encoding/xml` `(*printer).EscapeString`, used for attribute values.
fn escape_string(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            c if !in_character_range(c) => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
}

/// Go `encoding/xml` `isInCharacterRange`.
fn in_character_range(c: char) -> bool {
    matches!(c as u32,
        0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF)
}

/// Go `encoding/xml` `emitCDATA`: a nested `]]>` is split across two sections.
fn emit_cdata(out: &mut String, s: &str) {
    if s.is_empty() {
        return;
    }
    out.push_str("<![CDATA[");
    out.push_str(&s.replace("]]>", "]]]]><![CDATA[>"));
    out.push_str("]]>");
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::Diagnostic;

    fn sample(
        from: &str,
        text: &str,
        file: &str,
        line: i64,
        col: i64,
        severity: &str,
        source: Option<&str>,
    ) -> Issue {
        Issue {
            from_linter: from.into(),
            analyzer: from.into(),
            text: text.into(),
            severity: severity.into(),
            filename: file.into(),
            line,
            column: col,
            source_lines: source.map(|s| vec![s.into()]),
            line_range: None,
            hunk_pos: 0,
            fixes: Vec::new(),
            diagnostic: Diagnostic {
                message: text.into(),
                ..Diagnostic::default()
            },
        }
    }

    fn render(issues: &[Issue], extended: bool) -> String {
        let mut buf = Vec::new();
        JunitXmlFormatter::new(extended).print(issues, &mut buf).unwrap();
        String::from_utf8(buf).unwrap()
    }

    /// Measured against the golangci-lint v2.16.0 binary
    /// (`--output.junit-xml.extended`): suites sorted by path, attribute
    /// quotes as numeric references, raw quotes in CDATA, no final newline.
    #[test]
    fn junit_extended_matches_golangci_binary() {
        let issues = vec![
            sample("revive", "unused-parameter: parameter 'pass' seems to be unused", "a[e].go", 8, 8, "weird", Some("func F(pass int) {")),
            sample("errcheck", "Error return value of `os.Remove` is not checked", "sub/b.go", 6, 11, "Info", Some("\tos.Remove(\"b\")")),
            sample("govet", "printf: fmt.Printf format %d has arg \"x'y\" of wrong type string", "a[e].go", 9, 14, "warning", Some("\tfmt.Printf(\"%d |x| <&>\", \"x'y\")")),
        ];
        let expected = r#"<testsuites>
  <testsuite name="a[e].go" tests="2" errors="0" failures="2">
    <testcase name="revive" classname="a[e].go:8:8" file="a[e].go" line="8">
      <failure message="a[e].go:8:8: unused-parameter: parameter &#39;pass&#39; seems to be unused" type="weird"><![CDATA[weird: unused-parameter: parameter 'pass' seems to be unused
Category: revive
File: a[e].go
Line: 8
Details: func F(pass int) {]]></failure>
    </testcase>
    <testcase name="govet" classname="a[e].go:9:14" file="a[e].go" line="9">
      <failure message="a[e].go:9:14: printf: fmt.Printf format %d has arg &#34;x&#39;y&#34; of wrong type string" type="warning"><![CDATA[warning: printf: fmt.Printf format %d has arg "x'y" of wrong type string
Category: govet
File: a[e].go
Line: 9
Details: 	fmt.Printf("%d |x| <&>", "x'y")]]></failure>
    </testcase>
  </testsuite>
  <testsuite name="sub/b.go" tests="1" errors="0" failures="1">
    <testcase name="errcheck" classname="sub/b.go:6:11" file="sub/b.go" line="6">
      <failure message="sub/b.go:6:11: Error return value of `os.Remove` is not checked" type="Info"><![CDATA[Info: Error return value of `os.Remove` is not checked
Category: errcheck
File: sub/b.go
Line: 6
Details: 	os.Remove("b")]]></failure>
    </testcase>
  </testsuite>
</testsuites>"#;
        assert_eq!(render(&issues, true), expected);
    }

    #[test]
    fn junit_plain_omits_file_and_line_attributes() {
        let issues = vec![sample("x", "m", "f.go", 3, 0, "", None)];
        let expected = r#"<testsuites>
  <testsuite name="f.go" tests="1" errors="0" failures="1">
    <testcase name="x" classname="f.go:3">
      <failure message="f.go:3: m" type=""><![CDATA[: m
Category: x
File: f.go
Line: 3
Details: ]]></failure>
    </testcase>
  </testsuite>
</testsuites>"#;
        assert_eq!(render(&issues, false), expected);
    }

    /// Measured against the v2.16.0 binary on a package without issues.
    #[test]
    fn junit_no_issues_is_an_empty_root_without_newline() {
        assert_eq!(render(&[], false), "<testsuites></testsuites>");
        assert_eq!(render(&[], true), "<testsuites></testsuites>");
    }

    #[test]
    fn junit_escapes_like_encoding_xml() {
        let mut s = String::new();
        escape_string(&mut s, "a\tb\nc\rd<&>\u{1}\u{FFFE}é");
        assert_eq!(s, "a&#x9;b&#xA;c&#xD;d&lt;&amp;&gt;\u{FFFD}\u{FFFD}é");

        let mut s = String::new();
        emit_cdata(&mut s, "x]]>y]]>");
        assert_eq!(s, "<![CDATA[x]]]]><![CDATA[>y]]]]><![CDATA[>]]>");
    }

    #[test]
    fn position_string_matches_token_position() {
        let p = |file: &str, line, col| position_string(&sample("x", "m", file, line, col, "", None));
        assert_eq!(p("f.go", 3, 4), "f.go:3:4");
        assert_eq!(p("f.go", 3, 0), "f.go:3");
        assert_eq!(p("f.go", 0, 4), "f.go");
        assert_eq!(p("", 3, 4), "3:4");
        assert_eq!(p("", 0, 0), "-");
    }
}
