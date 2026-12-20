//! `empty-lines` — warn on leading/trailing blank lines inside blocks.

use std::collections::HashSet;

use guff::ast::{BlockStmt, File};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::line_of;

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    comment_lines: HashSet<usize>,
    failures: Vec<Failure>,
}

impl<'a> Checker<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            comment_lines: HashSet::new(),
            failures: Vec::new(),
        }
    }

    pub fn on_file(&mut self, file: &File) {
        // Upstream reads `file.CommentMap()`, which covers every comment in the
        // file. The analysis AST is parsed without comments, so a comment inside
        // a block is absent there and the block looks like it opens on a blank
        // line — a false "extra empty line at the start of a block".
        let fi = self
            .pass
            .files()
            .iter()
            .position(|f| std::ptr::eq(f, file))
            .unwrap_or(0);
        self.comment_lines = comment_lines(self.pass, fi).unwrap_or_else(|| {
            let mut lines = HashSet::new();
            for c in file.comments.iter().flat_map(|g| &g.list) {
                lines.extend(line_of(self.pass, c.slash.0)..=line_of(self.pass, c.end().0));
            }
            lines
        });
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::BlockStmt(block) = n else {
            return;
        };
        check_block(self.pass, block, &self.comment_lines, &mut self.failures);
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        c.on_file(file);
        walk::inspect(NodeRef::File(file), |n| {
            if let Some(n) = n {
                c.visit(n);
            }
            true
        });
    }
    c.into_failures()
}

/// Lines covered by a comment of file `index`: every line from its `/` to
/// its end, as upstream's `commentLines` walks `file.CommentMap()` (which holds
/// every comment of the file) through `file.ToPosition`.
///
/// The comments come from a scan of the bytes the pass parsed (the package's
/// retained source, else the file on disk) instead of a reparse
/// (PERF_TASKS_V9 §V9-104). A comment's byte offsets are the same in both, so
/// they resolve through the pass's own file, `//line` directives included, as
/// the block positions they are compared with do. Its end is `Slash +
/// len(Text)` with carriage returns stripped, as `ast.Comment.End` is.
fn comment_lines(pass: &Pass<'_>, index: usize) -> Option<HashSet<usize>> {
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
    let target = pass.fset().file(pass.files().get(index)?.pos())?;
    let mut lines = HashSet::new();
    for c in guff::scanner::comment_tokens(None, src) {
        let start = c.offset as i64;
        let end = start + c.text.len() as i64;
        if end > target.size() {
            continue;
        }
        let start = line_of(pass, target.pos(start).0);
        let end = line_of(pass, target.pos(end).0);
        for l in start..=end {
            lines.insert(l);
        }
    }
    Some(lines)
}

fn check_block(
    pass: &Pass<'_>,
    block: &BlockStmt,
    comment_lines: &HashSet<usize>,
    failures: &mut Vec<Failure>,
) {
    if block.list.is_empty() {
        return;
    }
    let block_start = line_of(pass, block.lbrace.0);
    let first_stmt = line_of(pass, block.list[0].pos().0);
    let first_block_line = block_start + 1;
    let first_is_stmt = first_stmt <= first_block_line;
    let first_is_comment = comment_lines.contains(&first_block_line);
    if !first_is_stmt && !first_is_comment {
        failures.push(Failure {
            rule: "empty-lines",
            pos: block.lbrace.0 as u32,
            end: crate::failure::node_end(guff::walk::NodeRef::BlockStmt(block)),
            message: "extra empty line at the start of a block".into(),
            ..Failure::default()
        });
    }

    let block_end = line_of(pass, block.rbrace.0);
    let last_stmt = line_of(pass, block.list.last().map(|s| s.end().0).unwrap_or(0));
    let last_block_line = block_end.saturating_sub(1);
    let last_is_stmt = last_block_line <= last_stmt;
    let last_is_comment = comment_lines.contains(&last_block_line);
    if !last_is_stmt && !last_is_comment {
        failures.push(Failure {
            rule: "empty-lines",
            // Upstream's failure node is the block for both checks, so even the
            // end-of-block finding is reported at the opening brace.
            pos: block.lbrace.0 as u32,
            end: crate::failure::node_end(guff::walk::NodeRef::BlockStmt(block)),
            message: "extra empty line at the end of a block".into(),
            ..Failure::default()
        });
    }
}
