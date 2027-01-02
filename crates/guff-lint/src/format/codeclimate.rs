//! Code Climate JSON — golangci-lint `pkg/printers/codeclimate.go`.
//!
//! The subset of the Code Climate spec GitLab CI Code Quality reads: one
//! object per issue with `description`, `check_name`, `severity`,
//! `fingerprint` and `location.{path,lines.begin}`, in report order.

use std::fmt::Write as _;
use std::io::{self, Write};

use md5::{Digest, Md5};
use serde::Serialize;

use crate::exclude::Issue;

use super::gojson;
use super::severity::CODE_CLIMATE;
use super::Formatter;

/// Code Climate formatter.
#[derive(Debug, Default, Clone)]
pub struct CodeClimateFormatter;

impl CodeClimateFormatter {
    pub fn new() -> Self {
        Self
    }
}

impl Formatter for CodeClimateFormatter {
    fn name(&self) -> &'static str {
        "code-climate"
    }

    fn print(&self, issues: &[Issue], w: &mut dyn Write) -> io::Result<()> {
        let out: Vec<CodeClimateIssue<'_>> = issues
            .iter()
            .map(|issue| CodeClimateIssue {
                // `result.Issue.Description`: always `linter: text`.
                description: format!("{}: {}", issue.from_linter, issue.text),
                check_name: &issue.from_linter,
                // The sanitizer never returns "", so upstream's `omitempty`
                // never drops the key.
                severity: CODE_CLIMATE.sanitize(&issue.severity),
                fingerprint: fingerprint(issue),
                location: Location {
                    path: &issue.filename,
                    lines: Lines { begin: issue.line },
                },
            })
            .collect();
        gojson::encode(w, &out)
    }
}

/// `result.Issue.Fingerprint`: upper-case hex MD5 of filename, text and the
/// first source line (empty when there is none).
fn fingerprint(issue: &Issue) -> String {
    let mut h = Md5::new();
    h.update(issue.filename.as_bytes());
    h.update(issue.text.as_bytes());
    if let Some(line) = issue.source_lines.as_ref().and_then(|l| l.first()) {
        h.update(line.as_bytes());
    }
    let mut hex = String::with_capacity(32);
    for b in h.finalize() {
        let _ = write!(hex, "{b:02X}");
    }
    hex
}

#[derive(Serialize)]
struct CodeClimateIssue<'a> {
    description: String,
    check_name: &'a str,
    severity: &'static str,
    fingerprint: String,
    location: Location<'a>,
}

#[derive(Serialize)]
struct Location<'a> {
    path: &'a str,
    lines: Lines,
}

#[derive(Serialize)]
struct Lines {
    begin: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::Diagnostic;

    fn sample(from: &str, text: &str, file: &str, line: i64, severity: &str, src: Option<&str>) -> Issue {
        Issue {
            from_linter: from.into(),
            analyzer: from.into(),
            text: text.into(),
            severity: severity.into(),
            filename: file.into(),
            line,
            column: 1,
            source_lines: src.map(|s| vec![s.into()]),
            line_range: None,
            hunk_pos: 0,
            fixes: Vec::new(),
            diagnostic: Diagnostic {
                message: text.into(),
                ..Diagnostic::default()
            },
        }
    }

    fn print(issues: &[Issue]) -> String {
        let mut buf = Vec::new();
        CodeClimateFormatter::new().print(issues, &mut buf).unwrap();
        String::from_utf8(buf).unwrap()
    }

    /// Upstream `TestCodeClimate_Print`. guff keeps one source line per issue;
    /// the fingerprint only reads the first, so the upstream expectations hold.
    #[test]
    fn matches_upstream_test_codeclimate_print() {
        let src = Some("func foo() {");
        let issues = [
            sample("linter-a", "some issue", "path/to/filea.go", 10, "minor", None),
            sample("linter-b", "another issue", "path/to/fileb.go", 300, "major", src),
            sample("linter-c", "without severity", "path/to/filec.go", 300, "", src),
            sample("linter-d", "unknown severity", "path/to/filed.go", 300, "foo", src),
        ];
        let expected = r#"[{"description":"linter-a: some issue","check_name":"linter-a","severity":"minor","fingerprint":"BA73C5DF4A6FD8462FFF1D3140235777","location":{"path":"path/to/filea.go","lines":{"begin":10}}},{"description":"linter-b: another issue","check_name":"linter-b","severity":"major","fingerprint":"0777B4FE60242BD8B2E9B7E92C4B9521","location":{"path":"path/to/fileb.go","lines":{"begin":300}}},{"description":"linter-c: without severity","check_name":"linter-c","severity":"critical","fingerprint":"84F89700554F16CCEB6C0BB481B44AD2","location":{"path":"path/to/filec.go","lines":{"begin":300}}},{"description":"linter-d: unknown severity","check_name":"linter-d","severity":"critical","fingerprint":"340BB02E7B583B9727D73765CB64F56F","location":{"path":"path/to/filed.go","lines":{"begin":300}}}]
"#;
        assert_eq!(print(&issues), expected);
    }

    #[test]
    fn no_issues_is_an_empty_array() {
        assert_eq!(print(&[]), "[]\n");
    }
}
