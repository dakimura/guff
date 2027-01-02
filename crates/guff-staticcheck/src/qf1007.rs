//! QF1007 — merge conditional assignment into variable declaration.
//!
//! Port of `honnef.co/go/tools/quickfix/qf1007`.
//!
//! Recognizes:
//! ```ignore
//! x := false
//! if cond {
//!     x = true
//! }
//! ```
//! and suggests `x := cond` (or `x := !cond` when the initial value is `true`).

use std::sync::OnceLock;

use guff::ast::{BlockStmt, FuncDecl, FuncLit, Stmt};
use guff::commentmap::{node_end, node_pos};
use guff::node_mask;
use guff::walk::{stmt_ref, NodeRef};
use guff_analysis::passes::inspect;
use guff_analysis::{
    match_pattern, AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix,
    TextEdit,
};
use guff_pattern::{must_parse, MatchValue, Matcher, Pattern};

use crate::astutil::not;
use crate::render::render_expr;

/// `(stmt_pos, stmt_end, rhs_pos, rhs_end, if_pos, if_end, replacement)`: the
/// declaration statement upstream reports, plus the two ranges the fix edits.
type PendingMerge = (u32, u32, u32, u32, u32, u32, String);

static DEFINE_PAT: OnceLock<Pattern> = OnceLock::new();
static IF_PAT: OnceLock<Pattern> = OnceLock::new();

/// `checkConditionalAssignmentQ`.
fn define_pat() -> &'static Pattern {
    DEFINE_PAT.get_or_init(|| {
        must_parse(
            r#"(AssignStmt x@(Object _) ":=" assign@(Builtin b@(Or "true" "false")))"#,
        )
    })
}

/// `checkConditionalAssignmentIfQ`.
fn if_pat() -> &'static Pattern {
    IF_PAT.get_or_init(|| {
        must_parse(
            r#"(IfStmt nil cond [(AssignStmt x@(Object _) "=" (Builtin b@(Or "true" "false")))] nil)"#,
        )
    })
}

/// The binding `b`: `"true"` or `"false"`.
fn bool_name<'a>(m: &Matcher<'a>) -> Option<&'a str> {
    match m.state.get("b")? {
        MatchValue::String(s) => Some(s),
        _ => None,
    }
}

fn check_pair(pass: &Pass<'_>, first: &Stmt, second: &Stmt) -> Option<PendingMerge> {
    let (first, second) = (stmt_ref(first), stmt_ref(second));
    let m1 = match_pattern(pass, define_pat(), first)?;
    let m2 = match_pattern(pass, if_pat(), second)?;
    if m1.state.get("x")?.as_object()? != m2.state.get("x")?.as_object()? {
        return None;
    }
    let init = bool_name(&m1)?;
    if init == bool_name(&m2)? {
        return None;
    }
    let cond = m2.state.get("cond")?.as_expr()?;
    let replacement = if init == "true" {
        render_expr(pass, &not(cond.clone()))
    } else {
        render_expr(pass, cond)
    };
    let assign = m1.state.get("assign")?.as_node()?;
    let range = |n: NodeRef<'_>| (node_pos(n).0 as u32, node_end(n).0 as u32);
    let ((pos, end), (rhs_pos, rhs_end), (if_pos, if_end)) =
        (range(first), range(assign), range(second));
    // Upstream reports the declaration statement; the edits still target the
    // RHS and the statement that is folded into it.
    Some((pos, end, rhs_pos, rhs_end, if_pos, if_end, replacement))
}

fn check_body(pass: &Pass<'_>, body: &BlockStmt, pending: &mut Vec<PendingMerge>) {
    pending.extend(
        body.list
            .windows(2)
            .filter_map(|w| check_pair(pass, &w[0], &w[1])),
    );
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "QF1007 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<PendingMerge> = Vec::new();
    inspect.preorder_typed(node_mask!(FuncDecl, FuncLit), pass.files(), |node| {
        match node {
            NodeRef::FuncDecl(FuncDecl { body: Some(body), .. }) => {
                check_body(pass, body, &mut pending);
            }
            NodeRef::FuncLit(FuncLit { body, .. }) => {
                check_body(pass, body, &mut pending);
            }
            _ => {}
        }
    });

    for (stmt_pos, stmt_end, rhs_pos, rhs_end, if_pos, if_end, replacement) in pending {
        pass.report(Diagnostic {
            pos: stmt_pos,
            end: stmt_end,
            message: "could merge conditional assignment into variable declaration".into(),
            suggested_fixes: vec![SuggestedFix {
                message: "Merge conditional assignment into variable declaration".into(),
                text_edits: vec![
                    TextEdit {
                        pos: rhs_pos,
                        end: rhs_end,
                        new_text: replacement,
                        empty_non_nil: false,
                    },
                    TextEdit {
                        pos: if_pos,
                        end: if_end,
                        new_text: String::new(),
                        empty_non_nil: false,
                    },
                ],
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

fn qf1007_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "QF1007",
        doc: "merge conditional assignment into variable declaration",
        url: "https://staticcheck.dev/docs/checks/#QF1007",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(qf1007_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn qf1007_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
