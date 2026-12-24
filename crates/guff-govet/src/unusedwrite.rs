//! `unusedwrite` — writes to struct fields and array elements that are never
//! read.
//!
//! Port of `golang.org/x/tools/go/analysis/passes/unusedwrite` (x/tools
//! v0.52.0). Outside golangci-lint's default govet set: it runs only under
//! `enable-all` or an explicit `enable`.
//!
//! A package that imports `unsafe` is skipped entirely (golang/go#67684: a
//! pointer to one field reaches the others). Otherwise, for every source
//! function (methods and function literals included), every `Store` whose
//! address is a `FieldAddr` or `IndexAddr` of an object `obj` is reported when
//!
//! - `obj` is an `Alloc` of a struct or array (any other value only when its
//!   *own* type is one, which an address never is — so in practice only
//!   allocations count; a type parameter's underlying type is its constraint
//!   interface, so `s.x`/`s[0]` through one is never reported), and
//! - no other referrer of `obj` uses it: a call, a `FieldAddr` of the *same*
//!   field, any `IndexAddr` (a second index of the same array, whatever its
//!   index, keeps every element live), a `Lookup`, a `Store` of `obj` itself,
//!   or any other instruction. A `FieldAddr` of another field, or a `Store`
//!   *into* `obj`, does not count.
//!
//! Upstream builds its SSA with `buildssa` (no debug info). guff shares the
//! `buildir` program, which is built with `GLOBAL_DEBUG` on the default path,
//! so `DebugRef`s are skipped here: upstream has none, and its `default` arm
//! would otherwise call every object with a `DebugRef` live. So are the φs
//! only a `DebugRef` keeps. A function with `x = [3]int{1}`, which the shared
//! body fills in place, is read from `LiftNotes::go_ssa_body` instead.
//!
//! The diagnostic sits at the store's position. The array form prints the
//! index with `%s`, i.e. the SSA value's `String()` — `1:int`,
//! `parameter i : int`, `i + 1:int`, `convert uint8 <- int (i)`,
//! `phi [0: 0:int, 2: t4] #i` — which [`value_string`] ports from go/ssa's
//! `print.go` (operands through `relName`, types relative to the function's
//! package). guff's disassembler is not usable for this: it prints constants
//! without their `:type` and types fully qualified.
//!
//! Register numbers follow upstream's debug-free SSA too; see
//! [`Numbering`].
//!
//! DEFERRED: a call of a generic method (Go 1.27) prints without its type
//! arguments — `(T).M(t, t1, 1:int)` where upstream has `(T).M[int](…)`,
//! and `(T).M$thunk` for `(T).M[int]$thunk` (golden case
//! `govet-unusedwrite-go127` pins only the registers after such calls).
//!
//! DEFERRED: registers after a `defer` can be numbered too low, because
//! guff-ssa builds neither go/ssa's recover block (one load per named result)
//! nor `ssa:deferstack()` and its cell (a `defer` in a range-over-func body).
//! After a block with nothing but `_ = &x` they can be too high: its
//! `DebugRef` keeps the block, and with it a φ, that go/ssa optimizes away.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff_analysis::passes::buildir;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_ssa::function::Function;
use guff_ssa::ids::{BlockId, FuncId, InstrId};
use guff_ssa::instr::{CallCommon, InstrData};
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::arena::TypeData;
use guff_types::{PackageId, TypeId};

use crate::govet_util::imports_package;

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "unusedwrite",
        doc: "checks for unused writes",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/unusedwrite",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    // `for _, pkg := range pass.Pkg.Imports() { if pkg.Path() == "unsafe" … }`
    if imports_package(pass, "unsafe") {
        return Ok(None);
    }
    let mut out: Vec<(u32, String)> = Vec::new();
    {
        let ir = pass
            .result_of::<buildir::BuildIrResult>(buildir::analyzer())
            .ok_or_else(|| "unusedwrite requires the buildir analyzer".to_string())?;
        for &fid in ir.src_funcs_with_methods() {
            check_stores(&ir.prog, fid, &mut out);
        }
    }
    for (pos, msg) in out {
        pass.reportf(pos, msg);
    }
    Ok(None)
}

