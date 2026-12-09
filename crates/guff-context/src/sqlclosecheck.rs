//! Port of [`github.com/ryanrolds/sqlclosecheck`](https://github.com/ryanrolds/sqlclosecheck)
//! v0.6.0 as golangci-lint 2.15.0 runs it: `analyzer.NewDeferOnlyAnalyzer()`
//! (`pkg/analyzer/defer_only.go`; golangci exposes no settings).
//!
//! Checks that `sql.Rows` / `sql.Stmt` / `sqlx.NamedStmt` / pgx `Rows` are
//! closed, and that `Close` uses `defer`.
//!
//! Upstream walks `buildssa`'s `SrcFuncs` and follows SSA referrers from every
//! call with a target result. This port does the same over the shared
//! `buildir` program, function for function (`getTargetTypesValues`,
//! `checkClosed`, `getAction`, `checkDeferred`), so it inherits upstream's
//! shape rules and quirks: passing the value to any call that is not a method
//! of a target type settles it when that call is its *last* referrer, a φ or an
//! interface conversion settles it the same way, a store into a struct field
//! settles it while a store into a slice, map or global does not, and a
//! deferred function settles it when *any* of its blocks closes *anything* of
//! a target type.
//!
//! Differences between the two SSA forms that this code accounts for:
//! - buildir is built in debug mode and buildssa is not: every referrer list
//!   and block walk skips `DebugRef` ([`refs`], [`instrs`]).
//! - guff passes a variadic tail unpacked where go/ssa packs it into one slice:
//!   a value in the tail is referred to by a `Store` into the varargs array
//!   there, not by the call ([`go_refs`], [`Ref::PackedStore`]). That
//!   includes `append`'s tail.
//! - A φ that only a `DebugRef` keeps alive is dead in buildssa
//!   ([`phi_live_without_debug`]).
//! - Referrer order is go/ssa's: guff-ssa's lift keeps the order its rename
//!   walk appends in (`keep_rename_order`), which `checkClosed`'s "last
//!   referrer" depends on.
//! - Recursion into a function body is cut on a cycle: upstream overflows the
//!   stack on a deferred helper that defers itself.
//!
//! A package that does not **directly** import a checked package is not
//! checked for it — see [`target_types`].

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff_analysis::passes::buildir::{self, BuildIrResult};
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_ssa::emit::static_callee;
use guff_ssa::function::Function;
use guff_ssa::ids::{FuncId, InstrId};
use guff_ssa::instr::{CallCommon, InstrData};
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::alias::unalias_readonly;
use guff_types::arena::{ObjectData, TypeData, TypeId};
use guff_types::signature::{signature_params, signature_recv, signature_variadic};
use guff_types::tuple::{tuple_at, tuple_len};

const SQL_PACKAGES: &[&str] = &[
    "database/sql",
    "github.com/jmoiron/sqlx",
    "github.com/jackc/pgx/v5",
    "github.com/jackc/pgx/v5/pgxpool",
];

const ROWS_NAME: &str = "Rows";
const STMT_NAME: &str = "Stmt";
const NAMED_STMT_NAME: &str = "NamedStmt";
const CLOSE_METHOD: &str = "Close";
const MSG_NOT_CLOSED: &str = "Rows/Stmt/NamedStmt was not closed";
const MSG_USE_DEFER: &str = "Close should use defer";

fn cut_vendor(path: &str) -> &str {
    if let Some(idx) = path.rfind("/vendor/") {
        &path[idx + "/vendor/".len()..]
    } else if let Some(rest) = path.strip_prefix("vendor/") {
        rest
    } else {
        path
    }
}

/// `action`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Unhandled,
    Handled,
    Returned,
    Passed,
    Closed,
    UnvaluedDefer,
    NoOp,
}

/// One entry of a go/ssa referrer list or block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ref {
    Instr(InstrId),
    /// The `Store` go/ssa emits to put a variadic-tail argument into the
    /// varargs array. Its address is an `IndexAddr` whose only referrer is
    /// that store, so every arm that looks at it falls through.
    PackedStore,
}

