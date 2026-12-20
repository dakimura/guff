//! Port of [`github.com/ultraware/whitespace`](https://github.com/ultraware/whitespace)
//! (golangci-lint wrapper in `pkg/golinters/whitespace`).
//!
//! Defaults match golangci-lint: `multi-if=false`, `multi-func=false`
//! (only unnecessary leading/trailing newlines).
//!
//! Comments inside blocks are required for leading-newline accuracy. Production
//! load uses `Mode::NONE` (no body comments on the typed AST), so we scan each
//! file once for COMMENT tokens and remap them onto the Pass [`FileSet`]. That
//! avoids a full `PARSE_COMMENTS` re-parse of every file. Comments can only
//! remove findings, so only blocks that have a finding when comments are
//! ignored are checked again, and only the gaps of those blocks before the
//! first statement and after the last are scanned (see `block_comments`).
//!
//! Not ported: `ignore-leading` / `ignore-trailing`. They exist only after
//! v0.2.0 (ultraware/whitespace#15); golangci-lint 2.15.0 pins v0.2.0 and its
//! `WhitespaceSettings` has `multi-if` / `multi-func` only.

use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, OnceLock};

use guff::ast::{BlockStmt, Comment, CommentGroup, Decl, FuncDecl, Stmt};
use guff::position::{File, FileSet, Pos};
use guff::scanner::{Scanner, SCAN_COMMENTS};
use guff::token::Token;
use guff::walk::{self, NodeRef, Visitor};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};

use crate::options::WhitespaceOptions;

struct WhitespaceVisitor<'a, 'v> {
    fset: &'a FileSet,
    pending: &'v mut Vec<(u32, String, TextEdit)>,
    /// Blocks that have a finding when comments are ignored, in walk order,
    /// with their `want_newline`. Only these can have one with comments.
    candidates: &'v mut Vec<(&'a BlockStmt, bool)>,
    want_newline: HashMap<i64, bool>,
    multi_if: bool,
    multi_func: bool,
}

/// Line of `pos` (with `//line` adjustments, as `position(pos).line`), without
/// cloning the file name into a `Position` — this runs several times per block.
fn pos_line(fset: &FileSet, pos: Pos) -> i64 {
    fset.line_for(pos, true)
}

fn check_multi_line(v: &mut WhitespaceVisitor<'_, '_>, body: &BlockStmt, start: Pos, end: Pos) {
    if pos_line(v.fset, end) > pos_line(v.fset, start) {
        v.want_newline.insert(body.lbrace.0, true);
    }
}

/// First/last content inside a block (statement or comment), plus opening pos.
fn first_and_last(
    comments: &[CommentGroup],
    fset: &FileSet,
    stmt: &BlockStmt,
) -> (Pos, Option<(Pos, Pos)>, Option<(Pos, Pos)>) {
    let mut opening_pos = Pos(stmt.lbrace.0 + 1);

    if stmt.list.is_empty() {
        return (opening_pos, None, None);
    }

    let mut first = (stmt.list[0].pos(), stmt.list[0].end());
    let mut last = {
        let s = stmt.list.last().unwrap();
        (s.pos(), s.end())
    };

    // Only comments whose start lies within the block's byte range
    // `[stmt.pos(), stmt.end())` can change `first`/`last`/`opening_pos`: every
    // branch below either requires the comment to be on the opening line
    // (`c.pos() > opening_pos`, i.e. past `{`) or strictly inside the block, and
    // the `<` / `>` guards drop everything else. `comments` arrives in source
    // order (ascending `pos`), so binary-search to the window start and stop at
    // the block end — turning the former O(blocks × file_comments) scan into
    // O(log C + comments_in_block). Comments after `stmt.end()` only ever reach
    // the opening-line branch for single-line blocks, which never yield a
    // leading/trailing-newline finding, so skipping them is finding-preserving.
    let lo = stmt.pos().0;
    let hi = stmt.end().0;
    let start = comments.partition_point(|c| c.pos().0 < lo);

    for c in &comments[start..] {
        if c.pos().0 >= hi {
            break;
        }
        // Comment on the `{` line after `{` → treat as opening content.
        if pos_line(fset, c.pos()) == pos_line(fset, opening_pos) && c.pos().0 > opening_pos.0 {
            if pos_line(fset, c.end()) != pos_line(fset, opening_pos) {
                first = (c.pos(), c.end());
            } else {
                opening_pos = c.end();
            }
        }

        if pos_line(fset, c.pos()) == pos_line(fset, stmt.pos())
            || pos_line(fset, c.end()) == pos_line(fset, stmt.end())
        {
            continue;
        }

        if c.pos().0 < stmt.pos().0 || c.end().0 > stmt.end().0 {
            continue;
        }

        if c.pos().0 < first.0.0 {
            first = (c.pos(), c.end());
        }
        if c.end().0 > last.1.0 {
            last = (c.pos(), c.end());
        }
    }

    (opening_pos, Some(first), Some(last))
}

