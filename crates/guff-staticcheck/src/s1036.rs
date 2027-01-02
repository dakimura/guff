//! S1036 — unnecessary guard around map access.
//!
//! Port of `honnef.co/go/tools/simple/s1036`.
//!
//! **Parentheses.** Upstream states this check as a `pattern` query, and
//! `pattern.match` strips `*ast.ParenExpr` at every recursion (before binding),
//! so `f((x))` matches wherever `f(x)` does. This port descends by hand, so
//! every descent has to `unparen` — `compat/fuzz.py`'s `paren` mutation found
//! nine S-checks going quiet on a parenthesized subexpression at once
//! (COMPAT-HARDENING §4, 2026-08-13).

use std::sync::OnceLock;

use guff_analysis::passes::inspect;
use guff_analysis::{
    match_pos, matches, AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn,
};
use guff_pattern::{must_parse, MatchValue, Pattern};

use crate::astutil::replace_if;
use crate::render::render_stmt;
use crate::sideeffects::may_have_side_effects;

static PAT: OnceLock<Pattern> = OnceLock::new();

fn pat() -> &'static Pattern {
    PAT.get_or_init(|| {
        must_parse(
            r#"(Or
                (IfStmt
                    (AssignStmt [(Ident "_") ok@(Ident _)] ":=" indexexpr@(IndexExpr _ _))
                    ok
                    set@(AssignStmt indexexpr "=" (CallExpr (Builtin "append") indexexpr:values))
                    (AssignStmt indexexpr "=" (CompositeLit _ values)))
                (IfStmt
                    (AssignStmt [(Ident "_") ok] ":=" indexexpr@(IndexExpr _ _))
                    ok
                    set@(AssignStmt indexexpr "+=" value)
                    (AssignStmt indexexpr "=" value))
                (IfStmt
                    (AssignStmt [(Ident "_") ok] ":=" indexexpr@(IndexExpr _ _))
                    ok
                    set@(IncDecStmt indexexpr "++")
                    (AssignStmt indexexpr "=" (IntegerLiteral "1"))))"#,
        )
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1036 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<Diagnostic> = Vec::new();
    matches(pass, &inspect, pat(), |node, m| {
        let index = m.state.get("indexexpr").and_then(|v| v.as_expr());
        if index.is_none_or(may_have_side_effects) {
            return true;
        }
        // `edit.ReplaceWithNode(fset, node, set)`: the whole `if`/`else`
        // collapses to the then-branch statement.
        let text = match m.state.get("set") {
            Some(MatchValue::Stmt(set)) => render_stmt(pass, set),
            _ => None,
        };
        pending.push(Diagnostic {
            pos: match_pos(node),
            message: "unnecessary guard around map access".into(),
            suggested_fixes: replace_if(node, "Simplify map access", text),
            ..Diagnostic::default()
        });
        true
    });
    for d in pending {
        pass.report(d);
    }
    Ok(None)
}

fn s1036_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "S1036",
        doc: "unnecessary guard around map access",
        url: "https://staticcheck.dev/docs/checks/#S1036",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(s1036_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn s1036_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
