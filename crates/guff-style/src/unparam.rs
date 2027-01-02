//! Port of [`mvdan.cc/unparam`](https://github.com/mvdan/unparam)
//! (golangci-lint wrapper in `pkg/golinters/unparam`).
//!
//! Reports unused function parameters. This is an AST-based approximation:
//! a parameter is unused when its name does not appear as an identifier in the
//! function body (excluding `_ = param` intentional keeps).
//!
//! Functions whose signature cannot be changed are skipped (AST approx of
//! upstream SSA `signRequiredBy`):
//! - package-level funcs referenced as values (not only called)
//! - methods used as values (assigned / passed / returned, not only called)
//! - func literals that are not immediately invoked (IIFE / `go`/`defer`)
//! - methods whose name and parameter/result types match a method declared by
//!   an interface in this package ([`collect_interface_methods`])
//!
//! Statements upstream's IR never reaches are not read at all: `buildssa` hands
//! go/ssa the `ctrlflow` no-return predicate, so a static call to a function
//! that cannot return is followed by a `Panic` and the rest of the block is
//! dropped before any linter sees it. guff's SSA still builds those
//! instructions, so this pass asks
//! [`guff_analysis::passes::facts::ctrlflow::DeadCode`] instead — for parameter
//! uses, for call sites, and for `return`s.
//!
//! Upstream also checks unused / constant results and uses SSA for interface
//! satisfaction, forwarded calls, and call-graph precision.
//!
//! DEFERRED: full SSA (`buildir`), unused/constant results, generated-file
//! skips, recursive-only uses.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff::ast::{Decl, Expr, FuncDecl, FuncLit, Stmt};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::passes::facts::ctrlflow::{self, CtrlFlowResult, DeadCode};
use guff_analysis::code;
use guff_analysis::passes::{buildir, inspect};
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use crate::options::UnparamOptions;

fn is_blank_param(name: &str) -> bool {
    name.is_empty() || name.starts_with('_')
}

/// The receiver type as go/ssa's `relMethod` prints it, relative to the
/// package: a generic receiver keeps its type parameters, `(Tuple[T1, T2]).m`.
fn recv_type_string(expr: &Expr) -> String {
    match expr {
        Expr::Ident(id) => id.name.clone(),
        Expr::StarExpr(s) => format!("*{}", recv_type_string(&s.x)),
        Expr::ParenExpr(p) => recv_type_string(&p.x),
        Expr::IndexExpr(ix) => {
            format!("{}[{}]", recv_type_string(&ix.x), recv_type_string(&ix.index))
        }
        Expr::IndexListExpr(ix) => format!(
            "{}[{}]",
            recv_type_string(&ix.x),
            ix.indices.iter().map(recv_type_string).collect::<Vec<_>>().join(", ")
        ),
        _ => "?".to_string(),
    }
}

/// The receiver's type name with any `*` stripped — the key
/// [`collect_types_implementing`] uses. (Go: `findNamed(recv.Type()).Obj().Name()`.)
fn recv_base_type_name(recv: &guff::ast::FieldList) -> Option<String> {
    let ty = recv.list.first()?.ty.as_ref()?;
    let name = recv_type_string(ty);
    let name = name.strip_prefix('*').unwrap_or(&name);
    // A generic receiver renders as `T[P]`; upstream keys on the origin's name.
    let name = name.split('[').next().unwrap_or(name);
    (name != "?" && !name.is_empty()).then(|| name.to_string())
}

fn func_display_name(fd: &FuncDecl) -> String {
    if let Some(recv) = &fd.recv {
        if let Some(field) = recv.list.first() {
            if let Some(ty) = &field.ty {
                return format!("({}).{}", recv_type_string(ty), fd.name.name);
            }
        }
    }
    fd.name.name.clone()
}

/// Upstream's IR never reaches the statements after a call that cannot return:
/// `buildssa` gives `go/ssa` the `ctrlflow` no-return predicate, `emitCall`
/// emits a `Panic` behind such a call, and `deleteUnreachableBlocks` takes the
/// rest of the block away. guff's SSA still builds those instructions
/// (`guff_ssa::emit::emit_call`'s DEFERRED note), so unparam asks here instead
/// — for identifier uses, for call sites, and for `return`s.
///
/// `None` where the pass has no type information (no `ctrlflow` answers), in
/// which case nothing is dead and the checks behave as they did before.
struct DeadView<'a> {
    code: &'a DeadCode,
    flow: &'a CtrlFlowResult,
    info: &'a guff_types::Info,
}

impl DeadView<'_> {
    fn is_dead(&self, pos: guff::Pos) -> bool {
        self.code.contains(pos)
    }

    /// Whether a call written as a statement is the one `go/cfg` cuts after.
    fn never_returns(&self, call: &guff::ast::CallExpr) -> bool {
        self.flow.call_never_returns(self.info, call)
    }
}

/// `pos` is inside code no live block covers.
fn dead_pos(dead: Option<&DeadView<'_>>, pos: guff::Pos) -> bool {
    dead.is_some_and(|d| d.is_dead(pos))
}

/// AST stand-in for upstream's `dummyImpl`, used **only when there is no IR**
/// (no `buildir` result for the package). With IR, [`dummy_impl`] is the
/// answer and this must not be consulted as well: it is the looser of the two,
/// and two gates in series means the looser one decides.
///
/// A function whose entry block "almost immediately panics, throws or returns
/// constants only".
///
/// Upstream walks the SSA entry block and stops at the first `Return`/`Panic`,
/// so `func f(p *T) error { return nil }` is a stub and its parameters are
/// never reported — consul's `validateURLRewrite` / `validateHeaderFilter`.
/// Anything that would appear as a `BinOp` operand (`return used + 1`) or as a
/// non-harmless `Call` instruction (`n := compute(s)`) disqualifies it, which is
/// why `example - unused is unused` is still reported.
fn is_stub_body(body: &guff::ast::BlockStmt, dead: Option<&DeadView<'_>>) -> bool {
    if body.list.is_empty() {
        return true;
    }
    for stmt in &body.list {
        match stmt {
            Stmt::ReturnStmt(ret) => {
                return ret.results.iter().all(harmless_expr);
            }
            Stmt::ExprStmt(e) => {
                if matches!(&e.x, Expr::CallExpr(call) if is_panic_call(call)) {
                    return true;
                }
                if !harmless_expr(&e.x) {
                    return false;
                }
                // A harmless call that cannot return — `log.Fatal("…")` — is
                // followed in upstream's IR by the `Panic` `emitCall` inserts,
                // and `dummyImpl` stops there and says "stub". Without this,
                // `func f(p bool) { log.Fatal("x"); if p {…} }` reads as a real
                // body whose only use of `p` is in dead code, and every such
                // parameter is reported where upstream reports none.
                if let Expr::CallExpr(call) = &e.x {
                    if dead.is_some_and(|d| d.never_returns(call)) {
                        return true;
                    }
                }
            }
            Stmt::AssignStmt(asgn) => {
                if !asgn.rhs.iter().all(harmless_expr) {
                    return false;
                }
            }
            Stmt::DeclStmt(_) | Stmt::EmptyStmt(_) => {}
            // Any control flow ends the entry block without reaching a
            // terminator we accept.
            _ => return false,
        }
    }
    // Falling off the end of a body with no results is an implicit `return`.
    true
}

fn is_panic_call(call: &guff::ast::CallExpr) -> bool {
    matches!(&*call.fun, Expr::Ident(id) if id.name == "panic")
}

/// `rxHarmlessCall`: `(?i)\b(log(ger)?|errors)\b|\bf?print|errorf?$`.
fn is_harmless_call_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let word_at = |hay: &str, needle: &str| -> bool {
        hay.match_indices(needle).any(|(i, _)| {
            let before_ok = i == 0 || !is_word_byte(hay.as_bytes()[i - 1]);
            let j = i + needle.len();
            let after_ok = j == hay.len() || !is_word_byte(hay.as_bytes()[j]);
            before_ok && after_ok
        })
    };
    if word_at(&lower, "log") || word_at(&lower, "logger") || word_at(&lower, "errors") {
        return true;
    }
    // `\bf?print`
    if lower.match_indices("print").any(|(i, _)| {
        let start = if i > 0 && lower.as_bytes()[i - 1] == b'f' {
            i - 1
        } else {
            i
        };
        start == 0 || !is_word_byte(lower.as_bytes()[start - 1])
    }) {
        return true;
    }
    lower.ends_with("error") || lower.ends_with("errorf")
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn callee_name(call: &guff::ast::CallExpr) -> String {
    fn name(e: &Expr) -> String {
        match e {
            Expr::Ident(id) => id.name.clone(),
            Expr::SelectorExpr(s) => format!("{}.{}", name(&s.x), s.sel.name),
            Expr::ParenExpr(p) => name(&p.x),
            _ => String::new(),
        }
    }
    name(&call.fun)
}

/// True when the expression would not put a disqualifying instruction in the
/// entry block: no arithmetic (`BinOp`), and no call other than the
/// panic/log/print/error family upstream allows.
fn harmless_expr(e: &Expr) -> bool {
    match e {
        Expr::BinaryExpr(_) => false,
        Expr::CallExpr(call) => {
            if !is_panic_call(call) && !is_harmless_call_name(&callee_name(call)) {
                return false;
            }
            call.args.iter().all(harmless_expr)
        }
        Expr::ParenExpr(p) => harmless_expr(&p.x),
        Expr::UnaryExpr(u) => harmless_expr(&u.x),
        Expr::StarExpr(s) => harmless_expr(&s.x),
        Expr::SelectorExpr(s) => harmless_expr(&s.x),
        Expr::IndexExpr(i) => harmless_expr(&i.x) && harmless_expr(&i.index),
        Expr::SliceExpr(s) => {
            harmless_expr(&s.x)
                && [&s.low, &s.high, &s.max]
                    .into_iter()
                    .flatten()
                    .all(|e| harmless_expr(e))
        }
        Expr::CompositeLit(c) => c.elts.iter().all(harmless_expr),
        Expr::KeyValueExpr(kv) => harmless_expr(&kv.value),
        Expr::TypeAssertExpr(t) => harmless_expr(&t.x),
        _ => true,
    }
}

/// `_ = param`, the developer's way to keep a parameter (upstream reads it off
/// the AST, since SSA drops the statement). Upstream compares objects
/// (`TypesInfo.Uses[right].Pos() == par.Pos()`), so a closure's own `x` does
/// not keep the outer `x`; without type information this falls back to the
/// name.
fn intentional_keep(
    body: &guff::ast::BlockStmt,
    param: &guff::ast::Ident,
    param_obj: Option<guff_types::ObjectId>,
    obj_of: &dyn Fn(&guff::ast::Ident) -> Option<guff_types::ObjectId>,
) -> bool {
    let mut kept = false;
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        if kept {
            return false;
        }
        let Some(NodeRef::AssignStmt(asgn)) = n else {
            return true;
        };
        if asgn.tok != Some(Token::ASSIGN) || asgn.lhs.len() != 1 || asgn.rhs.len() != 1 {
            return true;
        }
        let (Expr::Ident(blank), Expr::Ident(rhs)) = (&asgn.lhs[0], &asgn.rhs[0]) else {
            return true;
        };
        if blank.name == "_" && refers_to_param(rhs, param, param_obj, obj_of) {
            kept = true;
        }
        true
    });
    kept
}

/// Whether `id` spells the parameter: by object when the pass has types
/// (upstream resolves every use to its `types.Var`), by name otherwise.
fn refers_to_param(
    id: &guff::ast::Ident,
    param: &guff::ast::Ident,
    param_obj: Option<guff_types::ObjectId>,
    obj_of: &dyn Fn(&guff::ast::Ident) -> Option<guff_types::ObjectId>,
) -> bool {
    if id.name != param.name {
        return false;
    }
    // An identifier the type information did not resolve is matched by name,
    // as before: a gap in `uses` may cost a report, never invent one.
    match (param_obj, obj_of(id)) {
        (Some(obj), Some(o)) => o == obj,
        _ => true,
    }
}

/// The body of `fid` as go/ssa builds it. The shared one fills a partial array
/// literal, `a = [3]int{1}`, into `a` itself as honnef's IR does, which keeps
/// the parameter `a` in memory behind a store that reads as a use of it.
///
/// An `InstrId` belongs to one of the two bodies, so everything here that reads
/// instructions goes through this. The copy lacks what is not part of the body
/// (`decl_pos`, `synthetic`, ...).
fn go_ssa_body(
    prog: &guff_ssa::program::Program,
    fid: guff_ssa::ids::FuncId,
) -> &guff_ssa::function::Function {
    let f = prog.functions.get(fid);
    f.lift_notes.as_ref().and_then(|n| n.go_ssa_body.as_deref()).unwrap_or(f)
}

/// The function's IR, for reading a parameter's referrers the way upstream's
/// `anyRealUse` does.
struct ParamIr<'a> {
    prog: &'a guff_ssa::program::Program,
    func: &'a guff_ssa::function::Function,
    fid: guff_ssa::ids::FuncId,
    flow: Option<&'a CtrlFlowResult>,
    /// [`reachable_instrs`], computed on first use.
    live: std::cell::OnceCell<HashSet<guff_ssa::ids::InstrId>>,
}

impl<'a> ParamIr<'a> {
    fn new(
        prog: &'a guff_ssa::program::Program,
        func: &'a guff_ssa::function::Function,
        fid: guff_ssa::ids::FuncId,
        flow: Option<&'a CtrlFlowResult>,
    ) -> Self {
        ParamIr { prog, func, fid, flow, live: std::cell::OnceCell::new() }
    }
}

/// The instructions upstream's IR keeps. `buildssa` hands go/ssa the
/// `ctrlflow` no-return predicate, so `emitCall` puts a `Panic` behind
/// `log.Fatal(…)` and `deleteUnreachableBlocks` drops what only that path
/// reached. guff's IR keeps them (`guff_ssa::emit::emit_call`), so walk the
/// blocks from every root and stop each at such a call.
fn reachable_instrs(ir: &ParamIr<'_>) -> HashSet<guff_ssa::ids::InstrId> {
    use guff_ssa::instr::InstrData;

    let func = ir.func;
    let mut live = HashSet::new();
    let mut seen = HashSet::new();
    // The entry block, and the recover block, which no edge reaches.
    let mut stack: Vec<_> = func
        .live_blocks()
        .filter(|(_, b)| b.preds.is_empty())
        .map(|(id, _)| id)
        .collect();
    while let Some(bid) = stack.pop() {
        if !seen.insert(bid) {
            continue;
        }
        let block = func.blocks.get(bid);
        let mut falls_through = true;
        for &iid in &block.instrs {
            live.insert(iid);
            if let InstrData::Call(c) = func.instrs.get(iid) {
                if callee_never_returns(ir.prog, func, iid, &c.call, ir.flow) {
                    falls_through = false;
                    break;
                }
            }
        }
        if falls_through {
            stack.extend(block.succs.iter().copied());
        }
    }
    live
}

/// What a parameter's SSA referrers say, before the dead-code view is applied.
enum IrUse {
    /// No referrers at all: only `_ = par` keeps it.
    None,
    /// Referrers, but every one is a recursive pass-through or a store go/ssa
    /// inserted itself.
    Ignored,
    /// A real use.
    Real,
}

/// Whether go/ssa's lift, built without debug info, keeps the phi `phi`: some
/// chain of phis from it reaches an instruction that is neither a phi nor a
/// `DebugRef` (`markLiveNodes`). guff lifts with debug info, so a phi read
/// only by `DebugRef`s (`var _ = x`) survives in its IR.
fn phi_feeds_real_use(
    func: &guff_ssa::function::Function,
    phi: guff_ssa::ids::InstrId,
    live: Option<&HashSet<guff_ssa::ids::InstrId>>,
) -> bool {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;

    let mut seen = HashSet::new();
    let mut stack = vec![phi];
    while let Some(p) = stack.pop() {
        if !seen.insert(p) {
            continue;
        }
        for &r in guff_analysis::referrers(func, Value::Instr(p)) {
            if live.is_some_and(|live| !live.contains(&r)) {
                continue;
            }
            match func.instrs.get(r) {
                InstrData::DebugRef(_) => {}
                InstrData::Phi(_) => stack.push(r),
                _ => return true,
            }
        }
    }
    false
}

