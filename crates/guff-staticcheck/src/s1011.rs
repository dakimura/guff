//! S1011 — use a single append to concatenate two slices.
//!
//! Port of `honnef.co/go/tools/simple/s1011`.

use std::sync::OnceLock;

use guff::ast::{CallExpr, Expr};
use guff::walk::NodeRef;
use guff_analysis::code::{self, refers_to};
use guff_analysis::passes::{buildir, facts::purity, inspect};
use guff_analysis::{
    match_pos, matches, AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix,
    TextEdit,
};
use guff_pattern::{must_parse, Matcher, Pattern};
use guff_types::TypeId;

use crate::astutil::{self, identical};
use crate::render::render_stmt;
use crate::sideeffects::Purity;

fn expr_type(pass: &Pass<'_>, expr: &Expr) -> Option<TypeId> {
    pass.types_info()?.types.get(&expr.id()).map(|tv| tv.typ)
}

static PAT: OnceLock<Pattern> = OnceLock::new();

fn pat() -> &'static Pattern {
    PAT.get_or_init(|| {
        must_parse(
            r#"(Or
                (RangeStmt
                    (Ident "_")
                    val@(Object _)
                    _
                    x
                    [(AssignStmt [lhs] "=" [(CallExpr (Builtin "append") [lhs val])])])
                (RangeStmt
                    idx@(Object _)
                    nil
                    _
                    x
                    [(AssignStmt [lhs] "=" [(CallExpr (Builtin "append") [lhs (IndexExpr x idx)])])])
                (RangeStmt
                    idx@(Object _)
                    nil
                    _
                    x
                    [(AssignStmt val@(Object _) ":=" (IndexExpr x idx))
                    (AssignStmt [lhs] "=" [(CallExpr (Builtin "append") [lhs val])])]))"#,
        )
    })
}

/// `(lhs, x)` of a loop that is one `append`.
fn append_loop<'a>(
    pass: &Pass<'_>,
    purity: &Purity<'_, '_>,
    m: &Matcher<'a>,
) -> Option<(&'a Expr, &'a Expr)> {
    let lhs = m.state.get("lhs")?.as_expr()?;
    let x = m.state.get("x")?.as_expr()?;
    let object = |name| m.state.get(name).and_then(|v| v.as_object());
    if object("val").is_some_and(|val| refers_to(pass, lhs, val)) {
        return None;
    }
    // "When using an index-based loop, x gets evaluated repeatedly and thus
    // should be pure. This doesn't matter for value-based loops, because x only
    // gets evaluated once."
    if object("idx")
        .is_some_and(|idx| purity.may_have_side_effects(x) || refers_to(pass, lhs, idx))
    {
        return None;
    }
    // "The lhs may be dynamic and return different values on each iteration":
    // `bar()[0] = append(bar()[0], x[i])`.
    if purity.may_have_side_effects(lhs) {
        return None;
    }
    identical(pass, expr_type(pass, x)?, expr_type(pass, lhs)?).then_some((lhs, x))
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1011 requires inspect analyzer".to_string())?
        .clone();

    let purity =
        Purity::of(pass).ok_or_else(|| "S1011 requires buildir and purity".to_string())?;
    let mut pending: Vec<(u32, String, TextEdit)> = Vec::new();
    matches(pass, &inspect, pat(), |node, m| {
        let NodeRef::RangeStmt(rs) = node else {
            return true;
        };
        let Some((dst, src)) = append_loop(pass, &purity, &m) else {
            return true;
        };
        // `r` is the AssignStmt `lhs = append(lhs, x...)`: the message quotes
        // it, and `edit.ReplaceWithNode(fset, node, r)` puts it in the place of
        // the whole range statement.
        let (dst, src) = (dst.clone(), src.clone());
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
            return true;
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
        true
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
