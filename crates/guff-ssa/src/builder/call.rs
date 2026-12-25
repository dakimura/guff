//! SSA Builder — Function calls.
//!
//! Port of go/ssa's `builder.go` (call part).

use crate::builder::{unparen, value_type, Builder};
use crate::methods::recv_type;
use crate::value::Value;
use crate::instr::{Call, CallCommon, InstrData, MakeChan, MakeMap, MakeSlice, Panic};
use guff::ast::{CallExpr, Expr, SelectorExpr};
use guff_constant::make_int64;
use guff_types::arena::TypeData;
use guff_types::basic::BasicKind;
use guff_types::{is_interface, is_pointer, SelectionKind, TypeId};

/// `GUFF_DBG_CALLFUNC`, read once. `set_call_func` runs for every selector call
/// the SSA builder sees, and `getenv` takes the process-wide env lock and scans
/// `environ` linearly (0.8% of CPU on prometheus `./...` — PERF_TASKS_V9 §V9-48).
static DBG_CALLFUNC: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var_os("GUFF_DBG_CALLFUNC").is_some());

impl<'a> Builder<'a> {
    pub(crate) fn set_call(&mut self, e: &CallExpr, c: &mut CallCommon) {
        c.ellipsis = e.ellipsis.is_valid();
        self.set_call_func(e, c);
        self.emit_call_args(e, c);
    }

    /// Evaluates the actual parameters of `e` into `c.args`, then converts each
    /// to its formal parameter type. (Go: `emitCallArgs`.)
    ///
    /// The conversion is the point: without it a concrete value passed to an
    /// interface parameter never becomes a `MakeInterface`, so `take(t)` leaves
    /// no record that `T` was boxed — which is what upstream unparam builds its
    /// `typesImplementing` table from.
    ///
    /// **Deliberately not ported: the variadic slice construction.** go/ssa
    /// replaces the variadic tail with a freshly allocated array + `Slice`;
    /// guff passes those arguments through individually and records the spread
    /// with [`CallCommon::ellipsis`](crate::instr::CallCommon::ellipsis), which
    /// every analyzer here already reads. So the tail is converted to the
    /// variadic parameter's *element* type — the type each argument would have
    /// had inside the slice go/ssa builds.
    fn emit_call_args(&mut self, e: &CallExpr, c: &mut CallCommon) {
        // `offset` is 1 when `set_call_func` already pushed a concrete
        // receiver, 0 otherwise. (Go: `offset := len(args)`.)
        let offset = c.args.len();
        for arg in &e.args {
            let v = self.expr(arg);
            // A chained call `f(g())` where `g` has multiple results (MRV):
            // the tuple is flattened into one `Extract` per result, so the
            // actuals line up with the formals (and a suffix of them may fall
            // into the variadic tail). `f(g()...)` is not valid Go, so the
            // ellipsis form never reaches here with a tuple. (Go: the
            // `ttuple` loop in `emitCallArgs`.)
            let n = if c.ellipsis { None } else { self.tuple_len_of(v) };
            match n {
                Some(n) => {
                    for i in 0..n {
                        let x = self.emit_extract(v, i);
                        c.args.push(x);
                    }
                }
                None => c.args.push(v),
            }
        }
        self.convert_call_args(e, c, offset);
    }

