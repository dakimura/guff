//! `findcall` — calls to a function or method of a configured name.
//!
//! Port of `golang.org/x/tools/go/analysis/passes/findcall` (x/tools v0.52.0).
//!
//! The name comes from the analyzer's `-name` flag, which golangci-lint sets
//! from `linters.settings.govet.settings.findcall.name` (see
//! [`FindcallOptions`]). Its default is empty, and since no identifier is
//! empty, an unconfigured run reports nothing.
//!
//! Every `CallExpr` whose `Fun` is an `*ast.Ident` (the identifier) or an
//! `*ast.SelectorExpr` (its `Sel`) is reported when that identifier's name is
//! the configured one and `TypesInfo.Types[id].IsType()` is false. Any other
//! callee shape — `(f)(x)`, `f[int](x)`, `f()()` — is not looked at. Note that
//! go/types records `Types` for the *selector expression*, never for its `Sel`
//! identifier, so the `IsType` test can only ever exclude a bare identifier
//! naming a type (`T(x)`): `pkg.T(x)` with `name: T` is reported.
//!
//! The diagnostic sits at `call.Lparen` and carries a fix that inserts
//! `_TEST_` there. Upstream also exports a `foundFact` per matching
//! declaration; nothing consumes it and it never reaches a diagnostic, so it
//! is not ported.

use std::sync::OnceLock;

use guff::node_mask;
use guff::ast::Expr;
use guff::walk::NodeRef;
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_types::OperandMode;

/// Settings-bag key for [`FindcallOptions`].
pub const FINDCALL_SETTINGS_KEY: &str = "govet.findcall";

/// The `findcall` analyzer's flags.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindcallOptions {
    /// `-name`: the function or method name to find. Empty finds nothing.
    pub name: String,
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let name = match pass.settings::<FindcallOptions>(FINDCALL_SETTINGS_KEY) {
        Some(o) if !o.name.is_empty() => o.name.clone(),
        _ => return Ok(None),
    };
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "findcall requires inspect analyzer".to_string())?
        .clone();
    let info = pass.types_info();

    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(CallExpr), pass.files(), |n| {
        let NodeRef::CallExpr(call) = n else {
            return;
        };
        let id = match call.fun.as_ref() {
            Expr::Ident(id) => {
                // `pass.TypesInfo.Types[id].IsType()`; a missing entry is the
                // zero TypeAndValue, which is not a type.
                let is_type = info
                    .and_then(|info| info.types.get(&id.id))
                    .is_some_and(|tv| tv.mode == OperandMode::TypeExpr);
                if is_type {
                    return;
                }
                id
            }
            // `Types[fun.Sel]` is never recorded, so never a type.
            Expr::SelectorExpr(sel) => &sel.sel,
            _ => return,
        };
        if id.name == name {
            pending.push(call.lparen.0 as u32);
        }
    });

    for lparen in pending {
        pass.report(Diagnostic {
            pos: lparen,
            end: 0,
            message: format!("call of {name}(...)"),
            suggested_fixes: vec![SuggestedFix {
                message: "Add '_TEST_'".into(),
                text_edits: vec![TextEdit {
                    pos: lparen,
                    end: lparen,
                    new_text: "_TEST_".into(),
                    empty_non_nil: false,
                }],
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "findcall",
        doc: "find calls to a particular function",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/findcall",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
