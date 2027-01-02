//! Text / colored-line-number output — golangci-lint `pkg/printers/text.go`.
//!
//! Plain: `file:line:col: message (analyzer)`
//! Colored: bold path+line, red message, optional source line + yellow `^` caret.

use std::io::{self, Write};

use guff::position::FileSet;
use guff_analysis::Diagnostic;

use crate::exclude::Issue;

use super::color::{bold, red, yellow};
use super::Formatter;

/// golangci-style text line: `file:line:col: message (analyzer)`.
pub fn format_diagnostic_text(fset: &FileSet, analyzer: &str, diag: &Diagnostic) -> String {
    let loc = if diag.pos != 0 {
        let pos = fset.position(guff::Pos(diag.pos as i64));
        if pos.filename.is_empty() {
            "?:0:0".to_string()
        } else {
            format!("{}:{}:{}", pos.filename, pos.line, pos.column)
        }
    } else {
        "?:0:0".to_string()
    };
    format_with_loc(&loc, analyzer, &diag.message)
}

/// Format using explicit file:line:col (for post-processor issues without a token pos).
pub fn format_issue_text(filename: &str, line: i64, column: i64, analyzer: &str, message: &str) -> String {
    let loc = if filename.is_empty() {
        "?:0:0".to_string()
    } else {
        format!("{filename}:{line}:{column}")
    };
    format_with_loc(&loc, analyzer, message)
}

fn format_with_loc(loc: &str, analyzer: &str, message: &str) -> String {
    if analyzer.is_empty() {
        format!("{loc}: {message}")
    } else {
        format!("{loc}: {message} ({analyzer})")
    }
}

/// Plain text / colored-line-number formatter.
#[derive(Debug, Clone)]
pub struct TextFormatter {
    /// Whether to append ` (analyzer)` (golangci `print-linter-name`, default true).
    pub print_linter_name: bool,
    /// Print the source line + caret under the column (golangci `print-issued-line`).
    pub print_issued_line: bool,
    /// ANSI colors (golangci `colored-line-number` / `text.colors`).
    pub colors: bool,
}

impl TextFormatter {
    pub fn new() -> Self {
        Self {
            // Match golangci: `--print-issued-lines` / `output.print-issued-lines` default true.
            print_linter_name: true,
            print_issued_line: true,
            colors: false,
        }
    }

    /// `--out-format colored-line-number`: colors on; source line when available.
    pub fn colored() -> Self {
        Self {
            print_linter_name: true,
            print_issued_line: true,
            colors: true,
        }
    }

    /// Apply golangci `output.print-*` overrides (already defaulted).
    pub fn with_printer_options(mut self, opts: &super::PrinterOptions) -> Self {
        self.print_linter_name = opts.print_linter_name;
        self.print_issued_line = opts.print_issued_lines;
        self
    }
}

impl Default for TextFormatter {
    fn default() -> Self {
        Self::new()
    }
}

impl Formatter for TextFormatter {
    fn name(&self) -> &'static str {
        if self.colors {
            "colored-line-number"
        } else {
            "text"
        }
    }

    fn print(&self, issues: &[Issue], w: &mut dyn Write) -> io::Result<()> {
        for issue in issues {
            self.print_issue(issue, w)?;
            if self.print_issued_line {
                self.print_source_and_caret(issue, w)?;
            }
        }
        Ok(())
    }
}

impl TextFormatter {
    fn print_issue(&self, issue: &Issue, w: &mut dyn Write) -> io::Result<()> {
        let file_line = format!("{}:{}", issue.filename, issue.line);
        let mut pos = bold(self.colors, &file_line);
        if issue.column != 0 {
            pos.push_str(&format!(":{}", issue.column));
        }

        let message = red(self.colors, issue.text.trim());
        let mut text = message;
        if self.print_linter_name && !issue.from_linter.is_empty() {
            // golangci prints the linter name (`govet`), not the pass (`inline`).
            text.push_str(&format!(" ({})", issue.from_linter));
        }

        writeln!(w, "{pos}: {text}")
    }