/// unparam `anyRealUse`, minus its `len(refs) == 0` branch (the caller asks
/// [`intentional_keep`] then). `None` when the IR has no parameter for this
/// object.
fn ir_param_use(ir: &ParamIr<'_>, param_obj: guff_types::ObjectId) -> Option<IrUse> {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;

    let func = ir.func;
    let (pos, (pid, _)) = func
        .params
        .iter()
        .enumerate()
        .find(|(_, (_, p))| p.object == Some(param_obj))?;
    let par = Value::Param(pid);
    let mut any = false;
    for iid in guff_analysis::referrers(func, par) {
        let iid = *iid;
        let data = func.instrs.get(iid);
        // `buildssa` builds without debug info.
        if matches!(data, InstrData::DebugRef(_)) {
            continue;
        }
        let live = ir.live.get_or_init(|| reachable_instrs(ir));
        if !live.contains(&iid) {
            continue; // upstream's IR does not have it
        }
        if matches!(data, InstrData::Phi(_)) && !phi_feeds_real_use(func, iid, Some(live)) {
            continue; // upstream's lift removed it
        }
        match data {
            InstrData::Call(call) => {
                any = true;
                let common = &call.call;
                // `x.Call.Value != par.Parent()`: not a recursive call.
                if common.method.is_some() || common.value != Value::Function(ir.fid) {
                    return Some(IrUse::Real);
                }
                // Reused directly in a recursive call at its own position —
                // even if it is passed elsewhere in the same call as well.
                if common.args.get(pos) != Some(&par) {
                    return Some(IrUse::Real);
                }
            }
            InstrData::Store(_) => {
                any = true;
                if !inserted_store(func, iid, Some(live)) {
                    return Some(IrUse::Real);
                }
            }
            _ => return Some(IrUse::Real),
        }
    }
    Some(if any { IrUse::Ignored } else { IrUse::None })
}

#[allow(clippy::too_many_arguments)]
fn check_params(
    func_name: &str,
    params: &[guff::ast::Field],
    body: &guff::ast::BlockStmt,
    always_const: &[Option<String>],
    dead: Option<&DeadView<'_>>,
    // `ir_decided_stub`: `dummy_impl` already answered for this function, so do
    // not ask `is_stub_body` as well — see its doc.
    ir_decided_stub: bool,
    zero_size: &dyn Fn(&guff::ast::Ident) -> bool,
    obj_of: &dyn Fn(&guff::ast::Ident) -> Option<guff_types::ObjectId>,
    ir: Option<&ParamIr<'_>>,
    pending: &mut Vec<(u32, String)>,
) {
    if !ir_decided_stub && is_stub_body(body, dead) {
        return;
    }
    // What each parameter is, decided before looking at the body: blank and
    // zero-size names are skipped, an always-constant one is reported whether
    // or not the body uses it, and only the rest ask "is it used".
    enum Slot<'a> {
        Skip,
        Const(&'a str),
        Unused,
    }
    let mut slots: Vec<(&guff::ast::Ident, Slot<'_>)> = Vec::new();
    let mut index = 0usize;
    for field in params {
        for name in &field.names {
            let i = index;
            index += 1;
            let slot = if is_blank_param(&name.name) {
                Slot::Skip
            } else if zero_size(name) {
                // "skip - zero size": nothing is saved by removing it.
                Slot::Skip
            } else if let Some(cnst) = always_const.get(i).and_then(|c| c.as_deref()) {
                Slot::Const(cnst)
            } else {
                Slot::Unused
            };
            slots.push((name, slot));
        }
    }
    let objs: Vec<Option<guff_types::ObjectId>> =
        slots.iter().map(|(name, _)| obj_of(name)).collect();
    // With the IR, the referrers decide as upstream's `anyRealUse` does: an
    // assignment `x = v` or a read after one is not a use of the parameter,
    // nor is passing it to itself in a recursive call.
    let ir_uses: Vec<Option<IrUse>> = slots
        .iter()
        .zip(&objs)
        .map(|((_, slot), obj)| match slot {
            Slot::Unused => ir.zip(*obj).and_then(|(ir, obj)| ir_param_use(ir, obj)),
            _ => None,
        })
        .collect();
    // Without it, a parameter is "used" when a live identifier in the body
    // refers to it — the same object, not just the same name: a closure's own
    // `x`, a field `s.x`, a key `S{x: 1}` or a label `x:` is not the
    // parameter `x`. Match each identifier against the few candidates instead
    // of collecting the body's names into a set (V9-96), and stop descending
    // once every candidate has been seen.
    let mut live_use: Vec<bool> = slots
        .iter()
        .zip(&ir_uses)
        .map(|((_, slot), u)| !matches!(slot, Slot::Unused) || u.is_some())
        .collect();
    let mut left = live_use.iter().filter(|used| !**used).count();
    if left > 0 {
        walk::inspect(NodeRef::BlockStmt(body), |n| {
            if left == 0 {
                return false;
            }
            if let Some(NodeRef::Ident(id)) = n {
                let mut live = None;
                for (i, (name, _)) in slots.iter().enumerate() {
                    if !live_use[i]
                        && refers_to_param(id, name, objs[i], obj_of)
                    {
                        if !*live.get_or_insert_with(|| !dead_pos(dead, id.pos())) {
                            break;
                        }
                        live_use[i] = true;
                        left -= 1;
                    }
                }
            }
            true
        });
    }
    for (i, ((name, slot), ir_use)) in slots.into_iter().zip(ir_uses).enumerate() {
        let pname = &name.name;
        match slot {
            Slot::Skip => {}
            // `reason` is "is unused" unless every call site passes the same
            // constant, which upstream reports whether or not the body uses it.
            Slot::Const(cnst) => pending.push((
                name.name_pos.0 as u32,
                format!("{func_name} - {pname} always receives {cnst}"),
            )),
            Slot::Unused => {
                let used = match ir_use {
                    Some(IrUse::None | IrUse::Ignored) => false,
                    Some(IrUse::Real) => true,
                    None => live_use[i],
                };
                if used {
                    continue;
                }
                let keep_checked = !matches!(ir_use, Some(IrUse::Ignored));
                if keep_checked && intentional_keep(body, name, objs[i], obj_of) {
                    continue;
                }
                pending.push((
                    name.name_pos.0 as u32,
                    format!("{func_name} - {pname} is unused"),
                ));
            }
        }
    }
}

/// `!containsTypeParam(t) && stdSizes.Sizeof(t) == 0` for the parameter
/// `name` declares. guff never had this gate; unparam 2fa3d841b0c8 changed
/// `containsTypeParam` to look through aliases and into a named type's
/// underlying type instead of its type arguments.
fn zero_size_param(pass: &Pass<'_>, name: &guff::ast::Ident) -> bool {
    let Some(obj) = code::object_of(pass, name) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(t) = obj.typ(&artifacts.objects) else {
        return false;
    };
    let (types, objects) = (&artifacts.types, &artifacts.objects);
    !contains_type_param(types, objects, t, 0) && zero_sized(types, objects, t, 0)
}

/// `containsTypeParam`: whether sizing `t` needs a type parameter's size. It
/// follows only what `types.Sizes` descends into.
fn contains_type_param(
    types: &guff_types::TypeArena,
    objects: &guff_types::ObjectArena,
    t: guff_types::TypeId,
    depth: u32,
) -> bool {
    use guff_types::arena::TypeData;
    if depth > 32 {
        return false;
    }
    let t = guff_types::alias::unalias_readonly(types, t);
    match types.get(t) {
        TypeData::TypeParam(_) | TypeData::Union(_) => true,
        TypeData::Struct(s) => (0..s.num_fields()).any(|i| {
            s.field(i)
                .typ(objects)
                .is_some_and(|ft| contains_type_param(types, objects, ft, depth + 1))
        }),
        TypeData::Array(arr) => contains_type_param(types, objects, arr.elem(), depth + 1),
        TypeData::Named(_) => {
            let u = t.underlying(types);
            u != t && contains_type_param(types, objects, u, depth + 1)
        }
        _ => false,
    }
}

/// `stdSizes.Sizeof(t) == 0` (gc): an empty struct, a struct of zero-size
/// fields, or an array of length zero or of a zero-size element.
fn zero_sized(
    types: &guff_types::TypeArena,
    objects: &guff_types::ObjectArena,
    t: guff_types::TypeId,
    depth: u32,
) -> bool {
    use guff_types::arena::TypeData;
    if depth > 32 {
        return false;
    }
    let t = guff_types::alias::unalias_readonly(types, t);
    match types.get(t) {
        TypeData::Struct(s) => (0..s.num_fields()).all(|i| {
            s.field(i)
                .typ(objects)
                .is_some_and(|ft| zero_sized(types, objects, ft, depth + 1))
        }),
        TypeData::Array(arr) => arr.len() == 0 || zero_sized(types, objects, arr.elem(), depth + 1),
        TypeData::Named(_) => {
            let u = t.underlying(types);
            u != t && zero_sized(types, objects, u, depth + 1)
        }
        _ => false,
    }
}

fn should_check_exported(pass: &Pass<'_>, fd: &FuncDecl, check_exported: bool) -> bool {
    if check_exported || pass.pkg().name == "main" {
        return true;
    }
    if fd.name.name.contains('$') {
        return true;
    }
    !fd.name.is_exported()
}

/// Record identity of a `FuncLit` (node id, falling back to body `{` pos).
fn func_lit_key(lit: &FuncLit) -> u32 {
    if lit.id != 0 {
        lit.id
    } else {
        lit.body.lbrace.0 as u32
    }
}

fn unwrap_func_lit(expr: &Expr) -> Option<&FuncLit> {
    match expr {
        Expr::FuncLit(lit) => Some(lit),
        Expr::ParenExpr(p) => unwrap_func_lit(&p.x),
        _ => None,
    }
}

/// Collect call-fun Ident ids, and FuncLit keys used in value positions
/// (call args / composite elts / assign|return values) — signature required.
fn collect_call_sites(files: &[guff::ast::File]) -> (HashSet<u32>, HashSet<u32>) {
    let mut call_fun_ids = HashSet::new();
    let mut value_lits = HashSet::new();

    let mark_value_expr = |expr: &Expr, value_lits: &mut HashSet<u32>| {
        if let Some(lit) = unwrap_func_lit(expr) {
            value_lits.insert(func_lit_key(lit));
        }
    };

    for file in files {
        walk::inspect(NodeRef::File(file), |n| {
            match n {
                Some(NodeRef::CallExpr(call)) => {
                    // `f[int](x)` and `(f)(x)` are static calls in go/ssa just
                    // like `f(x)`: the instantiation is called, not passed
                    // around (unparam's typealias testscript, `use[int](…)`).
                    let mut fun = &*call.fun;
                    loop {
                        fun = match fun {
                            Expr::ParenExpr(p) => &p.x,
                            Expr::IndexExpr(ix) => &ix.x,
                            Expr::IndexListExpr(ix) => &ix.x,
                            _ => break,
                        };
                    }
                    match fun {
                        Expr::Ident(id) => {
                            call_fun_ids.insert(id.id);
                        }
                        Expr::SelectorExpr(sel) => {
                            call_fun_ids.insert(sel.sel.id);
                        }
                        _ => {}
                    }
                    for arg in &call.args {
                        mark_value_expr(arg, &mut value_lits);
                    }
                }
                Some(NodeRef::CompositeLit(lit)) => {
                    for elt in &lit.elts {
                        match elt {
                            Expr::KeyValueExpr(kv) => {
                                mark_value_expr(&kv.value, &mut value_lits);
                            }
                            other => mark_value_expr(other, &mut value_lits),
                        }
                    }
                }
                Some(NodeRef::AssignStmt(asgn)) => {
                    for rhs in &asgn.rhs {
                        mark_value_expr(rhs, &mut value_lits);
                    }
                }
                Some(NodeRef::ReturnStmt(ret)) => {
                    for r in &ret.results {
                        mark_value_expr(r, &mut value_lits);
                    }
                }
                Some(NodeRef::ValueSpec(spec)) => {
                    for v in &spec.values {
                        mark_value_expr(v, &mut value_lits);
                    }
                }
                _ => {}
            }
            true
        });
    }
    (call_fun_ids, value_lits)
}

/// Package-level (non-method) funcs referenced as values — signature required.
///
/// The syntactic fallback for a package without IR only; with IR,
/// [`collect_required`] answers `signRequiredBy` (see `check_func_decl`).
fn collect_sign_required_funcs(
    pass: &Pass<'_>,
    files: &[guff::ast::File],
    call_fun_ids: &HashSet<u32>,
) -> HashSet<String> {
    // By object, not by name: a receiver or local that happens to share a
    // function's name (`func (g1 GenericType1[T1]) m()` next to `func g1`,
    // unparam's typeparams testscript) is not a use of the function.
    let mut pkg_funcs: HashMap<guff_types::ObjectId, String> = HashMap::new();
    let mut decl_name_ids = HashSet::new();
    for file in files {
        for decl in &file.decls {
            let Decl::FuncDecl(fd) = decl else {
                continue;
            };
            if fd.recv.is_some() {
                continue;
            }
            if let Some(obj) = code::object_of(pass, &fd.name) {
                pkg_funcs.insert(obj, fd.name.name.clone());
            }
            decl_name_ids.insert(fd.name.id);
        }
    }

    let mut required = HashSet::new();
    for file in files {
        walk::inspect(NodeRef::File(file), |n| {
            let Some(NodeRef::Ident(id)) = n else {
                return true;
            };
            if !code::object_of(pass, id).is_some_and(|o| pkg_funcs.contains_key(&o)) {
                return true;
            }
            if decl_name_ids.contains(&id.id) {
                return true;
            }
            if call_fun_ids.contains(&id.id) {
                return true;
            }
            required.insert(id.name.clone());
            true
        });
    }
    required
}

/// Renders a type expression as a comparison key. Parameter names are left out
/// and `any` is spelled `interface{}`, so an interface method and the method
/// implementing it compare equal however either was written.
fn type_key(e: &Expr) -> String {
    match e {
        Expr::Ident(id) => {
            if id.name == "any" {
                "interface{}".to_string()
            } else {
                id.name.clone()
            }
        }
        Expr::SelectorExpr(s) => format!("{}.{}", type_key(&s.x), s.sel.name),
        Expr::StarExpr(s) => format!("*{}", type_key(&s.x)),
        Expr::ParenExpr(p) => type_key(&p.x),
        Expr::Ellipsis(e) => match &e.elt {
            Some(elt) => format!("...{}", type_key(elt)),
            None => "...".to_string(),
        },
        Expr::ArrayType(a) => match &a.len {
            Some(len) => format!("[{}]{}", type_key(len), type_key(&a.elt)),
            None => format!("[]{}", type_key(&a.elt)),
        },
        Expr::MapType(m) => format!("map[{}]{}", type_key(&m.key), type_key(&m.value)),
        Expr::ChanType(c) => {
            let arrow = if c.dir == guff::ast::ChanDir::SEND {
                "chan<-"
            } else if c.dir == guff::ast::ChanDir::RECV {
                "<-chan"
            } else {
                "chan"
            };
            format!("{arrow} {}", type_key(&c.value))
        }
        Expr::FuncType(f) => format!("func{}", signature_key(f)),
        Expr::InterfaceType(i) => format!("interface{{{}}}", field_keys(&i.methods.list).join(";")),
        Expr::StructType(s) => format!("struct{{{}}}", field_keys(&s.fields.list).join(";")),
        Expr::IndexExpr(i) => format!("{}[{}]", type_key(&i.x), type_key(&i.index)),
        Expr::IndexListExpr(i) => format!(
            "{}[{}]",
            type_key(&i.x),
            i.indices.iter().map(type_key).collect::<Vec<_>>().join(",")
        ),
        Expr::BasicLit(b) => b.value.clone(),
        // Anything else cannot appear in a signature that guff can compare;
        // an opaque key keeps it from matching another unrenderable type.
        other => format!("?{}", other.pos().0),
    }
}

/// Field types, one entry per declared name (`a, b string` counts twice) so a
/// grouped parameter list compares equal to a spelled-out one.
fn field_keys(fields: &[guff::ast::Field]) -> Vec<String> {
    let mut out = Vec::new();
    for field in fields {
        let key = match &field.ty {
            Some(ty) => type_key(ty),
            None => "?".to_string(),
        };
        for _ in 0..field.names.len().max(1) {
            out.push(key.clone());
        }
    }
    out
}

fn signature_key(ty: &guff::ast::FuncType) -> String {
    let params = ty
        .params
        .as_ref()
        .map(|p| field_keys(&p.list))
        .unwrap_or_default();
    let results = ty
        .results
        .as_ref()
        .map(|r| field_keys(&r.list))
        .unwrap_or_default();
    format!("({}) ({})", params.join(","), results.join(","))
}

fn method_key(name: &str, ty: &guff::ast::FuncType) -> String {
    format!("{name}{}", signature_key(ty))
}

/// `"<named type>.<method>"` for every method an interface requires of a type
/// that is actually converted to it somewhere in this package.
///
/// This is upstream's `typesImplementing`, built the way upstream builds it:
/// walk the IR for `MakeInterface` and record every method of the destination
/// interface against `findNamed(instr.X.Type())` (`check/check.go`'s "skip -
/// method required to implement an interface").
///
/// Being driven by the conversions rather than the declarations makes it
/// *narrower* than [`collect_interface_methods`] where that matters — an
/// interface nothing is ever converted to does not silence a report — and
/// *wider* elsewhere: the interface may be declared in another package, which
/// the AST scan cannot see. `WithValidator(&podValidator{})` in
/// controller-runtime is exactly that shape.
fn collect_types_implementing(pass: &Pass<'_>) -> HashSet<String> {
    use guff_ssa::instr::InstrData;

    let mut out = HashSet::new();
    let Some(ir) = pass.result_of::<buildir::BuildIrResult>(buildir::analyzer()) else {
        return out;
    };
    let arena = &ir.prog.type_arena;
    for &fid in ir.src_funcs_with_methods() {
        let func = ir.prog.functions.get(fid);
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                let InstrData::MakeInterface(mi) = func.instrs.get(iid) else {
                    continue;
                };
                let boxed = guff_ssa::program::value_type_of(&ir.prog, func, mi.x);
                let Some(named) = find_named_name(&ir.prog, boxed) else {
                    continue;
                };
                let iface = mi.typ.underlying(arena);
                if !matches!(arena.get(iface), guff_types::arena::TypeData::Interface(_)) {
                    continue;
                }
                let mut names = Vec::new();
                collect_iface_method_names(&ir.prog, iface, &mut names, 0);
                for m in names {
                    out.insert(format!("{named}.{m}"));
                }
            }
        }
    }

    // The AST half of `addImplementing`, which upstream reads before it looks
    // at any call: `var _ SomeIface = value`. It is the way a package says "this
    // type implements that interface" without ever converting one, and go/ssa
    // does not necessarily emit a `MakeInterface` for it — the destination is
    // the blank identifier.
    //
    // Upstream's shape is exact: one name, that name is `_`, an explicit type,
    // and one value (`check/check.go`'s `case *ast.ValueSpec`).
    if let Some(info) = pass.types_info() {
        for file in pass.files() {
            walk::inspect(NodeRef::File(file), |n| {
                let Some(NodeRef::ValueSpec(spec)) = n else {
                    return true;
                };
                if spec.values.len() != 1 || spec.names.len() != 1 || spec.names[0].name != "_" {
                    return true;
                }
                let Some(ty) = spec.ty.as_ref() else {
                    return true;
                };
                let (Some(iface_tv), Some(val_tv)) = (
                    info.types.get(&ty.id()),
                    info.types.get(&spec.values[0].id()),
                ) else {
                    return true;
                };
                let arena = &ir.prog.type_arena;
                let iface = iface_tv.typ.underlying(arena);
                if !matches!(arena.get(iface), guff_types::arena::TypeData::Interface(_)) {
                    return true;
                }
                let Some(named) = find_named_name(&ir.prog, val_tv.typ) else {
                    return true;
                };
                let mut names = Vec::new();
                collect_iface_method_names(&ir.prog, iface, &mut names, 0);
                for m in names {
                    out.insert(format!("{named}.{m}"));
                }
                true
            });
        }
    }

    out
}

