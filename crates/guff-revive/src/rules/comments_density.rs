//! `comments-density` — enforce a minimum comment / code line ratio.

use guff::ast::{Comment, CommentGroup};
use guff::position::{FileSet, Pos};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::config;
use crate::failure::Failure;

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let minimum = config::rule_arg_int(pass, "comments-density", 0).unwrap_or(0);
    if minimum <= 0 {
        return Vec::new();
    }

    let mut failures = Vec::new();
    for (i, file) in pass.files().iter().enumerate() {
        // The analysis AST is parsed without comments, so `file.comments` is
        // empty in production and every file looked like it had a density of 0%
        // — a false positive on any file whose comments were not doc comments.
        // Upstream reads `file.AST.Comments`; the comment groups come from a
        // scan of the same bytes, grouped as go/parser groups them, rather than
        // from a reparse (PERF_TASKS_V9 §V9-104).
        let comment_lines: usize = match file_comment_groups(pass, i) {
            Some(groups) => groups.iter().map(count_group_lines).sum(),
            None => file.comments.iter().map(count_group_lines).sum(),
        };
        let code_lines = count_statements(file);
        let total = comment_lines + code_lines;
        if total == 0 {
            continue;
        }
        let density = (comment_lines as f64 / total as f64) * 100.0;
        if density < minimum as f64 {
            failures.push(Failure {
                rule: "comments-density",
                pos: file.package.0 as u32,
                end: crate::failure::node_end(guff::walk::NodeRef::File(file)),
                // Upstream's format verb is `%2.f%%`: width 2, no decimals, so a
                // single-digit density is padded ("density of  0%").
                message: format!(
                    "the file has a comment density of {density:2.0}% ({comment_lines} comment lines for {code_lines} code lines) but expected a minimum of {minimum}%"
                ),
                ..Failure::default()
            });
        }
    }
    failures
}

/// File `index`'s comment groups, as go/parser builds `File.Comments`, by
/// scanning its bytes (the package's retained source, else the file on disk).
/// Only the comment text is read, so `slash` is the scan's byte offset.
fn file_comment_groups(pass: &Pass<'_>, index: usize) -> Option<Vec<CommentGroup>> {
    let pkg = pass.pkg();
    let path = pkg.compiled_go_files.get(index)?;
    let owned;
    let src: &[u8] = match pkg.source_bytes(index) {
        Some(b) => b,
        None => {
            owned = std::fs::read(path).ok()?;
            &owned
        }
    };
    Some(scanned_comment_groups(src))
}

/// The comment groups of `src`, as go/parser builds `File.Comments`.
fn scanned_comment_groups(src: &[u8]) -> Vec<CommentGroup> {
    let scratch = FileSet::new();
    let sfile = scratch.add_file("", scratch.base(), src.len() as i64);
    guff::scanner::comment_groups(&sfile, src)
        .into_iter()
        .map(|g| CommentGroup {
            list: g
                .into_iter()
                .map(|c| Comment { slash: Pos(c.offset as i64), text: c.text })
                .collect(),
        })
        .collect()
}

/// Upstream counts every comment group in `file.AST.Comments` — which already
/// includes doc comments — as `len(strings.Split(group.Text(), "\n")) - 1`.
fn count_group_lines(group: &CommentGroup) -> usize {
    group.text().lines().count()
}

fn count_statements(file: &guff::ast::File) -> usize {
    let mut count = 0usize;
    walk::inspect(NodeRef::File(file), |n| {
        if matches!(
            n,
            Some(NodeRef::ExprStmt(_))
                | Some(NodeRef::AssignStmt(_))
                | Some(NodeRef::ReturnStmt(_))
                | Some(NodeRef::GoStmt(_))
                | Some(NodeRef::DeferStmt(_))
                | Some(NodeRef::BranchStmt(_))
                | Some(NodeRef::IfStmt(_))
                | Some(NodeRef::SwitchStmt(_))
                | Some(NodeRef::TypeSwitchStmt(_))
                | Some(NodeRef::SelectStmt(_))
                | Some(NodeRef::ForStmt(_))
                | Some(NodeRef::RangeStmt(_))
                | Some(NodeRef::CaseClause(_))
                | Some(NodeRef::CommClause(_))
                | Some(NodeRef::DeclStmt(_))
                | Some(NodeRef::FuncDecl(_))
        ) {
            count += 1;
        }
        true
    });
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff::parser::{parse_file, PARSE_COMMENTS};

    /// The scanned groups count the same lines as a `PARSE_COMMENTS` parse's
    /// `File.comments`, group by group.
    #[test]
    fn scanned_groups_match_the_parse() {
        let sources: &[&[u8]] = &[
            b"package p\n",
            b"// doc\npackage p\n\n//go:generate x\n//go:noinline\nfunc a() int { // t\n\t// next\n\tx := 1 // t2\n\t// after\n\n\t// blank\n\n\n\t/* b\n\n\t   c */\n\treturn x\n}\n",
            b"package p\n\n/*\n */\nfunc b() int {\n\t//\n\t//\n\treturn 1 /* one */ /* two */\n}\n\n//export x\n//extern y\n//line z.go:1\nfunc c() {}\n",
            b"package p\r\n\r\n// one\r\n// two\r\nfunc e() {\r\n\t/* crlf\r\n\tblock */\r\n}\r\n",
            b"package p\n\nvar s = \"// no\" + `/* raw\n*/` // yes\nvar r = '/' /* r */\n",
            b"package p\n\nfunc f() {}\n//line x.go:10\nfunc g() {\n\t// \xc3\xa9 non-ascii\n}\n// last, no newline",
        ];
        for src in sources {
            let fset = FileSet::new();
            let parsed = parse_file(&fset, "p.go", src, PARSE_COMMENTS).expect("parses");
            let scanned = scanned_comment_groups(src);
            let texts = |gs: &[CommentGroup]| gs.iter().map(|g| (g.text(), count_group_lines(g))).collect::<Vec<_>>();
            assert_eq!(
                texts(&scanned),
                texts(&parsed.comments),
                "{}",
                String::from_utf8_lossy(src)
            );
        }
    }
}
