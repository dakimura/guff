//! QF1002 — convert untagged switch to tagged switch.
//!
//! Port of `honnef.co/go/tools/quickfix/qf1002`.

use std::sync::OnceLock;

use guff::ast::{BinaryExpr, CaseClause, Expr, Stmt, SwitchStmt};
use guff::node_mask;
use guff::token::Token;
use guff::walk::NodeRef;
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};

use crate::astutil::{equal, unparen};
use crate::render::render_expr;

use crate::sideeffects::may_have_side_effects;

/// Collect `x == y` / `x == y || x == z` pairs. Returns false if the expression
/// is not a valid switch-style comparison chain.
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

fn check_switch(pass: &Pass<'_>, swtch: &SwitchStmt, pending: &mut Vec<(u32, u32, String, Vec<TextEdit>)>) {
    if swtch.tag.is_some() || swtch.body.list.is_empty() {
        return;
    }

    let mut pairs: Vec<Vec<&BinaryExpr>> = Vec::with_capacity(swtch.body.list.len());
    for stmt in &swtch.body.list {
        let Stmt::CaseClause(clause) = stmt else {
            return;
        };
        let mut case_pairs = Vec::new();
        for cond in &clause.list {
            if !find_switch_pairs(cond, &mut case_pairs) {
                return;
            }
        }
        pairs.push(case_pairs);
    }

    let mut x: Option<&Expr> = None;
    for case_pairs in &pairs {
        if case_pairs.is_empty() {
            continue;
        }
        match x {
            None => x = Some(&case_pairs[0].x),
            Some(prev) if !equal(prev, &case_pairs[0].x) => return,
            _ => {}
        }
    }
    let Some(x) = x else {
        // default-only switch
        return;
    };

    let x_render = render_expr(pass, x);
    let mut edits = Vec::new();
    for (i, stmt) in swtch.body.list.iter().enumerate() {
        let Stmt::CaseClause(CaseClause { list, colon, .. }) = stmt else {
            continue;
        };
        if list.is_empty() {
            continue;
        }
        let values: Vec<String> = pairs[i]
            .iter()
            .map(|b| {
                // One level of parentheses, as upstream strips.
                let y = match &*b.y {
                    Expr::ParenExpr(p) => &p.x,
                    y => y,
                };
                render_expr(pass, y)
            })
            .collect();
        edits.push(TextEdit {
            pos: list[0].pos().0 as u32,
            end: colon.0 as u32,
            new_text: values.join(", "),
            empty_non_nil: false,
        });
    }
    // Insert tag after `{` of the switch body.
    let lbrace = swtch.body.lbrace.0 as u32;
    edits.push(TextEdit {
        pos: lbrace,
        end: lbrace,
        new_text: format!(" {x_render}"),
        empty_non_nil: false,
    });

    pending.push((
        swtch.switch.0 as u32,
        swtch.switch.0 as u32 + 6, // "switch"
        format!("could use tagged switch on {x_render}"),
        edits,
    ));
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "QF1002 requires inspect analyzer".to_string())?
        .clone();

    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(SwitchStmt), pass.files(), |node| {
        if let NodeRef::SwitchStmt(swtch) = node {
            check_switch(pass, swtch, &mut pending);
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

fn qf1002_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "QF1002",
        doc: "convert untagged switch to tagged switch",
        url: "https://staticcheck.dev/docs/checks/#QF1002",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(qf1002_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn qf1002_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
