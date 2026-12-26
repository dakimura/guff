//! `file-length-limit` — enforce a maximum number of lines per file.
//!
//! Port of revive v1.17.1 `rule/file_length_limit.go`.

use std::fs;

use guff_analysis::Pass;

use crate::config::{is_rule_option, rule_arg_map};
use crate::failure::Failure;
use crate::settings::RuleArgument;
use crate::util::{reparse_with_comments, scanned_lines};

#[derive(Default)]
struct Options {
    max: usize,
    skip_comments: bool,
    skip_blank_lines: bool,
}

/// `file-length-limit` takes a k,v map; without one, or without `max`, the
/// limit is 0, which means none.
fn options(pass: &Pass<'_>) -> Options {
    let mut o = Options::default();
    for (key, value) in rule_arg_map(pass, "file-length-limit", 0).into_iter().flatten() {
        match value {
            RuleArgument::Integer(n) if is_rule_option(&key, "max") => {
                o.max = usize::try_from(n).unwrap_or(0);
            }
            // yaml booleans arrive as strings.
            RuleArgument::String(b) if is_rule_option(&key, "skipComments") => {
                o.skip_comments = b == "true";
            }
            RuleArgument::String(b) if is_rule_option(&key, "skipBlankLines") => {
                o.skip_blank_lines = b == "true";
            }
            _ => {}
        }
    }
    o
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let options = options(pass);
    if options.max == 0 {
        return Vec::new();
    }

    let mut failures = Vec::new();
    let fset = pass.fset();
    let pkg = pass.pkg();
    for (i, file) in pass.files().iter().enumerate() {
        let Some(path) = pkg.compiled_go_files.get(i) else {
            continue;
        };
        let owned;
        let src: &[u8] = match pkg.source_bytes(i) {
            Some(bytes) => bytes,
            None => match fs::read(path) {
                Ok(bytes) => {
                    owned = bytes;
                    &owned
                }
                Err(_) => continue,
            },
        };
        // A line the scanner cannot hold is an internal failure of the rule,
        // which revive only logs.
        let (all, true) = scanned_lines(src) else {
            continue;
        };
        let mut lines = all.len() as i64;
        if options.skip_comments {
            if let Some(reparsed) = reparse_with_comments(path, Some(src)) {
                lines -= comment_lines(&reparsed.file);
            }
        }
        if options.skip_blank_lines {
            let blank = |l: &&&[u8]| String::from_utf8_lossy(l).trim().is_empty();
            lines -= all.iter().filter(blank).count() as i64;
        }
        if lines <= options.max as i64 {
            continue;
        }
        // Upstream reports `token.Position{Line: <line count>, Column: 0}`,
        // built by hand rather than from a token.Pos: the finding is about
        // the file, so it points past its last line of code, at no column.
        let Some(ft) = fset.file(file.pos()) else {
            continue;
        };
        if all.len() > ft.line_count() {
            continue;
        }
        failures.push(Failure::at_column(
            "file-length-limit",
            ft.line_start(all.len()).0 as u32,
            0,
            format!(
                "file length is {lines} lines, which exceeds the limit of {}",
                options.max
            ),
        ));
    }
    failures
}

/// `countCommentLines`: a line with code and a comment is counted too.
fn comment_lines(file: &guff::ast::File) -> i64 {
    let comments = file.comments.iter().flat_map(|group| &group.list);
    comments
        .map(|c| match c.text.as_bytes().get(1) {
            Some(b'/') => 1,
            Some(b'*') => c.text.matches('\n').count() as i64 + 1,
            _ => 0,
        })
        .sum()
}
