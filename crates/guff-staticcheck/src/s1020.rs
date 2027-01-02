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

use guff_analysis::passes::inspect;
use guff_analysis::{match_pos, matches, AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_pattern::{must_parse, Matcher, Pattern};

static PAT1: OnceLock<Pattern> = OnceLock::new();

fn pat1() -> &'static Pattern {
    PAT1.get_or_init(|| {
        must_parse(
            r#"(IfStmt
                (AssignStmt [(Ident "_") ok@(Object _)] _ [(TypeAssertExpr assert@(Object _) _)])
                (Or
                    (BinaryExpr ok "&&" (BinaryExpr assert "!=" (Builtin "nil")))
                    (BinaryExpr (BinaryExpr assert "!=" (Builtin "nil")) "&&" ok))
                _
                _)"#,
        )
    })
}

// Both `else` branches have to be absent: with one, dropping the check is not
// the same program (hashicorp/packer `command/build.go`).
static PAT2: OnceLock<Pattern> = OnceLock::new();

fn pat2() -> &'static Pattern {
    PAT2.get_or_init(|| {
        must_parse(
            r#"(IfStmt
                nil
                (BinaryExpr lhs@(Object _) "!=" (Builtin "nil"))
                [
                    ifstmt@(IfStmt
                        (AssignStmt [(Ident "_") ok@(Object _)] _ [(TypeAssertExpr lhs _)])
                        ok
                        _
                        nil)
                ]
                nil)"#,
        )
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1020 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<(u32, String)> = Vec::new();
    let message = |m: &Matcher<'_>, asserted: &str| {
        let objects = &pass.pkg().type_artifacts.as_ref()?.objects;
        let name = |binding| Some(m.state.get(binding)?.as_object()?.name(objects));
        Some(format!("when {} is true, {} can't be nil", name("ok")?, name(asserted)?))
    };
    matches(pass, &inspect, pat1(), |node, m| {
        if let Some(message) = message(&m, "assert") {
            pending.push((match_pos(node), message));
        }
        true
    });
    // The nested form is reported at the inner `if`.
    matches(pass, &inspect, pat2(), |_, m| {
        let inner = m.state.get("ifstmt").and_then(|v| v.as_node());
        if let Some((inner, message)) = inner.zip(message(&m, "lhs")) {
            pending.push((match_pos(inner), message));
        }
        true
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
