//! Port of [`github.com/jingyugao/rowserrcheck`](https://github.com/jingyugao/rowserrcheck)
//! as golangci-lint 2.15.0 pins it: the golangci fork
//! `github.com/golangci/rowserrcheck@v0.0.0-20261005233414-e0740d52dee8`,
//! `passes/rowserr`.
//!
//! Checks that `Rows.Err()` is called on the rows a call hands back
//! (`*database/sql.Rows`, and the `Rows` of every package listed in
//! `linters.settings.rowserrcheck.packages`).
//!
//! Upstream walks `buildssa`'s `SrcFuncs` and follows SSA referrers from every
//! call with a `*Rows` result. This port does the same over the shared
//! `buildir` program, function for function (`errCallMissing`,
//! `isErrCalledVisited`, `calledInFunc`, …), so it inherits upstream's shape
//! rules and quirks: a copy `r2 := rows` checked with `r2.Err()` counts (SSA
//! has no copies), any callee with a body that is handed the rows counts as
//! checking them, a closure that captures the rows counts only when it is
//! called, and the result of a call nobody reads is always reported.
//!
//! Differences between the two SSA forms that this code accounts for:
//! - buildir is built in debug mode and buildssa is not: every referrer list
//!   and block walk skips `DebugRef` ([`refs`], [`instrs`]).
//! - guff passes a variadic tail unpacked where go/ssa packs it into one slice
//!   ([`go_single_arg`]).
//! - Recursion into a callee is cut on a cycle (upstream would overflow the
//!   stack).
//!
//! A package that does not **directly** import a checked package is not
//! checked for it — see [`run`].

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff_analysis::passes::buildir::{self, BuildIrResult};
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_ssa::function::Function;
use guff_ssa::ids::{FuncId, InstrId};
use guff_ssa::instr::{CallCommon, InstrData};
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::alias::unalias_readonly;
use guff_types::arena::{ObjectData, TypeArena, TypeData, TypeId};
use guff_types::signature::{signature_params, signature_recv, signature_results, signature_variadic};
use guff_types::tuple::{tuple_at, tuple_len};

const DEFAULT_SQL_PKG: &str = "database/sql";
const ROWS_NAME: &str = "Rows";
const ERR_METHOD: &str = "Err";
const MSG: &str = "rows.Err must be checked";

/// Pass-time options from `linters.settings.rowserrcheck`.
///
/// `database/sql` is always checked; `packages` lists additional import paths
/// (e.g. `github.com/jmoiron/sqlx`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowserrcheckOptions {
    pub packages: Vec<String>,
}

fn effective_packages(opts: &RowserrcheckOptions) -> Vec<String> {
    let mut pkgs = vec![DEFAULT_SQL_PKG.to_string()];
    for p in &opts.packages {
        if !pkgs.iter().any(|x| x == p) {
            pkgs.push(p.clone());
        }
    }
    pkgs
}

fn cut_vendor(path: &str) -> &str {
    if let Some(idx) = path.rfind("/vendor/") {
        &path[idx + "/vendor/".len()..]
    } else if let Some(rest) = path.strip_prefix("vendor/") {
        rest
    } else {
        path
    }
}

/// `*v.Referrers()` without the `DebugRef`s buildssa never emits.
fn refs(f: &Function, v: Value) -> Vec<InstrId> {
    guff_analysis::filter_debug(guff_analysis::referrers(f, v), f)
}

/// `b.Instrs` without `DebugRef`s.
fn instrs<'a>(f: &'a Function, blk: &'a [InstrId]) -> impl Iterator<Item = InstrId> + 'a {
    blk.iter()
        .copied()
        .filter(|&iid| !matches!(f.instrs.get(iid), InstrData::DebugRef(_)))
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
        // `tN` and constant literals: never a method name.
        Value::Instr(_) | Value::Const(_) => "",
    }
}