    /// The callee's signature, as recorded for the `Fun` expression. `None` when
    /// it is not a signature (incomplete hybrid info), in which case the
    /// arguments are left unconverted.
    ///
    /// A builtin is no exception: go/types records the signature the call was
    /// checked against (`func([]any, ...any) []any` for `append([]any{}, x)`),
    /// so `x` is boxed there like in any other call.
    fn call_signature(&mut self, e: &CallExpr, c: &CallCommon) -> Option<TypeId> {
        // A generic callee, explicitly instantiated or inferred: go/types
        // records the *instantiated* signature for `g` in `g(i)`, and
        // go/ssa converts each actual against that (`func(int)`), which for an
        // `int` actual is no conversion at all. guff-types used to leave the
        // generic `func[T any](T)` in `Types` for the identifier, so every
        // argument got a `ChangeType`/`MakeInterface` to the type parameter
        // `T` that upstream never builds; it now records the instantiated
        // signature for `call.Fun` like go/types, and the instance recorded
        // for the identifier (looked up first) has the same type.
        // (Go: `fn.typeOf(e.Fun)` in `setCall`.)
        let ident_id = match unparen(&e.fun) {
            Expr::IndexExpr(ie) => instance_ident_id(&ie.x),
            Expr::IndexListExpr(ile) => instance_ident_id(&ile.x),
            other => instance_ident_id(other),
        };
        //
        // The one exception is a generic method's method expression
        // (`T.M(t, 3)`, Go 1.27): its instance is recorded with the receiver
        // moved back out of the parameters, while the receiver is the first
        // actual here. [`Self::convert_call_args`] skips over it; the
        // receiver has exactly the type `T.M` names, so upstream's conversion
        // of it is the identity.
        if let Some(inst) = ident_id.and_then(|id| self.prog.info.instances.get(&id)) {
            let u = self.typ_type(inst.typ).underlying(&self.prog.type_arena);
            if matches!(self.prog.type_arena.get(u), TypeData::Signature(_)) {
                return Some(u);
            }
        }
        if let Some(tv) = self.prog.info.types.get(&unparen(&e.fun).id()) {
            // The callee may be a value of type-parameter type (`F ~func(any)`).
            let typ = tv.typ;
            let sig = self.typ_type(typ);
            if let Some(u) = self.core_type_of(sig) {
                if matches!(self.prog.type_arena.get(u), TypeData::Signature(_)) {
                    return Some(u);
                }
            }
        }
        // Fall back to the callee *value*'s own type.
        //
        // An explicitly instantiated generic function is an `IndexExpr`
        // (`f[int](x)`), and guff's checker records no `Types` entry for that
        // node — so there was no signature, no argument was converted, and
        // `f[int](&impl{})` never got its `MakeInterface`. unparam builds
        // `typesImplementing` out of exactly those instructions, so `*impl`
        // stopped counting as an implementation of the interface and every
        // method it only has to satisfy became reportable: grafana/tempo's
        // three `(*rowIterator).peekNextID - result 1 (error) is always nil`,
        // whose only conversion site is `newBookmark[parquet.Row](iter)`.
        let t = match c.method {
            // Invoke mode: the callee is the interface method itself.
            Some(m) => m.typ(&self.prog.object_arena)?,
            None => value_type(self.prog, self.func_id, c.value),
        };
        let u = t.underlying(&self.prog.type_arena);
        matches!(self.prog.type_arena.get(u), TypeData::Signature(_)).then_some(u)
    }

    fn convert_call_args(&mut self, e: &CallExpr, c: &mut CallCommon, offset: usize) {
        let Some(sig) = self.call_signature(e, c) else {
            return;
        };
        let offset = offset + self.method_expr_recv_skip(e, sig);
        if c.args.len() < offset {
            return;
        }
        let arena = &self.prog.type_arena;
        let params = guff_types::signature::signature_params(arena, sig);
        let n_params = guff_types::tuple::tuple_len(arena, params);
        let variadic = guff_types::signature::signature_variadic(arena, sig);
        let n_actual = c.args.len() - offset;

        // Actuals and formals must line up one-for-one before anything is
        // converted. A chained multi-value call (`f(g())`) has already been
        // flattened by `emit_call_args`; what is left is incomplete type
        // info, where converting would coerce the wrong operand.
        let lines_up = if c.ellipsis {
            n_actual == n_params
        } else if variadic {
            n_actual + 1 >= n_params
        } else {
            n_actual == n_params
        };
        if !lines_up {
            return;
        }

        // `f(a, xs...)`: the slice is passed straight through, so every actual
        // takes its formal's type as-is, variadic parameter included.
        let n_direct = if c.ellipsis || !variadic {
            n_params
        } else {
            n_params - 1
        };

        let block = self.block.expect("no current block");
        let fid = self.func_id;
        for i in 0..n_direct {
            let Some(pt) = self.param_type(params, i) else {
                continue;
            };
            let arg = c.args[offset + i];
            c.args[offset + i] = crate::emit::emit_conv(self.prog, fid, block, arg, pt);
        }
        if c.ellipsis || !variadic {
            return;
        }
        // The variadic tail, converted to the element type.
        let Some(slice_ty) = self.param_type(params, n_params - 1) else {
            return;
        };
        let elem = {
            let arena = &self.prog.type_arena;
            let u = slice_ty.underlying(arena);
            match arena.get(u) {
                TypeData::Slice(_) => guff_types::slice::slice_elem(arena, u),
                _ => return,
            }
        };
        for i in (offset + n_direct)..c.args.len() {
            let arg = c.args[i];
            c.args[i] = crate::emit::emit_conv(self.prog, fid, block, arg, elem);
        }
    }