/// The name of the named type `t` denotes, following one level of pointer.
/// (Go: `findNamed`, plus `Named.Obj().Name()`.)
fn find_named_name(prog: &guff_ssa::program::Program, t: guff_types::TypeId) -> Option<String> {
    use guff_types::arena::TypeData;
    let arena = &prog.type_arena;
    let t = match arena.get(t) {
        TypeData::Pointer(p) => p.elem(),
        _ => t,
    };
    match arena.get(t) {
        TypeData::Named(_) => {
            let obj = guff_types::named::named_obj(arena, t);
            Some(obj.name(&prog.object_arena).to_string())
        }
        _ => None,
    }
}

/// Method names of an interface, explicit plus those promoted from embedded
/// interfaces. Walks the embeddings by hand because the type-set accessors that
/// would answer this directly need `&mut TypeArena`, and the IR hands out a
/// shared program.
fn collect_iface_method_names(
    prog: &guff_ssa::program::Program,
    iface: guff_types::TypeId,
    out: &mut Vec<String>,
    depth: u32,
) {
    use guff_types::arena::TypeData;
    if depth > 16 {
        return; // defensive: embedding cycles are ill-typed, but never hang
    }
    let arena = &prog.type_arena;
    let (methods, embeddeds) = match arena.get(iface) {
        TypeData::Interface(i) => (
            (0..i.num_explicit_methods())
                .map(|k| i.explicit_method(k))
                .collect::<Vec<_>>(),
            (0..i.num_embeddeds())
                .map(|k| i.embedded_type(k))
                .collect::<Vec<_>>(),
        ),
        _ => return,
    };
    for m in methods {
        out.push(m.name(&prog.object_arena).to_string());
    }
    for e in embeddeds {
        let u = e.underlying(arena);
        if matches!(arena.get(u), TypeData::Interface(_)) {
            collect_iface_method_names(prog, u, out, depth + 1);
        }
    }
}

/// Methods declared by an interface type in this package.
///
/// A method that satisfies an interface cannot have its signature changed, so
/// upstream never reports its parameters. This is the AST half of that: it
/// matches an interface method by name *and signature*, so it still covers
/// interfaces declared here that nothing in this package ever converts to —
/// which the IR-driven [`collect_types_implementing`] deliberately does not.
fn collect_interface_methods(files: &[guff::ast::File]) -> HashSet<String> {
    let mut out = HashSet::new();
    for file in files {
        walk::inspect(NodeRef::File(file), |n| {
            let Some(NodeRef::InterfaceType(it)) = n else {
                return true;
            };
            for field in &it.methods.list {
                let Some(Expr::FuncType(ft)) = field.ty.as_ref() else {
                    continue; // embedded interface, not a method
                };
                for name in &field.names {
                    out.insert(method_key(&name.name, ft));
                }
            }
            true
        });
    }
    out
}

/// Methods used as values (assigned / passed / returned), not only called.
/// Upstream unparam skips these via SSA `signRequiredBy`.
///
/// The syntactic fallback for a package without IR only — it matches by bare
/// method name, so it is far stricter than upstream.
fn collect_sign_required_methods(
    files: &[guff::ast::File],
    call_fun_ids: &HashSet<u32>,
) -> HashSet<String> {
    let mut method_names = HashSet::new();
    let mut decl_name_ids = HashSet::new();
    for file in files {
        for decl in &file.decls {
            let Decl::FuncDecl(fd) = decl else {
                continue;
            };
            if fd.recv.is_none() {
                continue;
            }
            method_names.insert(fd.name.name.clone());
            decl_name_ids.insert(fd.name.id);
        }
    }

    let mut required = HashSet::new();
    for file in files {
        walk::inspect(NodeRef::File(file), |n| {
            let Some(NodeRef::SelectorExpr(sel)) = n else {
                return true;
            };
            if !method_names.contains(&sel.sel.name) {
                return true;
            }
            if decl_name_ids.contains(&sel.sel.id) {
                return true;
            }
            if call_fun_ids.contains(&sel.sel.id) {
                return true;
            }
            required.insert(sel.sel.name.clone());
            true
        });
    }
    required
}


// ---------------------------------------------------------------- results

/// The flattened result list of a signature: one entry per result, with the
/// position upstream reports at (`types.Var.Pos()` — the name if there is one,
/// otherwise the type expression) and the name if it has one.
fn result_fields(ty: &guff::ast::FuncType) -> Vec<(u32, Option<String>)> {
    let mut out = Vec::new();
    let Some(results) = &ty.results else {
        return out;
    };
    for field in &results.list {
        if field.names.is_empty() {
            let pos = field
                .ty
                .as_ref()
                .map(|t| t.pos().0 as u32)
                .unwrap_or_default();
            out.push((pos, None));
        } else {
            for name in &field.names {
                out.push((name.pos().0 as u32, Some(name.name.clone())));
            }
        }
    }
    out
}

/// `paramDesc`: the name, or `index (type)` when there is none.
fn result_desc(
    prog: &guff_ssa::program::Program,
    index: usize,
    name: Option<&str>,
    typ: guff_types::TypeId,
) -> String {
    match name {
        Some(n) if n != "_" => n.to_string(),
        _ => format!(
            "{index} ({})",
            guff_types::typestring::type_string(
                &prog.type_arena,
                &prog.object_arena,
                &prog.package_arena,
                typ,
                None,
            )
        ),
    }
}

/// go/ssa normalizes a zero `Const` through `soleTypeKind`, so a zero of a
/// numeric, boolean or string type reads back as `0` / `false` / `""` and only
/// a nillable type reads back as nil. guff keeps the `None` (see
/// `guff_ssa::const_val::Const`), so normalize here — the difference decides
/// both the message and the `numRets == 1` exemption.
fn const_repr(prog: &guff_ssa::program::Program, c: &guff_ssa::const_val::Const) -> (bool, String) {
    use guff_types::arena::TypeData;
    if let Some(v) = &c.val {
        // `constant.Value.String()`: a float or fraction printed with `%.6g`
        // (`0.2`, `1.5`). `Display` prints a fraction exactly (`3/2`, and
        // `3602879701896397/18014398509481984` for a `float64` 0.2).
        return (false, v.go_string());
    }
    let under = c.typ.underlying(&prog.type_arena);
    match prog.type_arena.get(under) {
        TypeData::Basic(b) => {
            use guff_types::basic::{IS_BOOLEAN, IS_NUMERIC, IS_STRING};
            let info = b.info();
            if info.contains(IS_NUMERIC) {
                (false, "0".to_string())
            } else if info.contains(IS_BOOLEAN) {
                (false, "false".to_string())
            } else if info.contains(IS_STRING) {
                (false, "\"\"".to_string())
            } else {
                (true, "nil".to_string())
            }
        }
        _ => (true, "nil".to_string()),
    }
}

/// `constValue`: the constant behind a value, peeling the interface boxing that
/// `return nil` through an `error` result produces.
fn const_of(
    prog: &guff_ssa::program::Program,
    func: &guff_ssa::function::Function,
    v: guff_ssa::value::Value,
) -> Option<guff_ssa::ids::ConstId> {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;
    match v {
        Value::Const(id) => Some(id),
        Value::Instr(iid) => match func.instrs.get(iid) {
            InstrData::MakeInterface(mi) => const_of(prog, func, mi.x),
            _ => None,
        },
        _ => None,
    }
}

/// `result N is always X` — every `return` in the function gives result `N` the
/// same constant.
#[allow(clippy::too_many_arguments)]
fn check_constant_results(
    prog: &guff_ssa::program::Program,
    func: &guff_ssa::function::Function,
    fname: &str,
    fields: &[(u32, Option<String>)],
    result_types: &[guff_types::TypeId],
    dead: Option<&DeadView<'_>>,
    pending: &mut Vec<(u32, String)>,
) {
    use guff_ssa::instr::InstrData;

    let n = fields.len();
    if n == 0 {
        return;
    }
    // `sameConsts[i]`: Some(None) = not seen yet, Some(Some(c)) = agreed so far.
    let mut same: Vec<Option<guff_ssa::ids::ConstId>> = vec![None; n];
    let mut num_rets = 0usize;
    for (_, block) in func.live_blocks() {
        let Some(&last) = block.instrs.last() else {
            continue;
        };
        let InstrData::Return(ret) = func.instrs.get(last) else {
            continue;
        };
        // A `return` behind a no-return call is not in upstream's IR, so it is
        // not one of the returns `sameConsts` agrees over — and a function
        // whose only `return` is there has no returns at all.
        if dead_pos(dead, func.pos(last)) {
            continue;
        }
        if ret.results.len() != n {
            return;
        }
        for (i, &val) in ret.results.iter().enumerate() {
            let cnst = const_of(prog, func, val);
            if num_rets == 0 {
                same[i] = cnst;
            } else if !consts_equal(prog, same[i], cnst) {
                same[i] = None;
            }
        }
        num_rets += 1;
    }
    if num_rets == 0 {
        return;
    }
    for (i, slot) in same.iter().enumerate() {
        let Some(cid) = slot else {
            continue;
        };
        let (is_nil, repr) = const_repr(prog, prog.constants.get(*cid));
        if !is_nil && num_rets == 1 {
            // just one return and it's not an untyped nil (too many false
            // positives)
            continue;
        }
        let (pos, name) = &fields[i];
        let desc = result_desc(prog, i, name.as_deref(), result_types[i]);
        pending.push((*pos, format!("{fname} - result {desc} is always {repr}")));
    }
}

/// `types.Identical` for constant types (2fa3d841b0c8 `eqlConsts`; it used
/// `!=`, so `IntAlias(7)` and `7` differed). The arena's identity check needs
/// it mutably, so: equal after unaliasing, or — for two unnamed types, where
/// identity is structural — the same fully qualified spelling.
fn types_identical(
    prog: &guff_ssa::program::Program,
    a: guff_types::TypeId,
    b: guff_types::TypeId,
) -> bool {
    use guff_types::arena::TypeData;
    let ta = &prog.type_arena;
    let (a, b) = (
        guff_types::alias::unalias_readonly(ta, a),
        guff_types::alias::unalias_readonly(ta, b),
    );
    if a == b {
        return true;
    }
    let named = |t| matches!(ta.get(t), TypeData::Named(_) | TypeData::Basic(_) | TypeData::TypeParam(_));
    if named(a) || named(b) {
        return false;
    }
    let s = |t| {
        guff_types::typestring::type_string(ta, &prog.object_arena, &prog.package_arena, t, None)
    };
    s(a) == s(b)
}