/// A blank-line fix: everything between the brace and the code collapses to a
/// single newline.
///
/// The edit swallows the statement's indentation along with the blank lines —
/// upstream's spans start one past `{` and run to the statement itself — and
/// the formatter that runs after the fixes puts it back. Trying to preserve the
/// indent here would mean guessing at it; upstream does not.
fn newline_edit(pos: Pos, end: Pos) -> TextEdit {
    TextEdit {
        pos: pos.0 as u32,
        end: end.0 as u32,
        new_text: "\n".into(),
        empty_non_nil: false,
    }
}

fn check_start(fset: &FileSet, start: Pos, first: (Pos, Pos)) -> Option<(u32, String, TextEdit)> {
    if pos_line(fset, start) + 1 < pos_line(fset, first.0) {
        Some((
            start.0 as u32,
            "unnecessary leading newline".into(),
            newline_edit(start, first.0),
        ))
    } else {
        None
    }
}

fn check_end(fset: &FileSet, end: Pos, last: (Pos, Pos)) -> Option<(u32, String, TextEdit)> {
    if pos_line(fset, end) - 1 > pos_line(fset, last.1) {
        Some((
            end.0 as u32,
            "unnecessary trailing newline".into(),
            newline_edit(last.1, end),
        ))
    } else {
        None
    }
}

fn check_block<'a>(v: &mut WhitespaceVisitor<'a, '_>, stmt: &'a BlockStmt) {
    let want_newline = v.want_newline.get(&stmt.lbrace.0).copied().unwrap_or(false);
    let before = v.pending.len();
    check_block_with(v.fset, &[], stmt, want_newline, v.pending);
    if v.pending.len() > before {
        v.candidates.push((stmt, want_newline));
    }
}

/// The findings of one block, given the comments in its file (or any superset
/// of the ones inside the block — [`first_and_last`] windows them).
fn check_block_with(
    fset: &FileSet,
    comments: &[CommentGroup],
    stmt: &BlockStmt,
    want_newline: bool,
    pending: &mut Vec<(u32, String, TextEdit)>,
) {
    let comments = if want_newline { &[][..] } else { comments };
    let (opening, first, last) = first_and_last(comments, fset, stmt);

    if let Some(first) = first {
        let start_msg = check_start(fset, opening, first);
        if want_newline && start_msg.is_none() && !stmt.list.is_empty() {
            // The opposite direction: a multi-line header wants a blank line
            // after it, so this one *inserts* rather than collapsing.
            let at = stmt.list[0].pos();
            pending.push((
                opening.0 as u32,
                "multi-line statement should be followed by a newline".into(),
                TextEdit {
                    pos: at.0 as u32,
                    end: at.0 as u32,
                    new_text: "\n".into(),
                    empty_non_nil: false,
                },
            ));
        } else if !want_newline {
            if let Some(msg) = start_msg {
                pending.push(msg);
            }
        }
    }

    if let Some(last) = last {
        if let Some(msg) = check_end(fset, stmt.rbrace, last) {
            pending.push(msg);
        }
    }
}

