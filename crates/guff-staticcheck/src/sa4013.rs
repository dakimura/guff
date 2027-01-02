//! SA4013 — negating a boolean twice has no effect
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4013`.

use std::sync::OnceLock;

use guff::ast::Expr;
use guff::walk::NodeRef;
use guff_pattern::{must_parse, Pattern};
use guff_analysis::passes::inspect;
use guff_analysis::{
    match_pos, matches, AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix,
    TextEdit,
};

use crate::astutil::unparen;
use crate::render::render_expr;




static PAT: OnceLock<Pattern> = OnceLock::new();

fn pat() -> &'static Pattern {
    PAT.get_or_init(|| must_parse(r#"(UnaryExpr "!" single@(UnaryExpr "!" x))"#))
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA4013 requires inspect analyzer".to_string())?
        .clone();
    let mut pending: Vec<(u32, String, Vec<SuggestedFix>)> = Vec::new();
    matches(pass, &inspect, pat(), |node, _| {
        let NodeRef::UnaryExpr(outer) = node else { return true };
        // The bindings come without their parentheses.
        let single = unparen(&outer.x);
        let Expr::UnaryExpr(inner) = single else { return true };
        // Two fixes over one span, exactly as upstream. They conflict, so
        // golangci's fixer drops every staticcheck edit for the file and the
        // code is left alone — offering only one of them would rewrite a file
        // upstream does not (COMPAT-HARDENING 続き 66).
        let fixes = [
            (single, "Turn into single negation"),
            (unparen(&inner.x), "Remove double negation"),
        ]
        .into_iter()
        .map(|(with, label)| SuggestedFix {
            message: label.to_string(),
            text_edits: vec![TextEdit {
                pos: outer.op_pos.0 as u32,
                end: outer.x.end().0 as u32,
                new_text: render_expr(pass, with),
                empty_non_nil: false,
            }],
        })
        .collect();
        pending.push((
            match_pos(node),
            "negating a boolean twice has no effect; is this a typo?".into(),
            fixes,
        ));
        true
    });
    for (pos, message, suggested_fixes) in pending {
        pass.report(Diagnostic {
            pos,
            message,
            suggested_fixes,
            ..Diagnostic::default()
        });
    }
    Ok(None)
}


fn sa4013_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4013",
        doc: "negating a boolean twice has no effect",
        url: "https://staticcheck.dev/docs/checks/#SA4013",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4013_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4013_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
