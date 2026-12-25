//! S1011 — use a single append to concatenate two slices.
//!
//! Port of `honnef.co/go/tools/simple/s1011`.

use std::sync::OnceLock;

use guff::ast::{AssignStmt, CallExpr, Expr, Ident, IndexExpr, RangeStmt, Stmt};
use guff::node_mask;
use guff::token::Token;
use guff::walk::NodeRef;
use guff_analysis::code::{is_call_to, object_of, refers_to};
use guff_analysis::passes::{buildir, facts::purity, inspect};
use crate::astutil::{self, match_ast, unparen};
use crate::render::render_stmt;
use crate::sideeffects::Purity;
use guff_analysis::code;
use guff_analysis::{
    match_pos, AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_types::TypeId;

fn expr_type(pass: &Pass<'_>, expr: &Expr) -> Option<TypeId> {
    pass.types_info()?.types.get(&expr.id()).map(|tv| tv.typ)
}

fn render_type(pass: &Pass<'_>, typ: TypeId) -> Option<String> {
    let a = pass.pkg().type_artifacts.as_ref()?;
    Some(guff_types::typestring::type_string(
        &a.types,
        &a.objects,
        &a.packages,
        typ,
        None,
    ))
}

fn same_key(pass: &Pass<'_>, a: &Ident, b: &Ident) -> bool {
    match (object_of(pass, a), object_of(pass, b)) {
        (Some(oa), Some(ob)) => oa == ob,
        _ => a.name == b.name,
    }
}

fn is_append_to_lhs(pass: &Pass<'_>, call: &CallExpr, lhs: &Expr) -> bool {
    is_call_to(pass, call, "append") && call.args.len() == 2 && match_ast(pass, &call.args[0], lhs)
}

fn check_append_loop<'a>(
    pass: &Pass<'_>,
    purity: &Purity<'_, '_>,
    rs: &'a RangeStmt) -> Option<(&'a Expr, &'a Expr)> {
    let key = rs.key.as_ref().and_then(|e| match e {
        Expr::Ident(id) => Some(id),
        _ => None,
    })?;
    let x = &rs.x;
    let body = &rs.body.list;

    let (lhs, idx_obj) = if let Some(val) = rs.value.as_ref().and_then(|e| match e {
        Expr::Ident(id) => Some(id),
        _ => None,
    }) {
        if key.name != "_" || body.len() != 1 {
            return None;
        }
        let Stmt::AssignStmt(AssignStmt { lhs, rhs, tok, .. }) = &body[0] else {
            return None;
        };
        if tok != &Some(Token::ASSIGN) || lhs.len() != 1 || rhs.len() != 1 {
            return None;
        }
        let Expr::CallExpr(call) = unparen(&rhs[0]) else {
            return None;
        };
        if !is_append_to_lhs(pass, call, &lhs[0]) {
            return None;
        }
        let Expr::Ident(arg_val) = unparen(&call.args[1]) else {
            return None;
        };
        if !same_key(pass, arg_val, val) {
            return None;
        }
        let val_obj = object_of(pass, val)?;
        if refers_to(pass, &lhs[0], val_obj) {
            return None;
        }
        (&lhs[0], None)
    } else if body.len() == 1 {
        let Stmt::AssignStmt(AssignStmt { lhs, rhs, tok, .. }) = &body[0] else {
            return None;
        };
        if tok != &Some(Token::ASSIGN) || lhs.len() != 1 || rhs.len() != 1 {
            return None;
        };
        let Expr::CallExpr(call) = unparen(&rhs[0]) else {
            return None;
        };
        let Expr::IndexExpr(IndexExpr { x: ix, index, .. }) = unparen(call.args.get(1)?) else {
            return None;
        };
        if !match_ast(pass, ix, x) {
            return None;
        }
        let Expr::Ident(idx) = unparen(index) else {
            return None;
        };
        if !same_key(pass, idx, key) || !is_append_to_lhs(pass, call, &lhs[0]) {
            return None;
        }
        let idx_obj = object_of(pass, idx)?;
        if refers_to(pass, &lhs[0], idx_obj) {
            return None;
        }
        (&lhs[0], Some(idx_obj))
    } else if body.len() == 2 {
        let Stmt::AssignStmt(first) = &body[0] else {
            return None;
        };
        let Stmt::AssignStmt(second) = &body[1] else {
            return None;
        };
        if !matches!(first.tok, Some(Token::DEFINE)) || first.lhs.len() != 1 || first.rhs.len() != 1 {
            return None;
        };
        let val = match &first.lhs[0] {
            Expr::Ident(id) => id,
            _ => return None,
        };
        let Expr::IndexExpr(IndexExpr { x: ix, index, .. }) = unparen(&first.rhs[0]) else {
            return None;
        };
        if !match_ast(pass, ix, x) {
            return None;
        }
        let Expr::Ident(idx) = unparen(index) else {
            return None;
        };
        if !same_key(pass, idx, key) {
            return None;
        }
        if !matches!(second.tok, Some(Token::ASSIGN)) || second.lhs.len() != 1 || second.rhs.len() != 1 {
            return None;
        }
        let Expr::CallExpr(call) = unparen(&second.rhs[0]) else {
            return None;
        };
        if !is_append_to_lhs(pass, call, &second.lhs[0]) || !same_key(pass, match unparen(&call.args[1]) {
            Expr::Ident(v) => v,
            _ => return None,
        }, val) {
            return None;
        }
        let val_obj = object_of(pass, val)?;
        if refers_to(pass, &second.lhs[0], val_obj) {
            return None;
        }
        (&second.lhs[0], Some(object_of(pass, idx)?))
    } else {
        return None;
    };

    if let Some(idx_obj) = idx_obj {
        if refers_to(pass, lhs, idx_obj) {
            return None;
        }
        // "When using an index-based loop, x gets evaluated repeatedly and thus
        // should be pure. This doesn't matter for value-based loops, because x
        // only gets evaluated once."
        if purity.may_have_side_effects(x) {
            return None;
        }
    }

    // "The lhs may be dynamic and return different values on each iteration",
    // upstream's own example being
    // `bar()[0] = append(bar()[0], x[i])`. Dead weight while the destination
    // had to be an identifier; load-bearing now that it need not be.
    if purity.may_have_side_effects(lhs) {
        return None;
    }

    let src = expr_type(pass, x)?;
    let dst = expr_type(pass, lhs)?;
    if render_type(pass, src) != render_type(pass, dst) {
        return None;
    }
    Some((lhs, x))
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1011 requires inspect analyzer".to_string())?
        .clone();

    let purity =
        Purity::of(pass).ok_or_else(|| "S1011 requires buildir and purity".to_string())?;
    let mut pending: Vec<(u32, String, TextEdit)> = Vec::new();
    inspect.preorder_typed(node_mask!(RangeStmt), pass.files(), |node| {
        let NodeRef::RangeStmt(rs) = node else {
            return;
        };
        let Some((dst, src)) = check_append_loop(pass, &purity, rs) else {
            return;
        };
        // `r` is the AssignStmt `lhs = append(lhs, x...)`: the message quotes
        // it, and `edit.ReplaceWithNode(fset, node, r)` puts it in the place of
        // the whole range statement.
        let (dst, src) = (unparen(dst).clone(), unparen(src).clone());
        let append = Expr::CallExpr(CallExpr {
            fun: Box::new(astutil::ident("append")),
            lparen: Default::default(),
            args: vec![dst.clone(), src],
            // Any valid position, as upstream's `Ellipsis: 1`.
            ellipsis: guff::Pos(1),
            rparen: Default::default(),
            id: 0,
        });
        let Some(text) = render_stmt(pass, &astutil::assign(dst, append)) else {
            return;
        };
        pending.push((
            match_pos(node),
            format!("should replace loop with {text}"),
            TextEdit {
                pos: rs.for_.0 as u32,
                end: rs.body.end().0 as u32,
                new_text: text,
                empty_non_nil: false,
            },
        ));
    });
    for (pos, message, edit) in pending {
        if code::is_generated_file_at(pass, pos) {
            continue;
        }
        pass.report(Diagnostic {
            pos,
            message,
            suggested_fixes: vec![SuggestedFix {
                message: "Replace loop with call to append".into(),
                text_edits: vec![edit],
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

fn s1011_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "S1011",
        doc: "use a single append to concatenate two slices",
        url: "https://staticcheck.dev/docs/checks/#S1011",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer(), buildir::analyzer(), purity::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(s1011_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn s1011_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
