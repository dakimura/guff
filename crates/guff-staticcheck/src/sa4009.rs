//! SA4009 — function argument overwritten before first use.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4009`.
//!
//! Like upstream, a parameter counts as read when its SSA value has a referrer
//! after lifting — honnef's lifting, which also covers the part of a function
//! before the parameter escapes (see [`guff_ssa::irview`]).

use std::cell::OnceCell;
use std::sync::OnceLock;

use rustc_hash::FxHashMap;

use guff::ast::{BlockStmt, Expr};
use guff::node_mask;
use guff::walk::{preorder, NodeRef};
use guff_analysis::code::object_of;
use guff_analysis::passes::{buildir, inspect};
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RelatedInformation, RunError, RunFn,
};
use guff_ssa::ids::{FuncId, ParamId};
use guff_ssa::irview::plainly_used;
use guff_ssa::value::Value;
use guff_types::ObjectId;

/// Position of the first assignment to `obj`, in walk order.
///
/// Upstream keeps the node, not a yes/no: `report.Related(assignment, …)`
/// attaches "assignment to x" to the `*ast.AssignStmt` it found first. Its
/// `ast.Inspect` looks everywhere, in the init of a `switch` and in function
/// literals too.
fn body_assigns_to(pass: &Pass<'_>, body: &BlockStmt, obj: ObjectId) -> Option<u32> {
    let mut found = None;
    preorder(NodeRef::BlockStmt(body), |n| {
        if found.is_some() {
            return false;
        }
        if let NodeRef::AssignStmt(a) = n {
            if a.lhs
                .iter()
                .any(|e| matches!(e, Expr::Ident(id) if object_of(pass, id) == Some(obj)))
            {
                // `AssignStmt.Pos()` is `Lhs[0].Pos()`.
                found = Some(a.lhs[0].pos().0 as u32);
            }
        }
        true
    });
    found
}

/// SSA Parameter of each type-checker Var, over `SrcFuncs` with methods.
///
/// Built once per package instead of scanning every function's params for each
/// named param (that was O(params × funcs) and showed up as 0.61% self in the
/// V9-48 profile). The first function in `src_funcs_with_methods` order wins,
/// exactly like the `find_map` it replaces.
fn build_param_index(ir: &buildir::BuildIrResult) -> FxHashMap<ObjectId, (FuncId, ParamId)> {
    let mut index = FxHashMap::default();
    for &fid in ir.src_funcs_with_methods() {
        for (pid, p) in ir.prog.functions.get(fid).params.iter() {
            if let Some(obj) = p.object {
                index.entry(obj).or_insert((fid, pid));
            }
        }
    }
    index
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA4009 requires inspect analyzer".to_string())?
        .clone();
    let Some(ir) = pass.result_of::<buildir::BuildIrResult>(buildir::analyzer()) else {
        return Ok(None);
    };

    let param_index: OnceCell<FxHashMap<ObjectId, (FuncId, ParamId)>> = OnceCell::new();
    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(FuncDecl, FuncLit), pass.files(), |node| {
        let (params, body) = match node {
            NodeRef::FuncDecl(fd) => (
                fd.ty.params.as_ref().map(|p| &p.list),
                fd.body.as_ref(),
            ),
            NodeRef::FuncLit(fl) => (
                fl.ty.params.as_ref().map(|p| &p.list),
                Some(&fl.body),
            ),
            _ => return,
        };
        let (Some(params), Some(body)) = (params, body) else {
            return;
        };
        for field in params {
            for arg in &field.names {
                if matches!(arg.name.as_str(), "_" | "") {
                    continue;
                }
                let Some(obj) = object_of(pass, arg) else {
                    continue;
                };

                // Locate the SSA Parameter for this type-checker Var.
                let Some(&(fid, pid)) = param_index
                    .get_or_init(|| build_param_index(&ir))
                    .get(&obj)
                else {
                    continue;
                };
                // `len(*irobj.Referrers()) != 0`: the parameter's value is used.
                // Lifting has removed the store that spills it.
                let func = ir.prog.functions.get(fid);
                let v = Value::Param(pid);
                if plainly_used(func, v) || ir.view(fid).has_referrer(func, v) {
                    continue;
                }

                if let Some(assign_pos) = body_assigns_to(pass, body, obj) {
                    pending.push((
                        arg.name_pos.0 as u32,
                        format!("argument {} is overwritten before first use", arg.name),
                        assign_pos,
                        format!("assignment to {}", arg.name),
                    ));
                }
            }
        }
    });
    for (pos, msg, related_pos, related_msg) in pending {
        // `report.Related(assignment, "assignment to x")` — golangci renders it
        // as a second issue, `SA4009(related information): …`.
        pass.report(Diagnostic {
            pos,
            message: msg,
            related: vec![RelatedInformation {
                pos: related_pos,
                end: related_pos,
                message: related_msg,
            }],
            ..Default::default()
        });
    }
    Ok(None)
}

fn sa4009_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4009",
        doc: "a function argument is overwritten before its first use",
        url: "https://staticcheck.dev/docs/checks/#SA4009",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer(), buildir::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4009_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4009_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
