//! Port of [`github.com/sanposhiho/wastedassign`](https://github.com/sanposhiho/wastedassign).
//!
//! Finds local variable assignments whose value is never read before the next
//! assignment or function exit. Builds NaiveForm SSA internally (upstream
//! requires it; shared `buildir` uses GlobalDebug instead).

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff::ast::Expr;
use guff::node_mask;
use guff::walk::NodeRef;
use guff_analysis::passes::buildir::collect_src_funcs_with_methods;
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Diagnostic, RunError, RunFn, Pass};
use guff_ssa::function::Function;
use guff_ssa::ids::{BlockId, InstrId};
use guff_ssa::instr::{Alloc, InstrData};
use guff_ssa::mode::BuilderMode;
use guff_ssa::ssautil::build_functions_for_analysis;
use guff_ssa::value::Value;

use crate::wastedassign_candidates::candidate_decls;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WastedReason {
    NoUseUntilReturn,
    ReassignedSoon,
    NotWasted,
}

fn format_reason(reason: WastedReason, comment: &str) -> Option<String> {
    match reason {
        WastedReason::NoUseUntilReturn => Some(format!(
            "assigned to {comment}, but never used afterwards"
        )),
        WastedReason::ReassignedSoon => Some(format!(
            "assigned to {comment}, but reassigned without using the value"
        )),
        WastedReason::NotWasted => None,
    }
}


fn collect_type_switch_lines(pass: &Pass<'_>) -> HashSet<i64> {
    let mut lines = HashSet::new();
    let Some(inspect) = pass.result_of::<inspect::InspectResult>(inspect::analyzer()) else {
        return lines;
    };
    let fset = pass.fset();
    inspect.preorder_typed(node_mask!(TypeSwitchStmt), pass.files(), |n| {
        if let NodeRef::TypeSwitchStmt(stmt) = n {
            lines.insert(fset.as_ref().position(stmt.switch).line);
        }
    });
    lines
}

pub(crate) fn unparen(expr: &Expr) -> &Expr {
    match expr {
        Expr::ParenExpr(p) => unparen(&p.x),
        other => other,
    }
}

fn op_in_locals(locals: &[InstrId], op: Value) -> bool {
    let Value::Instr(id) = op else {
        return false;
    };
    locals.contains(&id)
}


fn rm_same_block(succs: &[BlockId], current: BlockId) -> Vec<BlockId> {
    succs.iter().copied().filter(|&b| b != current).collect()
}

fn contain_reassigned_soon(ws: &[WastedReason]) -> bool {
    ws.iter().any(|&w| w == WastedReason::ReassignedSoon)
}

fn instr_uses_value(func: &Function, iid: InstrId, current: Value) -> bool {
    let mut found = false;
    func.instrs.get(iid).for_each_operand(|op| {
        if *op == current {
            found = true;
        }
    });
    found
}

fn is_next_operation_to_op_is_store(
    func: &Function,
    blocks: &[(BlockId, Option<&[InstrId]>)],
    current_op: Value,
    have_checked: &mut HashMap<i32, u8>,
) -> WastedReason {
    let mut wasted_reasons = Vec::new();
    let mut wasted_reasons_current = Vec::new();

    for &(bid, instr_override) in blocks {
        let block = func.blocks.get(bid);
        let idx = block.index;
        if have_checked.get(&idx) == Some(&2) {
            continue;
        }
        *have_checked.entry(idx).or_insert(0) += 1;

        let instrs = instr_override.unwrap_or(&block.instrs);
        let mut break_flag = false;
        for &iid in instrs {
            if break_flag {
                break;
            }
            match func.instrs.get(iid) {
                InstrData::Store(store) => {
                    if instr_uses_value(func, iid, current_op) {
                        if store.addr == current_op {
                            wasted_reasons_current.push(WastedReason::ReassignedSoon);
                            break_flag = true;
                            break;
                        }
                        return WastedReason::NotWasted;
                    }
                }
                _ => {
                    if instr_uses_value(func, iid, current_op) {
                        return WastedReason::NotWasted;
                    }
                }
            }
        }

        if !block.succs.is_empty() && !break_flag {
            // Upstream hands the first frame a *copy* of the block
            // (`blCopy := *bl`, then `[]*ssa.BasicBlock{&blCopy}`), and
            // `rmSameBlock` compares successors against it by pointer. A copy
            // is not any block in the CFG, so nothing is filtered on that
            // first hop — a block that is its own successor is walked again.
            //
            // That is load-bearing. `optimizeBlocks` fuses `rangeint.loop`
            // into `rangeint.body`, so a `for i := range n` loop is a single
            // block that jumps to itself, and the read at the top of the next
            // iteration lives in that same block. Filtering the self-edge here
            // — which guff did, by passing the real `BlockId` — hid it, and
            // the last assignment in such a loop looked dead. k6
            // `lib/execution_segment_test.go` and `lib/executor/ramping_vus_test.go`
            // are two of them; go/ssa and guff agree on the CFG, byte for byte.
            //
            // Deeper frames pass the real block and do filter, as upstream does.
            let succs: Vec<(BlockId, Option<&[InstrId]>)> = if instr_override.is_some() {
                block.succs.iter().copied().map(|b| (b, None)).collect()
            } else {
                rm_same_block(&block.succs, bid)
                    .into_iter()
                    .map(|b| (b, None))
                    .collect()
            };
            let reason =
                is_next_operation_to_op_is_store(func, &succs, current_op, have_checked);
            if reason == WastedReason::NotWasted {
                return WastedReason::NotWasted;
            }
            wasted_reasons.push(reason);
        }
    }

    wasted_reasons.extend(wasted_reasons_current);
    if !wasted_reasons.is_empty() && contain_reassigned_soon(&wasted_reasons) {
        return WastedReason::ReassignedSoon;
    }
    WastedReason::NoUseUntilReturn
}


