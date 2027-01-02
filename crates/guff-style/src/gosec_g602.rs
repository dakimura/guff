//! Gosec **G602** — slice index / bounds out of range (SSA).
//!
//! Port of securego/gosec v2.30.0 `analyzers/slice_bounds.go` (+
//! `GetSliceBounds` / `ComputeSliceNewCap` from `util.go`), including the
//! `ifs` map collected via `extractSliceIfLenCondition` and the post-pass
//! that deletes issues in if-successor blocks.
//!
//! v2.30.0 (golangci-lint 2.16.0) rebuilt the guards: an inequality guard
//! (`len(s) > N`, `!= 0`, …) deletes an issue only on the guarded slice, in
//! the region its successor dominates, when the proven minimum length covers
//! a constant index; an equality guard trusts only its then successor; an
//! index into a `nil` slice constant survives unless the one `len(c) == N`
//! guard on that constant proves it; and `append` with a static length is
//! tracked. With the old unconditional deletion gone, issues found only by
//! `extractIntValueIndexAddr`'s fallback queue search became visible, so that
//! search (present upstream since before v2.29.0) is ported too.
//!
//! guff lowers `make([]T, n)` as [`MakeSlice`] (go/ssa often uses Alloc of
//! `[n]T` + Slice); the MakeSlice entry covers isolate fixtures.
//!
//! # Where guff's SSA does not spell the slice the way upstream reads it
//!
//! Upstream never asks "how big is this slice"; it asks "which `Alloc` of an
//! array does this slice come from", and every capacity it knows is read off
//! that array's type. Two of guff's lowerings put no such array in the program,
//! and each cost the analyzer a whole family of findings — measured against
//! golangci-lint 2.12.2 on twenty-four shapes, sixteen of which upstream
//! reports:
//!
//! - **`make([]T, constN)` passed to a function.** go/ssa lowers a constant
//!   `make` to `Alloc *[N]T` + `Slice`; guff emits a single [`MakeSlice`]. The
//!   entry point below already knows that, but [`track_slice_bounds`]'s
//!   `Call → parameter` step was a literal transcription of upstream's
//!   `arg.(*ssa.Slice)` test, so the walk stopped at the call.
//! - **a variadic call.** go/ssa packs `f(a, b)` into a fresh `Alloc *[2]any` +
//!   `Slice`, which is where upstream's capacity for `f`'s `args` parameter
//!   comes from. guff deliberately does not build that slice — it passes the
//!   tail through individually and records the spread in
//!   [`CallCommon::ellipsis`](guff_ssa::instr::CallCommon::ellipsis) — so there
//!   was no array, no entry point, and G602 never looked inside a variadic
//!   callee at all. [`variadic_call_cap`] synthesises exactly the capacity that
//!   array would have had.
//!
//! Two shapes say where that synthesis stops, and both were measured:
//! `f()` with an empty tail is silent upstream (go/ssa passes the `nil` slice
//! constant, not an `Alloc`), and a call through a function *value* is silent
//! too (upstream needs `Call.Value.(*ssa.Function)`).
//!
//! The SSA program and the `SrcFuncs` list come from [`crate::gosec_ssa`], which
//! builds them once for every SSA-based gosec analyzer.

use std::collections::{HashMap, HashSet};

use guff::token::Token;
use guff_analysis::callcheck::{extract_const_int, static_callee, SsaValue};
use guff_analysis::referrers;
use guff_ssa::function::Function;
use guff_ssa::ids::{BlockId, FuncId, InstrId, ParamId};
use guff_ssa::instr::{CallCommon, InstrData};
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::arena::TypeData;
use guff_types::signature::signature_variadic;
use guff_types::TypeId;
use rustc_hash::FxHashMap;

const MAX_DEPTH: u32 = 20;
const MSG_INDEX: &str = "G602: slice index out of range";
const MSG_BOUNDS: &str = "G602: slice bounds out of range";

/// Tracked SSA node: instruction or parameter within a function.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Node {
    Instr(FuncId, InstrId),
    Param(FuncId, guff_ssa::ids::ParamId),
}

impl Node {
    fn func(self) -> FuncId {
        match self {
            Node::Instr(f, _) | Node::Param(f, _) => f,
        }
    }