/// `checkStores` plus the report loop of `run`.
fn check_stores(prog: &Program, fid: FuncId, out: &mut Vec<(u32, String)>) {
    let f = prog.functions.get(fid);
    let f = f.lift_notes.as_ref().and_then(|n| n.go_ssa_body.as_deref()).unwrap_or(f);
    // Computed once, and only for a function with an array-index report.
    let mut numbering: Option<Numbering> = None;
    let live: OnceCell<HashSet<InstrId>> = OnceCell::new();
    for (_, blk) in f.live_blocks() {
        for &iid in &blk.instrs {
            let InstrData::Store(store) = f.instrs.get(iid) else {
                continue;
            };
            let Value::Instr(addr_id) = store.addr else {
                continue;
            };
            let msg = match f.instrs.get(addr_id) {
                InstrData::FieldAddr(fa) => {
                    if !is_dead_store(prog, f, &live, iid, fa.x, addr_id) {
                        continue;
                    }
                    // typeparams.CoreType(MustDeref(addr.X.Type())).(*types.Struct).Field(i)
                    let x_ty = value_type_of(prog, f, fa.x);
                    let elem = guff_types::pointer_elem(&prog.type_arena, x_ty);
                    let st = prog.core_type_of_built(elem);
                    let fld = guff_types::struct_field(&prog.type_arena, st, fa.field);
                    format!("unused write to field {}", fld.name(&prog.object_arena))
                }
                InstrData::IndexAddr(ia) => {
                    if !is_dead_store(prog, f, &live, iid, ia.x, addr_id) {
                        continue;
                    }
                    let nums = numbering.get_or_insert_with(|| Numbering::new(prog, f, live.get_or_init(|| live_phis(f))));
                    format!("unused write to array index {}", value_string(prog, f, nums, ia.index))
                }
                _ => continue,
            };
            out.push((f.pos(iid).0 as u32, msg));
        }
    }
}

