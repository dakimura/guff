//! SA1012 — nil `context.Context` passed to a function.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa1012`.

use std::sync::OnceLock;

use guff::ast::CallExpr;
use guff::node_mask;
use guff::walk::NodeRef;
use guff_analysis::code::{first_param_type, is_nil, type_with_name, used_object};
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit};
use guff_types::arena::ObjectData;

const MSG: &str = "do not pass a nil Context, even if a function permits it; pass context.TODO if you are unsure about which Context to use";

fn check_call(pass: &Pass<'_>, call: &CallExpr) -> Option<Diagnostic> {
    let first = call.args.first()?;
    if !is_nil(pass, first) {
        return None;
    }
    // `fun@(Symbol _)` binds `TypesInfo.ObjectOf(sel)` — not its `Origin()` —
    // so a method of `B[context.Context]` (or of an instantiated interface)
    // has the substituted signature, and its first parameter is
    // `context.Context`, not `T`. A generic *function* `f[context.Context]`
    // is different: `Uses` records the generic `f` itself, so `T` is seen and
    // nothing is reported.
    let obj = used_object(pass, &call.fun)?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    if !matches!(artifacts.objects.get(obj), ObjectData::Func(_)) {
        return None;
    }
    let param_typ = first_param_type(pass, obj)?;
    if !type_with_name(pass, param_typ, "context.Context") {
        return None;
    }
    let pos = first.pos().0 as u32;
    let end = first.end().0 as u32;
    // `edit.Fix("Use context.TODO", edit.ReplaceWithNode(pass.Fset,
    // call.Args[0], todo))`, then the same for `Background`. The replacement is
    // `edit.Selector("context", …)` — the package name is fixed, not the name
    // `context` is imported under in this file.
    let fix = |message: &str, fun: &str| SuggestedFix {
        message: message.to_string(),
        text_edits: vec![TextEdit {
            pos,
            end,
            new_text: format!("context.{fun}()"),
            empty_non_nil: false,
        }],
    };
    Some(Diagnostic {
        pos,
        message: MSG.to_string(),
        suggested_fixes: vec![
            fix("Use context.TODO", "TODO"),
            fix("Use context.Background", "Background"),
        ],
        ..Diagnostic::default()
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA1012 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<Diagnostic> = Vec::new();
    inspect.preorder_typed(node_mask!(CallExpr), pass.files(), |n| {
        let NodeRef::CallExpr(call) = n else {
            return;
        };
        if let Some(diag) = check_call(pass, call) {
            pending.push(diag);
        }
    });
    for diag in pending {
        pass.report(diag);
    }
    Ok(None)
}

fn sa1012_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA1012",
        doc: "do not pass a nil context.Context to a function",
        url: "https://staticcheck.dev/docs/checks/#SA1012",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

/// SA1012 analyzer singleton.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa1012_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa1012_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
