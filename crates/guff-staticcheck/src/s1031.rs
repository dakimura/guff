//! S1031 — omit redundant nil check around loop.
//!
//! Port of `honnef.co/go/tools/simple/s1031`.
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
use guff_pattern::{must_parse, Pattern};
use guff_types::TypeData;

use crate::astutil::all_terms;

static PAT: OnceLock<Pattern> = OnceLock::new();

fn pat() -> &'static Pattern {
    PAT.get_or_init(|| {
        must_parse(
            r#"(IfStmt
                nil
                (BinaryExpr x@(Object _) "!=" (Builtin "nil"))
                [(RangeStmt _ _ _ x _)]
                nil)"#,
        )
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1031 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<(u32, String)> = Vec::new();
    matches(pass, &inspect, pat(), |node, m| {
        // Channels and iterator functions block or panic when they are nil.
        let ok = m
            .state
            .get("x")
            .and_then(|v| v.as_object())
            .zip(pass.pkg().type_artifacts.as_ref())
            .and_then(|(obj, artifacts)| obj.typ(&artifacts.objects))
            .is_some_and(|typ| {
                all_terms(pass, typ, |t| matches!(t, TypeData::Slice(_) | TypeData::Map(_)))
            });
        if ok {
            pending.push((match_pos(node), "unnecessary nil check around range".into()));
        }
        true
    });
    for (pos, message) in pending {
        pass.report_unless_generated(pos, message);
    }
    Ok(None)
}

fn s1031_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "S1031",
        doc: "omit redundant nil check around loop",
        url: "https://staticcheck.dev/docs/checks/#S1031",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(s1031_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn s1031_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
