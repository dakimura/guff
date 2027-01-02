//! `file-header` — enforce a common header in each source file.

use guff::walk::NodeRef;
use guff_analysis::Pass;

use crate::config;
use crate::failure::{node_end, Failure};
use crate::util::{go_regex, scan_comment_groups};

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let pattern = config::file_header_pattern(pass);
    if pattern.is_empty() {
        return Vec::new();
    }
    let Some(regex) = go_regex(&pattern) else {
        return Vec::new();
    };

    let mut failures = Vec::new();
    for (i, file) in pass.files().iter().enumerate() {
        if !first_comment_group(pass, i).is_some_and(|header| regex.is_match(&header)) {
            failures.push(Failure {
                rule: "file-header",
                pos: file.package.0 as u32,
                message: "the file doesn't have an appropriate header".into(),
                end: node_end(NodeRef::File(file)),
                ..Failure::default()
            });
        }
    }
    failures
}

/// The text of `file.AST.Comments[0]`, wherever in the file that is. The
/// analysis AST holds no comments but the docs, and the package's is often not
/// the first one.
fn first_comment_group(pass: &Pass<'_>, index: usize) -> Option<String> {
    let groups = scan_comment_groups(pass, index)?;
    let mut out = String::new();
    for comment in groups.first()? {
        let text = comment.text.as_str();
        out.push_str(match text.strip_prefix("/*") {
            Some(body) => body.strip_suffix("*/").unwrap_or(body),
            None => text.strip_prefix("//").unwrap_or(text),
        });
    }
    Some(out)
}