/// `eqlConsts`, over the ids guff hands out.
fn consts_equal(
    prog: &guff_ssa::program::Program,
    a: Option<guff_ssa::ids::ConstId>,
    b: Option<guff_ssa::ids::ConstId>,
) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return a.is_none() && b.is_none();
    };
    let (ca, cb) = (prog.constants.get(a), prog.constants.get(b));
    if !types_identical(prog, ca.typ, cb.typ) {
        return false;
    }
    match (&ca.val, &cb.val) {
        (None, None) => true,
        // `constant.Compare(c1.Value, token.EQL, c2.Value)`, not
        // `String() == String()`. `Value.String()` is documented as "a short,
        // quoted (human-readable) form … for String values the result may be a
        // shortened string", and it shortens at 72 characters — so four
        // different scripts that open with the same long line compared equal
        // and the parameter looked constant. k6
        // `internal/js/runner_test.go:385` passes four distinct JavaScript
        // sources that share their first 60-odd characters.
        //
        // The shortened form is still what the *message* quotes, which is
        // upstream's `constValueString`.
        (Some(x), Some(y)) => guff_constant::compare(x.clone(), Token::EQL, y.clone()),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn check_func_decl(
    pass: &Pass<'_>,
    fd: &FuncDecl,
    check_exported: bool,
    sign_required: &HashSet<String>,
    sign_required_methods: &HashSet<String>,
    interface_methods: &HashSet<String>,
    types_implementing: &HashSet<String>,
    decl_counts: &std::cell::OnceCell<HashMap<String, usize>>,
    ssa: Option<&SsaFuncs<'_>>,
    dead: Option<&DeadView<'_>>,
    pending: &mut Vec<(u32, String)>,
) {
    if fd.name.name == "init" {
        return;
    }
    let Some(body) = &fd.body else {
        return;
    };
    if !should_check_exported(pass, fd, check_exported) {
        return;
    }
    // `signRequiredBy[fn]`: with the IR, read off how the function's value is
    // used — a call argument, a phi, a result, a store, a map value, a send,
    // an interface, a conversion — the walk [`collect_required`] makes.
    //
    // The syntactic sets are the fallback for a package without IR, and they
    // are far stricter than upstream: any mention of a function that is not
    // the callee of a call pinned it (`p := plain; p(8)` is static after lift,
    // so upstream reports `plain - a always receives 8`; `f := t.m; f(…)` and
    // `x != nil` pin nothing upstream), and methods were matched by bare name,
    // so taking one type's `handle` as a value silenced every `handle` in the
    // package.
    let ir_func = ssa.and_then(|s| s.func_for(pass, fd));
    match (ssa, ir_func) {
        (Some(ssa), Some((fid, _))) => {
            if ssa.sign_required.contains(&fid) {
                return;
            }
        }
        _ => {
            if fd.recv.is_none() && sign_required.contains(&fd.name.name) {
                return;
            }
            if fd.recv.is_some() && sign_required_methods.contains(&fd.name.name) {
                return;
            }
        }
    }
    // No `interface_methods` skip here. guff used to also silence a method
    // whose name and signature matched *any* interface declared in the package,
    // whether or not the receiver's own type implements it. Upstream has no
    // such rule: `typesImplementing` is filled from evidence — a `var _ I = T`
    // assertion, a conversion — and asks whether **this** named type needs the
    // method. syncthing declares `getState() (folderState, time.Time, error)`
    // in an interface that `*folder` implements by embedding a `stateTracker`,
    // and it is `(*stateTracker).getState` that upstream reports.
    if let Some(recv) = &fd.recv {
        if let Some(base) = recv_base_type_name(recv) {
            if types_implementing.contains(&format!("{base}.{}", fd.name.name)) {
                return;
            }
        }
    }
    let func_name = func_display_name(fd);

    // Multiple implementations via build tags: a parameter unused in this one
    // may well be used in the other.
    // Computed on first use: most packages have no function that gets this
    // far, and then the directory is never read at all.
    if decl_counts
        .get_or_init(|| decl_counts_of(pass))
        .get(&format!("{}{}", recv_prefix(fd.recv.as_ref()), fd.name.name))
        .is_some_and(|&n| n > 1)
    {
        return;
    }

    // The result families need the SSA body: `result N is always X` reads every
    // `return`, and the parameter and unused-result families read the call
    // sites.
    let mut always_const: Vec<Option<String>> = Vec::new();
    let mut ir_decided_stub = false;
    let mut param_ir = None;
    if let Some(ssa) = ssa {
        if let Some((fid, _)) = ir_func {
            let func = go_ssa_body(ssa.prog, fid);
            param_ir = Some(ParamIr::new(ssa.prog, func, fid, dead.map(|d| d.flow)));
            if dummy_impl(ssa.prog, func, dead.map(|d| d.flow)) {
                return;
            }
            ir_decided_stub = true;
            let fields = result_fields(&fd.ty);
            let types = ssa.result_types(func);
            // `return f(...)` in another function fixes f's results.
            if fields.len() == types.len() && !ssa.results_required.contains(&fid) {
                check_constant_results(
                    ssa.prog, func, &func_name, &fields, &types, dead, pending,
                );
                check_unused_results(
                    ssa.prog,
                    &ssa.sites,
                    fid,
                    func,
                    &func_name,
                    &fields,
                    &types,
                    dead,
                    pending,
                );
            }
            if ssa.params_required.contains(&fid) {
                return; // we can't change the params
            }
            always_const = always_received_consts(ssa, fid, &fd.ty, fd.recv.is_some());
        }
    }

    let Some(params) = &fd.ty.params else {
        return;
    };
    check_params(
        &func_name,
        &params.list,
        body,
        &always_const,
        dead,
        ir_decided_stub,
        &|id| zero_size_param(pass, id),
        &|id| code::object_of(pass, id),
        param_ir.as_ref(),
        pending,
    );
}


/// Every call instruction in the package that targets each function, and
/// whether the call's own value can be used (`site.Value()` is nil for a `go`
/// or `defer`). (Go: `localCallSites`.)
struct CallSites {
    /// callee -> (enclosing function, instruction, has a value)
    sites: std::collections::HashMap<
        guff_ssa::ids::FuncId,
        Vec<(guff_ssa::ids::FuncId, guff_ssa::ids::InstrId, bool)>,
    >,
    /// Callees with one more call site guff's IR does not hold: the body of
    /// a method instantiation wrapper upstream builds and guff does not (see
    /// [`Reach::instance_methods`]). Its arguments are the wrapper's
    /// parameters, so no parameter always receives a constant, and its value
    /// is returned (or coerced), so every result is really used.
    opaque: HashSet<guff_ssa::ids::FuncId>,
}

impl CallSites {
    fn build(
        ir: &buildir::BuildIrResult,
        pkg_funcs: &[guff_ssa::ids::FuncId],
        captured: &CapturedFuncs,
        dead: Option<&DeadView<'_>>,
    ) -> Self {
        use guff_ssa::instr::InstrData;

        let mut sites: std::collections::HashMap<_, Vec<_>> = std::collections::HashMap::new();
        // Every function of this package, the way upstream's
        // `ssautil.AllFunctions` does — **not** `src_funcs_with_methods()`.
        //
        // That list starts from *named* functions, so it omits the synthesized
        // package `init` and everything under it, and a `func` literal in a
        // package-level `var` initializer lives exactly there (upstream calls
        // it `init$1`). The comment on `lit_names` below has said so since the
        // literal-naming map was written; the call-site collection was still
        // reading the narrow list.
        //
        // The cost was silent. podman v6.1.0 puts its Ginkgo suites in
        // `var _ = Describe("...", func() { It("...", func() { ... }) })`, so
        // all eight `(*machineTestBuilder).setTimeout` call sites sit under
        // `init`; guff saw none, and `alwaysReceivedConst`'s "fewer than four
        // call sites" guard then returned without a word. What surfaced was
        // not a missing unparam finding but a nolintlint one — `//nolint:
        // unparam` reported as unused, because nothing had been suppressed.
        //
        // Sorted by name so the site order is stable across runs; `sites` is
        // keyed by callee and read in order by the always-receives check.
        let mut callers: Vec<_> = pkg_funcs
            .iter()
            .map(|&fid| (ir.prog.functions.get(fid), fid))
            .filter(|(f, _)| !f.blocks.is_empty())
            .map(|(f, fid)| (f.name.clone(), fid))
            .collect();
        callers.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, caller) in callers {
            let func = ir.prog.functions.get(caller);
            // A literal written in a statement nothing reaches is still built
            // upstream (`addSrcFunc` walks `AnonFuncs`), and its body is a live
            // function of its own: the calls in it are call sites. The dead
            // view covers that whole body (it is the enclosing function's), so
            // it is not applied — as in `check_func_lit`.
            let caller_dead = func.parent.is_some()
                && func.decl_pos != guff::NO_POS
                && dead_pos(dead, func.decl_pos);
            // A method wrapper's body is synthesized: nothing in it is
            // written anywhere, so no source range can make it dead.
            let dead = if caller_dead || func.pkg.is_none() { None } else { dead };
            let func = go_ssa_body(&ir.prog, caller);
            for (_, block) in func.live_blocks() {
                for &iid in &block.instrs {
                    let (common, has_value) = match func.instrs.get(iid) {
                        InstrData::Call(c) => (&c.call, true),
                        InstrData::Go(g) => (&g.call, false),
                        InstrData::Defer(d) => (&d.call, false),
                        _ => continue,
                    };
                    if common.method.is_some() {
                        continue; // interface invoke: no static callee
                    }
                    // `findFunction(freeVars, instr.Common().Value)`: a call
                    // through a captured func variable is a call site too.
                    let Some(callee) = find_function(&ir.prog, captured, caller, common.value)
                    else {
                        continue;
                    };
                    // Upstream cannot see a call in a block
                    // `deleteUnreachableBlocks` removed.
                    if dead_pos(dead, func.pos(iid)) {
                        continue;
                    }
                    sites.entry(callee).or_default().push((caller, iid, has_value));
                }
            }
        }
        CallSites { sites, opaque: HashSet::new() }
    }

    fn for_func(
        &self,
        fid: guff_ssa::ids::FuncId,
    ) -> &[(guff_ssa::ids::FuncId, guff_ssa::ids::InstrId, bool)] {
        self.sites.get(&fid).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

/// `result N is never used` — no call site reads result `N`, and at least two
/// call sites ignore it.
#[allow(clippy::too_many_arguments)]
fn check_unused_results(
    prog: &guff_ssa::program::Program,
    sites: &CallSites,
    fid: guff_ssa::ids::FuncId,
    func: &guff_ssa::function::Function,
    fname: &str,
    fields: &[(u32, Option<String>)],
    result_types: &[guff_types::TypeId],
    dead: Option<&DeadView<'_>>,
    pending: &mut Vec<(u32, String)>,
) {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;

    let n = fields.len();
    if n == 0 || sites.opaque.contains(&fid) {
        return;
    }
    // `allRetsExtracting`: every returned value comes straight out of another
    // call, so the results are not this function's to change.
    let mut all_rets_extracting = true;
    let mut any_return = false;
    for (_, block) in func.live_blocks() {
        let Some(&last) = block.instrs.last() else {
            continue;
        };
        let InstrData::Return(ret) = func.instrs.get(last) else {
            continue;
        };
        if dead_pos(dead, func.pos(last)) {
            continue;
        }
        any_return = true;
        for &val in &ret.results {
            let is_extract = matches!(val, Value::Instr(iid) if matches!(func.instrs.get(iid), InstrData::Extract(_)));
            if !is_extract {
                all_rets_extracting = false;
            }
        }
    }
    if !any_return || all_rets_extracting {
        return;
    }

    'result: for i in 0..n {
        if is_error_type(prog, result_types[i]) {
            // "error is never used" is less useful, and it is errcheck's job.
            continue;
        }
        let mut count = 0usize;
        for &(caller, iid, has_value) in sites.for_func(fid) {
            if !has_value {
                count += 1;
                continue;
            }
            let caller_fn = go_ssa_body(prog, caller);
            for rid in real_referrers(caller_fn, Value::Instr(iid), None) {
                let InstrData::Extract(ex) = caller_fn.instrs.get(rid) else {
                    continue 'result; // direct, real use
                };
                if ex.index != i {
                    continue;
                }
                if real_referrers(caller_fn, Value::Instr(rid), None).next().is_some() {
                    continue 'result; // real use after extraction
                }
            }
            count += 1;
        }
        if count < 2 {
            continue; // require ignoring at least twice
        }
        let (pos, name) = &fields[i];
        let desc = result_desc(prog, i, name.as_deref(), result_types[i]);
        pending.push((*pos, format!("{fname} - result {desc} is never used")));
    }
}

/// Referrers as upstream sees them. `buildssa` builds with `ssa.BuilderMode(0)`,
/// so there are no `DebugRef` instructions in the graph it walks; guff's SSA
/// keeps them, and counting one as a use makes every call site look like a real
/// use of the whole tuple. Nor are there phis only a `DebugRef` reads, or, given
/// [`reachable_instrs`] as `live`, instructions behind a no-return call.
fn real_referrers<'a>(
    func: &'a guff_ssa::function::Function,
    value: guff_ssa::value::Value,
    live: Option<&'a HashSet<guff_ssa::ids::InstrId>>,
) -> impl Iterator<Item = guff_ssa::ids::InstrId> + 'a {
    use guff_ssa::instr::InstrData;

    guff_analysis::referrers(func, value)
        .iter()
        .copied()
        .filter(move |rid| live.is_none_or(|live| live.contains(rid)))
        .filter(move |&rid| match func.instrs.get(rid) {
            InstrData::DebugRef(_) => false,
            InstrData::Phi(_) => phi_feeds_real_use(func, rid, live),
            _ => true,
        })
}

/// `alwaysReceivedConst`, one entry per declared parameter (receiver excluded,
/// as in the AST): the constant every call site passes, described as upstream
/// describes it.
///
/// Upstream runs it from `checkFunc`, so it covers func literals as well as
/// declared functions: `ty` is the literal's or the declaration's signature,
/// and `has_recv` whether go/ssa's arguments start with a receiver.
fn always_received_consts(
    ssa: &SsaFuncs<'_>,
    fid: guff_ssa::ids::FuncId,
    ty: &guff::ast::FuncType,
    has_recv: bool,
) -> Vec<Option<String>> {
    let params: Vec<&guff::ast::Field> = ty
        .params
        .as_ref()
        .map(|p| p.list.iter().collect())
        .unwrap_or_default();
    let count: usize = params.iter().map(|f| f.names.len().max(1)).sum();
    let mut out = vec![None; count];

    if ssa.sites.opaque.contains(&fid) {
        // A wrapper upstream builds passes its own parameters.
        return out;
    }
    let sites = ssa.sites.for_func(fid);
    if sites.len() < 4 {
        // Too few calls to be sure; upstream would rather miss than guess.
        return out;
    }
    // `ast.IsExported(fn.Name())`: we might not have every call site of an
    // exported func. go/ssa names a literal after its enclosing function
    // without the receiver (`Run$1` inside `(*T).Run`), so a literal written
    // in an exported function or method counts as exported too.
    if guff::token::is_exported(&ssa.prog.functions.get(fid).name) {
        return out;
    }
    // go/ast's `CallExpr.Args` does not include the receiver, go/ssa's does.
    let recv_offset = usize::from(has_recv);
    let variadic = ty
        .params
        .as_ref()
        .and_then(|p| p.list.last())
        .and_then(|f| f.ty.as_ref())
        .is_some_and(|t| matches!(t, Expr::Ellipsis(_)));

    for i in 0..count {
        out[i] = if variadic && i + 1 == count {
            ssa.variadic_nil_at(sites, i + recv_offset)
        } else {
            ssa.const_received_at(sites, i + recv_offset, i)
        };
    }
    out
}

/// `declCounts` + `multipleImpls`: how many times each function is declared in
/// the package *directory*, build-tag-excluded files included. A name declared
/// twice means a second implementation the analysis cannot see, where the
/// parameter or result may well be used — thanos builds two
/// `materializeForUnmarshal`s that way.
///
/// Upstream is `parser.ParseDir(fset, pkgDir, nil, 0)`: every `*.go` entry
/// that is not a directory, parsed in full. Any file that fails to parse (or to
/// read) makes `ParseDir` return an error, and then `declCounts` returns nil —
/// no name counts as declared twice anywhere in the package, so an excluded
/// file with a syntax error un-silences every build-tag twin.
///
/// The files of the pass itself were already parsed by the load, with the same
/// mode, so their declarations are read from `pass.files()` rather than parsed
/// a second time (on gitea that reparse was ~3% of CPU). That is only sound
/// when the load kept every file it was given (no syntax error dropped one)
/// and the files are the ones on disk (not cgo's cooked copies); otherwise
/// every entry is parsed, as before.
fn decl_counts_of(pass: &Pass<'_>) -> HashMap<String, usize> {
    use guff::parser::{parse_file, Mode};
    use guff::position::FileSet;

    let pkg = pass.pkg();
    let dir = &pkg.dir;
    let want = pkg.name.as_str();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return HashMap::new();
    };

    // File name → the pass's own syntax tree for it.
    let mut loaded: HashMap<&std::ffi::OsStr, &guff::ast::File> = HashMap::new();
    let files = pass.files();
    if !pkg.has_cgo && pkg.errors.is_empty() && files.len() == pkg.compiled_go_files.len() {
        for (path, file) in pkg.compiled_go_files.iter().zip(files) {
            if path.parent() == Some(dir.as_path()) {
                if let Some(name) = path.file_name() {
                    loaded.insert(name, file);
                }
            }
        }
    }

    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut count_decls = |file: &guff::ast::File| {
        // `parser.ParseDir` groups by package clause; only the one being
        // analysed counts (its `_test` variant declares its own names).
        if file.name.name != want {
            return;
        }
        for decl in &file.decls {
            let Decl::FuncDecl(fd) = decl else {
                continue;
            };
            let key = format!("{}{}", recv_prefix(fd.recv.as_ref()), fd.name.name);
            *counts.entry(key).or_default() += 1;
        }
    };
    let fset = FileSet::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return HashMap::new();
        };
        let name = entry.file_name();
        // `!d.IsDir() && strings.HasSuffix(d.Name(), ".go")`.
        if !name.as_encoded_bytes().ends_with(b".go") {
            continue;
        }
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if let Some(file) = loaded.get(name.as_os_str()) {
            count_decls(file);
            continue;
        }
        let Ok(src) = std::fs::read(entry.path()) else {
            return HashMap::new();
        };
        let Ok(file) = parse_file(&fset, &name.to_string_lossy(), &src, Mode::NONE) else {
            return HashMap::new();
        };
        count_decls(&file);
    }
    counts
}

/// `recvPrefix`: `Foo.` for `func (*Foo) Bar()`, empty for a plain function.
fn recv_prefix(recv: Option<&guff::ast::FieldList>) -> String {
    let Some(recv) = recv else {
        return String::new();
    };
    let Some(ty) = recv.list.first().and_then(|f| f.ty.as_ref()) else {
        return String::new();
    };
    fn ident_name(e: &Expr) -> String {
        match e {
            Expr::Ident(id) => format!("{}.", id.name),
            Expr::StarExpr(s) => ident_name(&s.x),
            Expr::ParenExpr(p) => ident_name(&p.x),
            Expr::IndexExpr(i) => ident_name(&i.x),
            Expr::IndexListExpr(i) => ident_name(&i.x),
            _ => String::new(),
        }
    }
    ident_name(ty)
}

/// Functions whose *results* another function fixes by returning them
/// directly — `return f(...)` means f's results cannot change. (Go:
/// `resultsRequiredBy["return"]`, via `callExtract`.)
/// `findFunction`: the function a value denotes, if it can be told.
///
/// A load (`*x`) resolves only through `captured` — upstream's `freeVars`,
/// keyed since 394cd0a56cd5 by a captured variable's `Alloc` *and* every
/// `FreeVar` that binds it, so a call through the variable resolves both in
/// the declaring function and in any closure, however deeply nested.
fn find_function(
    prog: &guff_ssa::program::Program,
    captured: &CapturedFuncs,
    func: guff_ssa::ids::FuncId,
    value: guff_ssa::value::Value,
) -> Option<guff_ssa::ids::FuncId> {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;

    match value {
        Value::Function(fid) => unwrap_method_wrapper(prog, fid),
        Value::Instr(iid) => match go_ssa_body(prog, func).instrs.get(iid) {
            // closure of a func — a bound method value is `MakeClosure` of
            // its `$bound` wrapper
            InstrData::MakeClosure(mc) => unwrap_method_wrapper(prog, mc.fn_),
            InstrData::UnOp(u) if u.op == guff::token::Token::MUL => {
                captured.get(&(func, u.x)).copied()
            }
            _ => None,
        },
        _ => None,
    }
}

/// The `$thunk` / `$bound` half of `findFunction`: a method wrapper stands for
/// the method it wraps — the static callee of the first `Call` in its first
/// block — and for nothing at all when that call has none (an interface
/// method's wrapper invokes it). Any other function stands for itself.
///
/// Without this, `use(t.m)` and `use(T.m)` pinned only the wrapper, and
/// `t.m(1)` ×4 plus one `T.m(t, 1)` read as four constant call sites of `m`
/// where upstream also counts the thunk's own `m(t, a)`.
fn unwrap_method_wrapper(
    prog: &guff_ssa::program::Program,
    fid: guff_ssa::ids::FuncId,
) -> Option<guff_ssa::ids::FuncId> {
    use guff_ssa::instr::InstrData;

    let f = prog.functions.get(fid);
    if !is_method_wrapper(&f.name) {
        return Some(fid);
    }
    let (_, entry) = f.blocks.iter().next()?;
    for &iid in &entry.instrs {
        let InstrData::Call(c) = f.instrs.get(iid) else {
            continue;
        };
        if c.call.method.is_some() {
            continue; // invoke: no static callee
        }
        if let Some(callee) = guff_ssa::emit::static_callee(prog, f, &c.call) {
            return Some(callee);
        }
    }
    None
}