/// `*v.Referrers()` as buildssa leaves them: no `DebugRef`s, and no φ that
/// only a `DebugRef` kept alive ([`phi_live_without_debug`]).
fn refs(f: &Function, v: Value) -> Vec<InstrId> {
    guff_analysis::referrers(f, v)
        .iter()
        .copied()
        .filter(|&iid| match f.instrs.get(iid) {
            InstrData::DebugRef(_) => false,
            InstrData::Phi(_) => phi_live_without_debug(f, iid),
            _ => true,
        })
        .collect()
}

/// Whether go/ssa's lift would keep the φ `phi` when it builds without debug
/// info, as buildssa does.
///
/// `removeDeadPhis` keeps a lifted φ only if something other than a φ reads
/// it, directly or through other φs. buildir is built in debug mode, where a
/// `DebugRef` counts as such a reader, so `var rows *sql.Rows` assigned in
/// both arms of an `if` and then never read keeps a φ here that buildssa
/// drops — and a φ referrer settles the rows (`actionPassed`).
/// The `&&`/`||` φs go/ssa always keeps are read by their `If`.
fn phi_live_without_debug(f: &Function, phi: InstrId) -> bool {
    let mut seen = HashSet::new();
    let mut stack = vec![phi];
    while let Some(p) = stack.pop() {
        if !seen.insert(p) {
            continue;
        }
        for &r in guff_analysis::referrers(f, Value::Instr(p)) {
            match f.instrs.get(r) {
                InstrData::DebugRef(_) => {}
                InstrData::Phi(_) => stack.push(r),
                _ => return true,
            }
        }
    }
    false
}

/// `b.Instrs` without `DebugRef`s.
fn instrs(f: &Function, blk: &[InstrId]) -> Vec<Ref> {
    blk.iter()
        .copied()
        .filter(|&iid| !matches!(f.instrs.get(iid), InstrData::DebugRef(_)))
        .map(Ref::Instr)
        .collect()
}

/// `v.Referrers() == nil`: go/ssa keeps no referrers for constants, globals,
/// builtins and package-level functions.
fn has_nil_referrers(prog: &Program, v: Value) -> bool {
    match v {
        Value::Const(_) | Value::Global(_) | Value::Builtin(_) => true,
        Value::Function(fid) => prog.functions.get(fid).parent.is_none(),
        Value::Instr(_) | Value::Param(_) | Value::FreeVar(_) => false,
    }
}

/// `v.Name()`.
fn value_name<'p>(prog: &'p Program, f: &'p Function, v: Value) -> &'p str {
    match v {
        Value::Function(fid) => &prog.functions.get(fid).name,
        Value::Param(p) => &f.params.get(p).name,
        Value::FreeVar(fv) => &f.freevars.get(fv).name,
        Value::Global(g) => &prog.globals.get(g).name,
        Value::Builtin(b) => &prog.builtins.get(b).name,
        // `tN` and constant literals: never `Close`.
        Value::Instr(_) | Value::Const(_) => "",
    }
}

/// The common call part of a `Call`, `Defer` or `Go`.
fn call_common(d: &InstrData) -> Option<&CallCommon> {
    match d {
        InstrData::Call(c) => Some(&c.call),
        InstrData::Defer(c) => Some(&c.call),
        InstrData::Go(c) => Some(&c.call),
        _ => None,
    }
}

