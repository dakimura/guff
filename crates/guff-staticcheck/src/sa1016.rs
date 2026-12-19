//! SA1016 — trapping a signal that cannot be trapped.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa1016`.

use std::sync::OnceLock;

use guff::ast::{CallExpr, Expr, Ident, SelectorExpr};
use guff::node_mask;
use guff::walk::NodeRef;
use guff_analysis::code::{is_call_to_any, selector_name};
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit};

use crate::render::{render_expr, render_node};

const SIGNAL_CALLS: &[&str] = &["os/signal.Ignore", "os/signal.Notify", "os/signal.Reset"];

fn unwrap_signal_arg<'a>(pass: &Pass<'_>, expr: &'a Expr) -> &'a Expr {
    // `isSignal(pass, conv.Fun, "os.Signal")`: a selector whose name is
    // `os.Signal` — the conversion `os.Signal(x)`, which is not a call to any
    // function object.
    if let Expr::CallExpr(call) = expr {
        if signal_selector_name(pass, &call.fun).as_deref() == Some("os.Signal") {
            if let Some(arg) = call.args.first() {
                return arg;
            }
        }
    }
    expr
}

fn signal_selector_name(pass: &Pass<'_>, expr: &Expr) -> Option<String> {
    let Expr::SelectorExpr(sel) = expr else {
        return None;
    };
    selector_name(pass, sel)
}

fn is_sigterm(pass: &Pass<'_>, expr: &Expr) -> bool {
    signal_selector_name(pass, expr).as_deref() == Some("syscall.SIGTERM")
}

fn is_sigkill(pass: &Pass<'_>, expr: &Expr) -> bool {
    matches!(
        signal_selector_name(pass, expr).as_deref(),
        Some("os.Kill") | Some("syscall.SIGKILL")
    )
}

fn is_sigstop(pass: &Pass<'_>, expr: &Expr) -> bool {
    signal_selector_name(pass, expr).as_deref() == Some("syscall.SIGSTOP")
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA1016 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<Diagnostic> = Vec::new();
    inspect.preorder_typed(node_mask!(CallExpr), pass.files(), |node| {
        let NodeRef::CallExpr(call) = node else {
            return;
        };
        if !is_call_to_any(pass, call, SIGNAL_CALLS) {
            return;
        }

        let has_sigterm = call
            .args
            .iter()
            .any(|arg| is_sigterm(pass, unwrap_signal_arg(pass, arg)));

        for (i, arg) in call.args.iter().enumerate() {
            let arg = unwrap_signal_arg(pass, arg);
            if is_sigkill(pass, arg) {
                let rendered = render(pass, arg);
                // Upstream offers the SIGTERM substitution only when the call
                // does not already list SIGTERM, but its message always asks
                // "did you mean syscall.SIGTERM?".
                let mut fixes = Vec::new();
                if !has_sigterm {
                    let sigterm = Expr::SelectorExpr(SelectorExpr {
                        x: Box::new(Expr::Ident(Ident::new_ident("syscall"))),
                        sel: Ident::new_ident("SIGTERM"),
                        id: 0,
                    });
                    fixes.extend(replace_call(
                        pass,
                        call,
                        format!("Use syscall.SIGTERM instead of {rendered}"),
                        with_arg(call, i, Some(sigterm)),
                    ));
                }
                fixes.extend(replace_call(
                    pass,
                    call,
                    format!("Remove {rendered} from list of arguments"),
                    with_arg(call, i, None),
                ));
                pending.push(Diagnostic {
                    pos: expr_pos(arg),
                    message: format!("{rendered} cannot be trapped (did you mean syscall.SIGTERM?)"),
                    suggested_fixes: fixes,
                    ..Diagnostic::default()
                });
            }
            if is_sigstop(pass, arg) {
                pending.push(Diagnostic {
                    pos: expr_pos(arg),
                    message: "syscall.SIGSTOP cannot be trapped".to_string(),
                    suggested_fixes: replace_call(
                        pass,
                        call,
                        "Remove syscall.SIGSTOP from list of arguments".to_string(),
                        with_arg(call, i, None),
                    )
                    .into_iter()
                    .collect(),
                    ..Diagnostic::default()
                });
            }
        }
    });

    for diag in pending {
        pass.report(diag);
    }
    Ok(None)
}

/// `report.Render(pass, arg)`: the argument as written — `sc.SIGKILL` under
/// `import sc "syscall"`, not the qualified name.
fn render(pass: &Pass<'_>, expr: &Expr) -> String {
    render_node(pass, expr).unwrap_or_else(|| render_expr(expr))
}

/// A copy of `call` whose `i`th argument is replaced by `with`, or dropped
/// when `with` is `None`. The other arguments, the parentheses and the callee
/// keep their source positions, as upstream's `ncall := *call` does — so
/// go/printer keeps the call's line breaks.
fn with_arg(call: &CallExpr, i: usize, with: Option<Expr>) -> CallExpr {
    let mut args = Vec::with_capacity(call.args.len());
    for (j, a) in call.args.iter().enumerate() {
        if i == j {
            if let Some(w) = &with {
                args.push(w.clone());
            }
        } else {
            args.push(a.clone());
        }
    }
    CallExpr {
        fun: call.fun.clone(),
        lparen: call.lparen,
        args,
        ellipsis: call.ellipsis,
        rparen: call.rparen,
        id: 0,
    }
}

/// `edit.Fix(message, edit.ReplaceWithNode(pass.Fset, call, &ncall))`.
fn replace_call(pass: &Pass<'_>, call: &CallExpr, message: String, ncall: CallExpr) -> Option<SuggestedFix> {
    let new_text = render_node(pass, &Expr::CallExpr(ncall))?;
    Some(SuggestedFix {
        message,
        text_edits: vec![TextEdit {
            pos: call.pos().0 as u32,
            end: call.end().0 as u32,
            new_text,
            empty_non_nil: false,
        }],
    })
}

fn expr_pos(expr: &Expr) -> u32 {
    expr.pos().0 as u32
}

fn sa1016_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA1016",
        doc: "trapping a signal that cannot be trapped",
        url: "https://staticcheck.dev/docs/checks/#SA1016",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

/// SA1016 analyzer singleton.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa1016_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa1016_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