    /// 1 when `sig` is the instance signature of a generic method called
    /// through a method expression (`T.M[int](t, x)`, `T.M(t, x)`): the
    /// signature keeps its receiver apart, but the receiver is the first
    /// actual. 0 otherwise — a non-generic method expression's `Types` entry
    /// already has the receiver as its first parameter.
    fn method_expr_recv_skip(&self, e: &CallExpr, sig: TypeId) -> usize {
        let fun = match unparen(&e.fun) {
            Expr::IndexExpr(ie) => unparen(&ie.x),
            Expr::IndexListExpr(ile) => unparen(&ile.x),
            other => other,
        };
        let Expr::SelectorExpr(sel) = fun else {
            return 0;
        };
        let is_method_expr = self
            .selection(sel)
            .is_some_and(|s| s.kind() == SelectionKind::MethodExpr);
        let has_recv =
            guff_types::signature::signature_recv(&self.prog.type_arena, sig).is_some();
        (is_method_expr && has_recv) as usize
    }

    /// The arity of `v`'s type when it is a tuple (a multi-value call's
    /// result), `None` otherwise.
    fn tuple_len_of(&self, v: Value) -> Option<usize> {
        let t = value_type(self.prog, self.func_id, v);
        match self.prog.type_arena.get(t) {
            TypeData::Tuple(tp) => Some(tp.len()),
            _ => None,
        }
    }

    /// The declared type of the `i`th parameter in a params tuple.
    fn param_type(&self, params: Option<TypeId>, i: usize) -> Option<TypeId> {
        let params = params?;
        let var = guff_types::tuple::tuple_at(&self.prog.type_arena, params, i);
        match self.prog.object_arena.get(var) {
            guff_types::arena::ObjectData::Var(v) => Some(v.typ()),
            _ => None,
        }
    }

    /// Populates the function parts of `c` from call expression `e`. (Go:
    /// `setCallFunc`.)
    fn set_call_func(&mut self, e: &CallExpr, c: &mut CallCommon) {
        let mut m = unparen(&e.fun);
        m = match m {
            Expr::IndexExpr(ie) => unparen(&ie.x),
            Expr::IndexListExpr(ile) => unparen(&ile.x),
            other => other,
        };

        if let Expr::SelectorExpr(sel) = m {
            if *DBG_CALLFUNC {
                eprintln!(
                    "DBG set_call_func sel={} selection={:?}",
                    sel.sel.name,
                    self.selection(sel).map(|s| format!("{:?}", s.kind()))
                );
            }
            if let Some(selection) = self.selection(sel) {
                if selection.kind() == SelectionKind::MethodVal {
                    let obj = selection.obj();
                    // Only treat as a method call when the object's type is a
                    // signature *with* a receiver. Mis-tagged selections (or
                    // non-Func objects) used to panic in `recv_type`.
                    let is_method = obj
                        .typ(&self.prog.object_arena)
                        .and_then(|sig| {
                            guff_types::signature::signature_recv(&self.prog.type_arena, sig)
                        })
                        .is_some();
                    if *DBG_CALLFUNC {
                        eprintln!("DBG   is_method={is_method} recv_t={:?}", recv_type(self.prog, obj).is_some());
                    }
                    if is_method {
                        let Some(recv_t) = recv_type(self.prog, obj) else {
                            // Defensive: signature_recv said method but type missing.
                            c.value = self.expr(&e.fun);
                            return;
                        };
                        let want_addr = is_pointer(&self.prog.type_arena, recv_t);
                        let v = self.receiver(&sel.x, want_addr, true, &selection);
                        if is_interface(&self.prog.type_arena, recv_t) {
                            c.value = v;
                            c.method = Some(obj);
                        } else {
                            c.value = Value::Function(self.prog.object_method(obj, &[]));
                            c.args.push(v);
                        }
                        return;
                    }
                }
            }
        }

        c.value = self.expr(&e.fun);
    }

