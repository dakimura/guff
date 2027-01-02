//! S1008 — simplify returning boolean expression.
//!
//! Port of `honnef.co/go/tools/simple/s1008`.

use std::sync::OnceLock;

use guff::ast::{BlockStmt, Comment, CommentGroup, Expr, Stmt};
use guff::commentmap::{new_comment_map, CommentMap};
use guff::parser::{parse_file, PARSE_COMMENTS};
use guff::position::FileSet;
use guff::node_mask;
use guff::token::Token;
use guff::walk::{stmt_ref, NodeRef};
use guff_analysis::code::{is_call_to_any, is_integer_literal};
use guff_analysis::passes::inspect;
use guff_analysis::{match_pattern, match_pos, AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_pattern::{must_parse, Pattern};

use crate::astutil::{not, paren};
use crate::render::render_expr;

static IF_PAT: OnceLock<Pattern> = OnceLock::new();
static RET_PAT: OnceLock<Pattern> = OnceLock::new();

/// `checkIfReturnQIf`.
fn if_pat() -> &'static Pattern {
    IF_PAT.get_or_init(|| {
        must_parse(
            r#"(IfStmt nil cond [(ReturnStmt [ret@(Builtin (Or "true" "false"))])] nil)"#,
        )
    })
}

/// `checkIfReturnQRet`.
fn ret_pat() -> &'static Pattern {
    RET_PAT.get_or_init(|| must_parse(r#"(ReturnStmt [ret@(Builtin (Or "true" "false"))])"#))
}

/// The file's comments, with positions in `pass.fset()`.
///
/// `file.comments` on the analysis AST is **empty for anything below the file
/// header**: the shared load runs the parser without `PARSE_COMMENTS`, so a
/// comment inside a function body is not in the tree at all. S1008 has always
/// had the `hasComments` guard upstream requires — it just always answered
/// "no", so every one of these was reported and upstream reports none:
///
/// ```go
/// if 1 == x { return true }
/// // any comment here
/// return false
/// ```
///
/// COMPAT-HARDENING §4 records this same root cause diagnosed separately for
/// buildtag, directive, comments-density, comment-spacings and four others;
/// this is the ninth, and the first one a fuzzer found rather than a human
/// (`compat/fuzz.py`, Phase 6).
///
/// The reparse gets its own `FileSet`, so every position has to be mapped back
/// before the comments can be matched against analysis-AST nodes — the comment
/// map keys on node identity in the tree it was built over, which must be the
/// analysis tree for `filter` to find anything.
fn comments_with_positions(pass: &Pass<'_>, file: &guff::ast::File) -> Vec<CommentGroup> {
    // The analysis FileSet may name a file by full path or by basename
    // depending on how it was loaded, so compare on the basename of both.
    let Some(fname) = pass.fset().file(file.pos()).map(|f| f.name().to_string()) else {
        return Vec::new();
    };
    let base = std::path::Path::new(&fname)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(fname.as_str())
        .to_string();
    let Some((index, path)) = pass
        .pkg()
        .compiled_go_files
        .iter()
        .enumerate()
        .find(|(_, p)| p.file_name().and_then(|s| s.to_str()) == Some(base.as_str()))
    else {
        return Vec::new();
    };
    // The type-checker already read this file; re-opening it makes the kernel
    // do the work twice (PERF_TASKS_V3 V1-4).
    let owned;
    let src: &[u8] = match pass.pkg().source_bytes(index) {
        Some(b) => b,
        None => match std::fs::read(path) {
            Ok(b) => {
                owned = b;
                &owned
            }
            Err(_) => return Vec::new(),
        },
    };
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let rfset = FileSet::new();
    let Ok(rfile) = parse_file(&rfset, name, src, PARSE_COMMENTS) else {
        return Vec::new();
    };
    let Some(to) = pass.fset().file(file.pos()) else {
        return Vec::new();
    };
    // Every comment came out of the same reparse, so it lives in the one file
    // `rfset` holds — look it up once instead of per comment.
    let Some(from) = rfset.file(rfile.package) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(rfile.comments.len());
    for group in &rfile.comments {
        let mut list = Vec::with_capacity(group.list.len());
        for c in &group.list {
            let offset = from.offset(c.slash);
            if offset < 0 || offset > to.size() {
                continue;
            }
            list.push(Comment {
                slash: to.pos(offset),
                text: c.text.clone(),
            });
        }
        if !list.is_empty() {
            out.push(CommentGroup { list });
        }
    }
    out
}

fn has_comments(cm: &CommentMap<'_>, n: NodeRef<'_>) -> bool {
    let filtered = cm.filter(n);
    for group in filtered.comments() {
        for cmt in &group.list {
            if cmt.text.starts_with("//@ diag") {
                continue;
            }
            return true;
        }
    }
    false
}

fn negate(pass: &Pass<'_>, expr: &Expr) -> Expr {
    match expr {
        Expr::BinaryExpr(b) => {
            let mut out = b.clone();
            out.op = match b.op {
                Token::EQL => Token::NEQ,
                Token::LSS => Token::GEQ,
                // Some builtins never return negative ints; "len(x) <= 0"
                // should be "len(x) == 0".
                Token::GTR => match &*b.x {
                    Expr::CallExpr(call)
                        if is_call_to_any(pass, call, &["len", "cap", "copy"])
                            && is_integer_literal(pass, &b.y, 0) =>
                    {
                        Token::EQL
                    }
                    _ => Token::LEQ,
                },
                Token::NEQ => Token::EQL,
                Token::LEQ => Token::GTR,
                Token::GEQ => Token::LSS,
                op => op,
            };
            Expr::BinaryExpr(out)
        }
        Expr::UnaryExpr(u) if u.op == Token::NOT => (*u.x).clone(),
        Expr::Ident(_)
        | Expr::CallExpr(_)
        | Expr::IndexExpr(_)
        | Expr::StarExpr(_)
        | Expr::UnaryExpr(_) => not(expr.clone()),
        other => not(paren(other.clone())),
    }
}

/// `cm` is `None` during the structural pre-pass, which asks only whether this
/// file contains the shape at all — see [`run`]. Everything above the comment
/// test is pure AST and answers identically either way.
fn check_block(
    pass: &Pass<'_>,
    block: &BlockStmt,
    cm: Option<&CommentMap<'_>>,
) -> Option<(u32, String)> {
    let [before @ .., n1, n2] = block.list.as_slice() else {
        return None;
    };
    // A series of if statements. A plain type assertion: unlike the patterns,
    // it does not look through a label or a block.
    if matches!(before.last(), Some(Stmt::IfStmt(_))) {
        return None;
    }
    // Matched as statements and commented and reported as such: `n1` may be the
    // block or the label around the `if`.
    let (n1, n2) = (stmt_ref(n1), stmt_ref(n2));
    let m1 = match_pattern(pass, if_pat(), n1)?;
    let m2 = match_pattern(pass, ret_pat(), n2)?;
    let cond = m1.state.get("cond")?.as_expr()?;
    if let Expr::BinaryExpr(b) = cond {
        if !matches!(
            b.op,
            Token::EQL | Token::LSS | Token::GTR | Token::NEQ | Token::LEQ | Token::GEQ
        ) {
            return None;
        }
    }
    let ret1 = &m1.state.get("ret")?.as_ident()?.name;
    let ret2 = &m2.state.get("ret")?.as_ident()?.name;
    if ret1 == ret2 {
        return None;
    }
    if let Some(cm) = cm {
        if has_comments(cm, n1) || has_comments(cm, n2) {
            return None;
        }
    }

    let orig = render_expr(pass, cond);
    let simplified = if ret1 == "false" {
        render_expr(pass, &negate(pass, cond))
    } else {
        orig.clone()
    };
    Some((
        match_pos(n1),
        format!(
            "should use 'return {simplified}' instead of 'if {orig} {{ return {ret1} }}; return {ret2}'"
        ),
    ))
}

/// `report.FilterGenerated`, which upstream passes to each `report.Report`:
/// decided per finding, by the file the finding *displays* in (a `//line`
/// into another `.go` file moves it), with honnef's whole-file scan rather
/// than the go/ast header rule (see `code::is_generated_file_at`). Not per
/// file: a generated file's findings after `//line plain.go:N` are kept.
fn filtered_as_generated(pass: &Pass<'_>, pos: u32) -> bool {
    guff_analysis::code::is_generated_file_at(pass, pos)
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1008 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<(u32, String)> = Vec::new();
    {
        let files = pass.files();
        for file in files {
            // The comment map below costs a disk read, a full `PARSE_COMMENTS`
            // reparse and a whole-file walk — more than every other S1008 check
            // put together, and it used to be paid for every file in the
            // package. Almost no file contains the `if cond { return true };
            // return false` shape, so ask the cheap question first and build
            // nothing when the answer is no. Same shape as SA4006's
            // `OnceCell<IdentIndex>`, spelled as two walks because a
            // `CommentMap` borrows the reparse it was built over.
            let mut has_candidate = false;
            inspect.preorder_typed(node_mask!(BlockStmt), std::slice::from_ref(file), |n| {
                if has_candidate {
                    return;
                }
                let NodeRef::BlockStmt(block) = n else {
                    return;
                };
                has_candidate = check_block(pass, block, None)
                    .is_some_and(|(pos, _)| !filtered_as_generated(pass, pos));
            });
            if !has_candidate {
                continue;
            }
            let reparsed = comments_with_positions(pass, file);
            let cm = new_comment_map(
                pass.fset(),
                guff::walk::NodeRef::File(file),
                &reparsed,
            );
            inspect.preorder_typed(node_mask!(BlockStmt), std::slice::from_ref(file), |n| {
                let NodeRef::BlockStmt(block) = n else {
                    return;
                };
                if let Some(diag) = check_block(pass, block, Some(&cm)) {
                    if !filtered_as_generated(pass, diag.0) {
                        pending.push(diag);
                    }
                }
            });
        }
    }
    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

fn s1008_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "S1008",
        doc: "simplify returning boolean expression",
        url: "https://staticcheck.dev/docs/checks/#S1008",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

/// S1008 analyzer singleton.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(s1008_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn s1008_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
