//! QF1001 — apply De Morgan's law.
//!
//! Port of `honnef.co/go/tools/quickfix/qf1001`.
//!
use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::Expr;
use guff::node_mask;
use guff::token::Token;
use guff::walk::{NodeMask, NodeRef, expr_ref, preorder};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_types::alias::unalias_readonly;
use guff_types::predicates::is_float;

use crate::astutil::{copyable, negate_de_morgan, paren, simplify_parentheses, unparen};
use crate::render::render_node;

fn has_floats(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let mut found = false;
    preorder(expr_ref(expr), |node| {
        if found {
            return false;
        }
        // Check typed expression nodes via their AST id when available.
        let id = match node {
            NodeRef::Ident(e) => e.id(),
            NodeRef::BasicLit(e) => e.id,
            NodeRef::ParenExpr(e) => e.id,
            NodeRef::SelectorExpr(e) => e.id,
            NodeRef::IndexExpr(e) => e.id,
            NodeRef::CallExpr(e) => e.id,
            NodeRef::StarExpr(e) => e.id,
            NodeRef::UnaryExpr(e) => e.id,
            NodeRef::BinaryExpr(e) => e.id,
            NodeRef::SliceExpr(e) => e.id,
            NodeRef::TypeAssertExpr(e) => e.id,
            NodeRef::CompositeLit(e) => e.id,
            NodeRef::IndexListExpr(e) => e.id,
            NodeRef::KeyValueExpr(e) => e.id,
            _ => return true,
        };
        if let Some(tav) = info.types.get(&id) {
            let typ = unalias_readonly(&artifacts.types, tav.typ);
            if is_float(&artifacts.types, typ) {
                found = true;
                return false;
            }
        }
        true
    });
    found
}

/// The `!` expressions whose parent is a binary expression or the condition /
/// tag of an `if`, `for` or `switch` — `c.Parent().Node()` in upstream, so a
/// `!` under a `ParenExpr` or a call does not count.
fn wrapped_nots(inspect: &inspect::InspectResult, pass: &Pass<'_>) -> HashSet<i64> {
    let mut out = HashSet::new();
    let mut add = |e: &Expr| {
        if let Expr::UnaryExpr(u) = e {
            if u.op == Token::NOT {
                out.insert(u.op_pos.0);
            }
        }
    };
    const WANTED: NodeMask = node_mask!(BinaryExpr, ForStmt, IfStmt, SwitchStmt);
    inspect.preorder_typed(WANTED, pass.files(), |node| match node {
        NodeRef::IfStmt(i) => add(&i.cond),
        NodeRef::ForStmt(f) => {
            if let Some(c) = &f.cond {
                add(c);
            }
        }
        NodeRef::SwitchStmt(s) => {
            if let Some(t) = &s.tag {
                add(t);
            }
        }
        NodeRef::BinaryExpr(b) => {
            add(&b.x);
            add(&b.y);
        }
        _ => {}
    });
    out
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "QF1001 requires inspect analyzer".to_string())?
        .clone();

    let wrapped = wrapped_nots(&inspect, pass);
    let mut pending: Vec<(u32, u32, Vec<(String, String)>)> = Vec::new();
    inspect.preorder_typed(node_mask!(UnaryExpr), pass.files(), |node| {
        let NodeRef::UnaryExpr(u) = node else {
            return;
        };
        if u.op != Token::NOT {
            return;
        }
        // Match `!BinaryExpr` or `!(BinaryExpr)` (unparen).
        let inner = unparen(&u.x);
        let Expr::BinaryExpr(_) = inner else {
            return;
        };
        if has_floats(pass, inner) {
            return;
        }
        if !copyable(inner) {
            return;
        }
        let n = negate_de_morgan(inner, false);
        let nr = negate_de_morgan(inner, true);
        let ns = simplify_parentheses(n.clone());
        let nrs = simplify_parentheses(nr.clone());
        // Always parenthesise under a binary expression or an if/for/switch
        // header; go/printer strips the redundant ones when the file is
        // formatted.
        let wrap = wrapped.contains(&u.op_pos.0);
        let render = |e: Expr| render_node(pass, &if wrap { paren(e) } else { e });
        let (Some(bn), Some(bnr), Some(bns), Some(bnrs)) =
            (render(n), render(nr), render(ns), render(nrs))
        else {
            return;
        };
        // Upstream's fix list, literally: the plain form always, the
        // simplified one when simplifying changes the text, and the recursive
        // pair only when recursion changes it — compared against `bn` /
        // `bnr`, not against every fix already kept, and in this order.
        let mut fixes = vec![("Apply De Morgan's law".to_string(), bn.clone())];
        if bn != bns {
            fixes.push(("Apply De Morgan's law & simplify".to_string(), bns));
        }
        if bn != bnr {
            let simplify = bnr != bnrs;
            fixes.push(("Apply De Morgan's law recursively".to_string(), bnr));
            if simplify {
                fixes.push(("Apply De Morgan's law recursively & simplify".to_string(), bnrs));
            }
        }
        pending.push((
            u.op_pos.0 as u32,
            // UnaryExpr ends at the end of its operand.
            u.x.end().0 as u32,
            fixes,
        ));
    });

    for (pos, end, fixes) in pending {
        let fixes = fixes
            .into_iter()
            .map(|(message, new_text)| SuggestedFix {
                message,
                text_edits: vec![TextEdit { pos, end, new_text, empty_non_nil: false }],
            })
            .collect();
        pass.report(Diagnostic {
            pos,
            end,
            message: "could apply De Morgan's law".into(),
            suggested_fixes: fixes,
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

fn qf1001_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "QF1001",
        doc: "apply De Morgan's law",
        url: "https://staticcheck.dev/docs/checks/#QF1001",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(qf1001_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn qf1001_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