    pub(crate) fn emit_call(&mut self, e: &CallExpr) -> Value {
        // Explicit type conversion, e.g. `string(x)` or `int64(n)`.
        // (Go: `fn.info.Types[e.Fun].IsType()` branch in `builder.expr0`.)
        if self.is_type_expr(&e.fun) {
            let Some(arg) = e.args.first() else {
                return self.invalid_zero();
            };
            let x = self.expr(arg);
            // Prefer the CallExpr's recorded type; fall back to the Fun type
            // expression when hybrid source-checking left the call untyped.
            let type_id = self
                .prog
                .info
                .types
                .get(&e.id)
                .or_else(|| self.prog.info.types.get(&unparen(&e.fun).id()))
                .map(|tv| tv.typ);
            let Some(type_id) = type_id else {
                // Incomplete checker info must not abort the SSA builder (and,
                // near the stack limit, a panic+backtrace can escalate to a
                // fatal stack overflow). Pass the argument through unconverted.
                return x;
            };
            let typ = self.typ_type(type_id);
            let block = self.block.expect("no current block");
            let fid = self.func_id;
            let y = crate::emit::emit_conv(self.prog, fid, block, x, typ);
            // Stamp the conversion instruction with the '(' position when we
            // actually emitted one (Go updates the pos of Convert, ChangeType,
            // MakeInterface, SliceToArrayPointer and the `*` load of a
            // slice-to-array conversion; guff stamps any instruction, which
            // differs for ChangeInterface). A no-op conversion returns `x`
            // itself, whose own position must not be overwritten
            // (Go: `if y != x`).
            if let (true, Value::Instr(iid)) = (y != x, y) {
                self.prog.functions.get_mut(fid).set_pos(iid, e.lparen);
            }
            return y;
        }

        let mut c = CallCommon {
            value: Value::Builtin(unsafe { std::mem::transmute(1u32) }),
            method: None,
            args: Vec::new(),
            ellipsis: e.ellipsis.is_valid(),
        };
        self.set_call_func(e, &mut c);

        if self.is_make_builtin(c.value) {
            return self.emit_make(e);
        }

        if self.is_builtin_named(c.value, "panic") {
            return self.emit_panic(e, c);
        }

        if self.is_builtin_named(c.value, "new") {
            return self.emit_new_builtin(e);
        }

        // len or cap of an array or *array is based on the type, not the
        // value, which may be nil. The value is still evaluated for its
        // effects. (If it had none, go/types folded the whole call to a
        // constant and the builder never gets here.)
        if self.is_builtin_named(c.value, "len") || self.is_builtin_named(c.value, "cap") {
            if let Some(arg) = e.args.first() {
                let t = self.type_of(arg.id());
                if let Some(n) = self.array_len_of(t) {
                    self.expr(arg); // for effects only
                    return self.int_const(n);
                }
            }
            // Otherwise treat as normal.
        }

        self.emit_call_args(e, &mut c);

        let typ = match self.prog.info.types.get(&e.id) {
            Some(tv) => self.typ_type(tv.typ),
            None => self.prog.basic_type(BasicKind::Invalid),
        };

        let block = self.block.expect("no current block");
        let id = crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::Call(Call { call: c, typ }),
            e.lparen,
        );
        // A static call to a function `ctrlflow` proved cannot return is
        // followed by a `Panic`, and the rest of this block belongs to a new,
        // unreachable one. (Go: the second half of `emitCall`.)
        if let Some(next) =
            crate::emit::emit_no_return_panic(self.prog, self.func_id, block, id, e.lparen)
        {
            self.set_block(Some(next));
        }
        Value::Instr(id)
    }

    /// Reports whether `e` denotes a type (used to distinguish `T(x)` conversions
    /// from ordinary calls). (Go: `TypeAndValue.IsType()`.)
    fn is_type_expr(&self, e: &Expr) -> bool {
        let e = unparen(e);
        if matches!(
            self.prog.info.types.get(&e.id()).map(|tv| tv.mode),
            Some(guff_types::OperandMode::TypeExpr)
        ) {
            return true;
        }
        // Syntactic fallback: hybrid source-checking of dependencies can omit
        // `TypeExpr` mode on nodes that are unambiguously types (notably
        // `[]byte` as `ArrayType` with nil Len). Without this, `T(x)` falls
        // through to value `expr()` and panics.
        match e {
            Expr::ArrayType(_)
            | Expr::StructType(_)
            | Expr::FuncType(_)
            | Expr::InterfaceType(_)
            | Expr::MapType(_)
            | Expr::ChanType(_) => true,
            Expr::StarExpr(s) => self.is_type_expr(&s.x),
            _ => false,
        }
    }

    fn is_builtin_named(&self, fun: Value, name: &str) -> bool {
        let Value::Builtin(bid) = fun else {
            return false;
        };
        self.prog.builtins.get(bid).name == name
    }

    fn is_make_builtin(&self, fun: Value) -> bool {
        self.is_builtin_named(fun, "make")
    }

    /// Lowers `panic(x)` to the `Panic` block terminator followed by an
    /// unreachable block, as go/ssa's `builder.builtin` does.
    ///
    /// Emitting it as an ordinary call instead left a fallthrough edge out of
    /// the panicking block, so `if p == nil { panic(…) }; p.F` had a join with
    /// two predecessors and the non-nil successor no longer dominated the
    /// deref — SA5011 then reported the guarded use (consul
    /// `internal/resource/sort.go`).
    ///
    /// The operand is boxed: `panic`'s recorded signature is
    /// `func(interface{})`. (Go: `emitConv(fn, b.expr(fn, args[0]), tEface)`.)
    fn emit_panic(&mut self, e: &CallExpr, mut c: CallCommon) -> Value {
        self.emit_call_args(e, &mut c);
        let x = match c.args.first() {
            Some(&x) => x,
            None => self.invalid_zero(),
        };
        let block = self.block.expect("no current block");
        crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::Panic(Panic { x }),
            e.lparen,
        );
        let unreachable = self.new_basic_block("unreachable".to_string());
        self.set_block(Some(unreachable));
        // go/ssa returns vFalse here: any non-nil value will do, and a const
        // keeps `expr` from recording a DebugRef for the discarded result.
        let bool_ty = self.prog.basic_type(BasicKind::Bool);
        self.prog
            .emit_const(Some(guff_constant::Value::Bool(false)), bool_ty)
    }

    /// Lowers `new(T)` to a heap `Alloc`, as go/ssa's `builder.builtin` does
    /// (`emitNew(fn, mustDeref(typ), pos, "new")`).
    ///
    /// Leaving it as an ordinary call to the `new` builtin hid it from every
    /// check that asks where a pointer came from: SA4031 proves `p != nil` by
    /// walking back to an `Alloc`, so `p := new(int); if p == nil` was silently
    /// not a finding.
    fn emit_new_builtin(&mut self, e: &CallExpr) -> Value {
        // The call's recorded type is `*T`; the Alloc allocates `T`.
        let ptr = self.type_of(e.id);
        // `new(undefined.T)` has no type; go/ssa never builds such a package,
        // and here it must not abort the build of the rest of it (cri-o's
        // linux-only cgroup types on a mac).
        if !guff_types::is_pointer(&self.prog.type_arena, ptr) {
            return self.invalid_zero();
        }
        let elem = guff_types::pointer::pointer_elem(&self.prog.type_arena, ptr);
        let block = self.block.expect("no current block");
        let fid = self.func_id;
        let alloc = crate::emit::emit_new(self.prog, fid, block, elem, e.lparen, "new".to_string());
        // go1.26's `new(expr)` allocates *and initialises*: the argument is a
        // value, not a type, and go/ssa stores it into the fresh cell. Skipping
        // it left the expression out of the SSA entirely, so gosec's G115 —
        // which reads `Convert` instructions — never saw dapr's
        // `new(uint32(repetition))`.
        if let Some(arg) = e.args.first() {
            if !self.is_type_expr(arg) {
                let v = self.expr(arg);
                let block = self.block.expect("no current block");
                crate::emit::emit_store(self.prog, fid, block, alloc, v, e.lparen);
            }
        }
        alloc
    }

    /// Lowers `make(T, …)` to `MakeSlice` / `MakeMap` / `MakeChan`. (Go: the
    /// `make` case of `builder.builtin`.)
    fn emit_make(&mut self, e: &CallExpr) -> Value {
        let typ = self.type_of(e.id);
        let Some(u) = self.core_type_of(typ) else {
            return self.invalid_zero();
        };

        let data = match self.prog.type_arena.get(u) {
            TypeData::Chan(_) => {
                let size = if e.args.len() >= 2 {
                    Some(self.expr(&e.args[1]))
                } else {
                    Some(self.int_zero())
                };
                InstrData::MakeChan(MakeChan { size, typ })
            }
            TypeData::Map(_) => {
                let reserve = e.args.get(1).map(|a| self.expr(a));
                InstrData::MakeMap(MakeMap { reserve, typ })
            }
            TypeData::Slice(_) => {
                let len = e.args.get(1).map(|a| self.expr(a));
                let cap = e
                    .args
                    .get(2)
                    .map(|a| self.expr(a))
                    .or(len);
                // go/ssa treats `make([]T, n, m)` with a constant `m` as
                // `new([m]T)[:n]`: an Alloc commented "makeslice", resliced.
                // gosec's G407 (and its byte-range analysis) reads exactly
                // that shape.
                if let Some(Value::Const(cid)) = cap {
                    let m = self
                        .prog
                        .constants
                        .get(cid)
                        .val
                        .as_ref()
                        .map(|v| guff_constant::int64_val(v).0)
                        .unwrap_or(0);
                    let elem = guff_types::slice_elem(&self.prog.type_arena, u);
                    let at = guff_types::new_array(&mut self.prog.type_arena, elem, m);
                    let fid = self.func_id;
                    let block = self.block.expect("no current block");
                    let alloc =
                        crate::emit::emit_new(self.prog, fid, block, at, e.lparen, "makeslice".to_string());
                    let id = crate::emit::emit_with_pos(
                        self.func_mut(),
                        block,
                        InstrData::Slice(crate::instr::Slice {
                            x: alloc,
                            low: None,
                            high: len,
                            max: None,
                            typ,
                        }),
                        e.lparen,
                    );
                    return Value::Instr(id);
                }
                InstrData::MakeSlice(MakeSlice { len, cap, typ })
            }
            _ => return self.invalid_zero(),
        };

        // The size may have moved to another block (`make(S, f(a && b))`).
        let block = self.block.expect("no current block");
        let id = crate::emit::emit_with_pos(self.func_mut(), block, data, e.lparen);
        Value::Instr(id)
    }

    fn int_zero(&mut self) -> Value {
        let int_ty = self.prog.basic_type(BasicKind::Int);
        self.prog
            .emit_const(Some(make_int64(0)), int_ty)
    }

    pub(crate) fn selection(&self, e: &SelectorExpr) -> Option<guff_types::Selection> {
        self.prog.info.selections.get(&e.id).cloned()
    }
}

/// The node id of the identifier an instance is recorded on: `g` in `g(x)`,
/// the `Sel` of `pkg.g(x)`. (Go: the `*ast.Ident` cases of `instance`.)
fn instance_ident_id(e: &Expr) -> Option<u32> {
    match unparen(e) {
        Expr::Ident(id) => Some(id.id),
        Expr::SelectorExpr(sel) => Some(sel.sel.id),
        _ => None,
    }
}
