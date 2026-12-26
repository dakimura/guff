//! JSON output format — golangci-lint `pkg/printers/json.go` schema.
//!
//! Top level: `{"Issues":[...],"Report":...}`.
//! Each issue: `FromLinter`, `Text`, `Severity`, `SourceLines`, `Pos`, 
//! `ExpectNoLint`, `ExpectedNoLintLinter` (plus optional `LineRange` / `SuggestedFixes`).

use std::io::{self, Write};

use serde::Serialize;

use crate::exclude::Issue;

use super::Formatter;

/// golangci-lint JSON printer (`NewJSON` + `JSONResult`).
#[derive(Debug, Default, Clone)]
pub struct JsonFormatter {
    /// Optional report blob (`Report` key). `None` → JSON `null`.
    pub report: Option<JsonReport>,
}

impl JsonFormatter {
    pub fn new() -> Self {
        Self { report: None }
    }
}

impl Formatter for JsonFormatter {
    fn name(&self) -> &'static str {
        "json"
    }

    fn print(&self, issues: &[Issue], w: &mut dyn Write) -> io::Result<()> {
        let result = JsonResult {
            issues: issues.iter().map(JsonIssue::from).collect(),
            report: self.report.clone(),
        };
        // golangci's `json.NewEncoder(...).Encode`: HTML-escaped (`<` →
        // `\u003c`), and always a trailing newline.
        super::gojson::encode(w, &result)
    }
}

/// Top-level envelope matching `printers.JSONResult`.
#[derive(Debug, Serialize)]
struct JsonResult {
    #[serde(rename = "Issues")]
    issues: Vec<JsonIssue>,
    #[serde(rename = "Report")]
    report: Option<JsonReport>,
}

/// Subset of golangci `report.Data` we currently emit (warnings / error string).
///
/// Linter listing in Report is unused for now; emit empty omitable fields only
/// when a non-null Report is attached (tests pass `Report: null`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct JsonReport {
    #[serde(rename = "Warnings", skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<JsonWarning>,
    #[serde(rename = "Error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct JsonWarning {
    #[serde(rename = "Tag", skip_serializing_if = "String::is_empty")]
    pub tag: String,
    #[serde(rename = "Text")]
    pub text: String,
}

#[derive(Debug, Serialize)]
struct JsonIssue {
    #[serde(rename = "FromLinter")]
    from_linter: String,
    #[serde(rename = "Text")]
    text: String,
    #[serde(rename = "Severity")]
    severity: String,
    /// `null` when the source line was not captured (matches golangci nil slice).
    #[serde(rename = "SourceLines")]
    source_lines: Option<Vec<String>>,
    #[serde(rename = "Pos")]
    pos: JsonPos,
    #[serde(rename = "LineRange", skip_serializing_if = "Option::is_none")]
    line_range: Option<JsonLineRange>,
    #[serde(rename = "HunkPos", skip_serializing_if = "is_zero")]
    hunk_pos: i64,
    /// `SuggestedFixes []analysis.SuggestedFix` with `json:",omitempty"`.
    #[serde(rename = "SuggestedFixes", skip_serializing_if = "Vec::is_empty")]
    suggested_fixes: Vec<JsonSuggestedFix>,
    #[serde(rename = "ExpectNoLint")]
    expect_no_lint: bool,
    #[serde(rename = "ExpectedNoLintLinter")]
    expected_no_lint_linter: String,
}

#[derive(Debug, Serialize)]
struct JsonPos {
    #[serde(rename = "Filename")]
    filename: String,
    #[serde(rename = "Offset")]
    offset: i64,
    #[serde(rename = "Line")]
    line: i64,
    #[serde(rename = "Column")]
    column: i64,
}

/// `analysis.SuggestedFix`.
#[derive(Debug, Serialize)]
struct JsonSuggestedFix {
    #[serde(rename = "Message")]
    message: String,
    /// A nil slice (`null`) when every edit was dropped.
    #[serde(rename = "TextEdits")]
    text_edits: Option<Vec<JsonTextEdit>>,
}

/// `analysis.TextEdit` after `goanalysis.buildIssues`: `Pos` and `End` are
/// byte offsets into the file, and `NewText` is a `[]byte` — base64.
#[derive(Debug, Serialize)]
struct JsonTextEdit {
    #[serde(rename = "Pos")]
    pos: i64,
    #[serde(rename = "End")]
    end: i64,
    /// `null` for an empty replacement, unless the edit says upstream built a
    /// non-nil empty slice (`[]byte("")`), which prints `""`. Upstream's
    /// deletions — nolintlint's `removeNolintCompletely`, the formatters' diff
    /// hunks — leave `NewText` nil.
    #[serde(rename = "NewText")]
    new_text: Option<String>,
}

