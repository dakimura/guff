//! S1019 — simplify make call by omitting redundant arguments.
//!
//! Port of `honnef.co/go/tools/simple/s1019`.

use std::sync::OnceLock;

use guff::ast::{CallExpr, Expr};
use guff::node_mask;
use guff::walk::NodeRef;
use guff_analysis::code::{call_name_is, is_integer_literal};
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, RunError, RunFn, Pass};
use crate::astutil::{type_terms, unparen};
use guff_pattern::match_ast;
use crate::render::render_expr;
use guff_types::chan::ChanDir;
use guff_types::{TypeData, TypeId};

fn type_of_expr(pass: &Pass<'_>, expr: &Expr) -> Option<TypeId> {
    pass.types_info()?.types.get(&expr.id()).map(|tv| tv.typ)
}

/// `typeutil.CoreType(typ).(*types.Chan)`: every term is a channel of one
/// element type, and no two disagree about the direction.
fn is_chan_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let types = &artifacts.types;
    let mut elem = None;
    let mut one_way = None;
    let terms = type_terms(pass, typ);
    !terms.is_empty()
        && terms.iter().all(|t| {
            let TypeData::Chan(ch) = types.get(t.underlying(types)) else {
                return false;
            };
            let same_dir = ch.dir() == ChanDir::SendRecv
                || *one_way.get_or_insert(ch.dir()) == ch.dir();
            same_dir && *elem.get_or_insert(ch.elem()) == ch.elem()
        })
}

/// The same call with its final argument dropped — `make(chan int)` for
/// `make(chan int, 0)`, `make([]int, 0)` for `make([]int, 0, 0)`. The pattern
/// binds the arguments without their parentheses.
fn suggested_make(pass: &Pass<'_>, call: &CallExpr) -> String {
    let kept: Vec<String> = call.args[..call.args.len() - 1]
        .iter()
        .map(|a| render_expr(pass, unparen(a)))
        .collect();
    format!("should use make({}) instead", kept.join(", "))
}

fn check_make(pass: &Pass<'_>, call: &CallExpr) -> Option<String> {
    if !call_name_is(pass, &call.fun, "make") {
        return None;
    }
    if call.args.len() == 2 && is_integer_literal(pass, &call.args[1], 0) {
        let typ = type_of_expr(pass, &call.args[0])?;
        if is_chan_type(pass, typ) {
            return Some(suggested_make(pass, call));
        }
    }
    if call.args.len() == 3
        && match_ast(&call.args[1], &call.args[2])
    {
        return Some(suggested_make(pass, call));
    }
    None
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1019 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<(u32, String)> = Vec::new();
    inspect.preorder_typed(node_mask!(CallExpr), pass.files(), |node| {
        let NodeRef::CallExpr(call) = node else {
            return;
        };
        if let Some(msg) = check_make(pass, call) {
            // Upstream reports the size argument, not the call.
            let pos = call.args.get(1).map(|a| unparen(a).pos().0 as u32).unwrap_or(call.lparen.0 as u32);
            pending.push((pos, msg));
        }
    });

    for (pos, message) in pending {
        pass.report_unless_generated(pos, message);
    }
    Ok(None)
}

fn s1019_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "S1019",
        doc: "simplify make call by omitting redundant arguments",
        url: "https://staticcheck.dev/docs/checks/#S1019",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(s1019_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn s1019_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