fn check_func(
    func: &Function,
    type_switch_lines: &HashSet<i64>,
    pass: &Pass<'_>,
    out: &mut Vec<(u32, String)>,
) {
    let fset = pass.fset().as_ref();
    for (bid, block) in func.live_blocks() {
        for &iid in &block.instrs {
            let InstrData::Store(_) = func.instrs.get(iid) else {
                continue;
            };
            let pos_in_block = block
                .instrs
                .iter()
                .position(|&id| id == iid)
                .unwrap_or(block.instrs.len());
            let bl_copy = block.instrs[pos_in_block + 1..].to_vec();
            let start = [(bid, Some(bl_copy.as_slice()))];

            let InstrData::Store(store) = func.instrs.get(iid) else {
                continue;
            };
            if !op_in_locals(&func.locals, store.addr) {
                continue;
            }
            let op = store.addr;
            let reason =
                is_next_operation_to_op_is_store(func, &start, op, &mut HashMap::new());
            if reason == WastedReason::NotWasted {
                continue;
            }

            let pos = func.pos(iid);
            if !pos.is_valid() {
                continue;
            }
            let line = fset.position(pos).line;
            if type_switch_lines.contains(&line) {
                continue;
            }

            let Value::Instr(alloc_id) = op else {
                continue;
            };
            let InstrData::Alloc(Alloc { comment, .. }) = func.instrs.get(alloc_id) else {
                continue;
            };

            // x/tools v0.50 (golangci-lint 2.14.0) dropped go/ssa's in-place
            // initialisation of composite literals: `x = T{…}` builds into a
            // temporary and stores once, at the left-hand name, which is the
            // shape guff-ssa already builds. The AST approximation that made
            // v0.44's answer (no store for a struct or array literal, the
            // literal's `{` for a slice or map) went with it.
            if let Some(msg) = format_reason(reason, comment) {
                out.push((pos.0 as u32, msg));
            }
        }
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    if pass.pkg().ill_typed {
        return Ok(None);
    }
    let candidates = candidate_decls(pass);
    if candidates.is_empty() {
        return Ok(None);
    }
    let artifacts = pass
        .pkg()
        .type_artifacts
        .as_ref()
        .ok_or_else(|| "wastedassign requires type artifacts (load with types mode)".to_string())?
        .snapshot_for_ssa();
    let built = build_functions_for_analysis(
        artifacts,
        pass.files(),
        pass.fset().clone(),
        BuilderMode::NAIVE_FORM,
        &guff_analysis::code::module_go_version(pass),
        |fd| candidates.contains(&fd.name.id),
    )
    .map_err(|e| format!("wastedassign: {e}"))?;

    let type_switch_lines = collect_type_switch_lines(pass);
    let mut reports = Vec::new();
    // Upstream's `srcFuncs` is every named function in the package's AST —
    // package-level *and* methods. Members alone leave out every method in the
    // package, which is the blind spot `collect_src_funcs_with_methods` was
    // written for (SA4006 once reported `x := f(); x = g(); return x` in a
    // function and stayed silent on the identical body with a receiver on it).
    // wastedassign carried its own members-only copy and had the same hole:
    // beats' `(FileTree).getByComponents` is a method, so none of its stores
    // were ever looked at.
    let src_funcs = collect_src_funcs_with_methods(&built.prog, built.pkg);
    for fid in src_funcs {
        let func = built.prog.functions.get(fid);
        check_func(
            func,
            &type_switch_lines,
            pass,
            &mut reports,
        );
    }

    for (pos, message) in reports {
        if pos == 0 {
            continue;
        }
        pass.report(Diagnostic {
            pos,
            message,
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

/// The `wastedassign` analyzer.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "wastedassign",
        doc: "Finds wasted assignment statements.",
        url: "https://github.com/sanposhiho/wastedassign",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
