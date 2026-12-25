//! S1020 — omit redundant nil check in type assertion.
//!
//! Port of `honnef.co/go/tools/simple/s1020`.
//!
//! **Parentheses.** Upstream states this check as a `pattern` query, and
//! `pattern.match` strips `*ast.ParenExpr` at every recursion (before binding),
//! so `f((x))` matches wherever `f(x)` does. This port descends by hand, so
//! every descent has to `unparen` — `compat/fuzz.py`'s `paren` mutation found
//! nine S-checks going quiet on a parenthesized subexpression at once
//! (COMPAT-HARDENING §4, 2026-08-13).

use std::sync::OnceLock;

use guff::ast::{AssignStmt, BinaryExpr, Expr, Ident, IfStmt, Stmt, TypeAssertExpr};
use guff::node_mask;
use guff::token::Token;
use guff::walk::NodeRef;
use guff_analysis::code::{is_nil, unparen};
use guff_analysis::passes::inspect;
use guff_analysis::{match_pos, AnalysisResult, Analyzer, RunError, RunFn, Pass};

fn type_assert_init(init: &Stmt) -> Option<(&Ident, &TypeAssertExpr)> {
    let Stmt::AssignStmt(AssignStmt { lhs, rhs, .. }) = init else {
        return None;
    };
    if lhs.len() != 2 || rhs.len() != 1 {
        return None;
    };
    let Expr::Ident(blank) = unparen(&lhs[0]) else {
        return None;
    };
    if blank.name != "_" {
        return None;
    };
    let Expr::Ident(ok) = unparen(&lhs[1]) else {
        return None;
    };
    let Expr::TypeAssertExpr(ta) = unparen(&rhs[0]) else {
        return None;
    };
    Some((ok, ta))
}

fn is_redundant_nil_cond(pass: &Pass<'_>, cond: &Expr, ok: &Ident, assert_expr: &Expr) -> bool {
    let Expr::Ident(asserted) = unparen(assert_expr) else {
        return false;
    };
    let Expr::BinaryExpr(BinaryExpr { x, op, y, .. }) = unparen(cond) else {
        return false;
    };
    if *op != Token::LAND {
        return false;
    }
    let assert_neq_nil = |e: &Expr| {
        let Expr::BinaryExpr(BinaryExpr { x, op, y, .. }) = unparen(e) else {
            return false;
        };
        *op == Token::NEQ
            && matches!(unparen(x), Expr::Ident(lhs) if lhs.name == asserted.name)
            && is_nil(pass, y)
    };
    match (unparen(x), unparen(y)) {
        (Expr::Ident(id), rhs) if id.name == ok.name => assert_neq_nil(rhs),
        (lhs, Expr::Ident(id)) if id.name == ok.name => assert_neq_nil(lhs),
        _ => false,
    }
}

/// `(ok's name, the asserted name)` — upstream prints both objects' names
/// (`when %s is true, %s can't be nil`), and the first one was hardcoded here as
/// the literal `ok`. Every fixture in the tree happens to call it `ok`, so the
/// message was right until `compat/fuzz.py`'s `rename` mutation called it
/// `err` and guff kept saying `ok`.
fn check_if(pass: &Pass<'_>, ifs: &IfStmt) -> Option<(String, String)> {
    let init = ifs.init.as_deref().and_then(type_assert_init);
    let (ok, ta) = init?;
    if !is_redundant_nil_cond(pass, &ifs.cond, ok, &ta.x) {
        return None;
    }
    let Expr::Ident(asserted) = unparen(&ta.x) else {
        return None;
    };
    Some((ok.name.clone(), asserted.name.clone()))
}

/// The nested form, `checkAssertNotNilFn2Q`.
///
/// Returns the position to report at as well as the two names: upstream reports
/// this one on the **inner** `if` (`report.Report(pass, ifstmt, …)`, where
/// `ifstmt` is the pattern's own binding), not on the outer one it matched from.
/// guff reported the outer `if`, one line and one column early.
///
/// Both `else` branches have to be absent. The pattern spells the outer body as
/// the one-element list `[ifstmt@(IfStmt … nil)]` and the outer `else` as the
/// trailing `nil`, so:
///
/// ```text
/// (IfStmt nil (BinaryExpr lhs "!=" nil) [ifstmt@(IfStmt (AssignStmt …) ok _ nil)] nil)
///                                                                             ^^^  ^^^
///                                                                    inner else    outer else
/// ```
///
/// guff checked neither, and hashicorp/packer has the shape that catches it:
/// `command/build.go:304` wraps `if _, ok := hcperr.(*registry.NotAHCPArtifactError); ok`
/// in an `if hcperr != nil`, and the inner `if` has an `else`. Rewriting it the
/// way the message suggests would drop the `else`'s reference to `hcperr` — the
/// nil check is not redundant there, which is why upstream stays quiet.
fn check_nested_if(pass: &Pass<'_>, ifs: &IfStmt) -> Option<(u32, String, String)> {
    if ifs.init.is_some() || ifs.else_.is_some() {
        return None;
    }
    let Expr::BinaryExpr(BinaryExpr { x, op, y, .. }) = unparen(&ifs.cond) else {
        return None;
    };
    if *op != Token::NEQ || !is_nil(pass, y) {
        return None;
    };
    let Expr::Ident(lhs) = unparen(x) else {
        return None;
    };
    if ifs.body.list.len() != 1 {
        return None;
    };
    let Stmt::IfStmt(inner) = &ifs.body.list[0] else {
        return None;
    };
    if inner.else_.is_some() {
        return None;
    }
    let (ok, ta) = inner.init.as_deref().and_then(type_assert_init)?;
    if ta.x.id() != lhs.id() && !matches!((unparen(&ta.x), unparen(x)), (Expr::Ident(a), Expr::Ident(b)) if a.name == b.name) {
        return None;
    }
    if !matches!(unparen(&inner.cond), Expr::Ident(id) if id.name == ok.name) {
        return None;
    }
    Some((
        match_pos(NodeRef::IfStmt(inner)),
        ok.name.clone(),
        lhs.name.clone(),
    ))
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1020 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<(u32, String)> = Vec::new();
    inspect.preorder_typed(node_mask!(IfStmt), pass.files(), |node| {
        let NodeRef::IfStmt(ifs) = node else {
            return;
        };
        // Upstream names the asserted expression rather than describing it.
        // The two forms report at different nodes — the flat one at the `if`
        // that matched, the nested one at the inner `if` — so the position
        // comes back from the check rather than from `node`.
        let found = check_if(pass, ifs)
            .map(|(ok, value)| (match_pos(node), ok, value))
            .or_else(|| check_nested_if(pass, ifs));
        if let Some((pos, ok, value)) = found {
            pending.push((pos, format!("when {ok} is true, {value} can't be nil")));
        }
    });
    for (pos, message) in pending {
        pass.report_unless_generated(pos, message);
    }
    Ok(None)
}

fn s1020_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "S1020",
        doc: "omit redundant nil check in type assertion",
        url: "https://staticcheck.dev/docs/checks/#S1020",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(s1020_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn s1020_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
