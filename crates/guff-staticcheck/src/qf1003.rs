//! QF1003 — convert if/else-if chain to tagged switch.
//!
//! Port of `honnef.co/go/tools/quickfix/qf1003`.

use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::{BinaryExpr, Expr, IfStmt, Stmt};
use guff::node_mask;
use guff::token::Token;
use guff::walk::{preorder, NodeRef};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};

use crate::astutil::{equal, unparen};
use crate::render::render_expr;

use crate::sideeffects::may_have_side_effects;

fn find_switch_pairs<'a>(expr: &'a Expr, pairs: &mut Vec<&'a BinaryExpr>) -> bool {
    let binexpr = match unparen(expr) {
        Expr::BinaryExpr(b) => b,
        _ => return false,
    };
    match binexpr.op {
        Token::EQL => {
            if may_have_side_effects(&binexpr.x) || may_have_side_effects(&binexpr.y) {
                return false;
            }
            if !pairs.is_empty() && !equal(&binexpr.x, &pairs[0].x) {
                return false;
            }
            pairs.push(binexpr);
            true
        }
        Token::LOR => {
            find_switch_pairs(&binexpr.x, pairs) && find_switch_pairs(&binexpr.y, pairs)
        }
        _ => false,
    }
}

fn body_has_non_goto_branch(body: &guff::ast::BlockStmt) -> bool {
    let mut skip = false;
    preorder(NodeRef::BlockStmt(body), |node| {
        if let NodeRef::BranchStmt(b) = node {
            if b.tok != Token::GOTO {
                skip = true;
                return false;
            }
        }
        true
    });
    skip
}

fn check_if_chain(pass: &Pass<'_>, ifstmt: &IfStmt, pending: &mut Vec<(u32, u32, String, Vec<TextEdit>)>) {
    // Each condition's equality pairs, in chain order. Upstream ranges over a
    // map here, so which of several `Equal` operands it prints varies; the
    // first one is as good an answer as any and always the same.
    let mut chain: Vec<Vec<&BinaryExpr>> = Vec::new();

    let mut item = Some(ifstmt);
    while let Some(cur) = item {
        if cur.init.is_some() {
            return;
        }
        if body_has_non_goto_branch(&cur.body) {
            return;
        }
        let mut pairs = Vec::new();
        if !find_switch_pairs(&cur.cond, &mut pairs) {
            return;
        }
        chain.push(pairs);
        item = match cur.else_.as_deref() {
            Some(Stmt::IfStmt(els)) => Some(els),
            Some(Stmt::BlockStmt(_)) | None => None,
            Some(_) => return,
        };
    }

    let mut x: Option<&Expr> = None;
    for pairs in &chain {
        if pairs.is_empty() {
            continue;
        }
        match x {
            None => x = Some(&pairs[0].x),
            Some(prev) if !equal(prev, &pairs[0].x) => return,
            _ => {}
        }
    }
    let Some(x) = x else {
        return;
    };
    // Require at least two `if`s to avoid clutter.
    if chain.len() < 2 {
        return;
    }

    let x_render = render_expr(pass, x);
    let mut edits = vec![TextEdit {
        pos: ifstmt.if_.0 as u32,
        end: ifstmt.if_.0 as u32,
        new_text: format!("switch {x_render} {{\n"),
        empty_non_nil: false,
    }];

    let mut pairs = chain.iter();
    let mut item = Some(ifstmt);
    while let Some(cur) = item {
        let end = match cur.else_.as_deref() {
            Some(els) => els.pos().0 as u32,
            None => cur.body.rbrace.0 as u32,
        };
        let conds: Vec<String> = pairs
            .next()
            .into_iter()
            .flatten()
            .map(|b| {
                // One level of parentheses, as upstream strips.
                let y = match &*b.y {
                    Expr::ParenExpr(p) => &p.x,
                    y => y,
                };
                render_expr(pass, y)
            })
            .collect();
        let sconds = conds.join(", ");
        edits.push(TextEdit {
            pos: cur.if_.0 as u32,
            end: cur.body.lbrace.0 as u32 + 1,
            new_text: format!("case {sconds}:"),
            empty_non_nil: false,
        });
        edits.push(TextEdit {
            pos: cur.body.rbrace.0 as u32,
            end,
            new_text: String::new(),
            empty_non_nil: false,
        });

        item = match cur.else_.as_deref() {
            Some(Stmt::IfStmt(els)) => Some(els),
            Some(Stmt::BlockStmt(els)) => {
                edits.push(TextEdit {
                    pos: els.lbrace.0 as u32,
                    end: els.lbrace.0 as u32 + 1,
                    new_text: "default:".into(),
                    empty_non_nil: false,
                });
                None
            }
            _ => None,
        };
    }

    pending.push((
        ifstmt.if_.0 as u32,
        ifstmt.if_.0 as u32 + 2, // "if"
        format!("could use tagged switch on {x_render}"),
        edits,
    ));
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "QF1003 requires inspect analyzer".to_string())?
        .clone();

    // Skip ifs that are else-if continuations (only process chain roots).
    let mut else_ifs = HashSet::new();
    inspect.preorder_typed(node_mask!(IfStmt), pass.files(), |node| {
        if let NodeRef::IfStmt(i) = node {
            if let Some(Stmt::IfStmt(els)) = i.else_.as_deref() {
                else_ifs.insert(els.id);
            }
        }
    });

    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(IfStmt), pass.files(), |node| {
        if let NodeRef::IfStmt(i) = node {
            if else_ifs.contains(&i.id) {
                return;
            }
            check_if_chain(pass, i, &mut pending);
        }
    });

    for (pos, end, message, text_edits) in pending {
        pass.report(Diagnostic {
            pos,
            end,
            message,
            suggested_fixes: vec![SuggestedFix {
                message: "Replace with tagged switch".into(),
                text_edits,
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

fn qf1003_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "QF1003",
        doc: "convert if/else-if chain to tagged switch",
        url: "https://staticcheck.dev/docs/checks/#QF1003",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(qf1003_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn qf1003_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