impl<'a> Visitor<'a> for WhitespaceVisitor<'a, '_> {
    fn enter(&mut self, node: NodeRef<'a>) -> bool {
        match node {
            NodeRef::IfStmt(stmt) if self.multi_if => {
                check_multi_line(self, &stmt.body, stmt.cond.pos(), stmt.cond.end());
            }
            NodeRef::FuncLit(stmt) if self.multi_func => {
                check_multi_line(self, &stmt.body, stmt.ty.pos(), stmt.ty.end());
            }
            NodeRef::FuncDecl(stmt) if self.multi_func => {
                if let Some(body) = &stmt.body {
                    check_multi_line(self, body, stmt.ty.pos(), stmt.ty.end());
                }
            }
            NodeRef::BlockStmt(stmt) => {
                check_block(self, stmt);
            }
            _ => {}
        }
        true
    }
}

fn run_func<'a>(
    fset: &'a FileSet,
    decl: &'a FuncDecl,
    multi_if: bool,
    multi_func: bool,
    pending: &mut Vec<(u32, String, TextEdit)>,
    candidates: &mut Vec<(&'a BlockStmt, bool)>,
) {
    if decl.body.is_none() {
        return;
    }
    let mut visitor = WhitespaceVisitor {
        fset,
        pending,
        candidates,
        want_newline: HashMap::new(),
        multi_if,
        multi_func,
    };
    walk::walk(&mut visitor, NodeRef::FuncDecl(decl));
}

/// Every block of the file's functions with a finding when comments are
/// ignored — the only blocks that can have one with them (see `run`).
fn candidate_blocks<'a>(
    decls: &'a [Decl],
    fset: &'a FileSet,
    multi_if: bool,
    multi_func: bool,
) -> Vec<(&'a BlockStmt, bool)> {
    let mut candidates = Vec::new();
    let mut findings = Vec::new();
    for decl in decls {
        let Decl::FuncDecl(f) = decl else {
            continue;
        };
        run_func(fset, f, multi_if, multi_func, &mut findings, &mut candidates);
    }
    candidates
}

fn src_may_have_comments(src: &[u8]) -> bool {
    src.windows(2)
        .any(|w| w == b"//" || w == b"/*")
}

/// Scan COMMENT tokens and remap them onto `pass_file`'s byte base.
///
/// Cheaper than a full `PARSE_COMMENTS` re-parse: we only tokenize, then walk
/// the already-typed AST. Grouping matches `consume_comment_group(1)` —
/// adjacent comments with no empty line between them form one group; a real
/// (non-semicolon) token flushes the current group.
fn collect_comments(src: &[u8], pass_file: &File) -> Vec<CommentGroup> {
    if !src_may_have_comments(src) {
        return Vec::new();
    }

    let temp_fset = FileSet::new();
    let temp_file = temp_fset.add_file(pass_file.name(), -1, src.len() as i64);
    let temp_base = temp_file.base();
    let pass_base = pass_file.base();

    let mut sc = Scanner::new();
    sc.init(Arc::clone(&temp_file), src, None, SCAN_COMMENTS);

    let mut groups = Vec::new();
    let mut cur: Vec<Comment> = Vec::new();
    let mut endline: i64 = -1;

    loop {
        let (pos, tok, lit) = sc.scan();
        match tok {
            Token::EOF => break,
            Token::COMMENT => {
                let line = temp_fset.line_for(pos, true);
                if !cur.is_empty() && (endline < 0 || line > endline + 1) {
                    groups.push(CommentGroup {
                        list: std::mem::take(&mut cur),
                    });
                }
                let mut el = line;
                if lit.as_bytes().get(1) == Some(&b'*') {
                    el += lit.bytes().filter(|&b| b == b'\n').count() as i64;
                }
                endline = el;
                cur.push(Comment {
                    slash: Pos(pass_base + (pos.0 - temp_base)),
                    text: lit.into_owned(),
                });
            }
            Token::SEMICOLON => {
                // Inserted newline semis sit between adjacent line comments;
                // line-gap logic above already decides whether to join.
            }
            _ => {
                if !cur.is_empty() {
                    groups.push(CommentGroup {
                        list: std::mem::take(&mut cur),
                    });
                    endline = -1;
                }
            }
        }
    }
    if !cur.is_empty() {
        groups.push(CommentGroup { list: cur });
    }
    groups
}

