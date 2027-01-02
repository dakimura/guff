//! QF1006 — lift `if`+`break` into loop condition.
//!
//! Port of `honnef.co/go/tools/quickfix/qf1006`.
//!
//! Recognizes:
//! ```ignore
//! for {
//!     if cond {
//!         break
//!     }
//!     ...
//! }
//! ```
//! and suggests `for !cond { ... }`.

use std::sync::OnceLock;

use guff::commentmap::{node_end, node_pos};
use guff_analysis::passes::inspect;
use guff_analysis::{
    matches, AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_pattern::{must_parse, Pattern};

use crate::astutil::negate_de_morgan;
use crate::render::render_expr;

static PAT: OnceLock<Pattern> = OnceLock::new();

/// `checkForLoopIfBreak`.
fn pat() -> &'static Pattern {
    PAT.get_or_init(|| {
        must_parse(
            r#"(ForStmt nil nil nil if@(IfStmt nil cond (BranchStmt "BREAK" nil) nil):_)"#,
        )
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "QF1006 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<(u32, u32, u32, String)> = Vec::new();
    matches(pass, &inspect, pat(), |node, m| {
        let bound = |name| m.state.get(name);
        let (Some(if_), Some(cond)) = (
            bound("if").and_then(|v| v.as_node()),
            bound("cond").and_then(|v| v.as_expr()),
        ) else {
            return true;
        };
        pending.push((
            node_pos(if_).0 as u32,
            node_end(if_).0 as u32,
            // `node.Pos() + len("for")`
            node_pos(node).0 as u32 + 3,
            format!(" {}", render_expr(pass, &negate_de_morgan(cond, false))),
        ));
        true
    });

    for (if_pos, if_end, insert_pos, cond_text) in pending {
        pass.report(Diagnostic {
            pos: if_pos,
            end: if_end,
            message: "could lift into loop condition".into(),
            suggested_fixes: vec![SuggestedFix {
                message: "Lift into loop condition".into(),
                text_edits: vec![
                    TextEdit {
                        pos: insert_pos,
                        end: insert_pos,
                        new_text: cond_text,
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

fn qf1006_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "QF1006",
        doc: "lift if+break into loop condition",
        url: "https://staticcheck.dev/docs/checks/#QF1006",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(qf1006_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn qf1006_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