/// The index of the first argument go/ssa packs into the variadic slice, when
/// it packs one.
///
/// guff passes a variadic tail unpacked; go/ssa allocates a `[N]T` array,
/// stores each tail argument into it and passes `t[:]`. So a value in the
/// tail is not an argument of the go/ssa call at all: its referrer there is a
/// `Store` into an `IndexAddr`.
fn packed_from(prog: &Program, f: &Function, common: &CallCommon) -> Option<usize> {
    // Builtins take their operands as written — except `append`, whose tail
    // go/ssa packs too (sqlclosecheck's `packed_from` returns `Some(1)`).
    // Treating it as unpacked is harmless here: go/ssa's referrer, the
    // `Store` into the varargs array, never finds an Err call (the array's
    // address has no other referrer), and neither does the guff `append`
    // call (not named Err, no body); and the single argument of guff's
    // `append(s)` is a slice, which is never a `Rows`.
    // The golden case `rowserrcheck-shapes` (`appendtail.go`) pins this.
    if common.ellipsis || matches!(common.value, Value::Builtin(_)) {
        return None;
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

/// `call.Args[0]` when go/ssa's `call.Args` is exactly that one value.
fn go_single_arg(prog: &Program, f: &Function, common: &CallCommon) -> Option<Value> {
    if common.args.len() != 1 {
        // A packed tail never turns two or more arguments into exactly one
        // that is not itself the packed slice.
        return None;
    }
    if packed_from(prog, f, common).is_some() {
        // go/ssa always passes the variadic slice — `nil:[]T` for an empty
        // tail, which guff does not emit — so its only argument, if it has
        // just one, is that slice: `use(q(db))` for `use(*sql.Rows, ...int)`
        // has two there.
        return None;
    }
    Some(common.args[0])
}

/// `isClosureCalled`.
fn is_closure_called(f: &Function, c: InstrId) -> bool {
    refs(f, Value::Instr(c))
        .iter()
        .any(|&r| matches!(f.instrs.get(r), InstrData::Call(_) | InstrData::Defer(_)))
}

struct Runner<'a> {
    prog: &'a Program,
    /// The named `Rows` type; `rowsTyp` is a pointer to it.
    rows_named: TypeId,
    /// `rowsInterface`: `Rows`'s underlying type when that is an interface.
    rows_iface: Option<TypeId>,
    /// A private copy of the program's type arena for `types.Implements`,
    /// made on first use (only a `packages` entry whose `Rows` is an
    /// interface needs one).
    scratch: Option<TypeArena>,
    implements: HashMap<TypeId, bool>,
    /// Callees the `Call` case of `isErrCalledVisited` is descending into.
    descending: HashSet<FuncId>,
}

impl<'a> Runner<'a> {
    /// `types.Identical(t, r.rowsTyp)`.
    fn is_rows_typ(&self, t: TypeId) -> bool {
        let types = &self.prog.type_arena;
        let t = unalias_readonly(types, t);
        let TypeData::Pointer(p) = types.get(t) else {
            return false;
        };
        unalias_readonly(types, p.elem()) == self.rows_named
    }

    /// `r.rowsInterface != nil && types.Implements(t, r.rowsInterface)`.
    fn implements_rows(&mut self, t: TypeId) -> bool {
        let Some(iface) = self.rows_iface else {
            return false;
        };
        if let Some(&hit) = self.implements.get(&t) {
            return hit;
        }
        let prog = self.prog;
        let types = self.scratch.get_or_insert_with(|| prog.type_arena.clone());
        // `types.Implements`, not `Checker.implements`: an invalid type
        // implements nothing (a call with no results has one here).
        let ok = guff_types::api_predicates::api_implements(
            types,
            &prog.object_arena,
            &prog.package_arena,
            t,
            iface,
        );
        self.implements.insert(t, ok);
        ok
    }

    fn matches(&mut self, t: TypeId) -> bool {
        self.is_rows_typ(t) || self.implements_rows(t)
    }

    /// `getCallReturnsRow`.
    fn call_returns_row(&mut self, f: &Function, iid: InstrId) -> bool {
        let InstrData::Call(call) = f.instrs.get(iid) else {
            return false;
        };
        let types = &self.prog.type_arena;
        let results: Vec<TypeId> = match types.get(call.typ) {
            TypeData::Tuple(_) => {
                let n = tuple_len(types, Some(call.typ));
                (0..n)
                    .filter_map(|i| tuple_at(types, call.typ, i).typ(&self.prog.object_arena))
                    .collect()
            }
            _ => vec![call.typ],
        };
        results.into_iter().any(|t| self.matches(t))
    }

    /// `getRowsVal`.
    fn rows_val(&mut self, f: &Function, iid: InstrId) -> Option<Value> {
        let d = f.instrs.get(iid);
        match d {
            InstrData::Call(c) => {
                let arg = go_single_arg(self.prog, f, &c.call)?;
                let t = value_type_of(self.prog, f, arg);
                self.matches(t).then_some(arg)
            }
            _ if d.is_value() => {
                let t = d.result_type()?;
                self.matches(t).then_some(Value::Instr(iid))
            }
            _ => None,
        }
    }

    /// `errCallMissing`.
    fn err_call_missing(&mut self, fid: FuncId, iid: InstrId) -> bool {
        let prog = self.prog;
        let f = prog.functions.get(fid);
        if !self.call_returns_row(f, iid) {
            return false;
        }
        for c_ref in refs(f, Value::Instr(iid)) {
            let Some(val) = self.rows_val(f, c_ref) else {
                continue;
            };
            if has_nil_referrers(prog, val) {
                return false;
            }
            let res_refs = refs(f, val);
            if res_refs.is_empty() {
                continue;
            }
            for res_ref in res_refs {
                if self.is_err_called(fid, val, res_ref) {
                    return false;
                }
            }
        }
        true
    }

    /// `isErrCalled`.
    fn is_err_called(&mut self, fid: FuncId, from: Value, iid: InstrId) -> bool {
        let mut visited = HashSet::new();
        self.is_err_called_visited(fid, from, iid, &mut visited)
    }

    /// `isErrCalledVisited`. `iid` is a referrer of `from`.
    fn is_err_called_visited(
        &mut self,
        fid: FuncId,
        from: Value,
        iid: InstrId,
        visited: &mut HashSet<InstrId>,
    ) -> bool {
        if !visited.insert(iid) {
            return false;
        }
        let prog = self.prog;
        let f = prog.functions.get(fid);
        match f.instrs.get(iid) {
            InstrData::Phi(_) => {
                for r in refs(f, Value::Instr(iid)) {
                    if self.is_err_called_visited(fid, Value::Instr(iid), r, visited) {
                        return true;
                    }
                }
            }
            // Call in closure function.
            InstrData::Store(st) => {
                let addr = st.addr;
                if has_nil_referrers(prog, addr) {
                    return false;
                }
                for aref in refs(f, addr) {
                    match f.instrs.get(aref) {
                        InstrData::MakeClosure(c) => {
                            let called = is_closure_called(f, aref);
                            if self.called_in_func(c.fn_, called) {
                                return true;
                            }
                        }
                        InstrData::UnOp(_) => {
                            for r in refs(f, Value::Instr(aref)) {
                                if self.is_err_called_visited(fid, Value::Instr(aref), r, visited) {
                                    return true;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            // Indirect function call.
            InstrData::Call(c) => {
                if let Some(k) = packed_from(prog, f, &c.call) {
                    let direct =
                        c.call.value == from || c.call.args.iter().take(k).any(|&a| a == from);
                    if !direct {
                        // go/ssa's referrer is the `Store` into the varargs
                        // array, whose address nothing else refers to.
                        return false;
                    }
                }
                if self.is_err_instruction(f, iid) {
                    return true;
                }
                if let Value::Function(callee) = c.call.value {
                    if !self.descending.insert(callee) {
                        return false;
                    }
                    let g = prog.functions.get(callee);
                    let mut found = false;
                    'walk: for (_, b) in g.live_blocks() {
                        for i in instrs(g, &b.instrs) {
                            if !self.err_call_missing(callee, i) {
                                found = true;
                                break 'walk;
                            }
                        }
                    }
                    self.descending.remove(&callee);
                    if found {
                        return true;
                    }
                }
            }
            InstrData::FieldAddr(_) => {
                for b_ref in refs(f, Value::Instr(iid)) {
                    // `getBodyOp`: any `UnOp`.
                    if !matches!(f.instrs.get(b_ref), InstrData::UnOp(_)) {
                        continue;
                    }
                    if refs(f, Value::Instr(b_ref))
                        .into_iter()
                        .any(|r| self.is_err_instruction(f, r))
                    {
                        return true;
                    }
                }
            }
            _ => {}
        }
        false
    }

    /// `isErrInstruction`: a `Call` or `Defer` of something named `Err`.
    fn is_err_instruction(&self, f: &Function, iid: InstrId) -> bool {
        match f.instrs.get(iid) {
            InstrData::Call(c) => self.is_err_call(f, &c.call),
            InstrData::Defer(d) => self.is_err_call(f, &d.call),
            _ => false,
        }
    }

    /// `isErrCall`.
    fn is_err_call(&self, f: &Function, call: &CallCommon) -> bool {
        if value_name(self.prog, f, call.value) == ERR_METHOD {
            return true;
        }
        call.method
            .is_some_and(|m| m.name(&self.prog.object_arena) == ERR_METHOD)
    }

    /// `calledInFunc`.
    fn called_in_func(&mut self, fid: FuncId, called: bool) -> bool {
        let prog = self.prog;
        let f = prog.functions.get(fid);
        for (_, b) in f.live_blocks() {
            for iid in instrs(f, &b.instrs) {
                match f.instrs.get(iid) {
                    InstrData::UnOp(_) => {
                        for r in refs(f, Value::Instr(iid)) {
                            let InstrData::Call(v_call) = f.instrs.get(r) else {
                                continue;
                            };
                            if value_name(prog, f, v_call.call.value) != ERR_METHOD {
                                continue;
                            }
                            if called {
                                return true;
                            }
                        }
                    }
                    _ => {
                        if self.err_call_missing(fid, iid) || !called {
                            return false;
                        }
                    }
                }
            }
        }
        false
    }

    /// The `isRefFunc` skip: a function with a `*Rows` result is not checked.
    fn returns_rows(&self, f: &Function) -> bool {
        let Some(sig) = f.signature else {
            return false;
        };
        let types = &self.prog.type_arena;
        let Some(results) = signature_results(types, sig) else {
            return false;
        };
        (0..tuple_len(types, Some(results))).any(|i| {
            tuple_at(types, results, i)
                .typ(&self.prog.object_arena)
                .is_some_and(|t| self.is_rows_typ(t))
        })
    }
}

/// `pkg.Type("Rows")` of the package at `path` among the package's **direct**
/// imports: the named type, and its underlying interface if it is one.
///
/// Upstream asks `pssa.Pkg.Prog.ImportedPackage(pkgPath)`. golangci-lint's
/// buildssa program only holds what the package being analysed imports
/// itself — a `*sql.DB` handed over by another package does not bring
/// `database/sql` with it (the isolate fixture `rowserrcheck/indirect`). So a
/// package with no import of its own is not checked at all, however it uses
/// the rows.
fn lookup_rows(pass: &Pass<'_>, path: &str) -> Option<(TypeId, Option<TypeId>)> {
    let a = pass.pkg().type_artifacts.as_ref()?;
    let me = a.packages.get(a.type_pkg);
    let pid = me
        .imports()
        .iter()
        .copied()
        .find(|&p| cut_vendor(a.packages.get(p).path()) == path)?;
    let obj = guff_types::scope::lookup(&a.scopes, a.packages.get(pid).scope(), ROWS_NAME)?;
    if !matches!(a.objects.get(obj), ObjectData::TypeName(_)) {
        return None;
    }
    let t = obj.typ(&a.objects)?;
    // `r.rowsObj.Type().(*types.Named)`: an alias `Rows` is not checked.
    if !matches!(a.types.get(t), TypeData::Named(_)) {
        return None;
    }
    let u = t.underlying(&a.types);
    let iface = matches!(a.types.get(u), TypeData::Interface(_)).then_some(u);
    Some((t, iface))
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let options = pass
        .settings::<RowserrcheckOptions>("rowserrcheck")
        .cloned()
        .unwrap_or_default();
    let targets: Vec<(TypeId, Option<TypeId>)> = effective_packages(&options)
        .iter()
        .filter_map(|p| lookup_rows(pass, p))
        .collect();
    if targets.is_empty() {
        return Ok(None);
    }

    let mut pending: Vec<u32> = Vec::new();
    {
        let pass_ref: &Pass<'_> = pass;
        let ir = pass_ref
            .result_of::<BuildIrResult>(buildir::analyzer())
            .ok_or_else(|| "rowserrcheck requires the buildir analyzer".to_string())?;
        let prog: &Program = &ir.prog;
        // Upstream runs a fresh runner per package path.
        for (rows_named, rows_iface) in targets {
            let mut r = Runner {
                prog,
                rows_named,
                rows_iface,
                scratch: None,
                implements: HashMap::new(),
                descending: HashSet::new(),
            };
            for &fid in ir.src_funcs_with_methods() {
                let f = prog.functions.get(fid);
                // Skip if the function is just referenced.
                if r.returns_rows(f) {
                    continue;
                }
                for (_, b) in f.live_blocks() {
                    for &iid in &b.instrs {
                        if r.err_call_missing(fid, iid) {
                            let pos = f.pos(iid);
                            if pos.is_valid() {
                                pending.push(pos.0 as u32);
                            }
                        }
                    }
                }
            }
        }
    }
    for pos in pending {
        pass.reportf(pos, MSG);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "rowserrcheck",
        doc: "Checks whether Rows.Err is checked",
        url: "https://github.com/jingyugao/rowserrcheck",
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
        assert_eq!(a.name, "rowserrcheck");
        assert!(!a.doc.is_empty());
    }

    #[test]
    fn effective_packages_always_includes_database_sql() {
        let opts = RowserrcheckOptions {
            packages: vec!["github.com/jmoiron/sqlx".into()],
        };
        let pkgs = effective_packages(&opts);
        assert_eq!(pkgs[0], DEFAULT_SQL_PKG);
        assert!(pkgs.iter().any(|p| p == "github.com/jmoiron/sqlx"));
    }
}
