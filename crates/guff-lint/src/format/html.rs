//! HTML report — golangci-lint `pkg/printers/html.go`.
//!
//! A static page (React + highlight.js from cdnjs) whose only dynamic part is
//! `const data = {{ . }};` inside a `<script>`. `html/template` renders that
//! action with `jsValEscaper`, which is `json.Marshal` (HTML-escaping `<>&`
//! and U+2028/U+2029) plus a space pad only when the value starts or ends with
//! an identifier character — never for an object, so the JSON goes out as is.
//! The page text around it is copied byte for byte from v2.16.0's
//! `templateContent` (`html_head.html` / `html_tail.html`); it has no trailing
//! newline.

use std::io::{self, Write};

use serde::Serialize;

use crate::exclude::Issue;

use super::gojson;
use super::Formatter;

const HEAD: &str = include_str!("html_head.html");
const TAIL: &str = include_str!("html_tail.html");

/// HTML formatter.
#[derive(Debug, Default, Clone)]
pub struct HtmlFormatter;

impl HtmlFormatter {
    pub fn new() -> Self {
        Self
    }
}

impl Formatter for HtmlFormatter {
    fn name(&self) -> &'static str {
        "html"
    }

    fn print(&self, issues: &[Issue], w: &mut dyn Write) -> io::Result<()> {
        // Upstream appends to a nil slice: no issues marshal as `null`.
        let list: Option<Vec<HtmlIssue<'_>>> = if issues.is_empty() {
            None
        } else {
            Some(issues.iter().map(HtmlIssue::from_issue).collect())
        };
        let data = gojson::marshal(&Page { issues: list })?;
        w.write_all(HEAD.as_bytes())?;
        w.write_all(&data)?;
        w.write_all(TAIL.as_bytes())
    }
}

#[derive(Serialize)]
struct Page<'a> {
    #[serde(rename = "Issues")]
    issues: Option<Vec<HtmlIssue<'a>>>,
}

#[derive(Serialize)]
struct HtmlIssue<'a> {
    #[serde(rename = "Title")]
    title: &'a str,
    #[serde(rename = "Pos")]
    pos: String,
    #[serde(rename = "Linter")]
    linter: &'a str,
    #[serde(rename = "Code")]
    code: &'a str,
}

impl<'a> HtmlIssue<'a> {
    fn from_issue(issue: &'a Issue) -> Self {
        let mut pos = format!("{}:{}", issue.filename, issue.line);
        if issue.column != 0 {
            pos.push_str(&format!(":{}", issue.column));
        }
        Self {
            // `strings.TrimSpace`: Unicode White_Space, which is what
            // `str::trim` strips too.
            title: issue.text.trim(),
            pos,
            linter: &issue.from_linter,
            // `strings.Join(SourceLines, "\n")`. guff keeps one source line
            // (see the multi-line `SourceLines` residual in COMPAT-HARDENING).
            code: issue.source_line.as_deref().unwrap_or(""),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exclude::Issue;
    use guff_analysis::Diagnostic;

    fn issue(text: &str, line: i64, column: i64, source: Option<&str>) -> Issue {
        Issue {
            from_linter: "linter-a".into(),
            analyzer: "linter-a".into(),
            text: text.into(),
            severity: "error".into(),
            filename: "path/to/filea.go".into(),
            line,
            column,
            source_line: source.map(Into::into),
            fixes: Vec::new(),
            diagnostic: Diagnostic {
                message: text.into(),
                ..Diagnostic::default()
            },
        }
    }

    fn render(issues: &[Issue]) -> String {
        let mut buf = Vec::new();
        HtmlFormatter::new().print(issues, &mut buf).unwrap();
        String::from_utf8(buf).unwrap()
    }

    fn data_line(out: &str) -> &str {
        let start = out.find("const data = ").unwrap();
        let end = start + out[start..].find('\n').unwrap();
        &out[start..end]
    }

    #[test]
    fn no_issues_marshal_as_null() {
        let out = render(&[]);
        assert_eq!(data_line(&out), r#"const data = {"Issues":null};"#);
        assert!(out.starts_with("<!doctype html>\n"), "{out}");
        assert!(out.ends_with("</body>\n</html>"), "{out}");
    }

    #[test]
    fn issues_follow_upstream_fields() {
        let out = render(&[
            issue("  some <issue> & \"x\"\n", 10, 4, Some("if a < b && c > d {")),
            issue("another", 3, 0, None),
        ]);
        assert_eq!(
            data_line(&out),
            concat!(
                r#"const data = {"Issues":["#,
                r#"{"Title":"some \u003cissue\u003e \u0026 \"x\"","Pos":"path/to/filea.go:10:4","Linter":"linter-a","Code":"if a \u003c b \u0026\u0026 c \u003e d {"},"#,
                r#"{"Title":"another","Pos":"path/to/filea.go:3","Linter":"linter-a","Code":""}"#,
                "]};"
            )
        );
    }
}
