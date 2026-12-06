//! Port of built-in function type-checking from
//! `cmd/compile/internal/types2/builtins.go`.
//!
//! **Chunk 29a**: the [`Checker::builtin`] entry + the common preamble (`...`
//! restriction, argument evaluation, arg-count check) and the value-argument
//! builtins `append` / `len` / `cap` / `copy`.
//!
//! Later sub-chunks add `make`/`new`/`delete`/`clear` (29b) and
//! `complex`/`real`/`imag`/`close`/`panic`/`recover`/`print`/`min`/`max`/
//! `unsafe.*` (29c); until then those ids fall through to a DEFERRED arm that
//! leaves the operand invalid.
//!
//! ## Deferrals (chunk-29a, see §8)
//!
//! - **Type-parameter arguments** (Go's `underIs` / `sliceElem`-over-typeset
//!   branches) are reduced to the operand's underlying type.
//! - `recordBuiltinType` records the call's signature on `call.Fun` (and any
//!   parentheses around it) wherever go/types does — never for a call whose
//!   result is a constant (`len("abc")`, `unsafe.Sizeof` of a fixed-size type).
//!   `verifyVersionf` version gates
//!   (clear/min/max → go1.21, unsafe.Add/Slice → go1.17,
//!   unsafe.SliceData/String/StringData → go1.20) are applied at the dispatch
//!   site in [`Checker::builtin`]; the `new(expr)` value form (go1.26) is gated
//!   inside `builtin_new`, which only reaches the gate once the argument itself
//!   checks out (Go reports the version error last, too).

use guff::ast::{CallExpr, Expr};
use guff::token::Token;
use guff_constant::{
    binary_op, compare, imag, make_imag, make_int64, real, sign, string_len, to_float, Value,
};
use guff_types_errors::Code;

use crate::arena::{ObjectData, ObjectId, TypeData, TypeId};
use crate::basic::BasicKind;
use crate::check::Checker;
use crate::lookup::{deref_struct_ptr, lookup_field_or_method, LookupResult};
use crate::object::builtin::{builtin_info, BuiltinId};
use crate::operand::{Operand, OperandMode};
use crate::pointer::{new_pointer, pointer_elem};
use crate::predicates::{is_integer_or_float, is_numeric, is_string, is_valid};
use crate::r#struct::{struct_field, struct_num_fields};
use crate::selection::SelectionKind;
use crate::signature::new_signature_type;
use crate::sizes::{default_sizes, Sizes};
use crate::slice::{new_slice, slice_elem};
use crate::expr::{EXCLUDE_BUILTIN, EXCLUDE_NOVALUE, EXCLUDE_TYPEXPR};
use crate::under::{all, common_under};
use crate::version::{go1_17, go1_20, go1_21, go1_26};

