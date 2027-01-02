//! TeamCity service messages — golangci-lint `pkg/printers/teamcity.go`.
//!
//! One `inspectionType` line the first time a linter appears, then one
//! `inspection` line per issue, in report order.
//! <https://www.jetbrains.com/help/teamcity/service-messages.html>

use std::collections::HashSet;
use std::io::{self, Write};

use crate::exclude::Issue;

use super::severity::TEAMCITY;
use super::Formatter;

/// Field limits (upstream `smallLimit` / `largeLimit`), in runes.
const SMALL_LIMIT: usize = 255;
const LARGE_LIMIT: usize = 4000;

/// TeamCity formatter.
#[derive(Debug, Default, Clone)]
pub struct TeamCityFormatter;

impl TeamCityFormatter {
    pub fn new() -> Self {
        Self
    }
}

impl Formatter for TeamCityFormatter {
    fn name(&self) -> &'static str {
        "teamcity"
    }

    fn print(&self, issues: &[Issue], w: &mut dyn Write) -> io::Result<()> {
        let mut seen: HashSet<&str> = HashSet::new();
        for issue in issues {
            let linter = issue.from_linter.as_str();
            if seen.insert(linter) {
                // Upstream escapes only `description`; `id`, `name` and the
                // constant `category` go out as they are.
                writeln!(
                    w,
                    "##teamcity[inspectionType id='{}' name='{}' description='{}' category='{}']",
                    cut_val(linter, SMALL_LIMIT),
                    cut_val(linter, SMALL_LIMIT),
                    cut_val(&escape(linter), LARGE_LIMIT),
                    cut_val("Golangci-lint reports", SMALL_LIMIT),
                )?;
            }
            // `strings.ToUpper` before sanitizing: `warning` → `WARNING`.
            let severity = TEAMCITY.sanitize(&issue.severity.to_uppercase());
            writeln!(
                w,
                "##teamcity[inspection typeId='{}' message='{}' file='{}' line='{}' SEVERITY='{}']",
                cut_val(linter, SMALL_LIMIT),
                cut_val(&escape(&issue.text), LARGE_LIMIT),
                cut_val(&escape(&issue.filename), LARGE_LIMIT),
                issue.line,
                severity,
            )?;
        }
        Ok(())
    }
}

/// Upstream's `strings.NewReplacer` over TeamCity's escaped values. A
/// `Replacer` of single-byte keys rewrites each input byte once, so `'` →
/// `|'` is not re-escaped into `||'`.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\'' => out.push_str("|'"),
            '\n' => out.push_str("|n"),
            '\r' => out.push_str("|r"),
            '|' => out.push_str("||"),
            '[' => out.push_str("|["),
            ']' => out.push_str("|]"),
            _ => out.push(c),
        }
    }
    out
}

