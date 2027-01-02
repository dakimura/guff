//! Port of [`github.com/gostaticanalysis/nilerr`](https://github.com/gostaticanalysis/nilerr).
//!
//! Flags returning `nil` after `err != nil`, or returning `err` after `err == nil`.
//!
//! DEFERRED: `//lint:ignore nilerr` via commentmap (guff `//nolint` covers the
//! common case at the runner layer).

use std::collections::HashSet;
use std::sync::OnceLock;

use guff::token::Token;
use guff_analysis::passes::buildir;
use guff_analysis::{AnalysisResult, Analyzer, Diagnostic, RunError, RunFn, Pass};
use guff_ssa::function::Function;
use guff_ssa::ids::BlockId;
use guff_ssa::instr::{BinOp, If, InstrData, Return};
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;

use crate::errtype::ErrTypeCache;

/// The error value that `bid` compares with a constant to branch.
/// (Go: `binOpErrNil`.)
fn bin_op_err_nil(
    prog: &Program,
    func: &Function,
    cache: &mut ErrTypeCache,
    bid: BlockId,
    op: Token,
) -> Option<Value> {
    let block = func.blocks.get(bid);
    let &last = block.instrs.last()?;
    let InstrData::If(If { cond }) = func.instrs.get(last) else {
        return None;
    };
    let Value::Instr(binop_id) = *cond else {
        return None;
    };
    let InstrData::BinOp(BinOp {
        op: bop, x, y, ..
    }) = func.instrs.get(binop_id)
    else {
        return None;
    };
    if *bop != op {
        return None;
    }
    for v in [*x, *y] {
        if !cache.is_err_type(prog, value_type_of(prog, func, v)) {
            return None;
        }
    }
    match (x, y) {
        (Value::Const(_), Value::Const(_)) => None,
        (_, Value::Const(_)) => Some(*x), // err != nil or err == nil
        (Value::Const(_), _) => Some(*y), // nil != err or nil == err
        _ => None,
    }
}

fn is_return_nil(
    prog: &Program,
    func: &Function,
    cache: &mut ErrTypeCache,
    bid: BlockId,
) -> Option<u32> {
    let block = func.blocks.get(bid);
    let &last = block.instrs.last()?;
    let InstrData::Return(Return { results }) = func.instrs.get(last) else {
        return None;
    };
    let mut error_returns = 0;
    for &res in results {
        if !cache.is_err_type(prog, value_type_of(prog, func, res)) {
            continue;
        }
        error_returns += 1;
        // The result itself, not what it flattens to: `return E(nil)` out of a
        // func returning `error` (E a named error interface) is a ChangeType of
        // the constant in go/ssa, so it is not "returns nil"; neither is a φ
        // whose edges are all nil, nor the zero value of an error struct.
        if !cache.is_nil_const(prog, res) {
            return None;
        }
    }
    if error_returns == 0 {
        return None;
    }
    let pos = func.pos(last);
    if !pos.is_valid() {
        return None;
    }
    Some(pos.0 as u32)
}

fn is_return_error(func: &Function, bid: BlockId, err_val: Value) -> Option<u32> {
    let block = func.blocks.get(bid);
    let &last = block.instrs.last()?;
    let InstrData::Return(Return { results }) = func.instrs.get(last) else {
        return None;
    };
    if !results.iter().any(|&v| v == err_val) {
        return None;
    }
    let pos = func.pos(last);
    if !pos.is_valid() {
        return None;
    }
    Some(pos.0 as u32)
}

/// Port of `isUsedInValue`, which is three cases and nothing else:
///
/// ```go
/// case *ssa.ChangeInterface: return isUsedInValue(value.X, lookedFor)
/// case *ssa.MakeInterface:   return isUsedInValue(value.X, lookedFor)
/// case *ssa.Call:            if value.Call.IsInvoke() { … }
/// ```
///
/// `MakeInterface` is the load-bearing one. Passing an `error` to anything
/// variadic — `fmt.Sprintf("failed: %v", err)`, `fmt.Errorf("…: %w", err)` —
/// boxes it first, so without peeling the box the block looks as though it
/// never mentions the error and `nilerr` reports a return that deliberately
/// swallowed it. dapr writes 25 of them.
fn is_used_in_value(func: &Function, value: Value, looked_for: Value) -> bool {
    if value == looked_for {
        return true;
    }
    let Value::Instr(iid) = value else {
        return false;
    };
    match func.instrs.get(iid) {
        InstrData::ChangeInterface(ci) => is_used_in_value(func, ci.x, looked_for),
        InstrData::MakeInterface(mi) => is_used_in_value(func, mi.x, looked_for),
        // `value.Call.IsInvoke()` — an interface method call, whose receiver is
        // `Call.Value`. A static call is not looked through at all.
        InstrData::Call(c) if c.call.method.is_some() => {
            is_used_in_value(func, c.call.value, looked_for)
        }
        _ => false,
    }
}