    fn value(self) -> Value {
        match self {
            Node::Instr(_, i) => Value::Instr(i),
            Node::Param(_, p) => Value::Param(p),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CacheKey {
    node: Node,
    slice_cap: i32,
}

/// The `(node, cap)` pairs one walk has entered.
///
/// Upstream's `trackCache` keeps each pair's violations and `ifs`, and appends
/// them again at every hit. Within one walk that adds nothing: whatever a pair
/// found is on its way to the lists the walk was entered with, and those end up
/// as map keys. The copies are not free, though. A re-slice of a parameter or
/// of another slice is walked from [`check_all_slices_bounds`] and again from
/// its caller, so a function that calls itself with `path[1:]` in eight places
/// multiplied the list at every level: 12 GB for opa's `internal/edittree`.
///
/// Each entry point starts with an empty set. A pair first entered near
/// [`MAX_DEPTH`] is cut short, and a shared set would keep a later, shallower
/// walk from going further.
type Visited = HashSet<CacheKey>;

/// Collects G602 out of the SSA build [`crate::gosec_ssa`] shares between the
/// gosec analyzers, appending `(pos, message)` into `pending`.
pub(crate) fn collect_g602(
    prog: &Program,
    src_funcs: &[FuncId],
    pending: &mut Vec<(u32, u32, String)>,
) {
    let mut reports: FxHashMap<(FuncId, InstrId), &'static str> = FxHashMap::default();
    collect_reports(prog, src_funcs, &mut reports);

    // Upstream ranges over a map here, so which finding of a line, or which
    // three of a text, golangci keeps is different from run to run. Source
    // order is one of the orders it can produce, and the same one every time.
    let first = pending.len();
    for ((fid, iid), msg) in reports {
        let func = prog.functions.get(fid);
        let pos = func.pos(iid);
        if pos.is_valid() {
            pending.push((pos.0 as u32, pos.0 as u32, msg.to_string()));
        }
    }
    pending[first..].sort_unstable();
}

fn collect_reports(
    prog: &Program,
    src_funcs: &[FuncId],
    reports: &mut FxHashMap<(FuncId, InstrId), &'static str>,
) {
    // Package-wide like gosec's single `ifs` map for the run.
    let mut ifs: HashMap<(FuncId, InstrId), InstrId> = HashMap::new();

    for &fid in src_funcs {
        let func = prog.functions.get(fid);
        // v2.30.0: indexes into a nil slice constant are deferred until the
        // whole function has been scanned, together with the `len(c) == N`
        // guards on the same constant (see [`resolve_nil_slice_accesses`]).
        // Keyed by the constant's value id: guff, like go/ssa, emits one
        // constant per variable, so two `var a []int` never share one.
        let mut nil_accesses: Vec<(Value, InstrId)> = Vec::new();
        let mut nil_guards: HashMap<Value, Vec<(InstrId, InstrId, i32)>> = HashMap::new();
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                match func.instrs.get(iid) {
                    InstrData::Alloc(_) => {
                        let ty = value_type_of(prog, func, Value::Instr(iid));
                        let Some(slice_cap) = extract_array_len(prog, ty) else {
                            continue;
                        };
                        for &ref_id in referrers(func, Value::Instr(iid)) {
                            let InstrData::Slice(_) = func.instrs.get(ref_id) else {
                                continue;
                            };
                            let (l, h, max_idx) = get_slice_bounds(prog, func, ref_id);
                            let mut violations: Vec<(FuncId, InstrId, bool)> = Vec::new();
                            if max_idx > 0 {
                                if !is_three_index_slice_inside_bounds(l, h, max_idx, slice_cap) {
                                    violations.push((fid, ref_id, true));
                                }
                            } else if !is_slice_inside_bounds(slice_cap, l, h) {
                                violations.push((fid, ref_id, true));
                            }
                            let new_cap = compute_slice_new_cap(l, h, max_idx, slice_cap);
                            track_slice_bounds(
                                prog,
                                0,
                                new_cap,
                                Node::Instr(fid, ref_id),
                                &mut violations,
                                &mut ifs,
                                &mut Visited::new(),
                            );
                            for (vf, vi, is_bounds) in violations {
                                if is_bounds {
                                    reports.insert((vf, vi), MSG_BOUNDS);
                                    continue;
                                }
                                // Skip IndexAddr that indexes the original Alloc directly.
                                if let InstrData::IndexAddr(ia) = prog.functions.get(vf).instrs.get(vi)
                                {
                                    if ia.x == Value::Instr(iid) && vf == fid {
                                        continue;
                                    }
                                }
                                reports.insert((vf, vi), MSG_INDEX);
                            }
                        }
                    }
                    InstrData::MakeSlice(ms) => {
                        // The capacity is the **cap** argument when there is
                        // one, and the length only when there is not:
                        // `make([]float64, 0, n)` has capacity `n`, not 0.
                        // Reading the length here made every index into a
                        // `make([]T, 0, cap)` slice a finding — photoprism's
                        // `pkg/vector/alg/json_importer.go`, where upstream is
                        // silent. Measured: `make([]byte, 2, 4)` reports `s[5]`
                        // on both sides (5 is past the cap), `make([]float64,
                        // 0, 8)` reports `g[0]` on neither (0 is inside it),
                        // and a non-constant cap is not tracked at all.
                        let Some(size_v) = ms.cap.or(ms.len) else {
                            continue;
                        };
                        let Some(slice_cap) =
                            extract_const_int(prog, func, SsaValue::new(size_v)).map(|n| n as i32)
                        else {
                            continue;
                        };
                        let mut violations: Vec<(FuncId, InstrId, bool)> = Vec::new();
                        track_slice_bounds(
                            prog,
                            0,
                            slice_cap,
                            Node::Instr(fid, iid),
                            &mut violations,
                            &mut ifs,
                            &mut Visited::new(),
                        );
                        for (vf, vi, is_bounds) in violations {
                            reports.insert((vf, vi), if is_bounds { MSG_BOUNDS } else { MSG_INDEX });
                        }
                    }
                    // The variadic tail go/ssa would have packed into an
                    // array. Upstream's entry point is that array's `Alloc`;
                    // guff never builds it, so the capacity is read off the
                    // call site instead and the callee's parameter is entered
                    // directly. See [`variadic_call_cap`].
                    InstrData::Call(c) => {
                        // v2.30.0 `nilSliceLenArg`: record `len(nilConst) == N`.
                        if let Some(nil_const) = nil_slice_len_arg(prog, func, iid) {
                            if let Some((if_id, binop_id)) =
                                extract_slice_if_len_condition(prog, func, iid)
                            {
                                if let Some((BoundKind::Bounded, v)) =
                                    extract_bin_op_bound(prog, func, binop_id)
                                {
                                    nil_guards
                                        .entry(nil_const)
                                        .or_default()
                                        .push((if_id, binop_id, v));
                                }
                            }
                        }
                        let Some((callee, pid, slice_cap)) = variadic_call_cap(prog, &c.call)
                        else {
                            continue;
                        };
                        let mut violations: Vec<(FuncId, InstrId, bool)> = Vec::new();
                        track_slice_bounds(
                            prog,
                            0,
                            slice_cap,
                            Node::Param(callee, pid),
                            &mut violations,
                            &mut ifs,
                            &mut Visited::new(),
                        );
                        for (vf, vi, is_bounds) in violations {
                            reports.insert((vf, vi), if is_bounds { MSG_BOUNDS } else { MSG_INDEX });
                        }
                    }
                    InstrData::IndexAddr(ia) => {
                        // Nil slice constant index (go/ssa Const nil):
                        // deferred, see `nil_accesses`.
                        if is_nil_slice_const(prog, func, ia.x) {
                            nil_accesses.push((ia.x, iid));
                        }
                        // v2.30.0: an index into the result of `append` whose
                        // length is statically known.
                        if let Value::Instr(xid) = ia.x {
                            if func.pos(iid).is_valid() {
                                if let Some(slice_len) = static_append_call_len(prog, func, xid, 0) {
                                    let const_out = extract_const_int(prog, func, SsaValue::new(ia.index))
                                        .is_some_and(|n| !is_slice_index_inside_bounds(slice_len, n as i32));
                                    let out = const_out
                                        || extract_int_value_index_addr(prog, fid, iid, slice_len)
                                            .is_some_and(|n| !is_slice_index_inside_bounds(slice_len, n));
                                    if out {
                                        reports.insert((fid, iid), MSG_INDEX);
                                    }
                                    collect_slice_len_guards(prog, fid, func, Value::Instr(xid), &mut ifs);
                                }
                            }
                        }
                        // Direct index into Alloc of fixed array.
                        if let Value::Instr(xid) = ia.x {
                            if matches!(func.instrs.get(xid), InstrData::Alloc(_)) {
                                let ty = value_type_of(prog, func, Value::Instr(xid));
                                if let Some(array_len) = extract_array_len(prog, ty) {
                                    if let Some(idx) =
                                        extract_int_value_index_addr(prog, fid, iid, array_len)
                                    {
                                        if !is_slice_index_inside_bounds(array_len, idx) {
                                            reports.insert((fid, iid), MSG_INDEX);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        resolve_nil_slice_accesses(prog, fid, &nil_accesses, &nil_guards, reports);
    }

    suppress_via_ifs(prog, &ifs, reports);
}

/// gosec v2.30.0 `resolveNilSliceAccesses`: an index into a nil slice constant
/// is safe only when exactly one `len(c) == N` guard was recorded for that
/// very constant, the index is a constant inside `N`, and the guard's then
/// successor dominates the access. Everything else is reported, as before.
fn resolve_nil_slice_accesses(
    prog: &Program,
    fid: FuncId,
    accesses: &[(Value, InstrId)],
    guards: &HashMap<Value, Vec<(InstrId, InstrId, i32)>>,
    reports: &mut FxHashMap<(FuncId, InstrId), &'static str>,
) {
    let func = prog.functions.get(fid);
    for &(c, access) in accesses {
        let mut then_block: Option<BlockId> = None;
        let mut asserted = 0i32;
        if let Some(gs) = guards.get(&c) {
            if gs.len() == 1 {
                let (if_id, binop_id, value) = gs[0];
                if let Some(if_block) = instr_block(func, if_id) {
                    if let Some(&succ) = func.blocks.get(if_block).succs.first() {
                        then_block = Some(succ);
                        asserted = asserted_len(prog, func, binop_id, value);
                    }
                }
            }
        }
        if let Some(tb) = then_block {
            if let InstrData::IndexAddr(ia) = func.instrs.get(access) {
                if let Some(idx) = extract_const_int(prog, func, SsaValue::new(ia.index)) {
                    if is_slice_index_inside_bounds(asserted, idx as i32)
                        && instr_block(func, access)
                            .is_some_and(|ab| func.blocks.get(tb).dominates(func.blocks.get(ab)))
                    {
                        continue;
                    }
                }
            }
        }
        reports.insert((fid, access), MSG_INDEX);
    }
}

fn builtin_name<'p>(prog: &'p Program, v: Value) -> Option<&'p str> {
    match v {
        Value::Builtin(bid) => Some(prog.builtins.get(bid).name.as_str()),
        _ => None,
    }
}

/// A `nil` constant of slice type (go/ssa `*ssa.Const` with a nil `Value`).
fn is_nil_slice_const(prog: &Program, func: &Function, v: Value) -> bool {
    let Value::Const(cid) = v else {
        return false;
    };
    if prog.constants.get(cid).val.is_some() {
        return false;
    }
    let u = value_type_of(prog, func, v).underlying(&prog.type_arena);
    matches!(prog.type_arena.get(u), TypeData::Slice(_))
}

/// gosec `nilSliceLenArg`: `call` is `len(c)` with `c` a nil slice constant.
fn nil_slice_len_arg(prog: &Program, func: &Function, call_id: InstrId) -> Option<Value> {
    let InstrData::Call(c) = func.instrs.get(call_id) else {
        return None;
    };
    if builtin_name(prog, c.call.value) != Some("len") || c.call.args.len() != 1 {
        return None;
    }
    let arg = c.call.args[0];
    is_nil_slice_const(prog, func, arg).then_some(arg)
}

/// gosec `appendGrowthDepth`: the number of elements `append` adds, when it is
/// static.
///
/// go/ssa packs the variadic tail into `Alloc [n]T` + `Slice`, so upstream
/// always sees two arguments and reads the count off that array (or a `nil`
/// constant for `append(s)`). guff passes the tail through unpacked
/// ([`CallCommon::ellipsis`]), so a non-spread call's count is simply the
/// number of arguments after the first. A spread `append(s, xs...)` is the
/// one shape where go/ssa forwards `xs` itself: any constant there (a `nil`
/// slice, but also the string of `append(b, "ab"...)`) counts as 0, exactly
/// like upstream's `args[1].(*ssa.Const)` test; otherwise `xs` must have a
/// static length.
fn append_growth(prog: &Program, func: &Function, call: &CallCommon, depth: u32) -> Option<i32> {
    if depth >= MAX_DEPTH || builtin_name(prog, call.value) != Some("append") || call.args.is_empty() {
        return None;
    }
    if !call.ellipsis {
        return Some((call.args.len() - 1) as i32);
    }
    if call.args.len() != 2 {
        return None;
    }
    if matches!(call.args[1], Value::Const(_)) {
        return Some(0);
    }
    static_slice_len(prog, func, call.args[1], depth + 1)
}

/// gosec `staticAppendCallLenDepth`: the length of `append(base, …)` when the
/// base and the growth are both static.
fn static_append_call_len(prog: &Program, func: &Function, call_id: InstrId, depth: u32) -> Option<i32> {
    if depth >= MAX_DEPTH {
        return None;
    }
    let InstrData::Call(c) = func.instrs.get(call_id) else {
        return None;
    };
    if builtin_name(prog, c.call.value) != Some("append") || c.call.args.is_empty() {
        return None;
    }
    let base = static_slice_len(prog, func, c.call.args[0], depth + 1)?;
    let growth = append_growth(prog, func, &c.call, depth + 1)?;
    if base < 0 || growth < 0 {
        return None;
    }
    base.checked_add(growth)
}

/// gosec `staticSliceLenDepth`: `v`'s guaranteed length.
///
/// `MakeSlice` stands in for go/ssa's `make([]T, n, constM)` →
/// `new([M]T)[:n]` lowering (see the module doc): upstream only has an
/// `Alloc` to read when the capacity (or, without one, the length) is
/// constant, and then the length is `n` when constant and the whole array
/// otherwise.
fn static_slice_len(prog: &Program, func: &Function, v: Value, depth: u32) -> Option<i32> {
    if depth >= MAX_DEPTH {
        return None;
    }
    if is_nil_slice_const(prog, func, v) {
        return Some(0);
    }
    let Value::Instr(iid) = v else {
        return None;
    };
    match func.instrs.get(iid) {
        InstrData::Call(_) => static_append_call_len(prog, func, iid, depth + 1),
        InstrData::Convert(cv) => {
            let Value::Const(cid) = cv.x else {
                return None;
            };
            let val = prog.constants.get(cid).val.as_ref()?;
            (val.kind() == guff_constant::Kind::String)
                .then(|| guff_constant::string_len(val) as i32)
        }
        InstrData::Slice(sl) => {
            let Value::Instr(xid) = sl.x else {
                return None;
            };
            if !matches!(func.instrs.get(xid), InstrData::Alloc(_)) {
                return None;
            }
            let arr_len = extract_array_len(prog, value_type_of(prog, func, sl.x))? as i64;
            let low = sl
                .low
                .and_then(|l| extract_const_int(prog, func, SsaValue::new(l)))
                .unwrap_or(0);
            let mut high = sl
                .high
                .and_then(|h| extract_const_int(prog, func, SsaValue::new(h)))
                .unwrap_or(-1);
            if high == -1 {
                high = arr_len;
            }
            if low < 0 || high < low || high > arr_len {
                return None;
            }
            if let Some(m) = sl.max {
                if let Some(max_val) = extract_const_int(prog, func, SsaValue::new(m)) {
                    if max_val < high || max_val > arr_len {
                        return None;
                    }
                }
            }
            Some((high - low) as i32)
        }
        InstrData::MakeSlice(ms) => {
            let arr_v = ms.cap.or(ms.len)?;
            let arr_len = extract_const_int(prog, func, SsaValue::new(arr_v))?;
            let high = match (ms.cap, ms.len) {
                (Some(_), Some(l)) => extract_const_int(prog, func, SsaValue::new(l)).unwrap_or(-1),
                _ => -1,
            };
            let high = if high == -1 { arr_len } else { high };
            if high < 0 || high > arr_len {
                return None;
            }
            Some(high as i32)
        }
        _ => None,
    }
}

/// gosec `staticAppendGrowth`: `call` is `append(slice, …)` with a static
/// growth.
fn static_append_growth(prog: &Program, func: &Function, call: &CallCommon, slice: Value) -> Option<i32> {
    if call.args.first() != Some(&slice) {
        return None;
    }
    append_growth(prog, func, call, 0)
}

/// gosec `collectSliceLenGuards`: every `len(v)` guard over `v`.
fn collect_slice_len_guards(
    prog: &Program,
    fid: FuncId,
    func: &Function,
    v: Value,
    ifs: &mut HashMap<(FuncId, InstrId), InstrId>,
) {
    for &rid in referrers(func, v) {
        if matches!(func.instrs.get(rid), InstrData::Call(_)) {
            if let Some((if_id, binop_id)) = extract_slice_if_len_condition(prog, func, rid) {
                ifs.insert((fid, if_id), binop_id);
            }
        }
    }
}

/// gosec `lenConditionSlice`: the slice whose `len` is compared in `binop`.
fn len_condition_slice(prog: &Program, func: &Function, binop_id: InstrId) -> Option<Value> {
    let InstrData::BinOp(b) = func.instrs.get(binop_id) else {
        return None;
    };
    for operand in [b.x, b.y] {
        if matches!(operand, Value::Const(_)) {
            continue;
        }
        let (base, _) = decompose_index(prog, func, operand);
        let Value::Instr(cid) = base else {
            continue;
        };
        let InstrData::Call(c) = func.instrs.get(cid) else {
            continue;
        };
        if builtin_name(prog, c.call.value) != Some("len") || c.call.args.len() != 1 {
            continue;
        }
        return Some(c.call.args[0]);
    }
    None
}

/// gosec `minimumLenForBranch`: the minimum length a constant comparison on
/// `len(s)` proves in successor `succ` (0 = then, 1 = else).
fn minimum_len_for_branch(prog: &Program, func: &Function, binop_id: InstrId, succ: usize) -> Option<i32> {
    let InstrData::BinOp(b) = func.instrs.get(binop_id) else {
        return None;
    };
    if succ > 1 {
        return None;
    }
    let mut op = b.op;
    let (length_expr, mut threshold) =
        if let Some(v) = extract_const_int(prog, func, SsaValue::new(b.y)) {
            (b.x, v)
        } else if let Some(v) = extract_const_int(prog, func, SsaValue::new(b.x)) {
            op = reverse_comparison(op);
            (b.y, v)
        } else {
            return None;
        };
    let (base, offset) = decompose_index(prog, func, length_expr);
    let Value::Instr(cid) = base else {
        return None;
    };
    let InstrData::Call(c) = func.instrs.get(cid) else {
        return None;
    };
    if builtin_name(prog, c.call.value) != Some("len") || c.call.args.len() != 1 {
        return None;
    }
    threshold -= offset as i64;
    if succ == 1 {
        op = invert_comparison(op);
    }
    let min_len = match op {
        Token::GTR => threshold.checked_add(1)?,
        Token::GEQ => threshold,
        Token::EQL => {
            if threshold < 0 {
                return None;
            }
            threshold
        }
        // Only `!= 0` proves a positive lower bound.
        Token::NEQ => {
            if threshold != 0 {
                return None;
            }
            1
        }
        _ => return None,
    };
    let min_len = min_len.max(0);
    i32::try_from(min_len).ok()
}

fn reverse_comparison(op: Token) -> Token {
    match op {
        Token::LSS => Token::GTR,
        Token::LEQ => Token::GEQ,
        Token::GTR => Token::LSS,
        Token::GEQ => Token::LEQ,
        other => other,
    }
}

fn invert_comparison(op: Token) -> Token {
    match op {
        Token::LSS => Token::GEQ,
        Token::LEQ => Token::GTR,
        Token::GTR => Token::LEQ,
        Token::GEQ => Token::LSS,
        Token::EQL => Token::NEQ,
        Token::NEQ => Token::EQL,
        other => other,
    }
}

/// gosec `assertedLen`: the length an equality asserts, undoing a constant
/// offset on the `len` side (`len(s) - 1 == 1` asserts 2).
fn asserted_len(prog: &Program, func: &Function, binop_id: InstrId, value: i32) -> i32 {
    let InstrData::BinOp(b) = func.instrs.get(binop_id) else {
        return value;
    };
    for operand in [b.x, b.y] {
        if matches!(operand, Value::Const(_)) {
            continue;
        }
        let (_, offset) = decompose_index(prog, func, operand);
        if offset != 0 {
            return value - offset;
        }
    }
    value
}

/// gosec `sliceWithinAssertedLen`: every explicit bound is a constant within
/// `length`.
fn slice_within_asserted_len(prog: &Program, func: &Function, slice_id: InstrId, length: i32) -> bool {
    let InstrData::Slice(sl) = func.instrs.get(slice_id) else {
        return false;
    };
    let mut bounds = [0i32, length, length];
    for (i, v) in [sl.low, sl.high, sl.max].into_iter().enumerate() {
        let Some(v) = v else {
            continue;
        };
        let Some(b) = extract_const_int(prog, func, SsaValue::new(v)) else {
            return false;
        };
        if b < 0 || b > length as i64 {
            return false;
        }
        bounds[i] = b as i32;
    }
    is_three_index_slice_inside_bounds(bounds[0], bounds[1], bounds[2], length)
}

fn track_slice_bounds(
    prog: &Program,
    depth: u32,
    slice_cap: i32,
    node: Node,
    violations: &mut Vec<(FuncId, InstrId, bool)>,
    ifs: &mut HashMap<(FuncId, InstrId), InstrId>,
    visited: &mut Visited,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    if !visited.insert(CacheKey { node, slice_cap }) {
        return;
    }

    let fid = node.func();
    let func = prog.functions.get(fid);
    let val = node.value();

    for &ref_id in referrers(func, val) {
        match func.instrs.get(ref_id) {
            InstrData::Slice(_) => {
                check_all_slices_bounds(
                    prog,
                    depth + 1,
                    slice_cap,
                    fid,
                    ref_id,
                    violations,
                    ifs,
                    visited,
                );
                // Upstream recurses for `Alloc | Parameter | Slice` and omits
                // MakeSlice — but that omission is unreachable there, not a
                // decision: go/ssa lowers `make([]T, constN)` to
                // `Alloc *[N]T` + `Slice`, so upstream enters at the Alloc and
                // a re-slice's X is always the *previous Slice*. guff lowers
                // the same source to a single MakeSlice, so a re-slice's X is
                // the MakeSlice, and copying the switch literally stopped the
                // walk one step in: `s := make([]byte, 10); s = s[:2]; s[4]`
                // reported nothing. MakeSlice stands where upstream's
                // Alloc/Slice pair stands, so it recurses with them.
                match slice_x_kind(prog, func, ref_id) {
                    SliceXKind::Alloc
                    | SliceXKind::Param
                    | SliceXKind::Slice
                    | SliceXKind::MakeSlice => {
                        let (l, h, max_idx) = get_slice_bounds(prog, func, ref_id);
                        let new_cap = compute_slice_new_cap(l, h, max_idx, slice_cap);
                        track_slice_bounds(
                            prog,
                            depth + 1,
                            new_cap,
                            Node::Instr(fid, ref_id),
                            violations,
                            ifs,
                            visited,
                        );
                    }
                    SliceXKind::Other => {}
                }
            }
            InstrData::IndexAddr(ia) => {
                if let Some(idx) = extract_const_int(prog, func, SsaValue::new(ia.index)).map(|n| n as i32)
                {
                    if !is_slice_index_inside_bounds(slice_cap, idx) {
                        violations.push((fid, ref_id, false));
                    }
                }
                if let Some(idx) = extract_int_value_index_addr(prog, fid, ref_id, slice_cap) {
                    if !is_slice_index_inside_bounds(slice_cap, idx) {
                        violations.push((fid, ref_id, false));
                    }
                }
            }
            InstrData::Call(c) => {
                // v2.30.0: `append(slice, …)` with a static growth carries the
                // grown capacity on to the result.
                if let Some(added) = static_append_growth(prog, func, &c.call, val) {
                    track_slice_bounds(
                        prog,
                        depth + 1,
                        slice_cap + added,
                        Node::Instr(fid, ref_id),
                        violations,
                        ifs,
                        visited,
                    );
                    continue;
                }
                // Always try len→If collection (including when tracking a Param).
                if let Some((if_id, binop_id)) = extract_slice_if_len_condition(prog, func, ref_id) {
                    ifs.insert((fid, if_id), binop_id);
                    continue;
                }
                // Call→Param only when the tracked node is the slice *value*
                // itself. Upstream writes that as `arg.(*ssa.Slice)`, which in
                // go/ssa covers `make([]T, constN)` as well, because that is
                // lowered to `Alloc` + `Slice`. guff emits a single MakeSlice
                // for it, so MakeSlice stands in the same place and has to be
                // accepted here too — without it `f(make([]any, 2))` never
                // reached `f`'s body.
                //
                // A *parameter* is still excluded, and that is not an
                // oversight: upstream stops there as well, so a variadic tail
                // forwarded on with `pairs...` is silent in both tools.
                let Node::Instr(_, tracked_iid) = node else {
                    continue;
                };
                if !matches!(
                    func.instrs.get(tracked_iid),
                    InstrData::Slice(_) | InstrData::MakeSlice(_)
                ) {
                    continue;
                }
                let mut par_pos: Option<usize> = None;
                for (pos, &arg) in c.call.args.iter().enumerate() {
                    if arg == val {
                        par_pos = Some(pos);
                        break;
                    }
                }
                let Some(pos) = par_pos else {
                    continue;
                };
                let Some(callee) = resolve_static_func(&c.call) else {
                    continue;
                };
                let callee_fn = prog.functions.get(callee);
                let params: Vec<_> = callee_fn.params.iter().map(|(pid, _)| pid).collect();
                if let Some(&pid) = params.get(pos) {
                    track_slice_bounds(
                        prog,
                        depth + 1,
                        slice_cap,
                        Node::Param(callee, pid),
                        violations,
                        ifs,
                        visited,
                    );
                }
            }
            _ => {}
        }
    }
}

fn check_all_slices_bounds(
    prog: &Program,
    depth: u32,
    slice_cap: i32,
    fid: FuncId,
    slice_id: InstrId,
    violations: &mut Vec<(FuncId, InstrId, bool)>,
    ifs: &mut HashMap<(FuncId, InstrId), InstrId>,
    visited: &mut Visited,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    let func = prog.functions.get(fid);
    let (low, high, max_idx) = get_slice_bounds(prog, func, slice_id);
    if max_idx > 0 {
        if !is_three_index_slice_inside_bounds(low, high, max_idx, slice_cap) {
            violations.push((fid, slice_id, true));
        }
    } else if !is_slice_inside_bounds(slice_cap, low, high) {
        violations.push((fid, slice_id, true));
    }
    match slice_x_kind(prog, func, slice_id) {
        SliceXKind::Alloc | SliceXKind::Param | SliceXKind::Slice => {
            let new_cap = compute_slice_new_cap(low, high, max_idx, slice_cap);
            track_slice_bounds(
                prog,
                depth + 1,
                new_cap,
                Node::Instr(fid, slice_id),
                violations,
                ifs,
                visited,
            );
        }
        SliceXKind::MakeSlice | SliceXKind::Other => {}
    }
}

/// gosec `extractSliceIfLenCondition`: Call is builtin `len`, walk referrers
/// for a BinOp whose referrer is an If.
fn extract_slice_if_len_condition(
    prog: &Program,
    func: &Function,
    call_id: InstrId,
) -> Option<(InstrId, InstrId)> {
    let InstrData::Call(c) = func.instrs.get(call_id) else {
        return None;
    };
    let Value::Builtin(bid) = c.call.value else {
        return None;
    };
    if prog.builtins.get(bid).name != "len" {
        return None;
    }

    // Upstream returns the *first* `if` it reaches, and only that one is
    // recorded — so which comparison against `len(s)` is found decides whether
    // the whole family of issues in the branch is deleted. go/ssa's referrer
    // list is in the order the referrers were built, which follows the source;
    // guff's is not, and on
    //
    //     for i := 0; i < p; i += 2 {
    //         if i+1 < p { _ = pairs[i+1] }
    //     }
    //
    // it offered `i+1 < p` first. That comparison has `lenOffset == -1`, which
    // makes the deletion rule `lenOffset+idxOffset-1 < 0` fire and the finding
    // disappear; upstream sees `i < p` (`lenOffset == 0`), keeps the finding,
    // and reports it. So the referrers are put back into build order here.
    let mut refs: Vec<InstrId> = in_build_order(func, referrers(func, Value::Instr(call_id)));
    let mut depth = 0u32;
    while !refs.is_empty() && depth < MAX_DEPTH {
        let mut newrefs = Vec::new();
        for rid in refs {
            if matches!(func.instrs.get(rid), InstrData::BinOp(_)) {
                for &r2 in in_build_order(func, referrers(func, Value::Instr(rid))).iter() {
                    if matches!(func.instrs.get(r2), InstrData::If(_)) {
                        return Some((r2, rid));
                    }
                    newrefs.push(r2);
                }
            }
        }
        refs = in_build_order(func, &newrefs);
        depth += 1;
    }
    None
}

/// `ids`, reordered the way go/ssa lists a value's referrers: in the order the
/// builder created them, which — because the builder walks the AST — is source
/// order.
///
/// guff's block arena is *not* that order: it holds a `for` statement's body
/// before its condition, so `referrers(p)` on
///
/// ```text
/// for i := 0; i < p; i += 2 { if i+1 < p { ... } }
/// ```
///
/// offers `i+1 < p` before `i < p`. Sorting on position puts them back.
/// Instructions with no position sort last rather than first, so a synthetic
/// instruction never displaces a real comparison.
fn in_build_order(func: &Function, ids: &[InstrId]) -> Vec<InstrId> {
    if ids.len() < 2 {
        return ids.to_vec();
    }
    let mut out = ids.to_vec();
    out.sort_by_key(|&iid| {
        let p = func.pos(iid).0;
        if p == 0 {
            u32::MAX
        } else {
            p as u32
        }
    });
    out
}

/// Post-pass: delete issues in if successor blocks (gosec `runSliceBounds` ~255–347).
fn suppress_via_ifs(
    prog: &Program,
    ifs: &HashMap<(FuncId, InstrId), InstrId>,
    reports: &mut FxHashMap<(FuncId, InstrId), &'static str>,
) {
    // Only ever removes reports.
    if reports.is_empty() {
        return;
    }
    for (&(fid, if_id), &binop_id) in ifs {
        let func = prog.functions.get(fid);
        let Some(if_block) = instr_block(func, if_id) else {
            continue;
        };
        let succs = func.blocks.get(if_block).succs.clone();

        let mut bound;
        let mut value = 0i32;
        let mut loop_var: Option<Value> = None;
        let mut len_offset = 0i32;
        let mut is_len_bound = false;

        if let Some((b, v)) = extract_bin_op_bound(prog, func, binop_id) {
            bound = b;
            value = v;
        } else if let Some((lv, off)) = extract_len_bound(prog, func, binop_id) {
            loop_var = Some(lv);
            len_offset = off;
            is_len_bound = true;
            bound = BoundKind::UpperBounded;
        } else {
            continue;
        }

        let asserted = asserted_len(prog, func, binop_id, value);
        for (i, &succ) in succs.iter().enumerate() {
            if i == 1 {
                bound = inv_bound(bound);
            }

            // v2.30.0: an inequality guard deletes only the issues on the
            // guarded slice itself, in the region this successor dominates,
            // and only when the proven minimum length covers the access.
            // (Upstream ranges over every issue of the run; `Dominates`
            // compares per-function numbering, and the slice-identity test
            // can only hold inside the guard's own function, so only that
            // function's issues are looked at here.)
            if matches!(bound, BoundKind::UpperUnbounded | BoundKind::Unbounded) {
                let guarded = len_condition_slice(prog, func, binop_id);
                let min_len = minimum_len_for_branch(prog, func, binop_id, i);
                if let (Some(guarded), Some(min_len)) = (guarded, min_len) {
                    let succ_block = func.blocks.get(succ);
                    let candidates: Vec<InstrId> = reports
                        .keys()
                        .filter(|(f, _)| *f == fid)
                        .map(|&(_, iid)| iid)
                        .collect();
                    for iid in candidates {
                        let Some(ib) = instr_block(func, iid) else {
                            continue;
                        };
                        if !succ_block.dominates(func.blocks.get(ib)) {
                            continue;
                        }
                        let delete = match func.instrs.get(iid) {
                            InstrData::Slice(sl) => {
                                sl.x == guarded
                                    && slice_within_asserted_len(prog, func, iid, min_len)
                            }
                            InstrData::IndexAddr(ia) => {
                                ia.x == guarded
                                    && extract_const_int(prog, func, SsaValue::new(ia.index))
                                        .is_some_and(|n| is_slice_index_inside_bounds(min_len, n as i32))
                            }
                            _ => false,
                        };
                        if delete {
                            reports.remove(&(fid, iid));
                        }
                    }
                }
            }

            process_suppress_block(
                prog,
                fid,
                succ,
                0,
                bound,
                value,
                loop_var,
                len_offset,
                is_len_bound,
                i == 0,
                asserted,
                reports,
            );
        }
    }
}

fn process_suppress_block(
    prog: &Program,
    fid: FuncId,
    block: BlockId,
    depth: u32,
    bound: BoundKind,
    value: i32,
    loop_var: Option<Value>,
    len_offset: i32,
    is_len_bound: bool,
    is_then: bool,
    asserted: i32,
    reports: &mut FxHashMap<(FuncId, InstrId), &'static str>,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    let func = prog.functions.get(fid);
    for &iid in &func.blocks.get(block).instrs {
        if reports.contains_key(&(fid, iid)) {
            match bound {
                BoundKind::LowerUnbounded => {}
                // v2.30.0: handled in `suppress_via_ifs` with dominance,
                // slice identity and a proven minimum length.
                BoundKind::UpperUnbounded | BoundKind::Unbounded => {}
                BoundKind::UpperBounded => match func.instrs.get(iid) {
                    InstrData::Slice(_) => {
                        if !is_len_bound {
                            let (_, _, m) = get_slice_bounds(prog, func, iid);
                            if is_slice_inside_bounds(value, m, value) {
                                reports.remove(&(fid, iid));
                            }
                        }
                    }
                    InstrData::IndexAddr(ia) => {
                        if is_len_bound {
                            if let Some(lv) = loop_var {
                                if let Some(idx_offset) = extract_index_offset(prog, func, ia.index, lv)
                                {
                                    if len_offset + idx_offset - 1 < 0 {
                                        reports.remove(&(fid, iid));
                                    }
                                }
                            }
                        } else if let Some(index_value) =
                            extract_const_int(prog, func, SsaValue::new(ia.index)).map(|n| n as i32)
                        {
                            if is_slice_index_inside_bounds(value, index_value) {
                                reports.remove(&(fid, iid));
                            }
                        }
                    }
                    _ => {}
                },
                // v2.30.0: an equality establishes a length in the then
                // successor only (`inv_bound` maps Bounded to itself, so the
                // else successor is walked with the same bound).
                BoundKind::Bounded => match func.instrs.get(iid) {
                    InstrData::Slice(_) => {
                        if is_then && slice_within_asserted_len(prog, func, iid, asserted) {
                            reports.remove(&(fid, iid));
                        }
                    }
                    InstrData::IndexAddr(ia) => {
                        if let Some(index_value) =
                            extract_const_int(prog, func, SsaValue::new(ia.index)).map(|n| n as i32)
                        {
                            if is_then && is_slice_index_inside_bounds(asserted, index_value) {
                                reports.remove(&(fid, iid));
                            }
                        }
                    }
                    _ => {}
                },
            }
        } else if matches!(func.instrs.get(iid), InstrData::If(_)) {
            if let Some(nested_block) = instr_block(func, iid) {
                let nested_succs = func.blocks.get(nested_block).succs.clone();
                for &nb in &nested_succs {
                    process_suppress_block(
                        prog,
                        fid,
                        nb,
                        depth + 1,
                        bound,
                        value,
                        loop_var,
                        len_offset,
                        is_len_bound,
                        is_then,
                        asserted,
                        reports,
                    );
                }
            }
        }
    }
}

fn instr_block(func: &Function, iid: InstrId) -> Option<BlockId> {
    for (bid, block) in func.live_blocks() {
        if block.instrs.contains(&iid) {
            return Some(bid);
        }
    }
    None
}

fn inv_bound(bound: BoundKind) -> BoundKind {
    match bound {
        BoundKind::LowerUnbounded => BoundKind::UpperUnbounded,
        BoundKind::UpperUnbounded => BoundKind::LowerUnbounded,
        BoundKind::UpperBounded => BoundKind::Unbounded,
        BoundKind::Unbounded => BoundKind::UpperBounded,
        BoundKind::Bounded => BoundKind::Bounded,
    }
}

/// gosec `extractIndexOffset`: index is `loopVar` or `loopVar ± C`.
fn extract_index_offset(
    prog: &Program,
    func: &Function,
    index_val: Value,
    loop_var: Value,
) -> Option<i32> {
    if index_val == loop_var {
        return Some(0);
    }
    let Value::Instr(iid) = index_val else {
        return None;
    };
    let InstrData::BinOp(bin) = func.instrs.get(iid) else {
        return None;
    };
    match bin.op {
        Token::ADD => {
            if bin.x == loop_var {
                return extract_const_int(prog, func, SsaValue::new(bin.y)).map(|n| n as i32);
            }
            if bin.y == loop_var {
                return extract_const_int(prog, func, SsaValue::new(bin.x)).map(|n| n as i32);
            }
        }
        Token::SUB => {
            if bin.x == loop_var {
                return extract_const_int(prog, func, SsaValue::new(bin.y)).map(|n| -(n as i32));
            }
        }
        _ => {}
    }
    None
}

/// The capacity go/ssa's variadic packing would have given the callee's
/// `args ...T` parameter at this call site — the number of arguments past the
/// last declared parameter — together with the callee and that parameter.
///
/// go/ssa turns `f(a, b)` into `Alloc *[2]any` + `Slice` + `f(t)`, and every
/// bound upstream's G602 knows about `f`'s `args` comes from that array's
/// type. guff passes the tail through individually, so this reads the same
/// number off the call.
///
/// `None` is the answer for the shapes that have no such array upstream
/// either, each one measured against golangci-lint rather than reasoned about:
///
/// - a spread call, `f(xs...)`: the length is whatever `xs` holds, and go/ssa
///   forwards the slice instead of building one;
/// - a call through a function *value* or an interface method: upstream needs
///   `Call.Value.(*ssa.Function)` to find the parameter at all;
/// - a non-variadic callee;
/// - an **empty tail**, `f()`: go/ssa passes the `nil` slice constant, not an
///   `Alloc`, so upstream is silent even though the capacity would be 0 and
///   every index into it out of range.
fn variadic_call_cap(prog: &Program, common: &CallCommon) -> Option<(FuncId, ParamId, i32)> {
    if common.ellipsis || common.method.is_some() {
        return None;
    }
    let callee = resolve_static_func(common)?;
    let f = prog.functions.get(callee);
    if !signature_variadic(&prog.type_arena, f.signature?) {
        return None;
    }
    // A method's receiver occupies both `params[0]` and `args[0]`, so counting
    // from the end is right for functions and methods alike.
    let last = f.params.iter().map(|(pid, _)| pid).last()?;
    let n_fixed = f.params.len() - 1;
    if common.args.len() <= n_fixed {
        return None;
    }
    Some((callee, last, (common.args.len() - n_fixed) as i32))
}

fn resolve_static_func(common: &CallCommon) -> Option<FuncId> {
    if let Some(fid) = static_callee(common) {
        return Some(fid);
    }
    match common.value {
        Value::Function(fid) => Some(fid),
        _ => None,
    }
}

enum SliceXKind {
    Alloc,
    Param,
    Slice,
    MakeSlice,
    Other,
}

fn slice_x_kind(prog: &Program, func: &Function, slice_id: InstrId) -> SliceXKind {
    let InstrData::Slice(s) = func.instrs.get(slice_id) else {
        return SliceXKind::Other;
    };
    match s.x {
        Value::Param(_) => SliceXKind::Param,
        Value::Instr(xid) => match func.instrs.get(xid) {
            InstrData::Alloc(_) => SliceXKind::Alloc,
            InstrData::Slice(_) => SliceXKind::Slice,
            InstrData::MakeSlice(_) => SliceXKind::MakeSlice,
            _ => SliceXKind::Other,
        },
        _ => {
            let _ = prog;
            SliceXKind::Other
        }
    }
}

fn extract_array_len(prog: &Program, typ: TypeId) -> Option<i32> {
    let mut t = typ.underlying(&prog.type_arena);
    if let TypeData::Pointer(p) = prog.type_arena.get(t) {
        t = p.elem().underlying(&prog.type_arena);
    }
    match prog.type_arena.get(t) {
        TypeData::Array(a) if a.len() >= 0 => Some(a.len() as i32),
        _ => None,
    }
}

fn get_slice_bounds(prog: &Program, func: &Function, slice_id: InstrId) -> (i32, i32, i32) {
    let InstrData::Slice(s) = func.instrs.get(slice_id) else {
        return (0, 0, 0);
    };
    let low = s
        .low
        .and_then(|v| extract_const_int(prog, func, SsaValue::new(v)))
        .unwrap_or(0) as i32;
    let high = s
        .high
        .and_then(|v| extract_const_int(prog, func, SsaValue::new(v)))
        .unwrap_or(0) as i32;
    let max_idx = s
        .max
        .and_then(|v| extract_const_int(prog, func, SsaValue::new(v)))
        .unwrap_or(0) as i32;
    (low, high, max_idx)
}

fn compute_slice_new_cap(l: i32, h: i32, max_idx: i32, old_cap: i32) -> i32 {
    if max_idx > 0 {
        return max_idx - l;
    }
    if l == 0 && h == 0 {
        return old_cap;
    }
    if l > 0 && h == 0 {
        return old_cap - l;
    }
    if l == 0 && h > 0 {
        return h;
    }
    h - l
}

/// The parent's lower bound is always 0 (v2.30.0 dropped the parameter).
fn is_slice_inside_bounds(h: i32, cl: i32, ch: i32) -> bool {
    (0 <= cl && h >= ch) && (0 <= ch && h >= cl)
}

fn is_three_index_slice_inside_bounds(l: i32, h: i32, max_idx: i32, old_cap: i32) -> bool {
    l >= 0 && h >= l && max_idx >= h && max_idx <= old_cap
}

fn is_slice_index_inside_bounds(h: i32, index: i32) -> bool {
    0 <= index && index < h
}

fn decompose_index(prog: &Program, func: &Function, v: Value) -> (Value, i32) {
    let Value::Instr(iid) = v else {
        return (v, 0);
    };
    match func.instrs.get(iid) {
        InstrData::BinOp(b) if b.op == Token::ADD => {
            if let Some(n) = extract_const_int(prog, func, SsaValue::new(b.y)) {
                let (base, off) = decompose_index(prog, func, b.x);
                return (base, off + n as i32);
            }
            if let Some(n) = extract_const_int(prog, func, SsaValue::new(b.x)) {
                let (base, off) = decompose_index(prog, func, b.y);
                return (base, off + n as i32);
            }
        }
        InstrData::BinOp(b) if b.op == Token::SUB => {
            if let Some(n) = extract_const_int(prog, func, SsaValue::new(b.y)) {
                let (base, off) = decompose_index(prog, func, b.x);
                return (base, off - n as i32);
            }
        }
        _ => {}
    }
    (v, 0)
}

fn extract_bin_op_bound(prog: &Program, func: &Function, iid: InstrId) -> Option<(BoundKind, i32)> {
    let InstrData::BinOp(b) = func.instrs.get(iid) else {
        return None;
    };
    if let Some(n) = extract_const_int(prog, func, SsaValue::new(b.x)).map(|v| v as i32) {
        return match b.op {
            Token::LSS | Token::LEQ => Some((BoundKind::UpperUnbounded, n)),
            Token::GTR | Token::GEQ => Some((BoundKind::LowerUnbounded, n)),
            Token::EQL => Some((BoundKind::Bounded, n)),
            Token::NEQ => Some((BoundKind::Unbounded, n)),
            _ => None,
        };
    }
    if let Some(n) = extract_const_int(prog, func, SsaValue::new(b.y)).map(|v| v as i32) {
        return match b.op {
            Token::LSS | Token::LEQ => Some((BoundKind::LowerUnbounded, n)),
            Token::GTR | Token::GEQ => Some((BoundKind::UpperUnbounded, n)),
            Token::EQL => Some((BoundKind::Bounded, n)),
            Token::NEQ => Some((BoundKind::Unbounded, n)),
            _ => None,
        };
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BoundKind {
    LowerUnbounded,
    UpperUnbounded,
    Unbounded,
    UpperBounded,
    Bounded,
}

/// `i < len…` style bound (gosec `extractLenBound`); only LSS.
fn extract_len_bound(prog: &Program, func: &Function, iid: InstrId) -> Option<(Value, i32)> {
    let InstrData::BinOp(b) = func.instrs.get(iid) else {
        return None;
    };
    if b.op != Token::LSS {
        return None;
    }
    if extract_const_int(prog, func, SsaValue::new(b.y)).is_some() {
        return None; // RHS constant → not a len bound
    }

    let loop_var = b.x;

    // RHS: len +/- const
    if let Value::Instr(yid) = b.y {
        if let InstrData::BinOp(rhs) = func.instrs.get(yid) {
            if matches!(rhs.op, Token::ADD | Token::SUB) {
                let mut const_val: Option<i32> = None;
                if let Some(n) = extract_const_int(prog, func, SsaValue::new(rhs.y)) {
                    const_val = Some(n as i32);
                } else if let Some(n) = extract_const_int(prog, func, SsaValue::new(rhs.x)) {
                    const_val = Some(n as i32);
                }
                if let Some(cv) = const_val {
                    match rhs.op {
                        Token::ADD => return Some((loop_var, cv)),
                        Token::SUB => {
                            if extract_const_int(prog, func, SsaValue::new(rhs.x)).is_some() {
                                // k - len → skip
                            } else {
                                return Some((loop_var, -cv));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    // LHS: (loopVar +/- const) < len
    if let Value::Instr(xid) = b.x {
        if let InstrData::BinOp(lhs) = func.instrs.get(xid) {
            if matches!(lhs.op, Token::ADD | Token::SUB) {
                let (const_val, var_val) = if let Some(n) = extract_const_int(prog, func, SsaValue::new(lhs.y))
                {
                    (Some(n as i32), Some(lhs.x))
                } else if let Some(n) = extract_const_int(prog, func, SsaValue::new(lhs.x)) {
                    (Some(n as i32), Some(lhs.y))
                } else {
                    (None, None)
                };
                if let (Some(cv), Some(vv)) = (const_val, var_val) {
                    let off = match lhs.op {
                        Token::ADD => -cv,
                        Token::SUB => cv,
                        _ => 0,
                    };
                    return Some((vv, off));
                }
            }
        }
    }

    Some((loop_var, 0))
}

fn extract_int_value_index_addr(
    prog: &Program,
    fid: FuncId,
    index_addr_id: InstrId,
    slice_cap: i32,
) -> Option<i32> {
    let func = prog.functions.get(fid);
    let InstrData::IndexAddr(ia) = func.instrs.get(index_addr_id) else {
        return None;
    };
    let (base, offset) = decompose_index(prog, func, ia.index);

    if let Some(val) = extract_const_int(prog, func, SsaValue::new(base)).map(|n| n as i32) {
        let final_idx = val + offset;
        if !is_slice_index_inside_bounds(slice_cap, final_idx) {
            return Some(final_idx);
        }
        return None;
    }

    if let Some(found) = phi_loop_bound(prog, func, index_addr_id, base, offset, slice_cap) {
        return Some(found);
    }
    queue_search(prog, func, base, offset, slice_cap)
}

/// gosec `extractIntValueIndexAddr` case 2: the index is a loop counter φ.
/// `None` falls through to [`queue_search`], as upstream does.
fn phi_loop_bound(
    prog: &Program,
    func: &Function,
    index_addr_id: InstrId,
    base: Value,
    offset: i32,
    slice_cap: i32,
) -> Option<i32> {
    let Value::Instr(phi_id) = base else {
        return None;
    };
    let InstrData::Phi(phi) = func.instrs.get(phi_id) else {
        return None;
    };

    let mut start = 0i32;
    let mut has_start = false;
    let mut next: Option<Value> = None;
    for edge in &phi.edges {
        let Some(e) = edge else {
            continue;
        };
        let (e_base, e_off) = decompose_index(prog, func, *e);
        if let Some(val) = extract_const_int(prog, func, SsaValue::new(e_base)).map(|n| n as i32) {
            start = val + e_off;
            has_start = true;
            if !is_slice_index_inside_bounds(slice_cap, start + offset) {
                return Some(start + offset);
            }
        } else {
            next = Some(*e);
        }
    }

    let (true, Some(next)) = (has_start, next) else {
        return None;
    };
    let (n_base, n_offset) = decompose_index(prog, func, next);

    let mut search = vec![Value::Instr(phi_id), n_base];
    if n_base != next {
        search.push(next);
    }

    for v in search {
        for &rid in referrers(func, v) {
            let InstrData::BinOp(bin) = func.instrs.get(rid) else {
                continue;
            };
            if let Some((bound, limit)) = extract_bin_op_bound(prog, func, rid) {
                let incr = if bin.op == Token::LSS { -1 } else { 0 };
                let max_v = limit + incr;
                let mut bound_adjust = 0;
                if (v == next && base != next && can_normalize_to_base(func, rid, index_addr_id))
                    || (v == n_base && n_base != Value::Instr(phi_id) && base != n_base)
                {
                    bound_adjust = -n_offset;
                }
                if matches!(bound, BoundKind::LowerUnbounded | BoundKind::UpperBounded) {
                    let final_max = max_v + bound_adjust;
                    if !is_slice_index_inside_bounds(slice_cap, final_max + offset) {
                        return Some(final_max + offset);
                    }
                }
            } else if let Some((_loop_var, off)) = extract_len_bound(prog, func, rid) {
                // Limit is the tracked sliceCap (gosec FP path for i < len(other)).
                let limit = slice_cap;
                let max_v = limit + off - 1; // LSS
                let mut bound_adjust = 0;
                if (v == next && base != next && can_normalize_to_base(func, rid, index_addr_id))
                    || (v == n_base && n_base != Value::Instr(phi_id) && base != n_base)
                {
                    bound_adjust = -n_offset;
                }
                let final_max = max_v + bound_adjust;
                if !is_slice_index_inside_bounds(slice_cap, final_max + offset) {
                    return Some(final_max + offset);
                }
            }
        }
    }

    None
}

/// gosec `canNormalizeToBase`: the comparison `bin` runs before the index —
/// in another block, or earlier in the same one.
fn can_normalize_to_base(func: &Function, bin: InstrId, index_addr: InstrId) -> bool {
    let (Some(bb), Some(ib)) = (instr_block(func, bin), instr_block(func, index_addr)) else {
        return false;
    };
    if bb != ib {
        return true;
    }
    let instrs = &func.blocks.get(bb).instrs;
    let bp = instrs.iter().position(|&i| i == bin);
    let ip = instrs.iter().position(|&i| i == index_addr);
    matches!((bp, ip), (Some(b), Some(i)) if b < i)
}

/// gosec `extractIntValueIndexAddr`'s fallback "queue search": a breadth-first
/// walk from the index's base over `+ C` / `- C` referrers, returning the
/// first constant comparison on a non-φ value whose bound (adjusted by the
/// walked offset, and by -1 for `<`) lies outside the capacity. The value
/// returned is `bound + offset` *without* the `<` adjustment, exactly as
/// upstream does; the caller checks it against the capacity again.
///
/// guff had stopped at the φ case. While v2.29.0's guards deleted every issue
/// under a `len(s) > N` unconditionally that was invisible; v2.30.0 keeps the
/// issue unless the guard proves the index, and gin's
/// `if length := len(a); length > 0 { return a[length-1] }` (reached from
/// `errorMsgs{}.Last()` in a test) is found only here.
fn queue_search(prog: &Program, func: &Function, base: Value, offset: i32, slice_cap: i32) -> Option<i32> {
    let mut queue: Vec<(Value, i32)> = vec![(base, offset)];
    let mut visited: HashSet<Value> = HashSet::new();
    let mut head = 0usize;
    let mut depth = 0u32;
    while head < queue.len() && depth < MAX_DEPTH {
        let level = queue.len() - head;
        for _ in 0..level {
            let (val, item_off) = queue[head];
            head += 1;
            if !visited.insert(val) {
                continue;
            }
            let is_phi = matches!(val, Value::Instr(i) if matches!(func.instrs.get(i), InstrData::Phi(_)));
            for rid in in_build_order(func, referrers(func, val)) {
                let InstrData::BinOp(bin) = func.instrs.get(rid) else {
                    continue;
                };
                match bin.op {
                    Token::ADD => {
                        if let Some(n) = extract_const_int(prog, func, SsaValue::new(bin.y)) {
                            queue.push((Value::Instr(rid), item_off - n as i32));
                        }
                    }
                    Token::SUB => {
                        if let Some(n) = extract_const_int(prog, func, SsaValue::new(bin.y)) {
                            queue.push((Value::Instr(rid), item_off + n as i32));
                        }
                    }
                    Token::LSS | Token::LEQ | Token::GTR | Token::GEQ => {
                        if is_phi {
                            continue;
                        }
                        let Some((_, index)) = extract_bin_op_bound(prog, func, rid) else {
                            continue;
                        };
                        let incr = if bin.op == Token::LSS { -1 } else { 0 };
                        if !is_slice_index_inside_bounds(slice_cap, index + incr + item_off) {
                            return Some(index + item_off);
                        }
                    }
                    _ => {}
                }
            }
        }
        depth += 1;
    }
    None
}