    fn print_source_and_caret(&self, issue: &Issue, w: &mut dyn Write) -> io::Result<()> {
        let lines = issue.source_lines.as_deref().unwrap_or_default();
        for line in lines {
            writeln!(w, "{line}")?;
        }

        // `printUnderLinePointer`: caret only when there is exactly one source
        // line and a known column.
        let [line] = lines else {
            return Ok(());
        };
        if issue.column == 0 {
            return Ok(());
        }
        let col0 = (issue.column - 1) as usize;
        let mut prefix = String::new();
        // The column is a byte offset, and upstream pads one blank per byte.
        for b in line.bytes().take(col0) {
            if b == b'\t' {
                prefix.push('\t');
            } else {
                prefix.push(' ');
            }
        }
        writeln!(w, "{}{}", prefix, yellow(self.colors, "^"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::Diagnostic;

    fn sample(from: &str, text: &str, file: &str, line: i64, col: i64) -> Issue {
        Issue {
            from_linter: from.into(),
            analyzer: from.into(),
            text: text.into(),
            severity: String::new(),
            filename: file.into(),
            line,
            column: col,
            source_lines: None,
            line_range: None,
            hunk_pos: 0,
            fixes: Vec::new(),
            diagnostic: Diagnostic {
                message: text.into(),
                ..Diagnostic::default()
            },
        }
    }

    #[test]
    fn plain_text_prints_source_and_caret_by_default() {
        let mut issue = sample("errcheck", "unchecked error", "bad.go", 5, 2);
        issue.source_lines = Some(vec!["\tx".into()]);
        let mut buf = Vec::new();
        TextFormatter::new().print(&[issue], &mut buf).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "bad.go:5:2: unchecked error (errcheck)\n\tx\n\t^\n"
        );
    }

    #[test]
    fn the_caret_is_padded_by_bytes() {
        let mut issue = sample("errcheck", "m", "bad.go", 5, 6);
        issue.source_lines = Some(vec!["é\té\tx".into()]);
        let mut buf = Vec::new();
        TextFormatter::new().print(&[issue], &mut buf).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "bad.go:5:6: m (errcheck)\né\té\tx\n  \t  ^\n"
        );
    }

    #[test]
    fn printer_options_can_disable_issued_line_and_linter_name() {
        let mut issue = sample("errcheck", "unchecked error", "bad.go", 5, 2);
        issue.source_lines = Some(vec!["\tx".into()]);
        let opts = crate::format::PrinterOptions {
            print_issued_lines: false,
            print_linter_name: false,
        };
        let mut buf = Vec::new();
        TextFormatter::new()
            .with_printer_options(&opts)
            .print(&[issue], &mut buf)
            .unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "bad.go:5:2: unchecked error\n"
        );
    }

    #[test]
    fn plain_text_line() {
        let mut buf = Vec::new();
        TextFormatter::new()
            .print(&[sample("errcheck", "unchecked error", "bad.go", 5, 2)], &mut buf)
            .unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "bad.go:5:2: unchecked error (errcheck)\n"
        );
    }

    #[test]
    fn colored_with_source_and_caret() {
        let mut issue = sample("linter-a", "some issue", "path/to/filea.go", 10, 4);
        issue.source_lines = Some(vec!["abcXdef".into()]);
        let mut buf = Vec::new();
        TextFormatter::colored()
            .print(&[issue], &mut buf)
            .unwrap();
        let s = String::from_utf8(buf).unwrap();
        // Bold file:line, red message, source, yellow caret under col 4 (0-based index 3).
        assert!(s.contains("\x1b[1mpath/to/filea.go:10\x1b[22m:4:"), "{s:?}");
        assert!(s.contains("\x1b[31msome issue\x1b[0m (linter-a)"), "{s:?}");
        assert!(s.contains("abcXdef\n"), "{s:?}");
        assert!(s.contains(&format!("   {}\n", "\x1b[33m^\x1b[0m")), "{s:?}");
    }

    #[test]
    fn colored_matches_golangci_enable_all() {
        // golangci's text_test "enable all options": the second issue has three
        // `SourceLines`, so all three print and no caret follows.
        let issues = vec![
            sample("linter-a", "some issue", "path/to/filea.go", 10, 4),
            {
                let mut i = sample("linter-b", "another issue", "path/to/fileb.go", 300, 9);
                i.source_lines = Some(vec![
                    "func foo() {".into(),
                    "\tfmt.Println(\"bar\")".into(),
                    "}".into(),
                ]);
                i
            },
        ];
        let mut buf = Vec::new();
        TextFormatter::colored().print(&issues, &mut buf).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "\x1b[1mpath/to/filea.go:10\x1b[22m:4: \x1b[31msome issue\x1b[0m (linter-a)\n\x1b[1mpath/to/fileb.go:300\x1b[22m:9: \x1b[31manother issue\x1b[0m (linter-b)\nfunc foo() {\n\tfmt.Println(\"bar\")\n}\n"
        );
    }
}