/// go/ssa's method-expression thunks and bound-method closures, by name —
/// upstream's own test (`strings.HasSuffix(name, "$thunk")`, …).
fn is_method_wrapper(name: &str) -> bool {
    name.ends_with("$thunk") || name.ends_with("$bound")
}

/// A function-local value (`Alloc` or `FreeVar`) in the function it lives in,
/// mapped to the function behind it.
type CapturedFuncs = std::collections::HashMap<
    (guff_ssa::ids::FuncId, guff_ssa::value::Value),
    guff_ssa::ids::FuncId,
>;

/// `capturedFuncs` (unparam 394cd0a56cd5): the functions behind func
/// variables captured by closures, keyed by each variable's `Alloc` and its
/// `FreeVar` in every closure. A variable is resolved only if its address
/// does not escape and it is only ever assigned the same function — possibly
/// through a copy of another such variable — or `nil`.
///
/// Before that version upstream filled the map from a `MakeClosure` binding
/// that was directly an `Alloc` holding a bare `*ssa.Function`, keyed by the
/// `FreeVar` alone: a literal two closures down (`t.Run(…, func(t) {
/// t.Run(…, func(t) { call(t) }) })`) or one capturing a variable resolved to
/// nothing, so its calls were not call sites and its stores pinned nothing.
fn captured_funcs(
    prog: &guff_ssa::program::Program,
    pkg_funcs: &[guff_ssa::ids::FuncId],
) -> CapturedFuncs {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;
    use guff_types::TypeData;

    let arena = &prog.type_arena;
    // Nested closures bind a free var of the enclosing closure.
    let mut bindings: std::collections::HashMap<
        (guff_ssa::ids::FuncId, guff_ssa::ids::FreeVarId),
        (guff_ssa::ids::FuncId, Value),
    > = std::collections::HashMap::new();
    let mut order = Vec::new();
    for &fid in pkg_funcs {
        let func = go_ssa_body(prog, fid);
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                let InstrData::MakeClosure(mc) = func.instrs.get(iid) else {
                    continue;
                };
                let inner = prog.functions.get(mc.fn_);
                for (i, (fvid, fv)) in inner.freevars.iter().enumerate() {
                    // `fv.Type().(*types.Pointer)` whose element's underlying
                    // type is a signature.
                    let TypeData::Pointer(ptr) = arena.get(fv.typ) else {
                        continue;
                    };
                    let elem = ptr.elem().underlying(arena);
                    if !matches!(arena.get(elem), TypeData::Signature(_)) {
                        continue;
                    }
                    let Some(&binding) = mc.bindings.get(i) else {
                        continue;
                    };
                    if bindings.insert((mc.fn_, fvid), (fid, binding)).is_none() {
                        order.push((mc.fn_, fvid));
                    }
                }
            }
        }
    }
    // Alloc (in its function) -> the Alloc itself followed by every FreeVar
    // that ends up binding it.
    let mut groups: Vec<((guff_ssa::ids::FuncId, Value), Vec<(guff_ssa::ids::FuncId, Value)>)> =
        Vec::new();
    let mut group_of: std::collections::HashMap<(guff_ssa::ids::FuncId, Value), usize> =
        std::collections::HashMap::new();
    for &(cf, fvid) in &order {
        let mut val = Some((cf, Value::FreeVar(fvid)));
        while let Some((f, Value::FreeVar(outer))) = val {
            val = bindings.get(&(f, outer)).copied();
        }
        let Some((owner, Value::Instr(alloc))) = val else {
            continue;
        };
        if !matches!(go_ssa_body(prog, owner).instrs.get(alloc), InstrData::Alloc(_)) {
            continue;
        }
        let key = (owner, Value::Instr(alloc));
        let idx = *group_of.entry(key).or_insert_with(|| {
            groups.push((key, vec![key]));
            groups.len() - 1
        });
        groups[idx].1.push((cf, Value::FreeVar(fvid)));
    }

    let mut funcs = CapturedFuncs::new();
    // Repeat until nothing new is resolved, to follow copies of other vars.
    loop {
        let mut resolved = false;
        'allocs: for (key, vals) in &groups {
            if funcs.contains_key(key) {
                continue;
            }
            let mut found: Option<guff_ssa::ids::FuncId> = None;
            for &(vf, val) in vals {
                let func = go_ssa_body(prog, vf);
                for rid in real_referrers(func, val, None) {
                    match func.instrs.get(rid) {
                        // loads, and bindings in nested closures
                        InstrData::UnOp(_) | InstrData::MakeClosure(_) => continue,
                        InstrData::Store(st) if st.addr == val => {
                            if matches!(st.val, Value::Const(_)) {
                                continue; // nil
                            }
                            if let Some(f) = find_function(prog, &funcs, vf, st.val) {
                                if found.is_none_or(|g| g == f) {
                                    found = Some(f);
                                    continue;
                                }
                            }
                        }
                        _ => {}
                    }
                    // the address escapes, or another func is assigned
                    continue 'allocs;
                }
            }
            if let Some(f) = found {
                for &v in vals {
                    funcs.insert(v, f);
                }
                resolved = true;
            }
        }
        if !resolved {
            break;
        }
    }
    funcs
}