impl Checker {
    /// Type-check a call to built-in `id`, recording the result in `x`.
    /// Returns `true` if the call checked out, `false` (operand left invalid by
    /// the caller) otherwise.
    ///
    /// Equivalent to `Checker.builtin` (chunk-29a subset).
    pub fn builtin<'a>(&mut self, x: &mut Operand<'a>, call: &'a CallExpr, id: BuiltinId) -> bool {
        // For len(x) and cap(x) we need to know if x contains any function
        // calls or receive operations: save the current setting and clear it
        // for the evaluation of the arguments, restore it afterwards.
        if matches!(id, BuiltinId::Len | BuiltinId::Cap) {
            let saved = std::mem::replace(&mut self.env.has_call_or_recv, false);
            let ok = self.builtin_call(x, call, id);
            self.env.has_call_or_recv = saved;
            return ok;
        }
        self.builtin_call(x, call, id)
    }

    fn builtin_call<'a>(&mut self, x: &mut Operand<'a>, call: &'a CallExpr, id: BuiltinId) -> bool {
        let bin = builtin_info(id);
        let has_dots = crate::util::has_dots(call);

        // `append` is the only built-in that permits `...` for the last arg.
        if has_dots && id != BuiltinId::Append {
            self.error(
                call.ellipsis.0 as u32,
                Code::InvalidDotDotDot,
                format!("invalid operation: invalid use of ... with built-in {}", bin.name),
            );
            self.use_exprs(&call.args);
            return false;
        }

        // Evaluate value arguments. Built-ins with special argument handling
        // (make/new — their first argument is a type; offsetof — its argument
        // is a selector evaluated specially) skip this and evaluate their
        // arguments themselves.
        let special = matches!(id, BuiltinId::Make | BuiltinId::New | BuiltinId::Offsetof);
        let mut args: Vec<Operand> = Vec::new();
        let nargs;
        if special {
            nargs = call.args.len();
        } else {
            args.reserve(call.args.len());
            if call.args.len() == 1 {
                // Go's `exprList` routes a lone argument through `multiExpr`,
                // so a multi-valued call spreads across the parameters
                // (`println(two())` is two arguments, not one tuple) and
                // `single_value` must not reduce it first.
                let a = &call.args[0];
                let mut op = Operand::invalid();
                self.raw_expr(&mut op, a, None, None, false);
                self.exclude(&mut op, EXCLUDE_NOVALUE | EXCLUDE_BUILTIN | EXCLUDE_TYPEXPR);
                let tuple = op.typ.filter(|_| op.mode != OperandMode::Invalid).filter(
                    |t| matches!(self.types.get(*t), crate::arena::TypeData::Tuple(_)),
                );
                match tuple {
                    Some(t) => {
                        // `multiExpr`: a dummy expression per result,
                        // `nth(i+1, "function result")` at the call's position.
                        let pos = op.pos();
                        for i in 0..crate::tuple::tuple_len(&self.types, Some(t)) {
                            let v = crate::tuple::tuple_at(&self.types, t, i);
                            let mut e = Operand::invalid();
                            e.mode = OperandMode::Value;
                            e.typ = v.typ(&self.objects);
                            e.dummy = Some(crate::operand::Dummy {
                                what: crate::operand::DummyWhat::FunctionResult(i as u32 + 1),
                                pos,
                            });
                            args.push(e);
                        }
                    }
                    None => args.push(op),
                }
            } else {
                for a in &call.args {
                    // `exprList` → `expr`: rawExpr, exclude, singleValue.
                    let mut op = Operand::invalid();
                    self.raw_expr(&mut op, a, None, None, false);
                    self.exclude(&mut op, EXCLUDE_NOVALUE | EXCLUDE_BUILTIN | EXCLUDE_TYPEXPR);
                    self.single_value(&mut op);
                    args.push(op);
                }
            }
            nargs = args.len();
            for a in &args {
                if a.mode == OperandMode::Invalid {
                    return false;
                }
            }
            // The first argument is always in x.
            if nargs > 0 {
                *x = args[0].clone();
            }
        }

        // Argument count.
        let too_few = nargs < bin.nargs as usize;
        let too_many = !bin.variadic && nargs > bin.nargs as usize;
        if too_few || too_many {
            let msg = if too_few { "not enough" } else { "too many" };
            // `argErrPos(call)` is the closing parenthesis; `%v` of the call
            // is its source form.
            let cs = crate::exprstring::expr_string_call(call);
            self.error(
                call.rparen.0 as u32,
                Code::WrongArgCount,
                format!(
                    "invalid operation: {} arguments for {} (expected {}, found {})",
                    msg, cs, bin.nargs, nargs
                ),
            );
            return false;
        }

        // Version gates: report (and continue) when the effective Go version
        // predates a feature. Go calls `check.verifyVersionf` inside each
        // handler and ignores the result; we do them up-front at the dispatch
        // site since `call`/`id` are both in scope. Equivalent builtins.go
        // gates: clear/min/max → go1.21, unsafe.Add/Slice → go1.17,
        // unsafe.SliceData/String/StringData → go1.20. (`new(expr)` → go1.26 is
        // gated in `builtin_new`, after the argument has been checked.)
        let fpos = call.fun.pos().0 as u32;
        match id {
            BuiltinId::Clear => {
                self.verify_versionf(fpos, &go1_21(), "clear");
            }
            BuiltinId::Min => {
                self.verify_versionf(fpos, &go1_21(), "built-in min");
            }
            BuiltinId::Max => {
                self.verify_versionf(fpos, &go1_21(), "built-in max");
            }
            BuiltinId::Add => {
                self.verify_versionf(fpos, &go1_17(), "unsafe.Add");
            }
            BuiltinId::Slice => {
                self.verify_versionf(fpos, &go1_17(), "unsafe.Slice");
            }
            BuiltinId::SliceData => {
                self.verify_versionf(fpos, &go1_20(), "unsafe.SliceData");
            }
            BuiltinId::String => {
                self.verify_versionf(fpos, &go1_20(), "unsafe.String");
            }
            BuiltinId::StringData => {
                self.verify_versionf(fpos, &go1_20(), "unsafe.StringData");
            }
            _ => {}
        }

        match id {
            BuiltinId::Append => self.builtin_append(x, call, &args, nargs),
            BuiltinId::Len | BuiltinId::Cap => self.builtin_len_cap(x, call, id, bin.name),
            BuiltinId::Copy => self.builtin_copy(x, call, &args),
            BuiltinId::Make => self.builtin_make(x, call, nargs),
            BuiltinId::New => self.builtin_new(x, call),
            BuiltinId::Delete => self.builtin_delete(x, call, &args),
            BuiltinId::Clear => self.builtin_clear(x, call),
            BuiltinId::Close => self.builtin_close(x, call),
            BuiltinId::Complex => self.builtin_complex(x, &args, call),
            BuiltinId::Real | BuiltinId::Imag => self.builtin_real_imag(x, call, id),
            BuiltinId::Min | BuiltinId::Max => {
                self.builtin_min_max(x, call, &args, id, bin.name)
            }
            BuiltinId::Panic => self.builtin_panic(x, call),
            BuiltinId::Print | BuiltinId::Println => {
                let ok = self.builtin_print(call, &mut args);
                if ok {
                    x.mode = OperandMode::NoValue;
                }
                ok
            }
            BuiltinId::Recover => self.builtin_recover(x, call),
            BuiltinId::Sizeof => self.builtin_sizeof(x, call),
            BuiltinId::Alignof => self.builtin_alignof(x, call),
            BuiltinId::Offsetof => self.builtin_offsetof(x, call),
            BuiltinId::Add => self.builtin_add(x, call, &args),
            BuiltinId::Slice => self.builtin_slice(x, call, &args),
            BuiltinId::SliceData => self.builtin_slice_data(x, call),
            BuiltinId::String => self.builtin_string(x, call, &args),
            BuiltinId::StringData => self.builtin_string_data(x, call),
            // DEFERRED: test-only assert/trace.
            _ => {
                x.mode = OperandMode::Invalid;
                x.typ = Some(self.invalid_type());
                false
            }
        }
    }

    /// Record `func(params...) res` as the signature of the built-in callee
    /// `call.Fun` — go/types' `check.recordBuiltinType(call.Fun, makeSig(res,
    /// params...))` under `check.recordTypes()`. As in `makeSig`, every
    /// parameter takes its default type (an untyped constant argument is
    /// recorded as `int`, `float64`, …).
    fn record_builtin_sig(
        &mut self,
        call: &CallExpr,
        res: Option<TypeId>,
        params: &[TypeId],
        variadic: bool,
    ) {
        if !self.record_info {
            return;
        }
        let vars: Vec<ObjectId> = params
            .iter()
            .map(|&t| {
                let d = crate::predicates::default_type(&self.types, &self.typ, t);
                crate::object::var::new_param(&mut self.objects, "", d)
            })
            .collect();
        let params = crate::tuple::new_tuple(&mut self.types, &vars);
        let results = res.and_then(|r| {
            let v = crate::object::var::new_var(&mut self.objects, "", r);
            if let ObjectData::Var(var) = self.objects.get_mut(v) {
                var.set_kind(crate::object::var::VarKind::Result);
            }
            crate::tuple::new_tuple(&mut self.types, &[v])
        });
        let sig = new_signature_type(&mut self.types, None, &[], &[], params, results, variadic);
        self.record_builtin_type(&call.fun, sig);
    }

    /// go/types' `emptyInterface`: the `interface{}` that `panic` takes and
    /// `recover` returns (the type `any` is an alias of).
    fn empty_interface(&mut self) -> TypeId {
        crate::alias::unalias(&mut self.types, self.universe_any)
    }

    /// go/types' `universeByte` — the basic spelled `byte`.
    pub(crate) fn universe_byte(&self) -> TypeId {
        crate::basic::lookup_byte(&self.types).unwrap_or_else(|| self.basic(BasicKind::Uint8))
    }

    /// `close(c)` — `c` must be a sendable channel.
    fn builtin_close(&mut self, x: &mut Operand, call: &CallExpr) -> bool {
        let typ = x.typ.unwrap_or_else(|| self.invalid_type());
        // `underIs(x.typ, …)`: every term of a type parameter's type set must
        // be a closeable channel; the terms need not share an element type.
        for uu in self.typeset_unders(typ) {
            let Some(u) = uu.filter(|u| matches!(self.types.get(*u), TypeData::Chan(_))) else {
                let xs = self.operand_string_of(x);
                self.error(
                    x.pos() as u32,
                    Code::InvalidClose,
                    format!("invalid operation: cannot close non-channel {xs}"),
                );
                return false;
            };
            if crate::chan::chan_dir(&self.types, u) == crate::chan::ChanDir::RecvOnly {
                let xs = self.operand_string_of(x);
                self.error(
                    x.pos() as u32,
                    Code::InvalidClose,
                    format!("invalid operation: cannot close receive-only channel {xs}"),
                );
                return false;
            }
        }
        x.mode = OperandMode::NoValue;
        self.record_builtin_sig(call, None, &[typ], false);
        true
    }

    /// The underlying types `underIs` / `typeset` visit: `under(t)` for an
    /// ordinary type, one entry per term of a type parameter's type set
    /// (`None` for a term-less set such as `any`).
    fn typeset_unders(&mut self, t: TypeId) -> Vec<Option<TypeId>> {
        let mut unders: Vec<Option<TypeId>> = Vec::new();
        all(&mut self.types, &self.objects, &self.packages, t, |_, uu| {
            unders.push(uu);
            true
        });
        unders
    }

    /// `complex(x, y floatT) complexT`.
    fn builtin_complex<'a>(&mut self, x: &mut Operand<'a>, args: &[Operand<'a>], call: &CallExpr) -> bool {
        let mut y = args[1].clone();

        // Convert or check untyped arguments.
        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        let yt = y.typ.unwrap_or_else(|| self.invalid_type());
        let d = (!crate::predicates::is_typed(&self.types, xt) as u8)
            | (((!crate::predicates::is_typed(&self.types, yt)) as u8) << 1);
        match d {
            0 => {}
            1 => self.convert_untyped(x, yt),
            2 => {
                let xt2 = x.typ.unwrap_or_else(|| self.invalid_type());
                self.convert_untyped(&mut y, xt2);
            }
            _ => {
                // Both untyped.
                if x.mode == OperandMode::Constant && y.mode == OperandMode::Constant {
                    let uf = self.basic(BasicKind::UntypedFloat);
                    if let Some(v) = &x.val {
                        if is_numeric(&self.types, xt) && sign(&imag(v.clone())) == 0 {
                            x.typ = Some(uf);
                        }
                    }
                    if let Some(v) = &y.val {
                        if is_numeric(&self.types, yt) && sign(&imag(v.clone())) == 0 {
                            y.typ = Some(uf);
                        }
                    }
                } else {
                    let f64t = self.basic(BasicKind::Float64);
                    self.convert_untyped(x, f64t);
                    self.convert_untyped(&mut y, f64t);
                }
            }
        }
        if x.mode == OperandMode::Invalid || y.mode == OperandMode::Invalid {
            return false;
        }

        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        let yt = y.typ.unwrap_or_else(|| self.invalid_type());
        if !crate::predicates::identical(&mut self.types, &self.objects, &self.packages, xt, yt) {
            let (xs, ys) = (self.type_str(xt), self.type_str(yt));
            self.error(
                x.pos() as u32,
                Code::InvalidComplex,
                format!("complex: mismatched types {} and {}", xs, ys),
            );
            return false;
        }

        // float → complex result type. (Type parameters deferred.)
        let res = match self.basic_kind(xt) {
            Some(BasicKind::Float32) => Some(self.basic(BasicKind::Complex64)),
            Some(BasicKind::Float64) => Some(self.basic(BasicKind::Complex128)),
            Some(BasicKind::UntypedFloat) => Some(self.basic(BasicKind::UntypedComplex)),
            _ => None,
        };
        let res = match res {
            Some(t) => t,
            None => {
                let xs = self.type_str(xt);
                self.error(
                    x.pos() as u32,
                    Code::InvalidComplex,
                    format!("arguments have type {}, expected floating-point", xs),
                );
                return false;
            }
        };

        if x.mode == OperandMode::Constant && y.mode == OperandMode::Constant {
            if let (Some(xv), Some(yv)) = (&x.val, &y.val) {
                x.val = Some(binary_op(
                    to_float(xv.clone()),
                    Token::ADD,
                    make_imag(to_float(yv.clone())),
                ));
            }
        } else {
            x.mode = OperandMode::Value;
        }
        if x.mode != OperandMode::Constant {
            self.record_builtin_sig(call, Some(res), &[xt, xt], false);
        }
        x.typ = Some(res);
        true
    }

    /// `real(complexT) floatT` / `imag(complexT) floatT`.
    fn builtin_real_imag(&mut self, x: &mut Operand, call: &CallExpr, id: BuiltinId) -> bool {
        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        if !crate::predicates::is_typed(&self.types, xt) {
            if x.mode == OperandMode::Constant {
                if is_numeric(&self.types, xt) {
                    x.typ = Some(self.basic(BasicKind::UntypedComplex));
                }
            } else {
                let c128 = self.basic(BasicKind::Complex128);
                self.convert_untyped(x, c128);
                if x.mode == OperandMode::Invalid {
                    return false;
                }
            }
        }

        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        let res = match self.basic_kind(xt) {
            Some(BasicKind::Complex64) => Some(self.basic(BasicKind::Float32)),
            Some(BasicKind::Complex128) => Some(self.basic(BasicKind::Float64)),
            Some(BasicKind::UntypedComplex) => Some(self.basic(BasicKind::UntypedFloat)),
            _ => None,
        };
        let res = match res {
            Some(t) => t,
            None => {
                let code = if id == BuiltinId::Real {
                    Code::InvalidReal
                } else {
                    Code::InvalidImag
                };
                let xs = self.type_str(xt);
                self.error(
                    x.pos() as u32,
                    code,
                    format!("argument has type {}, expected complex type", xs),
                );
                return false;
            }
        };

        if x.mode == OperandMode::Constant {
            if let Some(v) = &x.val {
                x.val = Some(if id == BuiltinId::Real {
                    real(v.clone())
                } else {
                    imag(v.clone())
                });
            }
        } else {
            x.mode = OperandMode::Value;
        }
        if x.mode != OperandMode::Constant {
            self.record_builtin_sig(call, Some(res), &[xt], false);
        }
        x.typ = Some(res);
        true
    }

    /// `min(x, ...)` / `max(x, ...)`.
    fn builtin_min_max<'a>(
        &mut self,
        x: &mut Operand<'a>,
        call: &CallExpr,
        args: &[Operand<'a>],
        id: BuiltinId,
        name: &str,
    ) -> bool {
        let op = if id == BuiltinId::Max {
            Token::GTR
        } else {
            Token::LSS
        };

        for (i, a) in args.iter().enumerate() {
            let mut a = a.clone();
            if a.mode == OperandMode::Invalid {
                return false;
            }
            let at = a.typ.unwrap_or_else(|| self.invalid_type());
            if !crate::predicates::all_ordered(&mut self.types, &self.objects, &self.packages, at)
            {
                let as_ = self.operand_string_of(&a);
                self.error(
                    a.pos() as u32,
                    Code::InvalidMinMaxOperand,
                    format!("invalid argument: {as_} cannot be ordered"),
                );
                return false;
            }
            // The first argument is already in x.
            if i > 0 {
                self.match_types(x, &mut a);
                if x.mode == OperandMode::Invalid {
                    return false;
                }
                let xt = x.typ.unwrap_or_else(|| self.invalid_type());
                let at = a.typ.unwrap_or_else(|| self.invalid_type());
                if !crate::predicates::identical(
                    &mut self.types,
                    &self.objects,
                    &self.packages,
                    xt,
                    at,
                ) {
                    let (xs, as_) = (self.type_str(xt), self.type_str(at));
                    let ae = a.expr.map(crate::exprstring::expr_string).unwrap_or_default();
                    self.error(
                        a.pos() as u32,
                        Code::MismatchedTypes,
                        format!(
                            "invalid argument: mismatched types {} (previous argument) and {} (type of {})",
                            xs, as_, ae
                        ),
                    );
                    return false;
                }
                if x.mode == OperandMode::Constant && a.mode == OperandMode::Constant {
                    if let (Some(xv), Some(av)) = (&x.val, &a.val) {
                        if compare(av.clone(), op, xv.clone()) {
                            *x = a.clone();
                        }
                    }
                } else {
                    x.mode = OperandMode::Value;
                }
            }
        }

        // If x is still untyped (e.g. min of one untyped constant treated as a
        // value), give it its default type.
        if x.mode != OperandMode::Constant {
            x.mode = OperandMode::Value;
            let any = self.universe_any;
            self.assignment(x, Some(any), &format!("argument to built-in {}", name));
            if x.mode == OperandMode::Invalid {
                return false;
            }
        }
        if x.mode != OperandMode::Constant {
            let t = x.typ.unwrap_or_else(|| self.invalid_type());
            self.record_builtin_sig(call, Some(t), &vec![t; args.len()], false);
        }
        true
    }

    /// `panic(x)`.
    fn builtin_panic(&mut self, x: &mut Operand, call: &CallExpr) -> bool {
        let any = self.universe_any;
        self.assignment(x, Some(any), "argument to panic");
        if x.mode == OperandMode::Invalid {
            return false;
        }
        x.mode = OperandMode::NoValue;
        let empty = self.empty_interface();
        self.record_builtin_sig(call, None, &[empty], false);
        true
    }

    /// `print(x, ...)` / `println(x, ...)`.
    fn builtin_print(&mut self, call: &CallExpr, args: &mut [Operand]) -> bool {
        let mut params: Vec<TypeId> = Vec::with_capacity(args.len());
        for a in args.iter_mut() {
            self.assignment(a, None, "argument to built-in print");
            if a.mode == OperandMode::Invalid {
                return false;
            }
            params.push(a.typ.unwrap_or_else(|| self.invalid_type()));
        }
        self.record_builtin_sig(call, None, &params, false);
        // The result of print is recorded on the first operand by the caller;
        // we set it below in builtin() via the returned NoValue mode.
        true
    }

    /// `recover() interface{}`.
    fn builtin_recover(&mut self, x: &mut Operand, call: &CallExpr) -> bool {
        x.mode = OperandMode::Value;
        // go/types: `x.typ = &emptyInterface` — spelled `interface{}`, not
        // the `any` alias.
        let empty = self.empty_interface();
        x.typ = Some(empty);
        self.record_builtin_sig(call, Some(empty), &[], false);
        true
    }

    /// `unsafe.Sizeof(x T) uintptr`. `x` already holds the (evaluated) argument.
    fn builtin_sizeof(&mut self, x: &mut Operand, call: &CallExpr) -> bool {
        self.assignment(x, None, "argument to unsafe.Sizeof");
        if x.mode == OperandMode::Invalid {
            return false;
        }
        let t = x.typ.unwrap_or_else(|| self.invalid_type());
        if self.has_var_size(t) {
            // Size depends on a type parameter — not a compile-time constant.
            x.mode = OperandMode::Value;
            let uintptr = self.basic(BasicKind::Uintptr);
            self.record_builtin_sig(call, Some(uintptr), &[t], false);
        } else {
            let size = self.conf_sizeof(t);
            if size < 0 {
                let xs = self.operand_string_of(x);
                self.error(
                    x.pos() as u32,
                    Code::TypeTooLarge,
                    format!("{} is too large", xs),
                );
                return false;
            }
            x.mode = OperandMode::Constant;
            x.val = Some(make_int64(size));
        }
        x.typ = Some(self.basic(BasicKind::Uintptr));
        true
    }

    /// `unsafe.Alignof(x T) uintptr`. `x` already holds the (evaluated) argument.
    fn builtin_alignof(&mut self, x: &mut Operand, call: &CallExpr) -> bool {
        self.assignment(x, None, "argument to unsafe.Alignof");
        if x.mode == OperandMode::Invalid {
            return false;
        }
        let t = x.typ.unwrap_or_else(|| self.invalid_type());
        if self.has_var_size(t) {
            x.mode = OperandMode::Value;
            let uintptr = self.basic(BasicKind::Uintptr);
            self.record_builtin_sig(call, Some(uintptr), &[t], false);
        } else {
            // alignof always returns a value >= 1.
            x.mode = OperandMode::Constant;
            x.val = Some(make_int64(self.conf_alignof(t)));
        }
        x.typ = Some(self.basic(BasicKind::Uintptr));
        true
    }

    /// `unsafe.Offsetof(x.f) uintptr`, where the argument must be a selector
    /// (its operand is *not* pre-evaluated — handled here).
    fn builtin_offsetof<'a>(&mut self, x: &mut Operand<'a>, call: &'a CallExpr) -> bool {
        let arg0 = &call.args[0];
        let selx = match unparen_expr(arg0) {
            Expr::SelectorExpr(s) => s,
            _ => {
                self.error(
                    arg0.pos().0 as u32,
                    Code::BadOffsetofSyntax,
                    "invalid argument: argument to unsafe.Offsetof is not a selector expression"
                        .to_string(),
                );
                self.use_exprs(std::slice::from_ref(arg0));
                return false;
            }
        };

        // Evaluate the selector's base operand (`x` in `x.f`).
        self.expr(x, &selx.x);
        if x.mode == OperandMode::Invalid {
            return false;
        }

        let xtyp = x.typ.unwrap_or_else(|| self.invalid_type());
        let base = deref_struct_ptr(&self.types, xtyp);
        let sel = selx.sel.name.clone();
        let result = lookup_field_or_method(
            &mut self.types,
            &self.objects,
            &self.packages,
            base,
            false,
            Some(self.pkg),
            &sel,
        );

        let (obj, index, indirect) = match result {
            LookupResult::Found {
                obj,
                index,
                indirect,
            } => (obj, index, indirect),
            // Ambiguous / pointer-receiver / not found: there is no single field.
            _ => {
                let bs = self.type_str(base);
                self.error(
                    x.pos() as u32,
                    Code::MissingFieldOrMethod,
                    format!("invalid argument: {} has no single field {}", bs, sel),
                );
                return false;
            }
        };

        // A method (value) is not a field.
        if matches!(self.objects.get(obj), ObjectData::Func(_)) {
            self.error(
                arg0.pos().0 as u32,
                Code::InvalidOffsetof,
                format!("invalid argument: {} is a method value", sel),
            );
            return false;
        }
        if indirect {
            let bs = self.type_str(base);
            self.error(
                x.pos() as u32,
                Code::InvalidOffsetof,
                format!(
                    "invalid argument: field {} is embedded via a pointer in {}",
                    sel, bs
                ),
            );
            return false;
        }

        // recordSelection(FieldVal) for the (non-method, non-indirect) field.
        // `index` is still needed by `conf_offsetof` below, so clone it.
        self.record_selection(
            selx,
            SelectionKind::FieldVal,
            base,
            obj,
            index.clone(),
            false,
        );

        if self.has_var_size(base) {
            x.mode = OperandMode::Value;
            let uintptr = self.basic(BasicKind::Uintptr);
            // `obj.Type()` — the field is a Var (methods were rejected above).
            let field_typ = match self.objects.get(obj) {
                ObjectData::Var(v) => v.typ(),
                _ => self.invalid_type(),
            };
            self.record_builtin_sig(call, Some(uintptr), &[field_typ], false);
        } else {
            let offs = self.conf_offsetof(base, &index);
            if offs < 0 {
                let xs = self.operand_string_of(x);
                self.error(
                    x.pos() as u32,
                    Code::TypeTooLarge,
                    format!("{} is too large", xs),
                );
                return false;
            }
            x.mode = OperandMode::Constant;
            x.val = Some(make_int64(offs));
        }
        x.typ = Some(self.basic(BasicKind::Uintptr));
        true
    }

    /// `unsafe.Add(ptr unsafe.Pointer, len IntegerType) unsafe.Pointer`.
    /// `x` already holds the first (evaluated) argument; `args[1]` is the
    /// length. The go1.17 version gate is applied at the dispatch site (see
    /// `builtin`).
    fn builtin_add<'a>(&mut self, x: &mut Operand<'a>, call: &CallExpr, args: &[Operand<'a>]) -> bool {
        let usp = self.basic(BasicKind::UnsafePointer);
        self.assignment(x, Some(usp), "argument to unsafe.Add");
        if x.mode == OperandMode::Invalid {
            return false;
        }
        let mut y = args[1].clone();
        if !self.is_valid_index(&mut y, Code::InvalidUnsafeAdd, "length", true) {
            return false;
        }
        x.mode = OperandMode::Value;
        x.typ = Some(usp);
        let yt = y.typ.unwrap_or_else(|| self.invalid_type());
        self.record_builtin_sig(call, Some(usp), &[usp, yt], false);
        true
    }

    /// `unsafe.Slice(ptr *T, len IntegerType) []T`. The go1.17 version gate is
    /// applied at the dispatch site (see `builtin`).
    fn builtin_slice<'a>(&mut self, x: &mut Operand<'a>, call: &CallExpr, args: &[Operand<'a>]) -> bool {
        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        let (u, _) = common_under(&mut self.types, &self.objects, &self.packages, xt, None);
        let ptr = u.filter(|&uid| matches!(self.types.get(uid), TypeData::Pointer(_)));
        let base = ptr.map(|uid| pointer_elem(&self.types, uid));
        let (ptr, base) = match (ptr, base) {
            (Some(p), Some(b)) => (p, b),
            _ => {
                let xs = self.operand_string_of(x);
                self.error(
                    x.pos() as u32,
                    Code::InvalidUnsafeSlice,
                    format!("invalid argument: {} is not a pointer", xs),
                );
                return false;
            }
        };
        let mut y = args[1].clone();
        if !self.is_valid_index(&mut y, Code::InvalidUnsafeSlice, "length", false) {
            return false;
        }
        x.mode = OperandMode::Value;
        let res = new_slice(&mut self.types, base);
        x.typ = Some(res);
        let yt = y.typ.unwrap_or_else(|| self.invalid_type());
        self.record_builtin_sig(call, Some(res), &[ptr, yt], false);
        true
    }

    /// `unsafe.SliceData(slice []T) *T`. The go1.20 version gate is applied at
    /// the dispatch site (see `builtin`).
    fn builtin_slice_data(&mut self, x: &mut Operand, call: &CallExpr) -> bool {
        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        let (u, _) = common_under(&mut self.types, &self.objects, &self.packages, xt, None);
        let slice = u.filter(|&uid| matches!(self.types.get(uid), TypeData::Slice(_)));
        let elem = slice.map(|uid| slice_elem(&self.types, uid));
        let (slice, elem) = match (slice, elem) {
            (Some(s), Some(e)) => (s, e),
            _ => {
                let xs = self.operand_string_of(x);
                self.error(
                    x.pos() as u32,
                    Code::InvalidUnsafeSliceData,
                    format!("invalid argument: {} is not a slice", xs),
                );
                return false;
            }
        };
        x.mode = OperandMode::Value;
        let res = new_pointer(&mut self.types, elem);
        x.typ = Some(res);
        self.record_builtin_sig(call, Some(res), &[slice], false);
        true
    }

    /// `unsafe.String(ptr *byte, len IntegerType) string`. The go1.20 version
    /// gate is treated as satisfied.
    fn builtin_string<'a>(&mut self, x: &mut Operand<'a>, call: &CallExpr, args: &[Operand<'a>]) -> bool {
        let byte_t = self.universe_byte();
        let ptr_byte = new_pointer(&mut self.types, byte_t);
        self.assignment(x, Some(ptr_byte), "argument to unsafe.String");
        if x.mode == OperandMode::Invalid {
            return false;
        }
        let mut y = args[1].clone();
        if !self.is_valid_index(&mut y, Code::InvalidUnsafeString, "length", false) {
            return false;
        }
        x.mode = OperandMode::Value;
        let str_t = self.basic(BasicKind::String);
        x.typ = Some(str_t);
        if self.record_info {
            let byte = self.universe_byte();
            let ptr_byte = new_pointer(&mut self.types, byte);
            let yt = y.typ.unwrap_or_else(|| self.invalid_type());
            self.record_builtin_sig(call, Some(str_t), &[ptr_byte, yt], false);
        }
        true
    }

    /// `unsafe.StringData(str string) *byte`. The go1.20 version gate is
    /// applied at the dispatch site (see `builtin`).
    fn builtin_string_data(&mut self, x: &mut Operand, call: &CallExpr) -> bool {
        let str_t = self.basic(BasicKind::String);
        self.assignment(x, Some(str_t), "argument to unsafe.StringData");
        if x.mode == OperandMode::Invalid {
            return false;
        }
        x.mode = OperandMode::Value;
        let byte_t = self.universe_byte();
        x.typ = Some(new_pointer(&mut self.types, byte_t));
        if self.record_info {
            let byte = self.universe_byte();
            let res = new_pointer(&mut self.types, byte);
            self.record_builtin_sig(call, Some(res), &[str_t], false);
        }
        true
    }

    // ---- sizes plumbing (Config.Sizes or the gc/amd64 default) -------------

    /// The effective [`Sizes`]: `conf.sizes` if set, else the `gc`/`amd64`
    /// default (Go's `stdSizes`).
    fn effective_sizes(&self) -> Sizes {
        self.conf.sizes.unwrap_or_else(default_sizes)
    }

    /// `(conf *Config) sizeof(T)`.
    pub(crate) fn conf_sizeof(&self, t: TypeId) -> i64 {
        self.effective_sizes()
            .sizeof(&self.types, &self.objects, &self.packages, t)
    }

    /// `(conf *Config) alignof(T)` — always >= 1.
    fn conf_alignof(&self, t: TypeId) -> i64 {
        self.effective_sizes()
            .alignof(&self.types, &self.objects, &self.packages, t)
    }

    /// `(conf *Config) offsetof(T, index)`. Walks the field-index path,
    /// accumulating per-struct field offsets. A negative result means the type
    /// is too large.
    fn conf_offsetof(&self, base: TypeId, index: &[i32]) -> i64 {
        let sizes = self.effective_sizes();
        let mut offs = 0i64;
        let mut t = base;
        for &i in index {
            let i = i as usize;
            let u = t.underlying(&self.types);
            let n = struct_num_fields(&self.types, u);
            let fields: Vec<_> = (0..n).map(|j| struct_field(&self.types, u, j)).collect();
            let offsets = sizes.offsetsof(&self.types, &self.objects, &self.packages, &fields);
            let d = offsets[i];
            if d < 0 {
                return -1;
            }
            offs += d;
            if offs < 0 {
                return -1;
            }
            t = fields[i]
                .typ(&self.objects)
                .expect("struct field has a type");
        }
        offs
    }

    /// `Checker.hasVarSize` (go1.27 `builtins.go`): whether the size of `t`
    /// is variable because of type parameters, or infinite because of a
    /// cycle the type's own check has not reported yet. A cycle through the
    /// object path is reported here (`cycleError`) and counts as variable,
    /// so `unsafe.Sizeof` of it is not a constant.
    ///
    /// Go walks a `Named`'s RHS so that every name of a `type B A` chain is
    /// on the path; guff keeps no separate RHS (`from_rhs` is the
    /// underlying), so a chain is crossed in one step and only its first
    /// name joins the cycle. That changes at most which element a
    /// multi-element cycle is reported on.
    pub(crate) fn has_var_size(&mut self, t: TypeId) -> bool {
        let t = crate::alias::unalias_readonly(&self.types, t);
        match self.types.get(t) {
            TypeData::Named(n) => {
                let (obj, is_instance, u) = (n.obj(), n.is_instance(), n.underlying());
                if let Some(&v) = self.var_size.get(&t) {
                    return v;
                }
                if let Some(i) = self.var_size_path_index(t, obj, is_instance) {
                    self.var_size_cycle_error(i);
                    return true;
                }

                self.var_size_path.push((self.obj_path.len(), t));
                self.push(obj);
                // An incomplete Named (still being declared) has no
                // underlying yet: nothing to walk.
                let mut var_size = match u {
                    Some(u) if u != t => self.has_var_size(u),
                    _ => false,
                };
                self.pop();
                self.var_size_path.pop();

                // Special case for portable simd types that rewrite to
                // unknown sizes.
                if obj.name(&self.objects) == "_simd"
                    && obj
                        .pkg(&self.objects)
                        .is_some_and(|p| self.packages.get(p).path() == "simd")
                {
                    var_size = true;
                }

                *self.var_size.entry(t).or_insert(var_size)
            }
            TypeData::Array(_) => {
                // The array length is already computed. If it was a valid
                // length, it is constant; else, an error was reported in the
                // computation.
                let elem = crate::array::array_elem(&self.types, t);
                self.has_var_size(elem)
            }
            TypeData::Struct(_) => {
                let n = struct_num_fields(&self.types, t);
                for i in 0..n {
                    let f = struct_field(&self.types, t, i);
                    let ftyp = f.typ(&self.objects).expect("struct field has a type");
                    if self.has_var_size(ftyp) {
                        return true;
                    }
                }
                false
            }
            TypeData::TypeParam(_) => true,
            _ => false,
        }
    }

    /// `check.objPathIdx[t.obj]` for the `Named` `t` declared by `obj`.
    ///
    /// An instance is on the path only if `has_var_size` pushed that very
    /// instance (Go: its own `TypeName`); a declared type matches its
    /// object anywhere on the path except where it stands for an instance.
    pub(crate) fn var_size_path_index(&self, t: TypeId, obj: ObjectId, is_instance: bool) -> Option<usize> {
        if is_instance {
            return self
                .var_size_path
                .iter()
                .find(|&&(_, typ)| typ == t)
                .map(|&(i, _)| i);
        }
        self.obj_path.iter().enumerate().position(|(i, &o)| {
            o == obj
                && !self.var_size_path.iter().any(|&(j, typ)| {
                    j == i && matches!(self.types.get(typ), TypeData::Named(n) if n.is_instance())
                })
        })
    }

    /// `check.cycleError(cycle, firstInSrc(cycle))` for the cycle
    /// `obj_path[i..]` found by `has_var_size`, `is_complete` or
    /// `valid_cycle`.
    ///
    /// Go adds a `\t%s refers to %s` line per edge; guff keeps the first
    /// line only (as `valid_type_cycle_error` does). An instance shares its
    /// origin's object, so it is reported at the declaration rather than
    /// at the instantiation.
    pub(crate) fn var_size_cycle_error(&mut self, i: usize) {
        let cycle: Vec<(ObjectId, Option<TypeId>)> = (i..self.obj_path.len())
            .map(|k| {
                let obj = self.obj_path[k];
                let typ = self
                    .var_size_path
                    .iter()
                    .find(|&&(j, _)| j == k)
                    .map(|&(_, t)| t)
                    .or_else(|| obj.typ(&self.objects));
                (obj, typ)
            })
            .collect();
        // firstInSrc: the element with the smallest source position.
        let mut start = 0;
        for (k, &(o, _)) in cycle.iter().enumerate().skip(1) {
            if o.pos(&self.objects) < cycle[start].0.pos(&self.objects) {
                start = k;
            }
        }
        let (obj, typ) = cycle[start];
        let is_tname = matches!(self.objects.get(obj), ObjectData::TypeName(_));
        // If obj is a type alias, mark it as valid (not broken) in order to
        // avoid follow-on errors.
        if let Some(a) = typ.filter(|&a| is_tname && matches!(self.types.get(a), TypeData::Alias(_))) {
            let invalid = self.invalid_type();
            crate::alias::alias_set_rhs(&mut self.types, a, invalid);
        }
        let name = self.cycle_name(obj, typ);
        let msg = match (cycle.len() == 1, is_tname) {
            (true, true) => format!("invalid recursive type: {} refers to itself", name),
            (true, false) => format!("invalid cycle in declaration: {} refers to itself", name),
            (false, true) => format!("invalid recursive type {}", name),
            (false, false) => format!("invalid cycle in declaration of {}", name),
        };
        self.error(obj.pos(&self.objects), Code::InvalidDeclCycle, msg);
    }

    /// The `BasicKind` of `t` if its underlying type is a `Basic`, else `None`.
    fn basic_kind(&self, t: TypeId) -> Option<BasicKind> {
        match self.types.get(t.underlying(&self.types)) {
            TypeData::Basic(b) => Some(b.kind()),
            _ => None,
        }
    }

    /// `make(T, n)` / `make(T, n, m)`.
    fn builtin_make(&mut self, x: &mut Operand, call: &CallExpr, nargs: usize) -> bool {
        let t = self.var_type(&call.args[0]);
        if !is_valid(&self.types, t) {
            return false;
        }
        // `commonUnder(T, cond)`: for a type parameter this is the underlying
        // type shared by every term of its type set, with `cond` rejecting the
        // terms `make` cannot build. Reading `underlying()` directly — what
        // this did — sees the *constraint interface* of a type parameter and
        // rejects it out of hand, so `make(T)` inside
        // `func Set[K comparable, V any, T ~map[K]V]` was "cannot make T: type
        // must be slice, map, or channel" and took tailscale's `util/mak` with
        // it.
        //
        // The loop is written out rather than calling `under::common_under`
        // because the condition has to look types up in the arena, and that
        // function holds it mutably for the whole call.
        let mut pairs: Vec<(Option<TypeId>, Option<TypeId>)> = Vec::new();
        crate::under::typeset_iter(
            &mut self.types,
            &self.objects,
            &self.packages,
            t,
            |tt, uu| {
                pairs.push((tt, uu));
                true
            },
        );
        let mut cu: Option<TypeId> = None;
        let mut ct: Option<TypeId> = None;
        let mut cause: Option<String> = None;
        for (tt, uu) in pairs {
            // `cond` first, exactly as upstream orders it: a term `make`
            // cannot build is reported as such even when the terms also differ.
            match uu {
                None => {
                    cause = Some("no specific type".to_string());
                }
                Some(u) => match self.types.get(u) {
                    TypeData::Slice(_) | TypeData::Map(_) | TypeData::Chan(_) => {}
                    _ => cause = Some("type must be slice, map, or channel".to_string()),
                },
            }
            if cause.is_some() {
                break;
            }
            let u = uu.expect("checked above");
            let this_t = tt.expect("tt is Some when uu is Some");
            if let Some(prev) = cu {
                if !crate::predicates::identical(
                    &mut self.types,
                    &self.objects,
                    &self.packages,
                    prev,
                    u,
                ) {
                    // `commonUnder`'s own wording for terms that do not share
                    // an underlying type.
                    let (a, b) = (
                        self.type_str(ct.expect("set with cu")),
                        self.type_str(this_t),
                    );
                    cause = Some(format!("{a} and {b} have different underlying types"));
                    break;
                }
            }
            cu = Some(u);
            ct = Some(this_t);
        }
        let u = match (cu, cause) {
            (Some(u), None) => u,
            (_, cause) => {
                // go/types: `invalidArg+"cannot make %s: %s", arg0` — the argument
                // expression as written, not its type.
                let es = crate::exprstring::expr_string(&call.args[0]);
                let cause = cause.unwrap_or_else(|| "no specific type".to_string());
                self.error(
                    call.args[0].pos().0 as u32,
                    Code::InvalidMake,
                    format!("invalid argument: cannot make {}: {}", es, cause),
                );
                return false;
            }
        };
        let min = match self.types.get(u) {
            TypeData::Slice(_) => 2,
            // Any other term was excluded by the condition above.
            _ => 1,
        };
        if nargs < min || min + 1 < nargs {
            self.error(
                call.pos().0 as u32,
                Code::WrongArgCount,
                format!(
                    "make expects {} or {} arguments; found {}",
                    min,
                    min + 1,
                    nargs
                ),
            );
            return false;
        }

        // The size arguments must be valid integer indices.
        let mut types: Vec<TypeId> = vec![t];
        let mut sizes: Vec<i64> = Vec::new();
        for arg in &call.args[1..] {
            // ok to continue with an invalid type
            let (typ, size) = self.index(arg, -1);
            types.push(typ);
            if size >= 0 {
                sizes.push(size);
            }
        }
        if sizes.len() == 2 && sizes[0] > sizes[1] {
            self.error(
                call.args[1].pos().0 as u32,
                Code::SwappedMakeArgs,
                "length and capacity swapped".to_string(),
            );
            // safe to continue
        }

        x.mode = OperandMode::Value;
        x.typ = Some(t);
        self.record_builtin_sig(call, Some(t), &types, false);
        true
    }

    /// `new(T)` — yields a `*T`.
    fn builtin_new<'a>(&mut self, x: &mut Operand<'a>, call: &'a CallExpr) -> bool {
        let arg = &call.args[0];

        // `new` takes either a type (`new(T)`) or, since go1.26, a value
        // (`new(x)` allocates a *T initialised to x). Go distinguishes the two
        // with `exprOrType`; our `expr` cannot evaluate composite type syntax
        // (`[]int`, `map[k]v`, `struct{...}`), so probe the argument as a type
        // first and roll back the "is not a type" diagnostics that probe emits
        // when it turns out to be a value.
        let mark = self.errors_mark();
        let delayed_mark = self.delayed.len();
        // Only shapes that can name a type are probed: any other one would
        // reach `typ`'s `default` arm, which evaluates the argument as a value
        // before the rollback below (see `may_denote_type`).
        let t = if crate::expr::may_denote_type(arg) {
            self.typ_probe(arg)
        } else {
            self.invalid_type()
        };
        if is_valid(&self.types, t) {
            // `exprOrType(x, arg, false)`: a bare generic type is rejected
            // (`nonGeneric`), and `new` gives up.
            x.mode = OperandMode::TypeExpr;
            x.typ = Some(t);
            self.non_generic(x, arg, None);
            if x.mode == OperandMode::Invalid {
                return false;
            }
            // go/types: `new(T)` → `check.validVarType(arg, x.typ())`.
            self.valid_var_type(arg.pos().0 as u32, t);
            x.mode = OperandMode::Value;
            let res = crate::pointer::new_pointer(&mut self.types, t);
            x.typ = Some(res);
            self.record_builtin_sig(call, Some(res), &[t], false);
            return true;
        }
        // A broken type literal (`new([-1]int)`) is still `new(T)`: keep the
        // probe's diagnostics; evaluating it again as an operand would repeat
        // them and add `… (type) is not an expression`.
        if crate::expr::is_type_literal(arg) {
            x.mode = OperandMode::Invalid;
            x.typ = Some(self.invalid_type());
            return false;
        }
        self.rollback_errors(mark);
        // As in `expr_or_type`: the value path queues its own delayed actions.
        self.delayed.truncate(delayed_mark);

        // new(expr): the operand's type is the allocated type.
        self.raw_expr_or_type(x, arg, false);
        if x.mode == OperandMode::Invalid {
            x.typ = Some(self.invalid_type());
            return false;
        }
        // `exprOrType` excludes novalue (hence "used as value or type"), then
        // `new` excludes builtin. A type expression here is one the `typ`
        // probe above rejected; report it rather than accept it silently.
        self.exclude(x, EXCLUDE_NOVALUE | EXCLUDE_BUILTIN);
        self.exclude(x, EXCLUDE_TYPEXPR);
        if x.mode == OperandMode::Invalid {
            return false;
        }
        // An untyped operand takes its default type; this also rejects
        // untyped nil and constant overflow (Go: `check.assignment(x, nil, ..)`).
        let untyped = x
            .typ
            .map(|t| crate::predicates::is_untyped(&self.types, t))
            .unwrap_or(false);
        if untyped {
            self.assignment(x, None, "argument to new");
            if x.mode == OperandMode::Invalid {
                x.typ = Some(self.invalid_type());
                return false;
            }
        }
        // Report the version error only once the argument itself checks out,
        // matching Go's ordering.
        self.verify_versionf(call.fun.pos().0 as u32, &go1_26(), "new(expr)");

        let elem = x.typ.unwrap_or_else(|| self.invalid_type());
        x.mode = OperandMode::Value;
        let res = crate::pointer::new_pointer(&mut self.types, elem);
        x.typ = Some(res);
        self.record_builtin_sig(call, Some(res), &[elem], false);
        true
    }

    /// `delete(m, k)`.
    fn builtin_delete<'a>(&mut self, x: &mut Operand<'a>, call: &CallExpr, args: &[Operand<'a>]) -> bool {
        let map_typ = x.typ.unwrap_or_else(|| self.invalid_type());
        // `underIs`: every term must be a map, and all of them must agree on
        // the key type (the value types may differ).
        let mut key: Option<TypeId> = None;
        for uu in self.typeset_unders(map_typ) {
            let Some(u) = uu.filter(|u| matches!(self.types.get(*u), TypeData::Map(_))) else {
                let xs = self.operand_string_of(x);
                self.error(
                    x.pos() as u32,
                    Code::InvalidDelete,
                    format!("invalid argument: {xs} is not a map"),
                );
                return false;
            };
            let k = crate::map::map_key(&self.types, u);
            if let Some(prev) = key {
                if !crate::predicates::identical(
                    &mut self.types,
                    &self.objects,
                    &self.packages,
                    prev,
                    k,
                ) {
                    let xs = self.operand_string_of(x);
                    self.error(
                        x.pos() as u32,
                        Code::InvalidDelete,
                        format!("invalid argument: maps of {xs} must have identical key types"),
                    );
                    return false;
                }
            }
            key = Some(k);
        }
        let key = key.unwrap_or_else(|| self.invalid_type());

        let mut k = args[1].clone();
        self.assignment(&mut k, Some(key), "argument to delete");
        if k.mode == OperandMode::Invalid {
            return false;
        }
        x.mode = OperandMode::NoValue;
        self.record_builtin_sig(call, None, &[map_typ, key], false);
        true
    }

    /// `clear(m)` / `clear(s)` — clears a map or slice.
    fn builtin_clear(&mut self, x: &mut Operand, call: &CallExpr) -> bool {
        let typ = x.typ.unwrap_or_else(|| self.invalid_type());
        // The message already says "(or constrained by)"; now it is true.
        // `underIs`: every term of the type set must be a map or a slice
        // (`~[]int | ~map[int]int` is clearable).
        let ok = self.typeset_unders(typ).into_iter().all(|uu| {
            uu.is_some_and(|u| matches!(self.types.get(u), TypeData::Map(_) | TypeData::Slice(_)))
        });
        if !ok {
            let xs = self.operand_string_of(x);
            self.error(
                x.pos() as u32,
                Code::InvalidClear,
                format!(
                    "invalid argument: cannot clear {xs}: argument must be (or constrained by) map or slice"
                ),
            );
            return false;
        }
        x.mode = OperandMode::NoValue;
        self.record_builtin_sig(call, None, &[typ], false);
        true
    }

    /// `append(s S, x ...E) S`.
    fn builtin_append<'a>(
        &mut self,
        x: &mut Operand<'a>,
        call: &'a CallExpr,
        args: &[Operand<'a>],
        nargs: usize,
    ) -> bool {
        // The first argument must be a slice; E is its element type.
        let s_typ = x.typ.unwrap_or_else(|| self.invalid_type());
        let elem = match self.slice_elem_checked(x) {
            Ok(e) => e,
            Err(msg) => {
                self.error(x.pos() as u32, Code::InvalidAppend, format!("invalid append: {msg}"));
                return false;
            }
        };

        // Special case: append(bytes, y...) appends the bytes of y, where the
        // type set of y is {string} or {string, []byte}. go/types: nargs==2
        // && dots, x assignable to []byte, and every term of typeset(y) is a
        // []byte (`Identical(s.elem, universeByte)`) or a string, at least
        // one being a string. A type parameter constrained by
        // `~[]byte | ~string` takes this path; `~[]byte` alone does not.
        if nargs == 2 && crate::util::has_dots(call) {
            let byte = self.universe_byte();
            let byte_slice = new_slice(&mut self.types, byte);
            let y_typ = args[1].typ.unwrap_or_else(|| self.invalid_type());
            if self.assignable_to(x, byte_slice).ok && self.typeset_is_bytes_or_string(y_typ) {
                // go/types does not run `check.arguments` here: the operands
                // were already evaluated (a lone `two()...` spread into two),
                // and an untyped string argument keeps its untyped type.
                // `makeSig(x.typ(), x.typ(), y.typ())`: an untyped string
                // argument is recorded as `string`.
                self.record_builtin_sig(call, Some(s_typ), &[s_typ, y_typ], true);
                x.mode = OperandMode::Value;
                x.typ = Some(s_typ);
                return true;
            }
        }

        // Build a custom variadic signature `func(s S, rest ...E) S` and run
        // it through the ordinary argument checker.
        let s_param = crate::object::var::new_param(&mut self.objects, "", s_typ);
        let elem_slice = new_slice(&mut self.types, elem);
        let rest_param = crate::object::var::new_param(&mut self.objects, "", elem_slice);
        let params = crate::tuple::new_tuple(&mut self.types, &[s_param, rest_param]);
        let result_var = crate::object::var::new_param(&mut self.objects, "", s_typ);
        let results = crate::tuple::new_tuple(&mut self.types, &[result_var]);
        let sig = new_signature_type(&mut self.types, None, &[], &[], params, results, true);
        // Discard the result — we already know the result type is S. go/types
        // passes the operands `builtin` evaluated (`check.arguments(call, sig,
        // nil, nil, args, nil)`), so a lone `two()` is checked as its dummy
        // `1st/2nd function result` values and nothing is evaluated twice.
        self.arguments_of(call, sig, &[], args.to_vec(), vec![Vec::new(); call.args.len()]);
        self.record_builtin_type(&call.fun, sig);

        x.mode = OperandMode::Value;
        x.typ = Some(s_typ); // unchanged
        true
    }

    /// `len(x)` / `cap(x)`.
    fn builtin_len_cap(&mut self, x: &mut Operand, call: &CallExpr, id: BuiltinId, name: &str) -> bool {
        let xtyp = x.typ.unwrap_or_else(|| self.invalid_type());
        let under = xtyp.underlying(&self.types);
        let t = self.array_ptr_deref(under);

        let mut mode = OperandMode::Invalid;
        let mut val: Option<Value> = None;

        match self.types.get(t) {
            TypeData::Basic(_) if is_string(&self.types, t) && id == BuiltinId::Len => {
                if x.mode == OperandMode::Constant {
                    mode = OperandMode::Constant;
                    if let Some(v) = &x.val {
                        val = Some(make_int64(string_len(v)));
                    }
                } else {
                    mode = OperandMode::Value;
                }
            }
            TypeData::Array(_) => {
                mode = OperandMode::Value;
                // spec: "The expressions len(s) and cap(s) are constants if
                // the type of s is an array or pointer to an array and the
                // expression s does not contain channel receives or function
                // calls; in this case s is not evaluated."
                if !self.env.has_call_or_recv {
                    mode = OperandMode::Constant;
                    let len = crate::array::array_len(&self.types, t);
                    val = Some(if len >= 0 {
                        make_int64(len)
                    } else {
                        Value::Unknown
                    });
                }
            }
            TypeData::Slice(_) | TypeData::Chan(_) => mode = OperandMode::Value,
            TypeData::Map(_) if id == BuiltinId::Len => mode = OperandMode::Value,
            // A type parameter's underlying is its *constraint*, which is an
            // interface — never a slice. The question "is this lengthable" has
            // to be asked of the type **set**, one term at a time (Go's
            // `underIs`), and it is weaker than `commonUnder`: `~[]int |
            // ~[]string` has no common underlying and `len` still works on it.
            //
            // Without this, `func f[E any, S ~[]E](s S) { _ = len(s) }` is
            // ill-typed and the whole package it lives in is skipped by every
            // analyzer — syncthing's `lib/sliceutil` is three of these, and
            // nothing in a finding-set diff can show it (`compat/health.py`).
            //
            // The arm is keyed on `xtyp` rather than on `under`, because
            // `Type::underlying` only reaches the constraint when the
            // constraint *is* an interface. A type parameter written with a
            // bare type — `func f[T []int](v T)`, or weaviate's
            // `[T []C, C float32 | []float32]` — has a constraint whose
            // underlying is a `Slice`, so `underlying` returns the type
            // parameter itself and an `Interface` pattern never fires. Go
            // normalises every constraint to an interface at declaration time
            // and so never has to ask.
            _ if crate::predicates::is_type_param(&self.types, xtyp) => {
                if self.len_cap_holds_for_typeset(xtyp, id) {
                    mode = OperandMode::Value;
                }
            }
            _ => {}
        }

        if mode == OperandMode::Invalid {
            if is_valid(&self.types, under) {
                let code = if id == BuiltinId::Len {
                    Code::InvalidLen
                } else {
                    Code::InvalidCap
                };
                let xs = self.operand_string_of(x);
                self.error(
                    x.pos() as u32,
                    code,
                    format!("invalid argument: {} for built-in {}", xs, name),
                );
            }
            return false;
        }

        // Record the signature before changing x.typ.
        let int = self.basic(BasicKind::Int);
        if mode != OperandMode::Constant {
            self.record_builtin_sig(call, Some(int), &[xtyp], false);
        }
        x.mode = mode;
        x.typ = Some(int);
        x.val = val;
        true
    }

    /// `copy(dst, src []E) int`.
    ///
    /// go/types has two paths and guff had neither of them quite right.
    ///
    /// ```go
    /// // get special case out of the way
    /// y := args[1]
    /// var special bool
    /// if ok, _ := x.assignableTo(check, NewSlice(universeByte), nil); ok {
    ///     special = true
    ///     for _, u := range typeset(y.typ) {
    ///         if s, _ := u.(*Slice); s != nil && Identical(s.elem, universeByte) {
    ///         } else if u != nil && isString(u) {
    ///         } else { special = false; break }
    ///     }
    /// }
    ///
    /// // general case
    /// if !special {
    ///     dstE, err := sliceElem(x); if err != nil { … }
    ///     srcE, err := sliceElem(y)
    ///     if err != nil {
    ///         if !allString(y.typ) { … }
    ///         srcE = universeByte
    ///     }
    ///     if !Identical(dstE, srcE) { … }
    /// }
    /// ```
    ///
    /// The special case is the one that matters for type parameters: a source
    /// whose **type set** is entirely `[]byte` and strings is accepted without
    /// asking for a core type at all. fiber's
    /// `func ScrubControls[S ~string | ~[]byte](s S, idx int) []byte` copies
    /// such an `s` into a `[]byte`, and guff — which only knew the concrete
    /// `copy([]byte, string)` special case — called `internal/logtemplate`
    /// ill-typed and analysed the whole package not at all.
    fn builtin_copy<'a>(&mut self, x: &mut Operand<'a>, call: &CallExpr, args: &[Operand<'a>]) -> bool {
        // "In either case, the first argument must be a slice; in particular
        // it cannot be the predeclared nil value. Note that nil is not
        // excluded by the assignability requirement alone for the special
        // case (go.dev/issue/79687)." — go1.27 asks `sliceElem(x)` before it
        // looks at the special case, so `copy(nil, "s")` is an error too.
        let dst_e = match self.slice_elem_checked(x) {
            Ok(e) => e,
            Err(msg) => {
                self.error(x.pos() as u32, Code::InvalidCopy, format!("invalid copy: {msg}"));
                return false;
            }
        };

        let y = &args[1];
        let src_typ = y.typ.unwrap_or_else(|| self.invalid_type());

        let byte = self.universe_byte();
        let byte_slice = new_slice(&mut self.types, byte);
        let mut special = self.assignable_to(x, byte_slice).ok;
        if special {
            let mut unders: Vec<Option<TypeId>> = Vec::new();
            all(
                &mut self.types,
                &self.objects,
                &self.packages,
                src_typ,
                |_, uu| {
                    unders.push(uu);
                    true
                },
            );
            for uu in unders {
                let ok = match uu {
                    Some(u) => {
                        if matches!(self.types.get(u), TypeData::Slice(_)) {
                            let e = slice_elem(&self.types, u);
                            crate::predicates::identical(
                                &mut self.types,
                                &self.objects,
                                &self.packages,
                                e,
                                byte,
                            )
                        } else {
                            is_string(&self.types, u)
                        }
                    }
                    None => false,
                };
                if !ok {
                    special = false;
                    break;
                }
            }
        }

        if !special {
            let src_e = match self.slice_elem_checked(y) {
                Ok(e) => e,
                Err(msg) => {
                    // "If we have a string, for a better error message proceed
                    // with byte element type."
                    if !crate::predicates::all_string(
                        &mut self.types,
                        &self.objects,
                        &self.packages,
                        src_typ,
                    ) {
                        self.error(
                            y.pos() as u32,
                            Code::InvalidCopy,
                            format!("invalid copy: {msg}"),
                        );
                        return false;
                    }
                    // `universeByte`, so the mismatch reads "int and byte".
                    byte
                }
            };
            if !crate::predicates::identical(
                &mut self.types,
                &self.objects,
                &self.packages,
                dst_e,
                src_e,
            ) {
                let (xs, ys) = (self.operand_string_of(x), self.operand_string_of(y));
                let (de, se) = (self.type_str(dst_e), self.type_str(src_e));
                self.error(
                    x.pos() as u32,
                    Code::InvalidCopy,
                    format!(
                        "invalid copy: arguments {xs} and {ys} have different element types {de} and {se}"
                    ),
                );
                return false;
            }
        }

        let (xt, yt) = (x.typ.unwrap_or_else(|| self.invalid_type()), src_typ);
        let int = self.basic(BasicKind::Int);
        self.record_builtin_sig(call, Some(int), &[xt, yt], false);
        x.mode = OperandMode::Value;
        x.typ = Some(int);
        true
    }

    /// The `append(bytes, y...)` test on y's type set: every term's
    /// underlying type is a `[]byte` or a string, and at least one is a
    /// string (`hasString`). An empty type set (no specific terms) fails.
    fn typeset_is_bytes_or_string(&mut self, y: TypeId) -> bool {
        let mut unders: Vec<Option<TypeId>> = Vec::new();
        all(&mut self.types, &self.objects, &self.packages, y, |_, uu| {
            unders.push(uu);
            true
        });
        let byte = self.universe_byte();
        let mut has_string = false;
        for uu in unders {
            let Some(u) = uu else { return false };
            if let TypeData::Slice(_) = self.types.get(u) {
                let elem = slice_elem(&self.types, u);
                if crate::predicates::identical(
                    &mut self.types,
                    &self.objects,
                    &self.packages,
                    elem,
                    byte,
                ) {
                    continue;
                }
            }
            if is_string(&self.types, u) {
                has_string = true;
                continue;
            }
            return false;
        }
        has_string
    }

    /// `sliceElem` — the element type shared by every term of the operand's
    /// type set, or the message go/types would print.
    fn slice_elem_checked<'a>(&mut self, x: &Operand<'a>) -> Result<TypeId, String> {
        let typ = x.typ.unwrap_or_else(|| self.invalid_type());
        let mut unders: Vec<Option<TypeId>> = Vec::new();
        all(&mut self.types, &self.objects, &self.packages, typ, |_, uu| {
            unders.push(uu);
            true
        });
        let mut e: Option<TypeId> = None;
        for uu in unders {
            let is_slice = uu.is_some_and(|u| matches!(self.types.get(u), TypeData::Slice(_)));
            if !is_slice {
                if x.is_nil() {
                    return Err("argument must be a slice; have untyped nil".to_string());
                }
                let xs = self.operand_string_of(x);
                return Err(format!("argument must be a slice; have {xs}"));
            }
            let elem = slice_elem(&self.types, uu.unwrap());
            match e {
                None => e = Some(elem),
                Some(prev) => {
                    if !crate::predicates::identical(
                        &mut self.types,
                        &self.objects,
                        &self.packages,
                        prev,
                        elem,
                    ) {
                        let (pe, ce) = (self.type_str(prev), self.type_str(elem));
                        let xs = self.operand_string_of(x);
                        return Err(format!(
                            "mismatched slice element types {pe} and {ce} in {xs}"
                        ));
                    }
                }
            }
        }
        e.ok_or_else(|| {
            let xs = self.operand_string_of(x);
            format!("argument must be a slice; have {xs}")
        })
    }

    /// If `t` is a pointer to an array, return that array type; else `t`.
    /// `t` is expected to be an underlying type. Mirrors `arrayPtrDeref`.
    /// `underIs` for `len` / `cap`: every term of `t`'s type set must be
    /// something the builtin accepts, after the `*[N]T` → `[N]T` deref that
    /// applies to each term individually.
    fn len_cap_holds_for_typeset(&mut self, t: TypeId, id: BuiltinId) -> bool {
        let mut unders: Vec<Option<TypeId>> = Vec::new();
        crate::under::under_is(
            &mut self.types,
            &self.objects,
            &self.packages,
            t,
            |u| {
                unders.push(u);
                true
            },
        );
        if unders.is_empty() {
            return false;
        }
        unders.iter().all(|u| {
            // A term-less set (`any`) yields `None`, and Go's predicate
            // returns false for it.
            let Some(u) = *u else { return false };
            let d = self.array_ptr_deref(u);
            match self.types.get(d) {
                TypeData::Basic(_) => is_string(&self.types, d) && id == BuiltinId::Len,
                TypeData::Array(_) | TypeData::Slice(_) | TypeData::Chan(_) => true,
                TypeData::Map(_) => id == BuiltinId::Len,
                _ => false,
            }
        })
    }

    fn array_ptr_deref(&self, t: TypeId) -> TypeId {
        if matches!(self.types.get(t), TypeData::Pointer(_)) {
            let base = pointer_elem(&self.types, t).underlying(&self.types);
            if matches!(self.types.get(base), TypeData::Array(_)) {
                return base;
            }
        }
        t
    }

    /// Evaluate each expression for its side effects (so variables are marked
    /// used and errors surface) discarding the result.
    fn use_exprs(&mut self, args: &[Expr]) {
        // go/types' `check.use`: the blank identifier is skipped.
        self.use_n(args, false);
    }
}

/// Whether `t` supports ordering (integers, floats, strings) — used by
/// `min`/`max`. Mirrors `allOrdered` for the non-type-parameter case.
fn is_ordered(arena: &crate::arena::TypeArena, t: TypeId) -> bool {
    is_integer_or_float(arena, t) || is_string(arena, t)
}

/// Strips enclosing parentheses from an expression. Mirrors `syntax.Unparen` /
/// `ast.Unparen`.
fn unparen_expr(e: &Expr) -> &Expr {
    let mut cur = e;
    while let Expr::ParenExpr(p) = cur {
        cur = &p.x;
    }
    cur
}