/// The index of the first argument go/ssa packs into the variadic slice, when
/// it packs one.
///
/// guff passes a variadic tail unpacked; go/ssa allocates a `[N]T` array,
/// stores each tail argument into it and passes `t[:]` (`nil:[]T` for an empty
/// tail).
fn packed_from(prog: &Program, f: &Function, common: &CallCommon) -> Option<usize> {
    if common.ellipsis {
        return None;
    }
    if let Value::Builtin(b) = common.value {
        // go/ssa's `builtin` handles the others itself; `append` falls through
        // to `setCall` with go/types' variadic signature and is packed like
        // any call: `append(out, rows)` stores `rows` into a `[1]T`.
        return (prog.builtins.get(b).name == "append").then_some(1);
    }
    let sig = match common.method {
        Some(m) => m.typ(&prog.object_arena),
        None => Some(value_type_of(prog, f, common.value)),
    }?;
    let types = &prog.type_arena;
    let sig = sig.underlying(types);
    if !matches!(types.get(sig), TypeData::Signature(_)) || !signature_variadic(types, sig) {
        return None;
    }
    // A static call of a method function passes the receiver first.
    let recv = usize::from(common.method.is_none() && signature_recv(types, sig).is_some());
    Some(tuple_len(types, signature_params(types, sig)).saturating_sub(1) + recv)
}

/// `*v.Referrers()` as go/ssa lists them.
///
/// guff's lift keeps go/ssa's order (users in the order the dominator-tree
/// walk reaches their loads; `checkClosed` decides on the *last* one). What
/// differs is the variadic tail: go/ssa refers to a value there through the
/// `Store` that puts it into the varargs array, so each such operand becomes a
/// [`Ref::PackedStore`] in its place. A call appears once per operand, in
/// operand order (value, then arguments), and the n-th time it appears stands
/// for the n-th of those operands that is `v`.
fn go_refs(prog: &Program, f: &Function, v: Value) -> Vec<Ref> {
    let raw = refs(f, v);
    let mut seen: HashMap<InstrId, usize> = HashMap::new();
    raw.into_iter()
        .map(|iid| {
            let Some(c) = call_common(f.instrs.get(iid)) else {
                return Ref::Instr(iid);
            };
            let Some(k) = packed_from(prog, f, c) else {
                return Ref::Instr(iid);
            };
            let n = seen.entry(iid).or_default();
            let occ = *n;
            *n += 1;
            // Operand positions holding `v`: 0 is the callee value, i + 1 is
            // argument i.
            let pos = std::iter::once(c.value)
                .chain(c.args.iter().copied())
                .enumerate()
                .filter(|&(_, a)| a == v)
                .map(|(p, _)| p)
                .nth(occ);
            match pos {
                Some(p) if p > k => Ref::PackedStore,
                _ => Ref::Instr(iid),
            }
        })
        .collect()
}

/// go/ssa's `call.Args[0]`, when there is one that is not the packed varargs
/// slice.
fn go_first_arg(prog: &Program, f: &Function, common: &CallCommon) -> Option<Value> {
    if packed_from(prog, f, common) == Some(0) {
        return None;
    }
    common.args.first().copied()
}

struct Runner<'a> {
    prog: &'a Program,
    /// `*types.Named` targets: each package's `Rows`.
    named: Vec<TypeId>,
    /// `*types.Pointer` targets, by element: `*Rows`, `*Stmt`, `*NamedStmt`.
    ptr_elems: Vec<TypeId>,
    /// Functions whose blocks `checkClosed` / `checkDeferred` is walking.
    walking: HashSet<FuncId>,
    pending: Vec<(u32, &'static str)>,
}

