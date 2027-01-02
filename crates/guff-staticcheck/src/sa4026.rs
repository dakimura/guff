//! SA4026 — Go constants cannot express negative zero
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4026`.

use std::sync::OnceLock;

use guff::ast::Expr;
use guff::commentmap::node_end;
use guff::walk::NodeRef;
use guff_analysis::passes::inspect;
use guff_analysis::{
    match_pos, matches, AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix,
    TextEdit,
};
use guff_pattern::{must_parse, Pattern};
use guff_types::arena::ObjectData;

use crate::render::render_expr;

static PAT: OnceLock<Pattern> = OnceLock::new();

fn pat() -> &'static Pattern {
    PAT.get_or_init(|| {
        must_parse(
            r#"(Or
                (UnaryExpr
                    "-"
                    (BasicLit "FLOAT" "0.0"))
                (UnaryExpr
                    "-"
                    (CallExpr conv@(Object (Or "float32" "float64")) lit@(Or (BasicLit "INT" "0") (BasicLit "FLOAT" "0.0"))))
                (CallExpr
                    conv@(Object (Or "float32" "float64"))
                    (UnaryExpr "-" lit@(BasicLit "INT" "0"))))"#,
        )
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA4026 requires inspect analyzer".to_string())?
        .clone();
    let mut pending: Vec<Diagnostic> = Vec::new();
    matches(pass, &inspect, pat(), |node, m| {
        let expr = match node {
            NodeRef::UnaryExpr(u) => Expr::UnaryExpr(u.clone()),
            NodeRef::CallExpr(c) => Expr::CallExpr(c.clone()),
            _ => return true,
        };
        // `m.State["conv"].(*types.TypeName)`: a variable may be called float64.
        let conv = m.state.get("conv").and_then(|v| v.as_object()).and_then(|obj| {
            let objects = &pass.pkg().type_artifacts.as_ref()?.objects;
            matches!(objects.get(obj), ObjectData::TypeName(_)).then(|| obj.name(objects))
        });
        let lit = m.state.get("lit").and_then(|v| v.as_expr());
        let (message, new_text) = match conv.zip(lit) {
            Some((conv, lit)) => (
                format!(
                    "in Go, the floating-point expression '{}' is the same as '{conv}({})', it does not produce a negative zero",
                    render_expr(pass, &expr),
                    render_expr(pass, lit),
                ),
                if conv == "float32" { "float32(math.Copysign(0, -1))" } else { "math.Copysign(0, -1)" },
            ),
            None => (
                "in Go, the floating-point literal '-0.0' is the same as '0.0', it does not produce a negative zero".into(),
                "math.Copysign(0, -1)",
            ),
        };
        pending.push(Diagnostic {
            pos: match_pos(node),
            message,
            suggested_fixes: vec![SuggestedFix {
                message: "Use math.Copysign to create negative zero".into(),
                text_edits: vec![TextEdit {
                    pos: match_pos(node),
                    end: node_end(node).0 as u32,
                    new_text: new_text.into(),
                    empty_non_nil: false,
                }],
            }],
            ..Diagnostic::default()
        });
        true
    });
    for d in pending {
        pass.report(d);
    }
    Ok(None)
}

fn sa4026_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4026",
        doc: "Go constants cannot express negative zero",
        url: "https://staticcheck.dev/docs/checks/#SA4026",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4026_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4026_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