/// `isDeadStore`: whether the write `store` through `addr` (a field or index
/// address of `obj`) is never observed.
fn is_dead_store(
    prog: &Program,
    f: &Function,
    live: &OnceCell<HashSet<InstrId>>,
    store: InstrId,
    obj: Value,
    addr: InstrId,
) -> bool {
    if !has_struct_or_array_type(prog, f, obj) {
        return false;
    }
    let addr_field = match f.instrs.get(addr) {
        InstrData::FieldAddr(fa) => Some(fa.field),
        _ => None,
    };
    for &r in guff_analysis::referrers(f, obj) {
        if r == store || r == addr {
            continue;
        }
        match f.instrs.get(r) {
            // Not in upstream's (debug-free) SSA; see the module doc.
            InstrData::DebugRef(_) => continue,
            InstrData::Phi(_) if !live.get_or_init(|| live_phis(f)).contains(&r) => continue,
            InstrData::Call(_) | InstrData::Go(_) | InstrData::Defer(_) => return false,
            InstrData::FieldAddr(ins) => {
                // The same field read elsewhere keeps the write live; another
                // field does not count.
                if ins.x == obj && addr_field == Some(ins.field) {
                    return false;
                }
            }
            InstrData::IndexAddr(ins) => {
                if ins.x == obj {
                    return false;
                }
            }
            InstrData::Lookup(ins) => {
                if ins.x == obj {
                    return false;
                }
            }
            InstrData::Store(ins) => {
                if ins.val == obj {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// `isStructOrArray`
fn is_struct_or_array(prog: &Program, t: TypeId) -> bool {
    matches!(
        prog.type_arena.get(t.underlying(&prog.type_arena)),
        TypeData::Array(_) | TypeData::Struct(_)
    )
}

/// `hasStructOrArrayType`: an `Alloc` is judged by its pointee, anything else
/// by its own type.
fn has_struct_or_array_type(prog: &Program, f: &Function, v: Value) -> bool {
    if let Value::Instr(iid) = v {
        if let InstrData::Alloc(a) = f.instrs.get(iid) {
            let t = guff_types::alias::unalias_readonly(&prog.type_arena, a.typ);
            return match prog.type_arena.get(t) {
                TypeData::Pointer(_) => {
                    is_struct_or_array(prog, guff_types::pointer_elem(&prog.type_arena, t))
                }
                _ => false,
            };
        }
    }
    is_struct_or_array(prog, value_type_of(prog, f, v))
}

// ---------------------------------------------------------------------------
// go/ssa `Value.String()` (print.go), for the index operand.
// ---------------------------------------------------------------------------

/// The package types and members are printed relative to: go/ssa's
/// `Function.relPkg()`.
fn rel_pkg(prog: &Program, f: &Function) -> Option<PackageId> {
    f.pkg.map(|p| prog.packages.get(p).pkg)
}

/// The go/types package of an SSA package (`Member.Package().Pkg`).
fn types_pkg(prog: &Program, p: guff_ssa::PackageId) -> PackageId {
    prog.packages.get(p).pkg
}

/// `relType`: `types.TypeString(t, types.RelativeTo(from))` — objects of
/// `from` print unqualified, others by import path.
fn rel_type(prog: &Program, t: TypeId, from: Option<PackageId>) -> String {
    let parena = &prog.package_arena;
    let from_path = from.map(|p| parena.get(p).path().to_string());
    let qf = |pid: PackageId, pa: &guff_types::PackageArena| -> String {
        let path = pa.get(pid).path();
        if from_path.as_deref() == Some(path) {
            String::new()
        } else {
            path.to_string()
        }
    };
    guff_types::typestring::type_string(&prog.type_arena, &prog.object_arena, parena, t, Some(&qf))
}

/// `(*Const).RelString(from)`.
fn const_rel_string(prog: &Program, id: guff_ssa::ids::ConstId, from: Option<PackageId>) -> String {
    let c = prog.constants.get(id);
    let s = match &c.val {
        // `typesinternal.ZeroString(c.typ, RelativeTo(from))`. guff's
        // renderer qualifies named composite zeros by import path; an index
        // is an integer, whose zero is `0` either way.
        None => guff_ssa::print::zero_value_string(prog, c.typ),
        Some(v @ guff_constant::Value::String(_)) => {
            let mut b = guff_constant::string_val(v);
            const MAX: usize = 20;
            if b.len() > MAX {
                b.truncate(MAX - 3);
                b.extend_from_slice(b"...");
            }
            guff_gostd::strconv::quote_bytes(&b)
        }
        Some(v) => v.to_string(),
    };
    format!("{}:{}", s, rel_type(prog, c.typ, from))
}

/// `relString(m, from)` for a package member.
fn member_rel_string(prog: &Program, pkg: Option<PackageId>, name: &str, from: Option<PackageId>) -> String {
    let parena = &prog.package_arena;
    match pkg {
        Some(p) if from.map(|q| parena.get(q).path()) != Some(parena.get(p).path()) => {
            format!("{}.{}", parena.get(p).path(), name)
        }
        _ => name.to_string(),
    }
}

/// `(*Function).declaredPackage()`: the package itself, an instance's
/// origin's, or an anonymous function's parent's.
fn declared_package(prog: &Program, fid: FuncId) -> Option<PackageId> {
    let fun = prog.functions.get(fid);
    if let Some(p) = fun.pkg {
        return Some(types_pkg(prog, p));
    }
    if let Some(o) = fun.top_level_origin {
        return prog.functions.get(o).pkg.map(|p| types_pkg(prog, p));
    }
    fun.parent.and_then(|p| declared_package(prog, p))
}

/// `(*Function).RelString(from)`.
fn func_rel_string(prog: &Program, fid: FuncId, from: Option<PackageId>) -> String {
    let fun = prog.functions.get(fid);
    // Anonymous?
    if let Some(parent) = fun.parent {
        let p = func_rel_string(prog, parent, from);
        if let Some(i) = prog.functions.get(parent).anon_funcs.iter().position(|&a| a == fid) {
            return format!("{}${}", p, i + 1);
        }
        return fun.name.clone();
    }
    let rel_method = |recv: TypeId| format!("({}).{}", rel_type(prog, recv, from), fun.name);
    // Method (declared or wrapper)?
    if let Some(sig) = fun.signature {
        if let Some(recv) = guff_types::signature::signature_recv(&prog.type_arena, sig) {
            if let Some(rt) = recv.typ(&prog.object_arena) {
                return rel_method(rt);
            }
        }
    }
    // Thunk?
    if let Some(m) = &fun.method {
        return rel_method(m.recv);
    }
    // Bound?
    if fun.freevars.len() == 1 && fun.name.ends_with("$bound") {
        if let Some((_, fv)) = fun.freevars.iter().next() {
            return rel_method(fv.typ);
        }
    }
    // Package-level function? Prefix with the package for cross-package
    // references only.
    let parena = &prog.package_arena;
    if let Some(p) = declared_package(prog, fid) {
        if from.map(|q| parena.get(q).path()) != Some(parena.get(p).path()) {
            return format!("{}.{}", parena.get(p).path(), fun.name);
        }
    }
    fun.name.clone()
}

/// Register numbers as upstream's debug-free `buildssa` program has them.
///
/// Three things guff-ssa builds differently shift them:
///
/// - `lift` keeps a new φ only when something other than a φ reads it (or a
///   live φ does). guff's program is built with `GLOBAL_DEBUG`, so a
///   `DebugRef` counts as such a reader: in `j := 0; if b { j = 1 }; _ = j`
///   the φ of `j` survives here and takes a register number that upstream's
///   φ-free function gives to the next value (`t2 - 1:int` instead of
///   `t1 - 1:int`). Those φs get no number. The `&&`/`||` φs the builder
///   makes are not lift's to prune and always count.
/// - go/ssa's `emitCallArgs` packs a variadic tail written without `...` into
///   a fresh slice: `new [N]T (varargs)`, one `IndexAddr` (and the store's
///   conversion) per element, then `Slice`. guff-ssa passes the tail through
///   individually (`builder/call.rs`), so `fmt.Println("x", i)` takes four
///   registers fewer here and every later value is numbered lower. The
///   missing registers are counted in just before the call, and the `Slice`'s
///   number is kept in [`Numbering::varargs`] for [`print_call`].
/// - the string a range-over-func loop panics with ("iterator call did not
///   preserve panic") is a `Panic` operand as it is; go/ssa boxes it first.
struct Numbering {
    regs: HashMap<InstrId, u32>,
    /// Call (`Call`/`Go`/`Defer`) → (index of the first packed argument, the
    /// register number of the varargs `Slice` upstream passes instead, or
    /// `None` for an empty tail — a `nil` constant — and the variadic
    /// parameter's slice type).
    varargs: HashMap<InstrId, (usize, Option<u32>, TypeId)>,
}

/// The φs go/ssa's `removeDeadPhis` keeps in a body without `DebugRef`s.
fn live_phis(f: &Function) -> HashSet<InstrId> {
    let is_lift_phi = |p: &guff_ssa::instr::Phi| &*p.comment != "&&" && &*p.comment != "||";
    let mut live: HashSet<InstrId> = HashSet::new();
    let mut work: Vec<InstrId> = Vec::new();
    for (_, b) in f.live_blocks() {
        for &iid in &b.instrs {
            let InstrData::Phi(p) = f.instrs.get(iid) else {
                continue;
            };
            let direct = !is_lift_phi(p)
                || guff_analysis::referrers(f, Value::Instr(iid)).iter().any(|&r| {
                    !matches!(f.instrs.get(r), InstrData::Phi(_) | InstrData::DebugRef(_))
                });
            if direct {
                work.push(iid);
            }
        }
    }
    // `markLivePhi`
    while let Some(iid) = work.pop() {
        if !live.insert(iid) {
            continue;
        }
        if let InstrData::Phi(p) = f.instrs.get(iid) {
            for e in p.edges.iter().flatten() {
                if let Value::Instr(e) = e {
                    if matches!(f.instrs.get(*e), InstrData::Phi(_)) {
                        work.push(*e);
                    }
                }
            }
        }
    }
    live
}

impl Numbering {
    fn new(prog: &Program, f: &Function, live: &HashSet<InstrId>) -> Self {
        // `numberRegisters`, in the order `Function::number_registers` walks.
        let mut regs = HashMap::new();
        let mut varargs = HashMap::new();
        let mut n = 0u32;
        for (_, b) in f.live_blocks() {
            for &iid in &b.instrs {
                let data = f.instrs.get(iid);
                let call = match data {
                    InstrData::Call(c) => Some(&c.call),
                    InstrData::Go(c) => Some(&c.call),
                    InstrData::Defer(c) => Some(&c.call),
                    _ => None,
                };
                if let Some(t) = call.and_then(|c| varargs_tail(prog, f, c)) {
                    let slice = if t.len == 0 {
                        None
                    } else {
                        // `new [N]T`, N × `IndexAddr`, the conversions guff
                        // did not make, then the `Slice`.
                        n += 1 + t.len as u32 + t.missing_convs;
                        n += 1;
                        Some(n - 1)
                    };
                    varargs.insert(iid, (t.start, slice, t.slice_type));
                }
                if let InstrData::Panic(p) = data {
                    let t = value_type_of(prog, f, p.x);
                    n += !guff_types::is_interface(&prog.type_arena, t) as u32;
                }
                if !data.is_value() || (matches!(data, InstrData::Phi(_)) && !live.contains(&iid)) {
                    continue;
                }
                regs.insert(iid, n);
                n += 1;
            }
        }
        Numbering { regs, varargs }
    }
}

/// The variadic tail of a call that go/ssa packs into a slice.
struct VarargsTail {
    /// Index in `CallCommon::args` of the first packed argument.
    start: usize,
    len: usize,
    /// The variadic parameter's type (`[]T`), for an empty tail's `nil`.
    slice_type: TypeId,
    /// Element conversions go/ssa's `emitStore` emits as registers that
    /// guff-ssa did not build (it converts no builtin's arguments).
    missing_convs: u32,
}

/// `sig.Variadic() && e.Ellipsis == 0` in `emitCallArgs`, with the tail it
/// packs. `None` when nothing is packed, and when guff's arguments do not
/// line up with the signature. (A chained multi-value call `f(g())` lines up:
/// guff-ssa flattens it with `Extract`s, as go/ssa does.)
fn varargs_tail(prog: &Program, f: &Function, c: &CallCommon) -> Option<VarargsTail> {
    if c.ellipsis {
        return None;
    }
    let ta = &prog.type_arena;
    let slice_elem_of = |t: TypeId| {
        let u = core_type(ta, t)?;
        matches!(ta.get(u), TypeData::Slice(_)).then(|| guff_types::slice::slice_elem(ta, u))
    };
    if let Value::Builtin(b) = c.value {
        // The only variadic builtin whose call reaches `emitCallArgs`: the
        // checker records `func(S, ...T) S` for `append(s, x, y)`.
        if prog.builtins.get(b).name != "append" || c.args.is_empty() {
            return None;
        }
        let slice_type = value_type_of(prog, f, c.args[0]);
        let elem = slice_elem_of(slice_type)?;
        let missing_convs =
            c.args[1..].iter().filter(|&&a| conv_is_register(prog, f, a, elem)).count() as u32;
        return Some(VarargsTail { start: 1, len: c.args.len() - 1, slice_type, missing_convs });
    }
    let sig = match c.method {
        Some(m) => m.typ(&prog.object_arena)?,
        None => value_type_of(prog, f, c.value),
    };
    let Some(sig) = core_type(ta, sig) else {
        return None;
    };
    if !matches!(ta.get(sig), TypeData::Signature(_))
        || !guff_types::signature::signature_variadic(ta, sig)
    {
        return None;
    }
    // A static method call passes its receiver as the first argument.
    let recv = (c.method.is_none() && guff_types::signature::signature_recv(ta, sig).is_some())
        as usize;
    let params = guff_types::signature::signature_params(ta, sig);
    let np = guff_types::tuple::tuple_len(ta, params);
    let start = recv + np - 1;
    if c.args.len() < start {
        return None;
    }
    let slice_type = guff_types::tuple::tuple_at(ta, params?, np - 1).typ(&prog.object_arena)?;
    let elem = slice_elem_of(slice_type)?;
    Some(VarargsTail { start, len: c.args.len() - start, slice_type, missing_convs: 0 })
}

/// `typeparams.CoreType(t)`, read-only: the underlying type, or for a type
/// parameter the one underlying type every term of its constraint's type set
/// shares (`F func(...int) int`, `S ~[]int`). `None` when there is none, or
/// when the type set was never computed (the checker computes it for every
/// constraint it checks against, so in practice it is there).
fn core_type(ta: &guff_types::arena::TypeArena, t: TypeId) -> Option<TypeId> {
    // A bound named by an interface type (`T fmt.Stringer`) is one more step.
    let u = t.underlying(ta).underlying(ta);
    if !matches!(ta.get(t), TypeData::TypeParam(_)) {
        return Some(u);
    }
    let TypeData::Interface(i) = ta.get(u) else {
        return None;
    };
    let terms = i.cached_typeset()?.term_types()?;
    let mut core: Option<TypeId> = None;
    for term in terms {
        let tu = term.underlying(ta);
        match core {
            None => core = Some(tu),
            Some(c) if c == tu => {}
            Some(_) => return None,
        }
    }
    core
}

/// Whether go/ssa's `emitConv(v, elem)` emits a register: not for identical
/// types, and not for a constant unless it is boxed into an interface
/// (a `nil` becomes the interface's zero constant).
fn conv_is_register(prog: &Program, f: &Function, v: Value, elem: TypeId) -> bool {
    let ta = &prog.type_arena;
    let t = value_type_of(prog, f, v);
    // `types.Identical`, approximated without the `&mut` arena: the same id,
    // or the same underlying type with neither side named. A type parameter's
    // underlying type is its constraint interface, which it is never
    // identical to.
    let plain = |t: TypeId| !matches!(ta.get(t), TypeData::Named(_) | TypeData::TypeParam(_));
    let same = t == elem || (plain(t) && plain(elem) && t.underlying(ta) == elem.underlying(ta));
    if same {
        return false;
    }
    match v {
        Value::Const(c) => {
            prog.constants.get(c).val.is_some() && guff_types::is_interface(ta, elem)
        }
        _ => true,
    }
}

/// `Value.Name()` of a register, parameter or free variable.
fn value_name(f: &Function, nums: &Numbering, v: Value) -> Option<String> {
    Some(match v {
        Value::Instr(id) => match nums.regs.get(&id) {
            Some(n) => format!("t{}", n),
            None => format!("t{}", guff_ssa::arena::ArenaId::index(id)),
        },
        Value::Param(id) => f.params.get(id).name.clone(),
        Value::FreeVar(id) => f.freevars.get(id).name.clone(),
        _ => return None,
    })
}

/// `relName(v, i)`: members and constants by `RelString(from)`, everything
/// else by `Name()`.
fn rel_name(prog: &Program, f: &Function, nums: &Numbering, v: Value) -> String {
    let from = rel_pkg(prog, f);
    match v {
        Value::Const(c) => const_rel_string(prog, c, from),
        Value::Global(g) => {
            let gl = prog.globals.get(g);
            member_rel_string(prog, Some(types_pkg(prog, gl.pkg)), &gl.name, from)
        }
        Value::Function(fid) => func_rel_string(prog, fid, from),
        Value::Builtin(b) => prog.builtins.get(b).name.clone(),
        _ => value_name(f, nums, v).unwrap_or_default(),
    }
}

fn comma_ok(b: bool) -> &'static str {
    if b {
        ",ok"
    } else {
        ""
    }
}

fn block_of(f: &Function, iid: InstrId) -> Option<BlockId> {
    f.live_blocks().find(|(_, b)| b.instrs.contains(&iid)).map(|(id, _)| id)
}

/// `printCall`
fn print_call(
    prog: &Program,
    f: &Function,
    nums: &Numbering,
    call: InstrId,
    c: &CallCommon,
    prefix: &str,
) -> String {
    let mut s = String::from(prefix);
    match c.method {
        None => s.push_str(&rel_name(prog, f, nums, c.value)),
        Some(m) => {
            s.push_str("invoke ");
            s.push_str(&rel_name(prog, f, nums, c.value));
            s.push('.');
            s.push_str(m.name(&prog.object_arena));
        }
    }
    s.push('(');
    // go/ssa's args: the variadic tail is one packed slice (or `nil`).
    let packed = nums.varargs.get(&call);
    let n_args = packed.map_or(c.args.len(), |&(start, _, _)| start);
    for (i, a) in c.args[..n_args].iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        s.push_str(&rel_name(prog, f, nums, *a));
    }
    if let Some(&(start, slice, slice_type)) = packed {
        if start > 0 {
            s.push_str(", ");
        }
        match slice {
            Some(n) => s.push_str(&format!("t{}", n)),
            None => {
                let from = rel_pkg(prog, f);
                s.push_str(&format!("nil:{}", rel_type(prog, slice_type, from)));
            }
        }
    }
    // `v.Signature().Variadic()`: the callee's signature, or for an invoke
    // the method's.
    let sig = match c.method {
        Some(m) => m.typ(&prog.object_arena),
        None => Some(value_type_of(prog, f, c.value)),
    };
    // `typeparams.CoreType(c.Value.Type())`, for a callee of type parameter
    // type.
    if sig.and_then(|t| core_type(&prog.type_arena, t)).is_some_and(|u| {
        matches!(prog.type_arena.get(u), TypeData::Signature(_))
            && guff_types::signature::signature_variadic(&prog.type_arena, u)
    }) {
        s.push_str("...");
    }
    s.push(')');
    s
}

/// `printConv`
fn print_conv(
    prog: &Program,
    f: &Function,
    nums: &Numbering,
    prefix: &str,
    typ: TypeId,
    x: Value,
) -> String {
    let from = rel_pkg(prog, f);
    format!(
        "{} {} <- {} ({})",
        prefix,
        rel_type(prog, typ, from),
        rel_type(prog, value_type_of(prog, f, x), from),
        rel_name(prog, f, nums, x)
    )
}

/// `fieldOf(t, i).Name()`
fn field_name(prog: &Program, struct_ty: TypeId, i: usize) -> String {
    let u = prog.core_type_of_built(struct_ty);
    if !matches!(prog.type_arena.get(u), TypeData::Struct(_)) {
        return "?".to_string();
    }
    guff_types::struct_field(&prog.type_arena, u, i).name(&prog.object_arena).to_string()
}

/// go/ssa's `Value.String()`.
fn value_string(prog: &Program, f: &Function, nums: &Numbering, v: Value) -> String {
    let from = rel_pkg(prog, f);
    let iid = match v {
        Value::Const(c) => return const_rel_string(prog, c, None),
        Value::Param(p) => {
            let p = f.params.get(p);
            return format!("parameter {} : {}", p.name, rel_type(prog, p.typ, from));
        }
        Value::FreeVar(fv) => {
            let fv = f.freevars.get(fv);
            return format!("freevar {} : {}", fv.name, rel_type(prog, fv.typ, from));
        }
        Value::Builtin(b) => return format!("builtin {}", prog.builtins.get(b).name),
        Value::Global(g) => {
            let gl = prog.globals.get(g);
            return member_rel_string(prog, Some(types_pkg(prog, gl.pkg)), &gl.name, None);
        }
        Value::Function(fid) => return func_rel_string(prog, fid, None),
        Value::Instr(iid) => iid,
    };
    let rn = |v: Value| rel_name(prog, f, nums, v);
    match f.instrs.get(iid) {
        InstrData::Alloc(a) => {
            let op = if a.heap { "new" } else { "local" };
            let elem = guff_types::pointer_elem(&prog.type_arena, a.typ);
            format!("{} {} ({})", op, rel_type(prog, elem, from), a.comment)
        }
        InstrData::Phi(p) => {
            let preds: Vec<i32> = match block_of(f, iid) {
                Some(b) => f.blocks.get(b).preds.iter().map(|&p| f.blocks.get(p).index).collect(),
                None => Vec::new(),
            };
            let mut s = String::from("phi [");
            for (i, e) in p.edges.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                let block = preds.get(i).copied().unwrap_or(-1);
                let ev = match e {
                    Some(e) => rn(*e),
                    None => "<nil>".to_string(),
                };
                s.push_str(&format!("{}: {}", block, ev));
            }
            s.push(']');
            if !p.comment.is_empty() {
                s.push_str(" #");
                s.push_str(&p.comment);
            }
            s
        }
        InstrData::Call(c) => print_call(prog, f, nums, iid, &c.call, ""),
        InstrData::BinOp(b) => format!("{} {} {}", rn(b.x), b.op.as_str(), rn(b.y)),
        InstrData::UnOp(u) => format!("{}{}{}", u.op.as_str(), rn(u.x), comma_ok(u.comma_ok)),
        InstrData::ChangeType(c) => print_conv(prog, f, nums, "changetype", c.typ, c.x),
        InstrData::Convert(c) => print_conv(prog, f, nums, "convert", c.typ, c.x),
        InstrData::MultiConvert(c) => {
            // Go: `MultiConvert.String` — printConv plus the term cross
            // product, each term through `relTerm`.
            let term = |tilde: bool, t: TypeId| {
                let r = rel_type(prog, t, from);
                if tilde { format!("~{r}") } else { r }
            };
            let pairs: Vec<String> = c
                .terms
                .iter()
                .map(|&((dt, d), (st, src))| format!("{} <- {}", term(dt, d), term(st, src)))
                .collect();
            format!(
                "{} [{}]",
                print_conv(prog, f, nums, "multiconvert", c.typ, c.x),
                pairs.join(" | ")
            )
        }
        InstrData::ChangeInterface(c) => print_conv(prog, f, nums, "change interface", c.typ, c.x),
        InstrData::MakeInterface(m) => print_conv(prog, f, nums, "make", m.typ, m.x),
        InstrData::Field(fld) => {
            let name = field_name(prog, value_type_of(prog, f, fld.x), fld.field);
            format!("{}.{} [#{}]", rn(fld.x), name, fld.field)
        }
        InstrData::FieldAddr(fld) => {
            let x_ty = value_type_of(prog, f, fld.x);
            let name = field_name(prog, guff_types::pointer_elem(&prog.type_arena, x_ty), fld.field);
            format!("&{}.{} [#{}]", rn(fld.x), name, fld.field)
        }
        InstrData::Index(i) => format!("{}[{}]", rn(i.x), rn(i.index)),
        InstrData::IndexAddr(i) => format!("&{}[{}]", rn(i.x), rn(i.index)),
        InstrData::Lookup(l) => format!("{}[{}]{}", rn(l.x), rn(l.index), comma_ok(l.comma_ok)),
        InstrData::TypeAssert(t) => format!(
            "typeassert{} {}.({})",
            comma_ok(t.comma_ok),
            rn(t.x),
            rel_type(prog, t.assert_type, from)
        ),
        InstrData::Extract(e) => format!("extract {} #{}", rn(e.tuple), e.index),
        // An integer index is none of the remaining value kinds (closures,
        // slices, maps, channels, iterators, select tuples).
        _ => {
            match block_of(f, iid) {
                Some(block) => guff_ssa::print::instruction_string(iid, block, f, prog),
                None => String::new(),
            }
        }
    }
}