/// The comment groups of `block` that [`first_and_last`] can act on, scanned
/// from `src` (the bytes of `pass_file`) without tokenizing the rest of the
/// file (PERF_TASKS_V9 §V9-99). `None` when the block's positions do not fit
/// the bytes; the caller then scans the whole file.
///
/// `first_and_last` reads only the first statement's start, the last
/// statement's end and `opening`, and a group can move them only when it lies
/// before the first statement or after the last one — or on the `{` line after
/// a first statement that shares it, where no leading-newline finding is
/// possible. So only two gaps matter: `{` to the first statement, and the last
/// statement to `}`. Both are bounded by tokens that end a group (`{`, `}` and
/// the statements' own first and last tokens), so the groups scanned there are
/// the whole file's groups, comment for comment. The one token that does *not*
/// end a group is a semicolon: when the first or last statement is an explicit
/// `;` (see [`is_semicolon`]), a group may run across it, so the whole block is
/// scanned instead — from `{`, which ends a group as well.
fn block_comments(src: &[u8], pass_file: &File, block: &BlockStmt) -> Option<Vec<CommentGroup>> {
    let (first, last) = (block.list.first()?, block.list.last()?);
    let base = pass_file.base();
    let off = |p: Pos| -> Option<usize> {
        let o = p.0.checked_sub(base)?;
        (0..=src.len() as i64).contains(&o).then_some(o as usize)
    };
    let lbrace = off(block.lbrace)?;
    let rbrace = off(block.rbrace)?;
    if rbrace >= src.len() || src[lbrace] != b'{' || src[rbrace] != b'}' {
        return None;
    }
    let mut groups = Vec::new();
    if is_semicolon(first) || is_semicolon(last) {
        scan_comment_range(src, pass_file, lbrace, rbrace + 1, &mut groups);
    } else {
        let (head_end, tail_start) = (off(first.pos())?, off(last.end())?);
        if !(lbrace < head_end && head_end <= tail_start && tail_start <= rbrace) {
            return None;
        }
        scan_comment_range(src, pass_file, lbrace + 1, head_end, &mut groups);
        scan_comment_range(src, pass_file, tail_start, rbrace, &mut groups);
    }
    Some(groups)
}

/// A statement whose last token may be a `;`, which does not end a comment
/// group: an `EmptyStmt`, bare or labelled (`L: ;`), or a `case` / `select`
/// clause whose body ends in one (a clause ends where its last statement
/// does).
fn is_semicolon(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::EmptyStmt(_) => true,
        Stmt::LabeledStmt(l) => is_semicolon(&l.stmt),
        Stmt::CaseClause(c) => c.body.last().is_some_and(is_semicolon),
        Stmt::CommClause(c) => c.body.last().is_some_and(is_semicolon),
        _ => false,
    }
}