/// Upstream `cutVal`: keep the first `limit` runes, one fewer when that would
/// leave a lone `|` (half of an escape sequence) at the end.
fn cut_val(s: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    let runes: Vec<char> = s.chars().collect();
    if runes.len() <= limit {
        return s.to_string();
    }
    let pipes = runes[..limit].iter().rev().take_while(|&&c| c == '|').count();
    let limit = if pipes % 2 == 1 { limit - 1 } else { limit };
    runes[..limit].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::Diagnostic;

    fn sample(from: &str, text: &str, file: &str, line: i64, col: i64, severity: &str) -> Issue {
        Issue {
            from_linter: from.into(),
            analyzer: from.into(),
            text: text.into(),
            severity: severity.into(),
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

    fn render(issues: &[Issue]) -> String {
        let mut buf = Vec::new();
        TeamCityFormatter::new().print(issues, &mut buf).unwrap();
        String::from_utf8(buf).unwrap()
    }

    /// golangci-lint v2.16.0 `TestTeamCity_Print`.
    #[test]
    fn teamcity_matches_golangci_unit_test() {
        let issues = vec![
            sample("linter-a", "warning issue", "path/to/filea.go", 10, 4, "WARNING"),
            sample("linter-a", "error issue", "path/to/filea.go", 10, 0, "error"),
            sample("linter-c", "without severity", "path/to/filec.go", 300, 10, ""),
            sample("linter-d", "unknown severity", "path/to/filed.go", 300, 11, "foo"),
            sample("linter-e", "warning issue [foo]", "path/to/file[e].go", 10, 4, "WARNING"),
        ];
        let expected = "##teamcity[inspectionType id='linter-a' name='linter-a' description='linter-a' category='Golangci-lint reports']
##teamcity[inspection typeId='linter-a' message='warning issue' file='path/to/filea.go' line='10' SEVERITY='WARNING']
##teamcity[inspection typeId='linter-a' message='error issue' file='path/to/filea.go' line='10' SEVERITY='ERROR']
##teamcity[inspectionType id='linter-c' name='linter-c' description='linter-c' category='Golangci-lint reports']
##teamcity[inspection typeId='linter-c' message='without severity' file='path/to/filec.go' line='300' SEVERITY='ERROR']
##teamcity[inspectionType id='linter-d' name='linter-d' description='linter-d' category='Golangci-lint reports']
##teamcity[inspection typeId='linter-d' message='unknown severity' file='path/to/filed.go' line='300' SEVERITY='ERROR']
##teamcity[inspectionType id='linter-e' name='linter-e' description='linter-e' category='Golangci-lint reports']
##teamcity[inspection typeId='linter-e' message='warning issue |[foo|]' file='path/to/file|[e|].go' line='10' SEVERITY='WARNING']
";
        assert_eq!(render(&issues), expected);
    }

    /// Measured against the golangci-lint v2.16.0 binary: lower-case
    /// `info`/`warning` are upper-cased and kept, quotes and pipes are escaped,
    /// and a linter seen again later does not repeat its `inspectionType`.
    #[test]
    fn teamcity_matches_golangci_binary() {
        let issues = vec![
            sample("errcheck", "Error return value of `os.Remove` is not checked", "a[e].go", 10, 11, "Info"),
            sample("govet", "printf: fmt.Printf format %d has arg \"x'y\" of wrong type string", "a[e].go", 9, 14, "warning"),
            sample("revive", "unused-parameter: parameter 'pass' |x|", "a[e].go", 8, 8, "weird"),
            sample("errcheck", "Error return value of `os.Remove` is not checked", "sub/b.go", 6, 11, "Info"),
        ];
        let expected = "##teamcity[inspectionType id='errcheck' name='errcheck' description='errcheck' category='Golangci-lint reports']
##teamcity[inspection typeId='errcheck' message='Error return value of `os.Remove` is not checked' file='a|[e|].go' line='10' SEVERITY='INFO']
##teamcity[inspectionType id='govet' name='govet' description='govet' category='Golangci-lint reports']
##teamcity[inspection typeId='govet' message='printf: fmt.Printf format %d has arg \"x|'y\" of wrong type string' file='a|[e|].go' line='9' SEVERITY='WARNING']
##teamcity[inspectionType id='revive' name='revive' description='revive' category='Golangci-lint reports']
##teamcity[inspection typeId='revive' message='unused-parameter: parameter |'pass|' ||x||' file='a|[e|].go' line='8' SEVERITY='ERROR']
##teamcity[inspection typeId='errcheck' message='Error return value of `os.Remove` is not checked' file='sub/b.go' line='6' SEVERITY='INFO']
";
        assert_eq!(render(&issues), expected);
    }

    #[test]
    fn teamcity_escapes_line_breaks_and_prints_nothing_for_no_issues() {
        let issues = vec![sample("x", "a\nb\rc", "f.go", 1, 1, "weak warning")];
        assert_eq!(
            render(&issues),
            "##teamcity[inspectionType id='x' name='x' description='x' category='Golangci-lint reports']\n\
             ##teamcity[inspection typeId='x' message='a|nb|rc' file='f.go' line='1' SEVERITY='WEAK WARNING']\n"
        );
        assert_eq!(render(&[]), "");
    }

    /// golangci-lint v2.16.0 `TestTeamCity_cutVal`.
    #[test]
    fn cut_val_matches_golangci_unit_test() {
        let cases: &[(&str, usize, &str)] = &[
            ("golangci-lint", 0, ""),
            ("golangci-lint", 8, "golangci"),
            ("golangci-lint", 13, "golangci-lint"),
            ("golangci-lint|n", 14, "golangci-lint"),
            ("golangci-lint||", 14, "golangci-lint"),
            ("golangci||lint|n", 14, "golangci||lint"),
            ("golangci|nlint|n", 14, "golangci|nlint"),
            ("golangci||lint||", 14, "golangci||lint"),
            ("||", 1, ""),
            ("|||n", 2, "||"),
            ("golangci-lint", 15, "golangci-lint"),
            ("こんにちは", 3, "こんに"),
        ];
        for &(input, max, expected) in cases {
            assert_eq!(cut_val(input, max), expected, "cut_val({input:?}, {max})");
        }
    }

    #[test]
    fn long_message_is_cut_at_the_large_limit() {
        let text = format!("{}'", "x".repeat(LARGE_LIMIT - 1));
        let out = render(&[sample("x", &text, "f.go", 1, 1, "")]);
        // `'` escapes to `|'`; cutting at 4000 runes would leave a lone `|`.
        let want = format!("message='{}' file=", "x".repeat(LARGE_LIMIT - 1));
        assert!(out.contains(&want), "{out}");
    }
}