impl From<&guff_runner::ResolvedFix> for JsonSuggestedFix {
    fn from(fix: &guff_runner::ResolvedFix) -> Self {
        Self {
            message: fix.message.clone(),
            text_edits: fix.edits.as_ref().map(|edits| {
                edits
                    .iter()
                    .map(|e| JsonTextEdit {
                        pos: e.start,
                        end: e.end,
                        new_text: (!e.new_text.is_empty() || e.empty_non_nil)
                            .then(|| base64_std(e.new_text.as_bytes())),
                    })
                    .collect()
            }),
        }
    }
}

/// `encoding/base64.StdEncoding` — how `encoding/json` writes a `[]byte`.
fn base64_std(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[derive(Debug, Serialize)]
struct JsonLineRange {
    #[serde(rename = "From")]
    from: i64,
    #[serde(rename = "To")]
    to: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl From<&Issue> for JsonIssue {
    fn from(issue: &Issue) -> Self {
        let source_lines = issue.source_lines.clone();
        // `Diagnostic.pos` is a guff token position (byte offset into the file set).
        // golangci's `token.Position.Offset` is the file-local byte offset; we reuse
        // the diagnostic pos when available (0 if unknown).
        let offset = i64::from(issue.diagnostic.pos);
        Self {
            from_linter: issue.from_linter.clone(),
            text: issue.text.clone(),
            severity: issue.severity.clone(),
            source_lines,
            pos: JsonPos {
                filename: issue.filename.clone(),
                offset,
                line: issue.line,
                column: issue.column,
            },
            line_range: issue
                .line_range
                .map(|r| JsonLineRange { from: r.from, to: r.to }),
            hunk_pos: issue.hunk_pos,
            suggested_fixes: issue.fixes.iter().map(JsonSuggestedFix::from).collect(),
            // nolintlint ExpectNoLint plumbing is unused for ordinary issues.
            expect_no_lint: false,
            expected_no_lint_linter: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::Diagnostic;

    fn sample(from: &str, text: &str, file: &str, line: i64, col: i64, offset: u32) -> Issue {
        Issue {
            from_linter: from.into(),
            analyzer: from.into(),
            text: text.into(),
            severity: "warning".into(),
            filename: file.into(),
            line,
            column: col,
            source_lines: None,
            line_range: None,
            hunk_pos: 0,
            fixes: Vec::new(),
            diagnostic: Diagnostic {
                pos: offset,
                message: text.into(),
                ..Diagnostic::default()
            },
        }
    }

    #[test]
    fn base64_matches_go_std_encoding() {
        // `base64.StdEncoding.EncodeToString`, measured with go1.27.5.
        assert_eq!(base64_std(b""), "");
        assert_eq!(base64_std(b"f"), "Zg==");
        assert_eq!(base64_std(b"fo"), "Zm8=");
        assert_eq!(base64_std(b"foo"), "Zm9v");
        assert_eq!(base64_std(b"received"), "cmVjZWl2ZWQ=");
        assert_eq!(base64_std("héllo\n".as_bytes()), "aMOpbGxvCg==");
        assert_eq!(base64_std(&[0xfb, 0xff, 0xfe]), "+//+");
    }

    #[test]
    fn suggested_fixes_print_like_buildissues_left_them() {
        use guff_runner::{ResolvedEdit, ResolvedFix};
        let edit = |start, end, text: &str| ResolvedEdit {
            filename: "a.go".into(),
            start,
            end,
            new_text: text.into(),
            empty_non_nil: false,
        };
        let bytes_edit = |start, end| ResolvedEdit { empty_non_nil: true, ..edit(start, end, "") };
        let mut issue = sample("misspell", "t", "a.go", 3, 12, 99);
        issue.fixes = vec![
            ResolvedFix {
                message: String::new(),
                edits: Some(vec![
                    edit(22, 30, "received"),
                    edit(40, 45, ""),
                    bytes_edit(50, 52),
                ]),
            },
            ResolvedFix {
                message: "only a message".into(),
                edits: None,
            },
        ];
        let plain = sample("misspell", "t", "a.go", 4, 1, 1);
        let mut buf = Vec::new();
        JsonFormatter::new().print(&[issue, plain], &mut buf).unwrap();
        let s = String::from_utf8(buf).unwrap();
        assert!(
            s.contains(concat!(
                r#""Pos":{"Filename":"a.go","Offset":99,"Line":3,"Column":12},"#,
                r#""SuggestedFixes":[{"Message":"","TextEdits":["#,
                r#"{"Pos":22,"End":30,"NewText":"cmVjZWl2ZWQ="},"#,
                r#"{"Pos":40,"End":45,"NewText":null},"#,
                r#"{"Pos":50,"End":52,"NewText":""}]},"#,
                r#"{"Message":"only a message","TextEdits":null}],"#,
                r#""ExpectNoLint":false"#,
            )),
            "{s}"
        );
        // omitempty: an issue without fixes has no key at all.
        assert_eq!(s.matches("SuggestedFixes").count(), 1, "{s}");
    }

    #[test]
    fn json_matches_golangci_key_structure() {
        let issues = vec![
            sample("linter-a", "some issue", "path/to/filea.go", 10, 4, 2),
            {
                let mut i = sample(
                    "linter-b",
                    "another issue",
                    "path/to/fileb.go",
                    300,
                    9,
                    5,
                );
                i.severity = "error".into();
                i.source_lines = Some(vec!["func foo() {".into()]);
                i
            },
        ];

        let mut buf = Vec::new();
        JsonFormatter::new().print(&issues, &mut buf).unwrap();
        let s = String::from_utf8(buf).unwrap();

        // Trailing newline from Encode.
        assert!(s.ends_with('\n'), "{s:?}");

        let v: serde_json::Value = serde_json::from_str(s.trim_end()).unwrap();
        assert!(v.get("Issues").unwrap().is_array());
        assert!(v.get("Report").unwrap().is_null());

        let first = &v["Issues"][0];
        assert_eq!(first["FromLinter"], "linter-a");
        assert_eq!(first["Text"], "some issue");
        assert_eq!(first["Severity"], "warning");
        assert!(first["SourceLines"].is_null());
        assert_eq!(first["Pos"]["Filename"], "path/to/filea.go");
        assert_eq!(first["Pos"]["Offset"], 2);
        assert_eq!(first["Pos"]["Line"], 10);
        assert_eq!(first["Pos"]["Column"], 4);
        assert_eq!(first["ExpectNoLint"], false);
        assert_eq!(first["ExpectedNoLintLinter"], "");

        let second = &v["Issues"][1];
        assert_eq!(second["FromLinter"], "linter-b");
        assert_eq!(second["SourceLines"], serde_json::json!(["func foo() {"]));
        assert_eq!(second["Pos"]["Line"], 300);
        assert_eq!(second["Severity"], "error");
    }

    #[test]
    fn line_range_and_every_source_line_are_printed() {
        // golangci's `"LineRange":{"From":..,"To":..}` sits between `Pos` and
        // `SuggestedFixes` and is omitted when nil.
        let mut issue = sample("dupl", "t", "a.go", 3, 0, 0);
        issue.line_range = Some(guff_analysis::LineRange { from: 3, to: 4 });
        issue.source_lines = Some(vec!["func f() {".into(), "}".into()]);
        let mut buf = Vec::new();
        JsonFormatter::new().print(&[issue], &mut buf).unwrap();
        let s = String::from_utf8(buf).unwrap();
        assert!(
            s.contains(r#""SourceLines":["func f() {","}"],"Pos":{"Filename":"a.go","Offset":0,"Line":3,"Column":0},"LineRange":{"From":3,"To":4},"ExpectNoLint""#),
            "{s}"
        );
    }

    #[test]
    fn empty_issues_emits_empty_array_not_null() {
        let mut buf = Vec::new();
        JsonFormatter::new().print(&[], &mut buf).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(v["Issues"], serde_json::json!([]));
        assert!(v["Report"].is_null());
    }

    /// Go's encoder escapes `<`, `>` and `&` (measured against 2.16.0 with a
    /// gocritic `dupSubExpr` on `&&`); serde_json alone would not.
    #[test]
    fn html_characters_are_escaped_like_go() {
        let issue = sample("gocritic", "for `&&` and <x>", "a.go", 1, 1, 0);
        let mut buf = Vec::new();
        JsonFormatter::new().print(&[issue], &mut buf).unwrap();
        let out = String::from_utf8(buf).unwrap();
        assert!(out.contains(r#""Text":"for `\u0026\u0026` and \u003cx\u003e""#), "{out}");
    }
}
