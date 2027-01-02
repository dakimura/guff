//! Tab-separated output — golangci-lint `pkg/printers/tab.go`.

use std::io::{self, Write};

use guff::tabwriter;

use crate::exclude::Issue;

use super::color::{bold, red};
use super::Formatter;

/// Tab formatter (`pos \\t [linter \\t] message`).
#[derive(Debug, Clone)]
pub struct TabFormatter {
    pub print_linter_name: bool,
    pub colors: bool,
}

impl TabFormatter {
    pub fn new() -> Self {
        Self {
            print_linter_name: true,
            colors: false,
        }
    }

    pub fn colored() -> Self {
        Self {
            print_linter_name: true,
            colors: true,
        }
    }

    /// Apply golangci `output.print-linter-name` override (already defaulted).
    pub fn with_printer_options(mut self, opts: &super::PrinterOptions) -> Self {
        self.print_linter_name = opts.print_linter_name;
        self
    }
}

impl Default for TabFormatter {
    fn default() -> Self {
        Self::new()
    }
}

impl Formatter for TabFormatter {
    fn name(&self) -> &'static str {
        if self.colors {
            "colored-tab"
        } else {
            "tab"
        }
    }

    fn print(&self, issues: &[Issue], w: &mut dyn Write) -> io::Result<()> {
        // `tabwriter.NewWriter(w, 0, 0, 2, ' ', 0)`. The escape sequences count
        // towards a cell's width, as they do upstream; every row has the same.
        let mut tw = tabwriter::Writer::new(w, 0, 0, 2, b' ', 0);
        for issue in issues {
            let pos = bold(self.colors, &format!("{}:{}", issue.filename, issue.line));
            write!(tw, "{pos}")?;
            if issue.column != 0 {
                write!(tw, ":{}", issue.column)?;
            }
            if self.print_linter_name {
                write!(tw, "\t{}", issue.from_linter)?;
            }
            writeln!(tw, "\t{}", red(self.colors, &issue.text))?;
        }
        tw.flush()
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
    fn tab_with_linter_name() {
        let issues = vec![
            sample("linter-a", "some issue", "path/to/filea.go", 10, 4),
            sample("linter-b", "another issue", "path/to/fileb.go", 300, 9),
        ];
        let mut buf = Vec::new();
        TabFormatter::new().print(&issues, &mut buf).unwrap();
        let s = String::from_utf8(buf).unwrap();
        assert_eq!(
            s,
            "path/to/filea.go:10:4   linter-a  some issue\n\
             path/to/fileb.go:300:9  linter-b  another issue\n"
        );
    }

    #[test]
    fn tab_without_linter_name() {
        let issues = vec![
            sample("linter-a", "some issue", "path/to/filea.go", 10, 4),
            sample("linter-b", "another issue", "path/to/fileb.go", 300, 9),
        ];
        let mut fmt = TabFormatter::new();
        fmt.print_linter_name = false;
        let mut buf = Vec::new();
        fmt.print(&issues, &mut buf).unwrap();
        let s = String::from_utf8(buf).unwrap();
        assert_eq!(
            s,
            "path/to/filea.go:10:4   some issue\n\
             path/to/fileb.go:300:9  another issue\n"
        );
    }

    /// A message that spans lines ends the column block, so what follows is
    /// aligned on its own.
    #[test]
    fn tab_with_a_multi_line_message() {
        let issues = vec![
            sample("l", "one\ntwo", "a.go", 1, 1),
            sample("linter-b", "x", "path/to/b.go", 300, 9),
            sample("l", "x", "c.go", 1, 0),
        ];
        let mut buf = Vec::new();
        TabFormatter::new().print(&issues, &mut buf).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "a.go:1:1  l  one\ntwo\npath/to/b.go:300:9  linter-b  x\nc.go:1              l         x\n"
        );
    }

    #[test]
    fn tab_colored() {
        let issues = vec![sample("linter-a", "some issue", "path/to/filea.go", 10, 4)];
        let mut buf = Vec::new();
        TabFormatter::colored().print(&issues, &mut buf).unwrap();
        let s = String::from_utf8(buf).unwrap();
        assert!(s.contains("\x1b[1m"), "expected bold: {s:?}");
        assert!(s.contains("\x1b[31m"), "expected red: {s:?}");
        assert!(s.contains("linter-a"));
    }
}