impl Runner<'_> {
    /// [`go_refs`] of `v` in function `fid`.
    fn refs_of(&mut self, fid: FuncId, v: Value) -> Vec<Ref> {
        let prog = self.prog;
        go_refs(prog, prog.functions.get(fid), v)
    }

    /// `isTargetType`: `types.Identical` against one of the targets.
    fn is_target(&self, t: TypeId) -> bool {
        let types = &self.prog.type_arena;
        let t = unalias_readonly(types, t);
        if self.named.contains(&t) {
            return true;
        }
        match types.get(t) {
            TypeData::Pointer(p) => self.ptr_elems.contains(&unalias_readonly(types, p.elem())),
            _ => false,
        }
    }

    /// `getTargetTypesValues`. One entry per (result, target, referrer) match,
    /// as upstream.
    fn target_values(&mut self, fid: FuncId, iid: InstrId) -> Vec<Value> {
        let prog = self.prog;
        let f = prog.functions.get(fid);
        let InstrData::Call(call) = f.instrs.get(iid) else {
            return Vec::new();
        };
        let types = &prog.type_arena;
        let results: Vec<TypeId> = match types.get(call.typ) {
            TypeData::Tuple(_) => (0..tuple_len(types, Some(call.typ)))
                .filter_map(|i| tuple_at(types, call.typ, i).typ(&prog.object_arena))
                .collect(),
            _ => vec![call.typ],
        };
        let mut out = Vec::new();
        for rt in results {
            // Targets are distinct types, so at most one of them is identical
            // to `rt`; the per-target loop collapses to this test.
            if !self.is_target(rt) {
                continue;
            }
            let rt = unalias_readonly(types, rt);
            let list = self.refs_of(fid, Value::Instr(iid));
            let same = |t: TypeId| unalias_readonly(types, t) == rt || self.same_target(t, rt);
            for r in list {
                let Ref::Instr(c_ref) = r else {
                    continue;
                };
                let d = f.instrs.get(c_ref);
                match d {
                    InstrData::Call(c) => {
                        if let Some(a0) = go_first_arg(prog, f, &c.call) {
                            if same(value_type_of(prog, f, a0)) {
                                out.push(a0);
                            }
                        }
                    }
                    _ if d.is_value() => {
                        if d.result_type().is_some_and(same) {
                            out.push(Value::Instr(c_ref));
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// `types.Identical(t, tt)` for a target `tt`: pointers are interned per
    /// arena entry, so compare their elements.
    fn same_target(&self, t: TypeId, tt: TypeId) -> bool {
        let types = &self.prog.type_arena;
        let t = unalias_readonly(types, t);
        match (types.get(t), types.get(tt)) {
            (TypeData::Pointer(a), TypeData::Pointer(b)) => {
                unalias_readonly(types, a.elem()) == unalias_readonly(types, b.elem())
            }
            _ => false,
        }
    }

    /// `checkClosed`.
    fn check_closed(&mut self, fid: FuncId, list: &[Ref]) -> bool {
        let n = list.len();
        for (idx, &r) in list.iter().enumerate() {
            match self.action(fid, r) {
                Action::Closed | Action::Returned | Action::Handled => return true,
                // Passed and not used after.
                Action::Passed if n == idx + 1 => return true,
                _ => {}
            }
        }
        false
    }

    /// `checkClosed` over every block of `g` (the `for _, b := range f.Blocks`
    /// loops of `getAction`).
    fn any_block_closes(&mut self, g: FuncId) -> bool {
        if !self.walking.insert(g) {
            return false;
        }
        let prog = self.prog;
        let gf = prog.functions.get(g);
        let mut hit = false;
        for (_, b) in gf.live_blocks() {
            if self.check_closed(g, &instrs(gf, &b.instrs)) {
                hit = true;
                break;
            }
        }
        self.walking.remove(&g);
        hit
    }

    /// `getAction`.
    fn action(&mut self, fid: FuncId, r: Ref) -> Action {
        let Ref::Instr(iid) = r else {
            return Action::Unhandled;
        };
        let prog = self.prog;
        let f = prog.functions.get(fid);
        match f.instrs.get(iid) {
            InstrData::Defer(d) => {
                if value_name(prog, f, d.call.value) == CLOSE_METHOD {
                    return Action::Closed;
                }
                if let Some(m) = d.call.method {
                    if m.name(&prog.object_arena) == CLOSE_METHOD {
                        return Action::Closed;
                    }
                } else if let Value::Function(g) = d.call.value {
                    // If it is a deferred function, go further down the call
                    // chain.
                    if self.any_block_closes(g) {
                        return Action::Handled;
                    }
                }
                Action::UnvaluedDefer
            }
            InstrData::Call(c) => {
                let is_target = static_callee(prog, f, &c.call).is_some_and(|callee| {
                    let sig = prog.functions.get(callee).signature;
                    sig.and_then(|s| signature_recv(&prog.type_arena, s))
                        .and_then(|recv| recv.typ(&prog.object_arena))
                        .is_some_and(|t| self.is_target(t))
                });
                if !is_target {
                    return Action::Passed;
                }
                if value_name(prog, f, c.call.value) == CLOSE_METHOD {
                    return Action::Closed;
                }
                Action::Unhandled
            }
            InstrData::Phi(_) | InstrData::MakeInterface(_) => Action::Passed,
            InstrData::Store(st) => {
                // A Row/Stmt is stored in a struct, which may be closed later
                // by a different flow.
                if let Value::Instr(a) = st.addr {
                    if matches!(f.instrs.get(a), InstrData::FieldAddr(_)) {
                        return Action::Returned;
                    }
                }
                if has_nil_referrers(prog, st.addr) {
                    return Action::NoOp;
                }
                let arefs = refs(f, st.addr);
                if arefs.is_empty() {
                    return Action::NoOp;
                }
                for aref in arefs {
                    if let InstrData::MakeClosure(mc) = f.instrs.get(aref) {
                        if self.any_block_closes(mc.fn_) {
                            return Action::Handled;
                        }
                    }
                }
                Action::Unhandled
            }
            InstrData::UnOp(u) => {
                if self.is_target(u.typ) {
                    let list = self.refs_of(fid, Value::Instr(iid));
                    if self.check_closed(fid, &list) {
                        return Action::Handled;
                    }
                }
                Action::Unhandled
            }
            InstrData::FieldAddr(_) => {
                let list = self.refs_of(fid, Value::Instr(iid));
                if self.check_closed(fid, &list) {
                    return Action::Handled;
                }
                Action::Unhandled
            }
            InstrData::Return(ret) => {
                let hit = ret
                    .results
                    .iter()
                    .any(|&v| self.is_target(value_type_of(prog, f, v)));
                if hit {
                    Action::Returned
                } else {
                    Action::Unhandled
                }
            }
            _ => Action::Unhandled,
        }
    }

    /// `checkDeferred`.
    fn check_deferred(&mut self, fid: FuncId, list: &[Ref], in_defer: bool) {
        let prog = self.prog;
        let f = prog.functions.get(fid);
        for &r in list {
            let Ref::Instr(iid) = r else {
                continue;
            };
            match f.instrs.get(iid) {
                InstrData::Defer(d) => {
                    if value_name(prog, f, d.call.value) == CLOSE_METHOD {
                        return;
                    }
                    if d.call.method.is_some_and(|m| m.name(&prog.object_arena) == CLOSE_METHOD) {
                        return;
                    }
                }
                InstrData::Call(c) => {
                    if value_name(prog, f, c.call.value) == CLOSE_METHOD {
                        if !in_defer {
                            let pos = f.pos(iid);
                            if pos.is_valid() {
                                self.pending.push((pos.0 as u32, MSG_USE_DEFER));
                            }
                        }
                        return;
                    }
                }
                InstrData::Store(st) => {
                    if has_nil_referrers(prog, st.addr) {
                        return;
                    }
                    let arefs = refs(f, st.addr);
                    if arefs.is_empty() {
                        return;
                    }
                    for aref in arefs {
                        if let InstrData::MakeClosure(mc) = f.instrs.get(aref) {
                            let g = mc.fn_;
                            if !self.walking.insert(g) {
                                continue;
                            }
                            let gf = prog.functions.get(g);
                            for (_, b) in gf.live_blocks() {
                                self.check_deferred(g, &instrs(gf, &b.instrs), true);
                            }
                            self.walking.remove(&g);
                        }
                    }
                }
                InstrData::UnOp(u) => {
                    if self.is_target(u.typ) {
                        let list = self.refs_of(fid, Value::Instr(iid));
                        self.check_deferred(fid, &list, in_defer);
                    }
                }
                InstrData::FieldAddr(_) => {
                    let list = self.refs_of(fid, Value::Instr(iid));
                    self.check_deferred(fid, &list, in_defer);
                }
                _ => {}
            }
        }
    }
}

/// `getTargetTypes`: `Rows`, `*Rows`, `*Stmt` and `*NamedStmt` of each SQL
/// package among the package's **direct** imports, as `(named, pointer
/// elements)`.
///
/// Upstream asks `pssa.Pkg.Prog.ImportedPackage(sqlPkg)`, and golangci-lint's
/// buildssa program only holds what the package being analysed imports
/// itself: a package that reaches `*sql.Rows` through a dependency is skipped
/// whole (vitess's `test/client/client.go`; the golden case
/// `sqlclosecheck-imports`). `obj.Type().(*types.Named)` drops an alias.
fn target_types(pass: &Pass<'_>) -> (Vec<TypeId>, Vec<TypeId>) {
    let mut named = Vec::new();
    let mut ptr_elems = Vec::new();
    let Some(a) = pass.pkg().type_artifacts.as_ref() else {
        return (named, ptr_elems);
    };
    let me = a.packages.get(a.type_pkg);
    for &path in SQL_PACKAGES {
        let Some(pid) = me
            .imports()
            .iter()
            .copied()
            .find(|&p| cut_vendor(a.packages.get(p).path()) == path)
        else {
            continue;
        };
        let lookup = |name: &str| -> Option<TypeId> {
            let obj = guff_types::scope::lookup(&a.scopes, a.packages.get(pid).scope(), name)?;
            if !matches!(a.objects.get(obj), ObjectData::TypeName(_)) {
                return None;
            }
            let t = obj.typ(&a.objects)?;
            matches!(a.types.get(t), TypeData::Named(_)).then_some(t)
        };
        if let Some(rows) = lookup(ROWS_NAME) {
            ptr_elems.push(rows);
            named.push(rows);
        }
        for name in [STMT_NAME, NAMED_STMT_NAME] {
            if let Some(t) = lookup(name) {
                ptr_elems.push(t);
            }
        }
    }
    (named, ptr_elems)
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let (named, ptr_elems) = target_types(pass);
    // If none of the types are found, skip.
    if named.is_empty() && ptr_elems.is_empty() {
        return Ok(None);
    }

    let pending = {
        let pass_ref: &Pass<'_> = pass;
        let ir = pass_ref
            .result_of::<BuildIrResult>(buildir::analyzer())
            .ok_or_else(|| "sqlclosecheck requires the buildir analyzer".to_string())?;
        let prog: &Program = &ir.prog;
        let mut r = Runner {
            prog,
            named,
            ptr_elems,
            walking: HashSet::new(),
            pending: Vec::new(),
        };
        for &fid in ir.src_funcs_with_methods() {
            let f = prog.functions.get(fid);
            for (_, b) in f.live_blocks() {
                for &iid in &b.instrs {
                    // Check if instruction is call that returns a target
                    // pointer type.
                    for value in r.target_values(fid, iid) {
                        // For each found target check if they are closed and
                        // deferred. A constant argument has no referrers
                        // (upstream would dereference nil here).
                        if has_nil_referrers(prog, value) {
                            continue;
                        }
                        let list = r.refs_of(fid, value);
                        if !r.check_closed(fid, &list) {
                            let pos = f.pos(iid);
                            if pos.is_valid() {
                                r.pending.push((pos.0 as u32, MSG_NOT_CLOSED));
                            }
                        }
                        r.check_deferred(fid, &list, false);
                    }
                }
            }
        }
        r.pending
    };
    for (pos, msg) in pending {
        pass.reportf(pos, msg);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "sqlclosecheck",
        doc: "Checks that sql.Rows, sql.Stmt, sqlx.NamedStmt, pgx.Query are closed.",
        url: "https://github.com/ryanrolds/sqlclosecheck",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzer_metadata() {
        let a = analyzer();
        assert_eq!(a.name, "sqlclosecheck");
        assert!(!a.doc.is_empty());
    }
}
