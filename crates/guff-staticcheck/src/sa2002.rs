//! SA2002 — `testing.T.FailNow` (and similar) called inside a goroutine.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa2002`.

use std::sync::OnceLock;

use guff_analysis::callcheck;
use guff_analysis::passes::buildir;
use guff_analysis::{
    call_node_starts, closure_fn_in, short_call_name, AnalysisResult, Analyzer, Diagnostic, Pass,
    RelatedInformation, RunError, RunFn,
};
use guff_ssa::function::Function;
use guff_ssa::instr::{Call, Go, InstrData};
use guff_ssa::program::Program;
use guff_types::arena::TypeData;
use guff_types::pointer::pointer_elem;
use guff_types::signature::signature_recv;
use guff_types::typestring::type_string;

const TESTING_FATAL_METHODS: &[&str] = &[
    "FailNow", "Fatal", "Fatalf", "SkipNow", "Skip", "Skipf",
];

fn is_testing_common_method(prog: &Program, common: &guff_ssa::instr::CallCommon) -> Option<String> {
    if common.method.is_some() {
        return None;
    }
    let callee = callcheck::static_callee(common)?;
    let name = short_call_name(prog, common)?;
    if !TESTING_FATAL_METHODS.iter().any(|&m| m == name) {
        return None;
    }
    // The callee's own signature: that of `(*testing.T).FailNow`, a thunk, has
    // no receiver.
    let sig = prog.functions.get(callee).signature?;
    let recv = signature_recv(&prog.type_arena, sig)?;
    let recv_typ = recv.typ(&prog.object_arena)?;
    if !is_pointer_to_testing_recv(prog, recv_typ) {
        return None;
    }
    Some(name)
}

fn is_pointer_to_testing_recv(prog: &Program, typ: guff_types::TypeId) -> bool {
    let underlying = typ.underlying(&prog.type_arena);
    let TypeData::Pointer(_) = prog.type_arena.get(underlying) else {
        return false;
    };
    let elem = pointer_elem(&prog.type_arena, underlying);
    let rendered = type_string(
        &prog.type_arena,
        &prog.object_arena,
        &prog.package_arena,
        elem,
        None,
    );
    rendered == "testing.common"
}

/// The calls in the goroutine's body: the method and the call's position.
fn check_goroutine_fn(
    prog: &Program,
    caller: &Function,
    go_call: &guff_ssa::instr::CallCommon,
) -> Vec<(String, u32)> {
    let Some(callee) = closure_fn_in(caller, go_call.value) else {
        return Vec::new();
    };
    let goroutine = prog.functions.get(callee);
    let mut calls = Vec::new();
    for (_, block) in goroutine.live_blocks() {
        for &iid in &block.instrs {
            let InstrData::Call(Call { call, .. }) = goroutine.instrs.get(iid) else {
                continue;
            };
            if let Some(name) = is_testing_common_method(prog, call) {
                calls.push((name, goroutine.pos(iid).0 as u32));
            }
        }
    }
    calls
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let ir = pass
        .result_of::<buildir::BuildIrResult>(buildir::analyzer())
        .ok_or_else(|| "SA2002 requires buildir analyzer".to_string())?;

    // The `go` statement, the method, and the call. Upstream has a TODO to
    // report one goroutine once; until then it does so for each call.
    let mut pending: Vec<(u32, String, u32)> = Vec::new();
    for &fid in ir.ir_src_funcs() {
        let func = ir.prog.functions.get(fid);
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                let InstrData::Go(Go { call, .. }) = func.instrs.get(iid) else {
                    continue;
                };
                for (name, at) in check_goroutine_fn(&ir.prog, func, call) {
                    pending.push((func.pos(iid).0 as u32, name, at));
                }
            }
        }
    }
    if pending.is_empty() {
        return Ok(None);
    }

    let starts = call_node_starts(pass);
    for (pos, name, call) in pending {
        pass.report(Diagnostic {
            pos,
            message: format!(
                "the goroutine calls T.{name}, which must be called in the same goroutine as the test"
            ),
            related: vec![RelatedInformation {
                pos: starts.get(&call).copied().unwrap_or(call),
                end: 0,
                message: format!("call to T.{name}"),
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

fn sa2002_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA2002",
        doc: "testing.T.FailNow or SkipNow called inside a goroutine",
        url: "https://staticcheck.dev/docs/checks/#SA2002",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    }
}

/// SA2002 analyzer singleton.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa2002_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa2002_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