fn uses_error_value(func: &Function, bid: BlockId, err_val: Value) -> bool {
    let block = func.blocks.get(bid);
    for &iid in &block.instrs {
        match func.instrs.get(iid) {
            InstrData::Call(call) => {
                // Upstream looks at `callInstr.Call.Args` and nothing else. An
                // *invoke* call keeps its receiver in `Call.Value`, not in
                // `Args`, so `err.Error()` on its own does **not** count as
                // using the error — while `x.Foo()` on a concrete receiver
                // does, because there the receiver is `Args[0]`. That
                // asymmetry is upstream's, and treating the invoke receiver as
                // a use silenced a finding golangci-lint makes.
                for &arg in &call.call.args {
                    if is_used_in_value(func, arg, err_val) {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// `v.Pos()`, for a value of `func`.
fn own_pos(prog: &Program, func: &Function, v: Value) -> guff::Pos {
    let declared = |object: Option<guff_types::ObjectId>| {
        object.map_or(guff::NO_POS, |o| guff::Pos(o.pos(&prog.object_arena) as i64))
    };
    match v {
        Value::Instr(iid) => func.pos(iid),
        Value::Param(pid) => declared(func.params.get(pid).object),
        Value::Global(gid) => declared(prog.globals.get(gid).object),
        // Where the captured variable is; it is a value of the function around.
        Value::FreeVar(id) => func.parent.map_or(guff::NO_POS, |parent| {
            own_pos(prog, prog.functions.get(parent), func.freevars.get(id).outer)
        }),
        _ => guff::NO_POS,
    }
}

/// The lines `v` gets its value at. An edge that several φs share is there once
/// for each of them, and only an `Extract` met for the first time stands for its
/// call: upstream does not remove duplicates, `lines [12 12 15]` is its output.
/// (Go: `getValueLineNumbers`, whose `seen` holds the names of the values.)
fn value_lines(
    fset: &guff::position::FileSet,
    prog: &Program,
    func: &Function,
    v: Value,
    seen: &mut HashSet<Value>,
) -> Vec<i64> {
    let line = |pos: guff::Pos| pos.is_valid().then(|| fset.position(pos).line);
    let instr = match v {
        Value::Instr(iid) => Some(func.instrs.get(iid)),
        _ => None,
    };
    match instr {
        Some(InstrData::Phi(phi)) => {
            let mut lines = Vec::new();
            for &edge in phi.edges.iter().flatten() {
                if seen.insert(edge) {
                    lines.extend(value_lines(fset, prog, func, edge, seen));
                } else {
                    lines.extend(line(own_pos(prog, func, edge)));
                }
            }
            lines.sort_unstable();
            lines
        }
        Some(InstrData::Extract(e)) => line(own_pos(prog, func, e.tuple)).into_iter().collect(),
        _ => line(own_pos(prog, func, v)).into_iter().collect(),
    }
}

fn err_line_hint(
    fset: &guff::position::FileSet,
    prog: &Program,
    func: &Function,
    err_val: Value,
) -> String {
    let lines = value_lines(fset, prog, func, err_val, &mut HashSet::new());
    match lines.as_slice() {
        // Upstream builds this with `fmt.Sprintf("lines %v", errLines)` on a
        // `[]int`, and Go renders a slice space-separated: `lines [39 41]`.
        // Rust's `{:?}` puts commas in, which no golangci-lint output has, so
        // every multi-line hint was a guaranteed mismatch.
        //
        // The empty case takes the same branch upstream — `%v` of a nil slice
        // is `[]` — so it prints `lines []`, not a word of our own choosing.
        [one] => format!("line {one}"),
        many => {
            let joined: Vec<String> = many.iter().map(|l| l.to_string()).collect();
            format!("lines [{}]", joined.join(" "))
        }
    }
}

fn run_func(
    prog: &Program,
    func: &Function,
    cache: &mut ErrTypeCache,
    out: &mut Vec<(u32, Value, bool)>,
) {
    for (bid, block) in func.live_blocks() {
        if let Some(v) = bin_op_err_nil(prog, func, cache, bid, Token::NEQ) {
            if block.succs.is_empty() {
                continue;
            }
            let then_b = block.succs[0];
            if let Some(pos) = is_return_nil(prog, func, cache, then_b) {
                if !uses_error_value(func, then_b, v) {
                    // true => "not nil"
                    out.push((pos, v, true));
                }
            }
        } else if let Some(v) = bin_op_err_nil(prog, func, cache, bid, Token::EQL) {
            if block.succs.is_empty() {
                continue;
            }
            let then_b = block.succs[0];
            if func.blocks.get(then_b).preds.len() == 1 {
                if let Some(pos) = is_return_error(func, then_b, v) {
                    // false => "is nil"
                    out.push((pos, v, false));
                }
            }
        }
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let mut diagnostics = Vec::new();
    {
        let ir = pass
            .result_of::<buildir::BuildIrResult>(buildir::analyzer())
            .ok_or_else(|| "nilerr requires buildir analyzer".to_string())?;
        let Some(mut cache) = ErrTypeCache::new(&ir.prog) else {
            return Ok(None);
        };
        let fset = pass.fset().clone();
        for &fid in ir.src_funcs_with_methods() {
            let func = ir.prog.functions.get(fid);
            let mut reports = Vec::new();
            run_func(&ir.prog, func, &mut cache, &mut reports);
            for (pos, err_val, not_nil) in reports {
                if pos == 0 {
                    continue;
                }
                let hint = err_line_hint(&fset, &ir.prog, func, err_val);
                let message = if not_nil {
                    format!("error is not nil ({hint}) but it returns nil")
                } else {
                    format!("error is nil ({hint}) but it returns error")
                };
                diagnostics.push((pos, message));
            }
        }
    }
    for (pos, message) in diagnostics {
        pass.report(Diagnostic {
            pos,
            message,
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

/// The `nilerr` analyzer.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "nilerr",
        doc: "Finds code that returns nil even though it checks that error is not nil.",
        url: "https://github.com/gostaticanalysis/nilerr",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    })
}