/// [`collect_comments`] over `src[lo..hi]`, which must start at a token
/// boundary, appending to `out`. Lines come from `pass_file`, which the parse
/// of the same bytes built — `//line` directives included — so they are the
/// lines a scan of the whole file would see.
fn scan_comment_range(src: &[u8], pass_file: &File, lo: usize, hi: usize, out: &mut Vec<CommentGroup>) {
    let part = &src[lo..hi];
    if !part.contains(&b'/') {
        return;
    }
    let temp_fset = FileSet::new();
    let temp_file = temp_fset.add_file(pass_file.name(), -1, part.len() as i64);
    let temp_base = temp_file.base();
    let shift = pass_file.base() + lo as i64 - temp_base;

    let mut sc = Scanner::new();
    sc.init(Arc::clone(&temp_file), part, None, SCAN_COMMENTS);

    let mut cur: Vec<Comment> = Vec::new();
    let mut endline: i64 = -1;
    loop {
        let (pos, tok, lit) = sc.scan();
        match tok {
            Token::EOF => break,
            Token::COMMENT => {
                let at = Pos(pos.0 + shift);
                let line = pass_file.line_for(at, true);
                if !cur.is_empty() && (endline < 0 || line > endline + 1) {
                    out.push(CommentGroup {
                        list: std::mem::take(&mut cur),
                    });
                }
                let mut el = line;
                if lit.as_bytes().get(1) == Some(&b'*') {
                    el += lit.bytes().filter(|&b| b == b'\n').count() as i64;
                }
                endline = el;
                cur.push(Comment {
                    slash: at,
                    text: lit.into_owned(),
                });
            }
            Token::SEMICOLON => {}
            _ => {
                if !cur.is_empty() {
                    out.push(CommentGroup {
                        list: std::mem::take(&mut cur),
                    });
                    endline = -1;
                }
            }
        }
    }
    if !cur.is_empty() {
        out.push(CommentGroup { list: cur });
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "whitespace requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<WhitespaceOptions>("whitespace")
        .copied()
        .unwrap_or_default();

    let mut pending = Vec::new();
    let fset = pass.fset().clone();
    let paths = pass.pkg().compiled_go_files.clone();
    let n = pass.files().len();

    for i in 0..n {
        let file = &pass.files()[i];
        if !fset.with_position(file.pos(), true, |name, _, _, _| name.ends_with(".go")) {
            continue;
        }

        let Some(pass_file) = fset.file(file.pos()) else {
            continue;
        };

        // Comments can only *remove* findings: they move `first` earlier and
        // `last` later (never across a line that would create a gap), and an
        // opening-line comment keeps `opening` on the `{` line. A block with
        // no finding when comments are ignored therefore has none with them.
        // So check the file without comments first and look at comments only
        // in the blocks that found a candidate — most blocks have none.
        let candidates = candidate_blocks(&file.decls, &fset, options.multi_if, options.multi_func);
        if candidates.is_empty() {
            continue;
        }

        // Prefer a comment scan when the on-disk path is known. Fall back to
        // whatever comments the loaded AST already has (tests / overlays).
        let read;
        let src: Option<&[u8]> = if let Some(bytes) = pass.pkg().source_bytes(i) {
            Some(bytes)
        } else if let Some(path) = paths.get(i) {
            read = fs::read(path).ok();
            read.as_deref()
        } else {
            None
        };
        let src = src.filter(|b| b.len() as i64 == pass_file.size());

        let mut whole_file: Option<Vec<CommentGroup>> = None;
        for (block, want_newline) in candidates {
            let scanned;
            let comments: &[CommentGroup] = match src {
                _ if want_newline => &[],
                Some(src) => match block_comments(src, pass_file.as_ref(), block) {
                    Some(groups) => {
                        scanned = groups;
                        &scanned
                    }
                    None => whole_file.get_or_insert_with(|| collect_comments(src, pass_file.as_ref())),
                },
                None => &file.comments,
            };
            check_block_with(&fset, comments, block, want_newline, &mut pending);
        }
    }

    // Upstream's `analysis.SuggestedFix` literals (whitespace.go:118, 203,
    // 225 in v0.2.0) set no `Message`: the fix's message is `""`, not the
    // diagnostic's — it shows in `--out-format json`'s `SuggestedFixes`.
    for (pos, message, edit) in pending {
        pass.report(Diagnostic {
            pos,
            message,
            suggested_fixes: vec![SuggestedFix {
                message: String::new(),
                text_edits: vec![edit],
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "whitespace",
        doc: "Whitespace is a linter that checks for unnecessary newlines at the start and end of functions, if, for, etc.",
        url: "https://github.com/ultraware/whitespace",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff::parser::{parse_file, Mode};

    /// Every block's findings from the gap scan equal the ones from the whole
    /// file's comments, for every shape the gap argument in [`block_comments`]
    /// leans on.
    #[test]
    fn block_comments_match_the_whole_file_scan() {
        let src = "package p

func f(x int) {

	// leading group
	// still leading

	g()
	// between
	g()
	g() // trailing on the last line
	// trailing group

}

func onOpening() { // on the brace line
	g()

}

func onOpeningBlock() { /* opens
	and spans */

	g()
}

func firstOnBrace() { g() // after first

	g()
}

func semis() {
	// a
	;
	// b

}

func labelled() {

	g()
L: /* a */ ;
	// b

}

func nested() {
	if true {

		// c
		g()

	}
	_ = func() {
		/* x */ g() /* y */

	}
	for {
		// only a comment


		g()
	}
}

func clauses(x int, c chan int) {
	switch x { case 1: /* a
	*/ ;
	// b
	}
	switch x { case 1: /* a
	*/ ; // b

	}
	select { default: /* a
	*/ ;
	// b
	}
	switch x {
	case 1:
		g()
	// after the clause

	}
}

func directive() {

//line other.go:100
	g()

	/* tail */

}

func strings() {

	_ = \"// not a comment\"
	_ = `/* nor this
	*/`

}

func g() {}
";
        let fset = FileSet::new();
        let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parses");
        let pass_file = fset.file(file.pos()).expect("file");
        let whole = collect_comments(src.as_bytes(), pass_file.as_ref());
        assert!(whole.len() > 10, "fixture has comments: {}", whole.len());

        let mut blocks: Vec<&BlockStmt> = Vec::new();
        walk::inspect(NodeRef::File(&file), |n| {
            if let Some(NodeRef::BlockStmt(b)) = n {
                blocks.push(b);
            }
            true
        });
        assert_eq!(blocks.len(), 18);

        let (mut scanned, mut with_findings) = (0, 0);
        for b in blocks {
            let Some(groups) = block_comments(src.as_bytes(), pass_file.as_ref(), b) else {
                assert!(b.list.is_empty(), "block at {:?} fell back", b.lbrace);
                continue;
            };
            scanned += 1;
            let (o1, f1, l1) = first_and_last(&whole, &fset, b);
            let (o2, f2, l2) = first_and_last(&groups, &fset, b);
            // A first statement on the `{` line rules out a leading-newline
            // finding, so a comment after it on that line (which the gap scan
            // does not see) may move `opening` along the line harmlessly.
            if pos_line(&fset, b.list[0].pos()) != pos_line(&fset, b.lbrace) {
                assert_eq!(o1, o2, "opening of block at {:?}", b.lbrace);
                assert_eq!(f1.map(|f| f.0), f2.map(|f| f.0), "first of block at {:?}", b.lbrace);
            } else {
                for o in [o1, o2] {
                    assert_eq!(pos_line(&fset, o), pos_line(&fset, b.lbrace));
                }
            }
            assert_eq!(l1.map(|l| l.1), l2.map(|l| l.1), "last of block at {:?}", b.lbrace);

            let (mut a, mut c) = (Vec::new(), Vec::new());
            check_block_with(&fset, &whole, b, false, &mut a);
            check_block_with(&fset, &groups, b, false, &mut c);
            let key = |v: &[(u32, String, TextEdit)]| -> Vec<(u32, String, u32, u32)> {
                v.iter().map(|(p, m, e)| (*p, m.clone(), e.pos, e.end)).collect()
            };
            assert_eq!(key(&a), key(&c), "findings of block at {:?}", b.lbrace);
            with_findings += usize::from(!a.is_empty());
        }
        assert_eq!(scanned, 17);
        assert!(with_findings >= 6, "{with_findings}");
    }
}
