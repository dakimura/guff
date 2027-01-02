//! `assign` — check for useless assignments.
//!
//! Port of `golang.org/x/tools/go/analysis/passes/assign`.

use std::sync::OnceLock;

use guff::ast::{AssignStmt, Expr, IndexExpr};
use guff::node_mask;
use guff::position::Pos;
use guff::token::Token;
use guff::walk::NodeRef;
use guff_analysis::passes::inspect;
use guff_analysis::{
    refactor, AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix,
    TextEdit,
};
use guff_types::arena::TypeData;

use crate::expreq::unparen;
use crate::govet_util::{no_effects, same_format, ExprFormatter};

fn is_map_index(pass: &Pass<'_>, e: &Expr) -> bool {
    let Expr::IndexExpr(IndexExpr { x, .. }) = unparen(e) else {
        return false;
    };
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(t) = info.types.get(&x.id()).map(|tv| tv.typ) else {
        return false;
    };
    matches!(artifacts.types.get(t.underlying(&artifacts.types)), TypeData::Map(_))
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "assign requires inspect analyzer".to_string())?
        .clone();

    let mut fmt = ExprFormatter::default();
    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(AssignStmt), pass.files(), |n| {
        let NodeRef::AssignStmt(AssignStmt { tok, lhs, rhs, .. }) = n else {
            return;
        };
        if *tok != Some(Token::ASSIGN) || lhs.len() != rhs.len() {
            return;
        }
        let mut exprs = Vec::new();
        let mut edits = Vec::new();
        // The start of the current run of self-assignments, on either side.
        let mut run_start: Option<(Pos, Pos)> = None;
        for (i, (l, r)) in lhs.iter().zip(rhs).enumerate() {
            // Upstream's tests in the cheapest order. The two sides have to be
            // the same kind of node before their texts are compared: go/printer
            // writes `((x))` as `(x)`.
            let is_self_assign = std::mem::discriminant(l) == std::mem::discriminant(r)
                && same_format(pass, &mut fmt, l, r)
                && !is_map_index(pass, l)
                && no_effects(pass, l)
                && no_effects(pass, r);
            if is_self_assign {
                exprs.push(fmt.format(pass, l));
                if run_start.is_none() {
                    // A run takes the comma before it, or, when it opens the
                    // statement, the one after it.
                    run_start = Some(match i {
                        0 => (l.pos(), r.pos()),
                        _ => (lhs[i - 1].end(), rhs[i - 1].end()),
                    });
                }
            } else if let Some((from_l, from_r)) = run_start.take() {
                let (to_l, to_r) = if from_l == lhs[0].pos() {
                    (l.pos(), r.pos())
                } else {
                    (lhs[i - 1].end(), rhs[i - 1].end())
                };
                edits.extend([deletion(from_l, to_l), deletion(from_r, to_r)]);
            }
        }
        if exprs.is_empty() {
            return;
        }
        let (pos, end) = (lhs[0].pos(), rhs[rhs.len() - 1].end());
        if let Some((from_l, from_r)) = run_start {
            edits.extend([deletion(from_l, lhs[lhs.len() - 1].end()), deletion(from_r, end)]);
        }
        if exprs.len() == lhs.len() {
            // Nothing else is assigned: the statement goes.
            edits = refactor::enclosing_file(pass, pos.0 as u32)
                .map(|file| refactor::delete_stmt(pass, file, pos.0 as u32, end.0 as u32))
                .unwrap_or_default();
        }
        pending.push(Diagnostic {
            pos: pos.0 as u32,
            message: format!("self-assignment of {}", exprs.join(", ")),
            suggested_fixes: vec![SuggestedFix {
                message: "Remove self-assignment".into(),
                text_edits: edits,
            }],
            ..Diagnostic::default()
        });
    });

    for diagnostic in pending {
        pass.report(diagnostic);
    }
    Ok(None)
}

fn deletion(from: Pos, to: Pos) -> TextEdit {
    TextEdit {
        pos: from.0 as u32,
        end: to.0 as u32,
        new_text: String::new(),
        empty_non_nil: false,
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "assign",
        doc: "check for useless assignments",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/assign",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
