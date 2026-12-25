//! S1033 — unnecessary guard around call to delete.
//!
//! Port of `honnef.co/go/tools/simple/s1033`.
//!
//! **Parentheses.** Upstream states this check as a `pattern` query, and
//! `pattern.match` strips `*ast.ParenExpr` at every recursion (before binding),
//! so `f((x))` matches wherever `f(x)` does. This port descends by hand, so
//! every descent has to `unparen` — `compat/fuzz.py`'s `paren` mutation found
//! nine S-checks going quiet on a parenthesized subexpression at once
//! (COMPAT-HARDENING §4, 2026-08-13).

use std::sync::OnceLock;

use guff_analysis::code;
use guff_analysis::passes::inspect;
use guff_analysis::{
    match_pos, matches, AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn,
};
use guff_pattern::{must_parse, Pattern};

use crate::astutil::replace_if;
use crate::render::render_node;

static PAT: OnceLock<Pattern> = OnceLock::new();

fn pat() -> &'static Pattern {
    PAT.get_or_init(|| {
        must_parse(
            r#"(IfStmt
                (AssignStmt [(Ident "_") ok@(Ident _)] ":=" (IndexExpr m key))
                ok
                [call@(CallExpr (Builtin "delete") [m key])]
                nil)"#,
        )
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1033 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<Diagnostic> = Vec::new();
    matches(pass, &inspect, pat(), |node, m| {
        let pos = match_pos(node);
        if code::is_generated_file_at(pass, pos) {
            return true;
        }
        // `edit.ReplaceWithNode(fset, node, call)`: the whole `if` collapses to
        // the call it was guarding. `report.ShortRange()` narrows where the
        // diagnostic is *reported*, not what the fix rewrites.
        let text = m
            .state
            .get("call")
            .and_then(|v| v.as_expr())
            .and_then(|call| render_node(pass, call));
        pending.push(Diagnostic {
            pos,
            message: "unnecessary guard around call to delete".into(),
            suggested_fixes: replace_if(node, "Remove guard", text),
            ..Diagnostic::default()
        });
        true
    });
    for d in pending {
        pass.report(d);
    }
    Ok(None)
}

fn s1033_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "S1033",
        doc: "unnecessary guard around call to delete",
        url: "https://staticcheck.dev/docs/checks/#S1033",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

/// S1033 analyzer singleton.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(s1033_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn s1033_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