/// `signRequiredBy`: functions whose signature is pinned by the way their value
/// is used, so neither their parameters nor their results may be criticised.
///
/// guff had an AST approximation of this for func literals — "the literal
/// appears in a call argument, a composite element, an assignment right-hand
/// side, or a return" — and the assignment case is the one upstream does not
/// have. A plain local is an SSA register, not a store: `handler := func(c
/// Ctx) error { … }` stays checkable, and a fixture that never assigned a
/// literal to a variable could not tell the two rules apart. Upstream pins
/// every `*ssa.Store` of a function (since 394cd0a56cd5; before, only into a
/// field, an element, or a global) except into a captured variable that
/// [`captured_funcs`] follows to that same function.
/// `signRequiredBy`, `resultsRequiredBy` and `paramsRequiredBy`, from the
/// same walk upstream makes over every function of the package.
fn collect_required(
    ir: &buildir::BuildIrResult,
    pkg_funcs: &[guff_ssa::ids::FuncId],
    captured: &CapturedFuncs,
) -> Required {
    use guff_ssa::instr::InstrData;

    let mut out = HashSet::new();
    let mut results_required = HashSet::new();
    let mut params_required = HashSet::new();
    for &fid in pkg_funcs {
        let func = go_ssa_body(&ir.prog, fid);
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                // fn(someFunc()) fixes params — a call, `go` or `defer`.
                let call = match func.instrs.get(iid) {
                    InstrData::Call(c) => Some(&c.call),
                    InstrData::Go(g) => Some(&g.call),
                    InstrData::Defer(d) => Some(&d.call),
                    _ => None,
                };
                if let Some(call) = call {
                    if let Some(t) = receives_extracted_args(&ir.prog, captured, fid, iid, call) {
                        params_required.insert(t);
                    }
                }
                match func.instrs.get(iid) {
                    // someFunc(fn), also via go or defer (2fa3d841b0c8)
                    InstrData::Call(guff_ssa::instr::Call { call, .. })
                    | InstrData::Go(guff_ssa::instr::Go { call, .. })
                    | InstrData::Defer(guff_ssa::instr::Defer { call, .. }) => {
                        for &arg in &call.args {
                            if let Some(t) = find_function(&ir.prog, captured, fid, arg) {
                                out.insert(t);
                            }
                        }
                    }
                    // nonConstVar = fn; upstream has no phi for a variable
                    // only a `DebugRef` reads (`_ = f`)
                    InstrData::Phi(phi) if phi_feeds_real_use(func, iid, None) => {
                        for edge in phi.edges.iter().flatten() {
                            if let Some(t) = find_function(&ir.prog, captured, fid, *edge) {
                                out.insert(t);
                            }
                        }
                    }
                    // return fn — and `return fn()` fixes fn's results. Both
                    // read `returnValues`, which sees through the stores and
                    // loads go/ssa puts around deferred calls.
                    InstrData::Return(ret) => {
                        let results = return_values(func, &block.instrs, &ret.results);
                        for &val in &results {
                            if let Some(t) = find_function(&ir.prog, captured, fid, val) {
                                out.insert(t);
                            }
                        }
                        if let Some(call_iid) = call_extract(&ir.prog.type_arena, func, iid, &results) {
                            if let InstrData::Call(c) = func.instrs.get(call_iid) {
                                if let Some(t) =
                                    find_function(&ir.prog, captured, fid, c.call.value)
                                {
                                    results_required.insert(t);
                                }
                            }
                        }
                    }
                    // someMap[someKey] = fn
                    InstrData::MapUpdate(mu) => {
                        if let Some(t) = find_function(&ir.prog, captured, fid, mu.value) {
                            out.insert(t);
                        }
                    }
                    // someChan <- fn
                    InstrData::Send(s) => {
                        if let Some(t) = find_function(&ir.prog, captured, fid, s.x) {
                            out.insert(t);
                        }
                    }
                    // select { case someChan <- fn: }
                    InstrData::Select(sel) => {
                        for st in &sel.states {
                            if st.dir != guff_types::ChanDir::SendOnly {
                                continue;
                            }
                            if let Some(t) = st
                                .send
                                .and_then(|v| find_function(&ir.prog, captured, fid, v))
                            {
                                out.insert(t);
                            }
                        }
                    }
                    // x.field = fn / x[i] = fn / someGlobal = fn / *p = fn /
                    // someVar = fn — every store of a function pins it
                    // (394cd0a56cd5), except into a captured variable whose
                    // calls `captured` already follows to that same function.
                    InstrData::Store(st) => {
                        if let Some(t) = find_function(&ir.prog, captured, fid, st.val) {
                            if captured.get(&(fid, st.addr)) != Some(&t) {
                                out.insert(t);
                            }
                        }
                    }
                    // emptyIface = fn
                    InstrData::MakeInterface(mi) => {
                        if let Some(t) = find_function(&ir.prog, captured, fid, mi.x) {
                            out.insert(t);
                        }
                    }
                    // someType(fn) — upstream only ever sees `ChangeType` for
                    // this, because go/ssa spells every no-op conversion that
                    // way. guff emits `Convert` when the two types are distinct
                    // ids that happen to be identical, which is what a call to
                    // a *generic* function does to a func literal handed to one
                    // of its instantiated parameters: gitea's
                    // `db.Iterate(ctx, nil, func(ctx, attach) error { … })`.
                    InstrData::ChangeType(ct) => {
                        if let Some(t) = find_function(&ir.prog, captured, fid, ct.x) {
                            out.insert(t);
                        }
                    }
                    InstrData::Convert(cv) => {
                        if let Some(t) = find_function(&ir.prog, captured, fid, cv.x) {
                            out.insert(t);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Required { sign: out, results: results_required, params: params_required }
}

/// What [`collect_required`] finds: the functions whose signature, results,
/// or parameters another function's use of them pins.
struct Required {
    sign: HashSet<guff_ssa::ids::FuncId>,
    results: HashSet<guff_ssa::ids::FuncId>,
    params: HashSet<guff_ssa::ids::FuncId>,
}

/// `receivesExtractedArgs` (unparam 394cd0a56cd5): the statically called
/// function, if its two or more parameters all come straight out of one other
/// call — `foo(bar())`. Its parameters then cannot be removed one by one, so
/// upstream checks none of them (`paramsRequiredBy[fn] = "forwarded call"`).
///
/// `paramArgs` drops the receiver of a static method call (`x.m(bar())` has
/// the receiver as `Args[0]`) only when there are more arguments than
/// parameters.
///
/// [`find_function`] sees through `$bound` and `$thunk` to the method, as
/// upstream's `findFunction` does, so `mv := x.m; mv(bar())` pins `m`. A
/// method expression `T.m(bar())` resolves to `m` too, and fails on `Extract`
/// 1 ≠ 0 once the receiver is dropped, as upstream.
///
/// go/ssa packs a variadic callee's trailing arguments into one slice, which is
/// never an `Extract`, so upstream never matches a variadic callee. guff passes
/// those arguments through one by one; it has to refuse the callee itself.
fn receives_extracted_args(
    prog: &guff_ssa::program::Program,
    captured: &CapturedFuncs,
    fid: guff_ssa::ids::FuncId,
    parent: guff_ssa::ids::InstrId,
    call: &guff_ssa::instr::CallCommon,
) -> Option<guff_ssa::ids::FuncId> {
    let callee = find_function(prog, captured, fid, call.value)?;
    let sig = prog.functions.get(callee).signature?;
    let arena = &prog.type_arena;
    let n_params = guff_types::tuple::tuple_len(
        arena,
        guff_types::signature::signature_params(arena, sig),
    );
    if n_params < 2 {
        // there aren't multiple parameters
        return None;
    }
    if guff_types::signature::signature_variadic(arena, sig) {
        return None;
    }
    let mut args = call.args.as_slice();
    if guff_types::signature::signature_recv(arena, sig).is_some() && args.len() > n_params {
        args = &args[1..];
    }
    call_extract(arena, go_ssa_body(prog, fid), parent, args).map(|_| callee)
}

/// `returnValues`: a return's values, with a load of a local replaced by the
/// value last stored into it within the block — go/ssa stores the results of a
/// function with deferred calls and loads them again after the defers run.
/// Good only for suppressing reports (a deferred call may change the stored
/// value), which is the only use either caller makes of it.
fn return_values(
    func: &guff_ssa::function::Function,
    block: &[guff_ssa::ids::InstrId],
    results: &[guff_ssa::value::Value],
) -> Vec<guff_ssa::value::Value> {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;

    results
        .iter()
        .map(|&val| {
            // `storedValue`.
            let Value::Instr(load) = val else { return val };
            let InstrData::UnOp(u) = func.instrs.get(load) else {
                return val;
            };
            if u.op != Token::MUL {
                return val;
            }
            let Value::Instr(alloc) = u.x else { return val };
            if !matches!(func.instrs.get(alloc), InstrData::Alloc(_)) {
                return val;
            }
            block
                .iter()
                .filter_map(|&i| match func.instrs.get(i) {
                    InstrData::Store(st) if st.addr == u.x => Some(st.val),
                    _ => None,
                })
                .last()
                .unwrap_or(val)
        })
        .collect()
}


/// `callExtract`: the single call these values all come out of, in order, and
/// only when the call is *part of* the parent instruction rather than something
/// assigned earlier —
///
/// ```ignore
/// return fn()          // yes
/// a, b := fn(); return a, b   // no: `prev.Pos() < parent.Pos()`
/// ```
fn call_extract(
    arena: &guff_types::TypeArena,
    func: &guff_ssa::function::Function,
    parent: guff_ssa::ids::InstrId,
    values: &[guff_ssa::value::Value],
) -> Option<guff_ssa::ids::InstrId> {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;

    if values.len() == 1 {
        if let Value::Instr(iid) = values[0] {
            if matches!(func.instrs.get(iid), InstrData::Call(_)) {
                return Some(iid);
            }
        }
    }
    let parent_pos = func.pos(parent);
    let mut prev: Option<guff_ssa::ids::InstrId> = None;
    for (i, val) in values.iter().enumerate() {
        let Value::Instr(iid) = val else {
            return None;
        };
        let InstrData::Extract(ex) = func.instrs.get(*iid) else {
            return None;
        };
        if ex.index != i {
            return None; // not extracted in the same order
        }
        let Value::Instr(tuple) = ex.tuple else {
            return None;
        };
        if !matches!(func.instrs.get(tuple), InstrData::Call(_)) {
            return None;
        }
        match prev {
            None => prev = Some(tuple),
            Some(p) if p != tuple => return None,
            _ => {}
        }
    }
    let call = prev?;
    // not extracting all the results
    let n_results = match func.instrs.get(call) {
        InstrData::Call(c) => match arena.get(c.typ) {
            guff_types::TypeData::Tuple(t) => t.len(),
            _ => 1,
        },
        _ => return None,
    };
    if n_results != values.len() {
        return None;
    }
    if func.pos(call).0 < parent_pos.0 {
        // `a, b := fn()` then `return a, b`: the call is not part of the
        // return, so the callee's results are not fixed by it.
        return None;
    }
    Some(call)
}

/// `dummyImpl`: a first block that will almost immediately panic, throw, or
/// return constants only. Upstream skips such a function entirely — which is
/// why `func f() (int, error) { return 0, nil }` is not "result 1 is always
/// nil", and why a body whose only call is to `errors.New` is not checked
/// either.
///
/// This is the whole of upstream's answer, and it is the only one: upstream has
/// no second, syntactic opinion about what a stub is. [`is_stub_body`] is the
/// stand-in for when guff has no IR at all, and consulting both meant the
/// looser of the two decided — `return func(…) error { … }` reads as "returns a
/// constant" through an AST walk and as `MakeClosure`, which the operand
/// whitelist above does not accept, through the IR. scaleway-cli's three
/// `//nolint:unparam` directives were reported unused for exactly that reason.
fn dummy_impl(
    prog: &guff_ssa::program::Program,
    func: &guff_ssa::function::Function,
    flow: Option<&CtrlFlowResult>,
) -> bool {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;

    let Some((_, block)) = func.live_blocks().next() else {
        return false;
    };
    for &iid in &block.instrs {
        if inserted_store(func, iid, None) {
            continue; // inserted by go/ssa, not from the code
        }
        let data = func.instrs.get(iid);
        if matches!(data, InstrData::DebugRef(_)) {
            // `buildssa` builds without debug info, so upstream's block holds
            // no `DebugRef`s at all.
            continue;
        }
        let mut bad_operand = false;
        data.for_each_operand(|v| {
            if bad_operand {
                return;
            }
            let ok = match v {
                Value::Const(_) | Value::Function(_) | Value::Global(_) | Value::Param(_) => true,
                Value::Instr(op) => matches!(
                    func.instrs.get(*op),
                    InstrData::ChangeType(_)
                        | InstrData::Alloc(_)
                        | InstrData::MakeInterface(_)
                        | InstrData::MakeMap(_)
                        | InstrData::IndexAddr(_)
                        | InstrData::Slice(_)
                        | InstrData::UnOp(_)
                        // A call operand is neither accepted nor rejected
                        // upstream: the switch simply ends.
                        | InstrData::Call(_)
                ),
                _ => false,
            };
            if !ok {
                bad_operand = true;
            }
        });
        if bad_operand {
            return false;
        }
        match data {
            InstrData::Alloc(_)
            | InstrData::Store(_)
            | InstrData::UnOp(_)
            | InstrData::BinOp(_)
            | InstrData::MakeInterface(_)
            | InstrData::MakeMap(_)
            | InstrData::Extract(_)
            | InstrData::IndexAddr(_)
            | InstrData::FieldAddr(_)
            | InstrData::Slice(_)
            | InstrData::Lookup(_)
            | InstrData::ChangeType(_)
            | InstrData::TypeAssert(_)
            | InstrData::Convert(_)
            | InstrData::ChangeInterface(_) => {}
            InstrData::Return(_) | InstrData::Panic(_) => return true,
            InstrData::Call(c) => {
                let name = call_target_name(prog, func, &c.call);
                if is_harmless_call_name(&name) {
                    // Upstream's IR puts a `Panic` behind a call that cannot
                    // return (`log.Fatal(…)`), and the next turn of this loop
                    // reads it as "stub". guff's IR has no such instruction
                    // (`guff_ssa::emit::emit_call`), so ask `ctrlflow` here.
                    if callee_never_returns(prog, func, iid, &c.call, flow) {
                        return true;
                    }
                    continue;
                }
                return name.rsplit('.').next() == Some("throw");
            }
            _ => return false,
        }
    }
    false
}

/// `insertedStore`: a position-less store into an alloc that nothing else
/// refers to — go/ssa's own spill, not the author's code.
///
/// `q = &a` with `q` never read leaves such an alloc, once what upstream's IR
/// does not hold is left out ([`real_referrers`]).
fn inserted_store(
    func: &guff_ssa::function::Function,
    iid: guff_ssa::ids::InstrId,
    live: Option<&HashSet<guff_ssa::ids::InstrId>>,
) -> bool {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;

    if func.pos(iid).is_valid() {
        return false;
    }
    let InstrData::Store(store) = func.instrs.get(iid) else {
        return false;
    };
    let Value::Instr(addr) = store.addr else {
        return false;
    };
    if !matches!(func.instrs.get(addr), InstrData::Alloc(_)) {
        return false;
    }
    real_referrers(func, Value::Instr(addr), live).count() == 1
}

/// Whether upstream's IR has a `Panic` behind this call: its static callee is
/// one `ctrlflow` proved cannot return, and go/ssa made it with `emitCall`.
///
/// The call `for range seq {}` makes of `seq` is not: `rangeFunc` emits that
/// instruction directly, so what follows the loop stays even when `seq` always
/// panics. It is the only call without a position.
fn callee_never_returns(
    prog: &guff_ssa::program::Program,
    func: &guff_ssa::function::Function,
    iid: guff_ssa::ids::InstrId,
    common: &guff_ssa::instr::CallCommon,
    flow: Option<&CtrlFlowResult>,
) -> bool {
    use guff_ssa::value::Value;
    let Some(flow) = flow else {
        return false;
    };
    if common.method.is_some() {
        return false; // interface call: no static callee, as upstream has none
    }
    if !func.pos(iid).is_valid() {
        return false;
    }
    let Value::Function(fid) = common.value else {
        return false;
    };
    prog.functions
        .get(fid)
        .object
        .is_some_and(|obj| flow.is_no_return(obj))
}

/// The printed callee of a call, for `rxHarmlessCall`.
fn call_target_name(
    prog: &guff_ssa::program::Program,
    func: &guff_ssa::function::Function,
    common: &guff_ssa::instr::CallCommon,
) -> String {
    use guff_ssa::value::Value;
    if let Some(obj) = common.method {
        return obj.name(&prog.object_arena).to_string();
    }
    match common.value {
        Value::Function(fid) => {
            let callee = prog.functions.get(fid);
            match callee.object.and_then(|o| o.pkg(&prog.object_arena)) {
                Some(pkg) => format!(
                    "{}.{}",
                    prog.package_arena.get(pkg).path(),
                    callee.name
                ),
                None => callee.name.clone(),
            }
        }
        Value::Builtin(b) => prog.builtins.get(b).name.clone(),
        _ => {
            let _ = func;
            String::new()
        }
    }
}

/// `nodeStr`: `printer.Fprint` into a fresh `token.FileSet`. With no file
/// registered every position resolves to line 0, so the argument is laid out
/// canonically — `k*2 + 1` by precedence, a call's arguments joined by `, `,
/// and an expression wrapped over several source lines on one line.
///
/// This used to be a hand-written renderer for identifiers, literals,
/// selectors, unary operators and one-argument calls; anything else (`k + 1`,
/// `2 * time.Second`, `max(1, 2)`) rendered empty, and an empty spelling makes
/// the message the bare value.
fn arg_text(expr: &Expr) -> String {
    let fset = std::sync::Arc::new(guff::position::FileSet::new());
    let mut buf = Vec::new();
    match guff::printer::fprint(&mut buf, &fset, guff::printer::PrintNode::Expr(expr)) {
        Ok(()) => String::from_utf8_lossy(&buf).into_owned(),
        // Upstream panics; an empty spelling falls back to the bare value.
        Err(_) => String::new(),
    }
}

/// `types.Unalias(res.Type()) == errorType`: since 2fa3d841b0c8 an alias of
/// `error` is skipped like `error` itself.
fn is_error_type(prog: &guff_ssa::program::Program, typ: guff_types::TypeId) -> bool {
    let typ = guff_types::alias::unalias_readonly(&prog.type_arena, typ);
    guff_types::typestring::type_string(
        &prog.type_arena,
        &prog.object_arena,
        &prog.package_arena,
        typ,
        None,
    ) == "error"
}

/// The package's SSA functions, keyed by the object they were declared as.
struct SsaFuncs<'a> {
    prog: &'a guff_ssa::program::Program,
    by_object: std::collections::HashMap<guff_types::ObjectId, guff_ssa::ids::FuncId>,
    sites: CallSites,
    results_required: HashSet<guff_ssa::ids::FuncId>,
    /// `paramsRequiredBy`: functions called as `fn(someFunc())`, whose
    /// parameters are therefore not checked at all.
    params_required: HashSet<guff_ssa::ids::FuncId>,
    /// `signRequiredBy`, read off the IR rather than guessed from the syntax.
    sign_required: HashSet<guff_ssa::ids::FuncId>,
    /// Every call in the package, keyed by the position go/ssa gives the call
    /// — its `(`. (Go: `callByPos`.) A `defer`/`go` call is also keyed by its
    /// keyword: guff's `Defer`/`Go` instruction carries the keyword's position,
    /// where go/ssa's `CallCommon.Pos()` is the `(` of the call either way.
    /// The arguments are rendered only for the few calls a message needs.
    call_by_pos: std::collections::HashMap<u32, &'a guff::ast::CallExpr>,
    /// go/ssa's name for each function literal, keyed by the `func` keyword's
    /// position. Upstream reports a literal by that name — `l1$1`, `l4$1$1`,
    /// `init$1$1` for one in a package-level `var` initializer — because it
    /// walks `ssa.Function`s and prints `fn.Name()`. See [`Self::lit_name`].
    lit_names: std::collections::HashMap<u32, String>,
    /// The same literals by `func` keyword position, as IR functions, so
    /// `dummyImpl` can be asked about them too.
    lit_funcs: std::collections::HashMap<u32, guff_ssa::ids::FuncId>,
}

/// go/ssa `Function.RelString(fn.Package().Pkg)`, which is what upstream's
/// `addIssue` prints: an anonymous function is its parent's string plus `$n`
/// (and its `Name()` is already the parent's name plus that suffix), a method
/// is `(T).m` with `T` relative to the package. `closureMethod$2` was missing
/// its `(*closureHolder[T1]).`.
fn rel_string(prog: &guff_ssa::program::Program, fid: guff_ssa::ids::FuncId) -> String {
    let f = prog.functions.get(fid);
    if let Some(parent) = f.parent {
        let pname = &prog.functions.get(parent).name;
        let suffix = f.name.strip_prefix(pname.as_str()).unwrap_or(&f.name);
        return format!("{}{suffix}", rel_string(prog, parent));
    }
    let recv = f
        .signature
        .and_then(|s| guff_types::signature::signature_recv(&prog.type_arena, s))
        .and_then(|r| r.typ(&prog.object_arena));
    let (Some(recv), Some(pkg)) = (recv, f.pkg) else {
        return f.name.clone();
    };
    let here = prog.packages.get(pkg).type_pkg();
    // `types.RelativeTo(from)`.
    let qf = move |p: guff_types::PackageId, pa: &guff_types::PackageArena| {
        if p == here {
            String::new()
        } else {
            pa.get(p).path().to_string()
        }
    };
    let ty = guff_types::typestring::type_string(
        &prog.type_arena,
        &prog.object_arena,
        &prog.package_arena,
        recv,
        Some(&qf),
    );
    format!("({ty}).{}", f.name)
}

/// Every function of this package — upstream's `addSrcFunc` adds them all —
/// plus the `$bound` / `$thunk` and instantiation wrappers
/// `ssautil.AllFunctions` reaches. go/ssa gives those wrappers no package, and
/// neither does guff.
///
/// A wrapper's body calls the wrapped method with the wrapper's own
/// parameters, and upstream walks it like any other function: `t.m(1)` ×4
/// next to one `T.m(t, 1)` is five call sites of `m`, one of them not
/// constant, and a single-result `t.m` value is a `return m(…)` that fixes
/// `m`'s result. Promotion wrappers ("wrapper for func …") upstream skips;
/// their names do not match.
///
/// Only a wrapper `AllFunctions` reaches counts, and that is narrower than
/// "referred to by some function of the package": unparam 394cd0a adds every
/// source function to `allFuncs` itself, but follows no operand of the ones it
/// adds. So a `T.m` taken only in a method of an unexported type that is never
/// called nor boxed, or only in a literal written after `panic` (the block is
/// deleted, so no `MakeClosure` reaches it), leaves the wrapper's body unseen,
/// and `(da).m - a always receives 1` stands. See [`all_functions_reach`].
fn package_funcs(
    ir: &buildir::BuildIrResult,
    dead: Option<&DeadView<'_>>,
) -> (Vec<guff_ssa::ids::FuncId>, HashSet<guff_ssa::ids::FuncId>) {
    let prog = &ir.prog;
    let mut out: Vec<guff_ssa::ids::FuncId> = Vec::new();
    let mut wrappers: Vec<guff_ssa::ids::FuncId> = Vec::new();
    for (fid, f) in prog.functions.iter() {
        if f.pkg == Some(ir.pkg) {
            out.push(fid);
        } else if f.pkg.is_none()
            && (is_method_wrapper(&f.name) || is_instantiation_wrapper(f))
            && names_package_func(ir, f)
        {
            wrappers.push(fid);
        }
    }
    // The walk answers two questions: which of `wrappers` count, and which
    // methods of this package's generic types an instance's method set reaches.
    // Most packages have neither, and then there is nothing to ask.
    if wrappers.is_empty() && !declares_generic_methods(ir) {
        return (out, HashSet::new());
    }
    let reach = all_functions_reach(ir, dead);
    out.extend(wrappers.into_iter().filter(|w| reach.funcs.contains(w)));
    (out, reach.instance_methods)
}

/// Whether the body of wrapper `f` names a function of this package, directly
/// or through a `$thunk` / `$bound` that stands for one ([`find_function`]).
///
/// Only such a wrapper can say anything about a function unparam checks. The
/// rest — `wg.Done` as a value, `slices.Sort[[]int]`, a method value of an
/// interface — call something declared elsewhere, or nothing static at all.
fn names_package_func(ir: &buildir::BuildIrResult, f: &guff_ssa::function::Function) -> bool {
    use guff_ssa::instr::InstrData;
    use guff_ssa::value::Value;

    let prog = &ir.prog;
    let local = |fid: guff_ssa::ids::FuncId| {
        let here = |fid| prog.functions.get(fid).pkg == Some(ir.pkg);
        here(fid) || unwrap_method_wrapper(prog, fid).is_some_and(here)
    };
    f.live_blocks().flat_map(|(_, block)| &block.instrs).any(|&iid| {
        let instr = f.instrs.get(iid);
        let mut found = matches!(instr, InstrData::MakeClosure(mc) if local(mc.fn_));
        instr.for_each_operand(|v| {
            if let Value::Function(callee) = v {
                found = found || local(*callee);
            }
        });
        found
    })
}

/// Whether this package declares a generic type with methods, without which
/// [`Reach::instance_methods`] is empty.
fn declares_generic_methods(ir: &buildir::BuildIrResult) -> bool {
    let ta = &ir.prog.type_arena;
    ir.prog.packages.get(ir.pkg).members.values().any(|mem| {
        let guff_ssa::member::MemberData::Type(t) = *mem else {
            return false;
        };
        matches!(ta.get(t), guff_types::arena::TypeData::Named(n)
            if n.type_params().is_some_and(|p| !p.list().is_empty()))
            && guff_types::named::named_num_methods(ta, t) > 0
    })
}

/// go/ssa's instantiation wrapper of a generic function or method (`g[int]`,
/// `(S[int]).m`): what every call or value of an instance names when generics
/// are not instantiated, as under `buildssa`. Its body is `return g(params…)`,
/// so walking it — upstream walks everything `AllFunctions` reaches — fixes
/// the origin's results and gives the origin a call site whose arguments are
/// not constant: `_ = g(1, 2)` leaves `g - result 0 (error) is always nil`
/// unreported, while a `g` called only where `AllFunctions` does not reach
/// keeps it.
fn is_instantiation_wrapper(f: &guff_ssa::function::Function) -> bool {
    f.top_level_origin.is_some()
        && f.synthetic.as_deref().is_some_and(|s| s.starts_with("instantiation wrapper of "))
}

/// What `ssautil.AllFunctions` reaches of this package, read off the built IR
/// without the `&mut Program` that [`guff_ssa::ssautil::all_functions`] needs
/// (`MethodValue` and `RuntimeTypes` intern types and wrappers). Only the
/// functions matter here, not the wrappers `MethodValue` would create for a
/// root: a promotion wrapper's body is a static call of the embedded method,
/// so the embedded method is taken as a root directly.
///
/// The roots, as upstream: every package member function (`init` included);
/// every method of `T` and `*T` for an exported, non-generic named type of the
/// package (the "exported type hack"); every method of every named type in
/// the reflective closure of the types boxed into an interface
/// (`RuntimeTypes`). From there, every function an operand of a live
/// instruction names — static callees, function values, closures, wrappers.
///
/// A statement after a call that cannot return is not live: go/ssa deletes the
/// block, so nothing written there reaches anything. guff keeps the block, so
/// the dead view is applied as in [`CallSites::build`].
fn all_functions_reach(
    ir: &buildir::BuildIrResult,
    dead: Option<&DeadView<'_>>,
) -> Reach {
    use guff_ssa::instr::InstrData;
    use guff_ssa::member::MemberData;
    use guff_ssa::value::Value;
    use guff_types::arena::TypeData;

    let prog = &ir.prog;
    let ta = &prog.type_arena;
    let oa = &prog.object_arena;
    // A type of another package without type arguments: imports are acyclic, so
    // nothing it is made of — fields, embedded types, method signatures — can be
    // declared here, and neither it nor what hangs off it has a method in
    // `method_fn`. (`Box[inner]` from elsewhere can hold a type of ours.)
    let here = prog.packages.get(ir.pkg).type_pkg();
    let is_foreign = |t: guff_types::TypeId| {
        matches!(ta.get(t), TypeData::Named(n) if n.obj().pkg(oa) != Some(here))
            && guff_types::named::named_type_args(ta, t).is_none_or(|a| a.len() == 0)
    };
    // This package's methods, by their `Func` object. A method of another
    // package has no body in this program, so it reaches nothing.
    let mut method_fn: HashMap<guff_types::ObjectId, guff_ssa::ids::FuncId> = HashMap::new();
    for (fid, f) in prog.functions.iter() {
        if f.pkg == Some(ir.pkg) && f.parent.is_none() {
            if let Some(obj) = f.object {
                method_fn.entry(obj).or_insert(fid);
            }
        }
    }

    let mut roots: Vec<guff_ssa::ids::FuncId> = Vec::new();
    // Named types whose whole method set (of `T` and `*T`) is a root, with
    // whether the methods promoted through embedded fields are to be added
    // too. A runtime type's embedded fields are runtime types of their own,
    // so only the exported type hack needs the promotion walk.
    let mut method_types: Vec<MethodType> = Vec::new();
    for mem in prog.packages.get(ir.pkg).members.values() {
        match *mem {
            MemberData::Function(fid) => roots.push(fid),
            MemberData::Type(t) => {
                let TypeData::Named(n) = ta.get(t) else {
                    continue; // aliases are ignored upstream
                };
                if n.type_params().is_some_and(|p| !p.list().is_empty()) {
                    continue;
                }
                let exported = n.obj().name(oa).chars().next().is_some_and(char::is_uppercase);
                if exported && !guff_types::is_interface(ta, t) {
                    method_types.push(MethodType { t, promote: true, wrapped: true, shadow: Vec::new() });
                }
            }
            _ => {}
        }
    }

    // `RuntimeTypes`: `typesinternal.ForEachElement` from every boxed type.
    // `skip` marks the underlying of a named type, whose own method set is
    // empty and which is not itself a runtime type. The signatures of each
    // type's methods are walked too, as `ForEachElement` does — a boxed `T`
    // whose method returns `*inner` makes `inner` a runtime type. This is an
    // over-approximation of `Program::runtime_types`, kept separate because
    // that one needs `&mut Program` (it substitutes instance type arguments
    // and canonicalizes) and this runs on the shared one: here every type
    // argument of an instance is walked, so `generic[notArg]` reaches
    // `notArg` even when no method or field mentions `T` (upstream does not).
    // That only adds roots, so it can only keep unparam quiet.
    {
        // `approx` marks a type reached only through the type-argument walk
        // below — maybe not a runtime type upstream, so it is a root here
        // (quiet) but its methods get no wrapper effect (which would be
        // quieter still, and wrong).
        let mut visited: HashMap<guff_types::TypeId, (bool, bool)> = HashMap::new();
        let mut stack: Vec<(guff_types::TypeId, bool, bool)> =
            prog.make_interface_types().map(|t| (t, false, false)).collect();
        stack.sort_by_cached_key(|(t, _, _)| format!("{t:?}"));
        const MAX_RUNTIME_TYPES: usize = 100_000;
        let push_sig = |stack: &mut Vec<(guff_types::TypeId, bool, bool)>,
                        m: guff_types::ObjectId,
                        approx: bool| {
            if let Some(sig) = m.typ(oa) {
                if guff_types::signature_type_params(ta, sig).is_some_and(|p| !p.list().is_empty()) {
                    return;
                }
                for tup in [
                    guff_types::signature::signature_params(ta, sig),
                    guff_types::signature::signature_results(ta, sig),
                ]
                .into_iter()
                .flatten()
                {
                    stack.push((tup, false, approx));
                }
            }
        };
        while let Some((t, skip, approx)) = stack.pop() {
            if visited.len() > MAX_RUNTIME_TYPES {
                break;
            }
            // Revisit only a type reached in a better way than before: as a
            // runtime type rather than an underlying, or exactly rather than
            // through a type argument.
            let (skip, approx) = match visited.get(&t) {
                Some(&(prev_skip, prev_approx)) => {
                    if (!prev_skip || skip) && (!prev_approx || approx) {
                        continue;
                    }
                    (prev_skip && skip, prev_approx && approx)
                }
                None => (skip, approx),
            };
            visited.insert(t, (skip, approx));
            let resolved = guff_types::alias::unalias_readonly(ta, t);
            if resolved != t {
                stack.push((resolved, skip, approx));
                continue;
            }
            match ta.get(t) {
                TypeData::Named(_) if is_foreign(t) => {}
                TypeData::Named(_) => {
                    if !skip {
                        // A boxed `G[T]` in a generic body is no runtime type
                        // upstream (`emitConv` skips parameterized types);
                        // guff records it, so it stays a root but no wrapper.
                        let wrapped = !approx && !mentions_type_param(ta, oa, t, 0);
                        method_types.push(MethodType { t, promote: false, wrapped, shadow: Vec::new() });
                    }
                    let origin = guff_types::named::named_origin(ta, t);
                    for i in 0..guff_types::named::named_num_methods(ta, origin) {
                        push_sig(&mut stack, guff_types::named::named_method(ta, origin, i), approx);
                    }
                    // An instance's method signatures and fields are the
                    // origin's with the type arguments substituted, and only
                    // the origin's are at hand (an instance's underlying may
                    // not even be expanded). Walking the arguments as well
                    // reaches what the substitution would: `Box[inner]` with
                    // `Get() T` makes `inner` a runtime type upstream.
                    // An argument whose parameter the origin's fields or
                    // method signatures mention is reached exactly; the
                    // others (`generic[notArg]`) only approximately.
                    if let Some(args) = guff_types::named::named_type_args(ta, t) {
                        let tparams = origin_type_params(ta, origin);
                        for i in 0..args.len() {
                            let exact = tparams.get(i).is_some_and(|&tp| {
                                origin_mentions(ta, oa, origin, tp)
                            });
                            stack.push((args.at(i), false, approx || !exact));
                        }
                    }
                    stack.push((t.underlying(ta), true, approx));
                }
                TypeData::Interface(it) => {
                    for i in 0..it.num_explicit_methods() {
                        push_sig(&mut stack, it.explicit_method(i), approx);
                    }
                    for i in 0..it.num_embeddeds() {
                        stack.push((it.embedded_type(i), false, approx));
                    }
                }
                TypeData::Pointer(p) => stack.push((p.elem(), false, approx)),
                TypeData::Slice(sl) => stack.push((sl.elem(), false, approx)),
                TypeData::Array(a) => stack.push((a.elem(), false, approx)),
                TypeData::Chan(c) => stack.push((c.elem(), false, approx)),
                TypeData::Map(m) => {
                    stack.push((m.key(), false, approx));
                    stack.push((m.elem(), false, approx));
                }
                TypeData::Struct(st) => {
                    for i in 0..st.num_fields() {
                        if let Some(ft) = st.field(i).typ(oa) {
                            stack.push((ft, false, approx));
                        }
                    }
                }
                TypeData::Tuple(tp) => {
                    for i in 0..tp.len() {
                        if let Some(vt) = tp.at(i).typ(oa) {
                            stack.push((vt, false, approx));
                        }
                    }
                }
                TypeData::Signature(sig) => {
                    for tup in [sig.params(), sig.results()].into_iter().flatten() {
                        stack.push((tup, false, approx));
                    }
                }
                _ => {}
            }
        }
    }

    // Every method of each such type, the promoted ones through the methods
    // they forward to.
    // Keyed by whether the methods were taken as wrapped, so a type seen
    // first as a plain root and later as a runtime type is not skipped.
    let mut seen_types: HashSet<(guff_types::TypeId, bool)> = HashSet::new();
    let mut instance_methods: HashSet<guff_ssa::ids::FuncId> = HashSet::new();
    while let Some(MethodType { t, promote, wrapped, shadow }) = method_types.pop() {
        let t = guff_types::alias::unalias_readonly(ta, t);
        let t = match ta.get(t) {
            TypeData::Pointer(p) => guff_types::alias::unalias_readonly(ta, p.elem()),
            _ => t,
        };
        if !matches!(ta.get(t), TypeData::Named(_))
            || is_foreign(t)
            || seen_types.contains(&(t, true))
            || !seen_types.insert((t, wrapped))
        {
            continue;
        }
        // For an instance (`G[int]` boxed into `any`) upstream's `MethodValue`
        // yields each method's instantiation wrapper, whose body `return
        // m(recv, params…)` is what reaches the origin's method. Without
        // `&mut Program` no wrapper can be made here, so the origin's method
        // is the root, and what walking the wrapper would have added is
        // recorded instead: see [`Reach::instance_methods`].
        let origin = guff_types::named::named_origin(ta, t);
        let instance = guff_types::named::named_type_args(ta, t).is_some_and(|a| a.len() > 0);
        for i in 0..guff_types::named::named_num_methods(ta, origin) {
            let m = guff_types::named::named_method(ta, origin, i);
            if let Some(&fid) = method_fn.get(&m) {
                roots.push(fid);
                // `methodsOf` reads the method set: a method with type
                // parameters of its own is not in it, and neither is one an
                // outer type's method or field of the same name shadows.
                let generic_method = m.typ(oa).is_some_and(|sig| {
                    guff_types::signature_type_params(ta, sig).is_some_and(|p| !p.list().is_empty())
                });
                if instance
                    && wrapped
                    && !generic_method
                    && !shadow.iter().any(|n| n == m.name(oa))
                {
                    instance_methods.insert(fid);
                }
            }
        }
        if !promote {
            continue;
        }
        if let TypeData::Struct(st) = ta.get(t.underlying(ta)) {
            // Names declared at this depth shadow the deeper ones.
            let mut inner_shadow = shadow.clone();
            for i in 0..guff_types::named::named_num_methods(ta, origin) {
                inner_shadow.push(guff_types::named::named_method(ta, origin, i).name(oa).to_string());
            }
            for i in 0..st.num_fields() {
                inner_shadow.push(st.field(i).name(oa).to_string());
            }
            for i in 0..st.num_fields() {
                let f = st.field(i);
                let embedded = matches!(oa.get(f), guff_types::ObjectData::Var(v) if v.embedded());
                if let (true, Some(ft)) = (embedded, f.typ(oa)) {
                    if !guff_types::is_interface(ta, ft) {
                        method_types.push(MethodType {
                            t: ft,
                            promote: true,
                            wrapped,
                            shadow: inner_shadow.clone(),
                        });
                    }
                }
            }
        }
    }

    let mut seen: HashSet<guff_ssa::ids::FuncId> = HashSet::new();
    roots.sort_unstable_by_key(|&r| guff_ssa::arena::ArenaId::index(r));
    let mut stack = roots;
    while let Some(fid) = stack.pop() {
        if !seen.insert(fid) {
            continue;
        }
        let func = prog.functions.get(fid);
        // The same dead view `CallSites::build` uses: none for a literal
        // written in dead code (its body is a live function of its own) and
        // none for a wrapper or anything else not written in this package.
        let caller_dead = func.parent.is_some()
            && func.decl_pos != guff::NO_POS
            && dead_pos(dead, func.decl_pos);
        let dead = if caller_dead || func.pkg != Some(ir.pkg) { None } else { dead };
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                let instr = func.instrs.get(iid);
                // Upstream builds without debug info, and `f := T.m` alone
                // leaves nothing else behind.
                if matches!(instr, InstrData::DebugRef(_)) {
                    continue;
                }
                if dead_pos(dead, func.pos(iid)) {
                    continue;
                }
                // Nor a phi for `f` if all that reads it is `_ = f`.
                if matches!(instr, InstrData::Phi(p) if p.edges.iter().flatten().any(|e| matches!(e, Value::Function(_))))
                    && !phi_feeds_real_use(func, iid, None)
                {
                    continue;
                }
                if let InstrData::MakeClosure(mc) = instr {
                    stack.push(mc.fn_);
                }
                instr.for_each_operand(|v| {
                    if let Value::Function(w) = v {
                        stack.push(*w);
                    }
                });
            }
        }
    }
    Reach { funcs: seen, instance_methods }
}

/// A named type whose methods [`all_functions_reach`] takes as roots.
struct MethodType {
    t: guff_types::TypeId,
    /// Also the methods promoted through its embedded fields (the exported
    /// type hack; a runtime type's embedded fields are runtime types too).
    promote: bool,
    /// Whether upstream's `MethodValue` gives an instance's methods their
    /// instantiation wrappers here — see [`Reach::instance_methods`].
    wrapped: bool,
    /// Method and field names declared by the outer types this one is
    /// embedded in, which hide its methods of the same name.
    shadow: Vec<String>,
}

/// Whether `t` mentions a type parameter anywhere (`isParameterized`).
fn mentions_type_param(
    ta: &guff_types::TypeArena,
    oa: &guff_types::ObjectArena,
    t: guff_types::TypeId,
    depth: usize,
) -> bool {
    use guff_types::arena::TypeData;
    if depth > 32 {
        return false;
    }
    let t = guff_types::alias::unalias_readonly(ta, t);
    let rec = |x: guff_types::TypeId| mentions_type_param(ta, oa, x, depth + 1);
    match ta.get(t) {
        TypeData::TypeParam(_) => true,
        TypeData::Named(_) => guff_types::named::named_type_args(ta, t)
            .is_some_and(|args| (0..args.len()).any(|i| rec(args.at(i)))),
        TypeData::Pointer(p) => rec(p.elem()),
        TypeData::Slice(sl) => rec(sl.elem()),
        TypeData::Array(a) => rec(a.elem()),
        TypeData::Chan(c) => rec(c.elem()),
        TypeData::Map(m) => rec(m.key()) || rec(m.elem()),
        TypeData::Struct(st) => (0..st.num_fields()).any(|i| st.field(i).typ(oa).is_some_and(rec)),
        TypeData::Tuple(tp) => (0..tp.len()).any(|i| tp.at(i).typ(oa).is_some_and(rec)),
        TypeData::Signature(sig) => [sig.params(), sig.results()].into_iter().flatten().any(rec),
        _ => false,
    }
}

/// The type parameters a generic type declares.
fn origin_type_params(ta: &guff_types::TypeArena, origin: guff_types::TypeId) -> Vec<guff_types::TypeId> {
    match ta.get(origin) {
        guff_types::arena::TypeData::Named(n) => {
            n.type_params().map(|p| p.list().to_vec()).unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// Whether generic type `origin`'s underlying type or the signature of one of
/// its methods (those without type parameters of their own, as
/// `ForEachElement` walks) mentions its type parameter `tp`.
fn origin_mentions(
    ta: &guff_types::TypeArena,
    oa: &guff_types::ObjectArena,
    origin: guff_types::TypeId,
    tp: guff_types::TypeId,
) -> bool {
    // A method's receiver type parameters are its own, distinct from the
    // type declaration's: match by position.
    let Some(index) = origin_type_params(ta, origin).iter().position(|&x| x == tp) else {
        return false;
    };
    if guff_types::is_parameterized(ta, oa, &[tp], origin.underlying(ta)) {
        return true;
    }
    (0..guff_types::named::named_num_methods(ta, origin)).any(|i| {
        let m = guff_types::named::named_method(ta, origin, i);
        let Some(sig) = m.typ(oa) else {
            return false;
        };
        if guff_types::signature_type_params(ta, sig).is_some_and(|p| !p.list().is_empty()) {
            return false;
        }
        let Some(rtp) = guff_types::signature::signature_recv_type_params(ta, sig)
            .and_then(|p| p.list().get(index).copied())
        else {
            return false;
        };
        [
            guff_types::signature::signature_params(ta, sig),
            guff_types::signature::signature_results(ta, sig),
        ]
        .into_iter()
        .flatten()
        .any(|tup| guff_types::is_parameterized(ta, oa, &[rtp], tup))
    })
}

/// What [`all_functions_reach`] found.
struct Reach {
    funcs: HashSet<guff_ssa::ids::FuncId>,
    /// Methods of a generic type that `AllFunctions` reaches through an
    /// instance's method set (`G[int]` boxed into `any`, an embedded `e[int]`
    /// of an exported type), i.e. through a method instantiation wrapper
    /// `(G[int]).m` that guff's shared IR does not have. The wrapper's body is
    /// `return (G[T]).m(recv, params…)`, which upstream walks: one call site
    /// whose arguments are the wrapper's parameters (never constant) and whose
    /// value is used, and — when no result needs a type coercion — a `return
    /// m()` that fixes `m`'s results (`resultsRequiredBy`). See
    /// [`CallSites::opaque`] and [`instance_wrapper_returns_call`].
    instance_methods: HashSet<guff_ssa::ids::FuncId>,
}

/// Whether the instantiation wrapper of the generic method `fid` returns the
/// call of `fid` itself, so that `callExtract` finds it: go/ssa's
/// `buildInstantiationWrapper` coerces each result to the instance's type, and
/// a coercion is a no-op only when the origin's result type does not mention
/// the receiver's type parameters (`error` stays, `T` or `[]T` becomes a
/// `ChangeType`). A method with no results returns nothing to extract.
fn instance_wrapper_returns_call(
    prog: &guff_ssa::program::Program,
    fid: guff_ssa::ids::FuncId,
) -> bool {
    let ta = &prog.type_arena;
    let oa = &prog.object_arena;
    let Some(sig) = prog.functions.get(fid).signature else {
        return false;
    };
    let tparams: Vec<guff_types::TypeId> = guff_types::signature::signature_recv_type_params(ta, sig)
        .map(|p| p.list().to_vec())
        .unwrap_or_default();
    let Some(results) = guff_types::signature::signature_results(ta, sig) else {
        return false;
    };
    let guff_types::arena::TypeData::Tuple(tup) = ta.get(results) else {
        return false;
    };
    if tup.len() == 0 {
        return false;
    }
    (0..tup.len()).all(|i| {
        tup.at(i).typ(oa).is_some_and(|t| {
            !guff_types::infer::is_parameterized(ta, oa, &tparams, t)
        })
    })
}

impl<'a> SsaFuncs<'a> {
    fn build(
        ir: &'a buildir::BuildIrResult,
        files: &'a [guff::ast::File],
        dead: Option<&DeadView<'_>>,
    ) -> Self {
        let mut by_object = std::collections::HashMap::new();
        for &fid in ir.src_funcs_with_methods() {
            if let Some(obj) = ir.prog.functions.get(fid).object {
                by_object.entry(obj).or_insert(fid);
            }
        }
        let mut call_by_pos = std::collections::HashMap::new();
        for file in files {
            walk::inspect(NodeRef::File(file), |n| {
                match n {
                    Some(NodeRef::CallExpr(call)) => {
                        call_by_pos.insert(call.lparen.0 as u32, call);
                    }
                    Some(NodeRef::DeferStmt(d)) => {
                        call_by_pos.insert(d.defer_.0 as u32, &d.call);
                    }
                    Some(NodeRef::GoStmt(g)) => {
                        call_by_pos.insert(g.go_.0 as u32, &g.call);
                    }
                    _ => {}
                }
                true
            });
        }
        // Every anonymous function of this package, by the position of its
        // `func` keyword — which is what the builder records as `decl_pos` and
        // what the AST side has in `lit.ty.func`.
        //
        // Walking `prog.functions` rather than `src_funcs_with_methods()` is
        // deliberate: that list starts from named functions, so it omits the
        // synthesized package `init` and everything under it, and a literal in
        // a package-level `var` initializer lives exactly there. Upstream
        // reaches it (`ssautil.AllFunctions`) and names it `init$1`.
        let mut lit_names = std::collections::HashMap::new();
        let mut lit_funcs = std::collections::HashMap::new();
        for (fid, f) in ir.prog.functions.iter() {
            if f.pkg != Some(ir.pkg) || f.parent.is_none() {
                continue;
            }
            if f.decl_pos != guff::NO_POS {
                lit_names.insert(f.decl_pos.0 as u32, rel_string(&ir.prog, fid));
                lit_funcs.insert(f.decl_pos.0 as u32, fid);
            }
        }
        let (pkg_funcs, instance_methods) = package_funcs(ir, dead);
        let captured = captured_funcs(&ir.prog, &pkg_funcs);
        let mut required = collect_required(ir, &pkg_funcs, &captured);
        required.results.extend(
            instance_methods
                .iter()
                .copied()
                .filter(|&fid| instance_wrapper_returns_call(&ir.prog, fid)),
        );
        let mut sites = CallSites::build(ir, &pkg_funcs, &captured, dead);
        sites.opaque = instance_methods;
        SsaFuncs {
            prog: &ir.prog,
            by_object,
            sites,
            results_required: required.results,
            params_required: required.params,
            sign_required: required.sign,
            call_by_pos,
            lit_names,
            lit_funcs,
        }
    }

    /// The IR function for the literal whose `func` keyword is at `pos`.
    fn lit_func(&self, pos: guff::Pos) -> Option<guff_ssa::ids::FuncId> {
        self.lit_funcs.get(&(pos.0 as u32)).copied()
    }

    /// go/ssa's name for the literal whose `func` keyword is at `pos`.
    ///
    /// Upstream prints `fn.Name()`, so a literal is reported as
    /// `<enclosing>$<n>` — never as a placeholder. guff used the string
    /// "<func literal>", which no golangci-lint output can contain, so every
    /// such finding was a guaranteed mismatch. Nothing caught it because the
    /// fixture had no literal in it.
    fn lit_name(&self, pos: guff::Pos) -> Option<&str> {
        self.lit_names.get(&(pos.0 as u32)).map(String::as_str)
    }

    fn func_for(
        &self,
        pass: &Pass<'_>,
        fd: &FuncDecl,
    ) -> Option<(guff_ssa::ids::FuncId, &guff_ssa::function::Function)> {
        let info = pass.types_info()?;
        let obj = (*info.defs.get(&fd.name.id)?)?;
        let fid = *self.by_object.get(&obj)?;
        Some((fid, self.prog.functions.get(fid)))
    }

    /// What upstream sees at a **variadic** parameter.
    ///
    /// go/ssa packs the variadic tail into a fresh slice, so `call.Args[pos]`
    /// is that slice: an untyped `nil` constant when the tail is empty, and an
    /// `*ssa.Slice` — never a constant — as soon as anything is passed. guff
    /// deliberately does not build the slice (see `guff_ssa::builder::call`,
    /// which passes the tail through individually and records `f(a, xs...)` in
    /// `CallCommon::ellipsis`), so the same answer has to be read off the
    /// argument count and that flag instead.
    ///
    /// Skipping the parameter outright — what guff did, to keep thanos's
    /// `zLabelSetFromStrings("a", "1")` from reading its first *argument* as
    /// the parameter's constant — also lost `count always receives nil` for
    /// every helper whose variadic tail no caller ever fills (fiber's
    /// `testClient`).
    fn variadic_nil_at(
        &self,
        sites: &[(guff_ssa::ids::FuncId, guff_ssa::ids::InstrId, bool)],
        ssa_pos: usize,
    ) -> Option<String> {
        use guff_ssa::instr::InstrData;

        for &(caller, iid, _) in sites {
            let caller_fn = go_ssa_body(self.prog, caller);
            let common = match caller_fn.instrs.get(iid) {
                InstrData::Call(c) => &c.call,
                InstrData::Go(g) => &g.call,
                InstrData::Defer(d) => &d.call,
                _ => return None,
            };
            if common.ellipsis {
                // `f(xs...)` hands the slice straight through, so it is a
                // constant only when the spread value itself is `nil`.
                let arg = *common.args.get(ssa_pos)?;
                let cid = const_of(self.prog, caller_fn, arg)?;
                let (_, repr) = const_repr(self.prog, self.prog.constants.get(cid));
                if repr != "nil" {
                    return None;
                }
            } else if common.args.len() != ssa_pos {
                // Something was passed: upstream's packed slice is an
                // `*ssa.Slice`, which is not a constant.
                return None;
            }
        }
        // Upstream's `origArg` is empty for a parameter that was not given, so
        // the message is the bare value with no source spelling beside it.
        Some("nil".to_string())
    }

    /// The constant argument every call site passes at `ssa_pos`, described as
    /// upstream describes it: the source spelling when every site writes it the
    /// same way, and the value in parentheses when the two differ.
    fn const_received_at(
        &self,
        sites: &[(guff_ssa::ids::FuncId, guff_ssa::ids::InstrId, bool)],
        ssa_pos: usize,
        ast_pos: usize,
    ) -> Option<String> {
        use guff_ssa::instr::InstrData;

        let mut seen: Option<guff_ssa::ids::ConstId> = None;
        let mut seen_orig: Option<String> = None;
        let mut first = true;
        for &(caller, iid, _) in sites {
            let caller_fn = go_ssa_body(self.prog, caller);
            let common = match caller_fn.instrs.get(iid) {
                InstrData::Call(c) => &c.call,
                InstrData::Go(g) => &g.call,
                InstrData::Defer(d) => &d.call,
                _ => return None,
            };
            if ssa_pos >= common.args.len() {
                return None;
            }
            let cnst = const_of(self.prog, caller_fn, common.args[ssa_pos])?;
            let orig = self
                .call_by_pos
                .get(&(caller_fn.pos(iid).0 as u32))
                .and_then(|call| call.args.get(ast_pos))
                .map(arg_text)
                .unwrap_or_default();
            if first {
                seen = Some(cnst);
                seen_orig = Some(orig);
                first = false;
            } else {
                if !consts_equal(self.prog, seen, Some(cnst)) {
                    return None;
                }
                if seen_orig.as_deref() != Some(orig.as_str()) {
                    seen_orig = Some(String::new());
                }
            }
        }
        let cid = seen?;
        let (_, repr) = const_repr(self.prog, self.prog.constants.get(cid));
        match seen_orig {
            Some(orig) if !orig.is_empty() && orig != repr => Some(format!("{orig} ({repr})")),
            _ => Some(repr),
        }
    }

    fn result_types(&self, func: &guff_ssa::function::Function) -> Vec<guff_types::TypeId> {
        let Some(sig) = func.signature else {
            return Vec::new();
        };
        let arena = &self.prog.type_arena;
        let results = guff_types::signature::signature_results(arena, sig);
        let n = guff_types::tuple::tuple_len(arena, results);
        let Some(results) = results else {
            return Vec::new();
        };
        (0..n)
            .filter_map(|i| {
                guff_types::tuple::tuple_at(arena, results, i).typ(&self.prog.object_arena)
            })
            .collect()
    }
}

fn check_func_lit(
    pass: &Pass<'_>,
    lit: &FuncLit,
    value_lits: &HashSet<u32>,
    ssa: Option<&SsaFuncs<'_>>,
    dead: Option<&DeadView<'_>>,
    pending: &mut Vec<(u32, String)>,
) {
    // Upstream names the literal after its enclosing function (`l1$1`). Without
    // the SSA name there is nothing truthful to print, and a placeholder can
    // only produce a finding golangci-lint never emits — so stay silent.
    let Some(name) = ssa.and_then(|s| s.lit_name(lit.ty.func)) else {
        return;
    };
    let name = name.to_string();
    // A literal in a statement nothing reaches is checked too, since unparam
    // 2fa3d841b0c8: go/ssa builds it into an unreachable block (deleted later,
    // so `ssautil.AllFunctions` never reached it), but its `AnonFuncs` entry
    // stays, and `addSrcFunc` now walks `AnonFuncs` from every declared func.
    // (Under 2.12.2 thanos's `TestProxyStoreWithTSDBSelector_Acceptance`, whose
    // body begins with `t.Skip`, was seven findings guff had to decline.)
    //
    // Such a literal is a function of its own upstream, live from its entry;
    // the enclosing function's dead range covers all of its body, which would
    // make every use of a parameter look unreachable. So the dead view is not
    // applied to it. (What that gives up: a `panic` *inside* the dead literal
    // no longer hides the statements after it.)
    let dead = dead.filter(|d| !d.is_dead(lit.ty.func));
    let lit_fid = ssa.and_then(|s| s.lit_func(lit.ty.func));
    match (ssa, lit_fid) {
        // With the IR in hand, ask `signRequiredBy` the way upstream does.
        (Some(ssa), Some(fid)) => {
            if ssa.sign_required.contains(&fid) {
                return;
            }
        }
        // Without it, fall back to the syntactic guess. It is stricter than
        // upstream (it pins a literal assigned to a plain local, which upstream
        // does not), and being stricter can only cost findings, never invent
        // them.
        _ => {
            if value_lits.contains(&func_lit_key(lit)) {
                return;
            }
        }
    }
    let Some(params) = &lit.ty.params else {
        return;
    };
    // Upstream runs `checkFunc` — and so `dummyImpl`, and the two result
    // families — over literals just as it does over declared functions. guff
    // only ever ran the parameter family here, so `result 0 (error) is always
    // nil` could not be reported for a func literal at all.
    let mut ir_decided_stub = false;
    let mut param_ir = None;
    let mut always_const: Vec<Option<String>> = Vec::new();
    if let (Some(ssa), Some(fid)) = (ssa, lit_fid) {
        let func = go_ssa_body(ssa.prog, fid);
        param_ir = Some(ParamIr::new(ssa.prog, func, fid, dead.map(|d| d.flow)));
        if dummy_impl(ssa.prog, func, dead.map(|d| d.flow)) {
            return;
        }
        ir_decided_stub = true;
        let fields = result_fields(&lit.ty);
        let types = ssa.result_types(func);
        if fields.len() == types.len() && !ssa.results_required.contains(&fid) {
            check_constant_results(ssa.prog, func, &name, &fields, &types, dead, pending);
            check_unused_results(
                ssa.prog, &ssa.sites, fid, func, &name, &fields, &types, dead, pending,
            );
        }
        if ssa.params_required.contains(&fid) {
            return; // we can't change the params
        }
        always_const = always_received_consts(ssa, fid, &lit.ty, false);
    }
    check_params(
        &name,
        &params.list,
        &lit.body,
        &always_const,
        dead,
        ir_decided_stub,
        &|id| zero_size_param(pass, id),
        &|id| code::object_of(pass, id),
        param_ir.as_ref(),
        pending,
    );
}

/// unparam 2fa3d841b0c8 `linknameDoc`: the funcs whose doc comment carries a
/// `//go:linkname ` directive, by name position. The analysis AST has no
/// comments, so the doc is the reparsed group ending on the line just above
/// the `func` keyword — go/parser's lead comment.
fn linknamed_funcs(pass: &Pass<'_>, file: &guff::ast::File) -> HashSet<u32> {
    let mut out = HashSet::new();
    if !guff_analysis::comments::file_source_contains(pass, file, b"//go:linkname ") {
        return out;
    }
    let groups = guff_analysis::comments::file_comments(pass, file);
    let fset = pass.fset();
    for decl in &file.decls {
        let Decl::FuncDecl(fd) = decl else { continue };
        let func_pos = fd.ty.pos();
        let func_line = fset.position(func_pos).line;
        let doc = groups
            .iter()
            .filter(|g| g.end().0 <= func_pos.0)
            .last()
            .filter(|g| fset.position(g.end()).line + 1 == func_line);
        if doc.is_some_and(|g| g.list.iter().any(|c| c.text.starts_with("//go:linkname "))) {
            out.insert(fd.name.pos().0 as u32);
        }
    }
    out
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "unparam requires inspect analyzer".to_string())?;

    let opts = pass
        .settings::<UnparamOptions>("unparam")
        .copied()
        .unwrap_or_default();

    let files = pass.files();
    let (call_fun_ids, value_lits) = collect_call_sites(files);
    let sign_required = collect_sign_required_funcs(pass, files, &call_fun_ids);
    let sign_required_methods = collect_sign_required_methods(files, &call_fun_ids);
    let interface_methods = collect_interface_methods(files);
    let types_implementing = collect_types_implementing(pass);
    let decl_counts = std::cell::OnceCell::new();
    // `ctrlflow` answers "does this callee ever return?"; `DeadCode` turns that
    // into the source ranges upstream's IR drops. Both are absent only when the
    // package has no type information, and then nothing is dead.
    let flow = pass.result_of::<CtrlFlowResult>(ctrlflow::analyzer());
    let dead_code = match (flow, pass.types_info()) {
        (Some(flow), Some(info)) => Some((DeadCode::build(flow, info, files), flow, info)),
        _ => None,
    };
    let dead = dead_code
        .as_ref()
        .map(|(code, flow, info)| DeadView { code, flow, info });
    let dead = dead.as_ref();

    let ir = pass.result_of::<buildir::BuildIrResult>(buildir::analyzer());
    let ssa = ir.as_ref().map(|ir| SsaFuncs::build(ir, files, dead));

    let mut pending: Vec<(u32, String)> = Vec::new();
    for file in files {
        let linknamed = linknamed_funcs(pass, file);
        for decl in &file.decls {
            let Decl::FuncDecl(fd) = decl else {
                continue;
            };
            // `c.linknamed[fn.Pos()]`: the signature cannot change.
            if linknamed.contains(&(fd.name.pos().0 as u32)) {
                continue;
            }
            check_func_decl(
                pass,
                fd,
                opts.check_exported,
                &sign_required,
                &sign_required_methods,
                &interface_methods,
                &types_implementing,
                &decl_counts,
                ssa.as_ref(),
                dead,
                &mut pending,
            );
        }
        walk::inspect(NodeRef::File(file), |n| {
            let Some(NodeRef::FuncLit(lit)) = n else {
                return true;
            };
            check_func_lit(pass, lit, &value_lits, ssa.as_ref(), dead, &mut pending);
            true
        });
    }

    // Upstream returns `c.issues` sorted by position, and golangci-lint's
    // uniq-by-line keeps the first issue reported on a line. Emitted in check
    // order instead (result families before parameters), a line carrying both
    // `result 0 … is never used` and `x is unused` kept the result finding
    // where upstream keeps the parameter one (argo-rollouts
    // `newInvalidSpecCondition`). Within one file the position is the offset,
    // which is all uniq-by-line compares.
    pending.sort_by_key(|&(pos, _)| pos);
    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "unparam",
        doc: "Reports unused function parameters",
        url: "https://github.com/mvdan/unparam",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![
            inspect::analyzer(),
            buildir::analyzer(),
            ctrlflow::analyzer(),
        ],
        fact_types: vec![],
    })
}
