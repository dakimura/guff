//! Port of expression type-checking from `go/types/expr.go` (+ `ident` from
//! `typexpr.go`).
//!
//! **Chunk 25a**: the dispatch skeleton ([`Checker::expr`] / [`Checker::raw_expr`]
//! / [`Checker::expr_internal`]) and the identifier case ([`Checker::ident`]).
//! **Chunk 25b**: basic literals ([`Checker::basic_lit`]) and unary operators
//! ([`Checker::unary`]: `+`/`-`/`^`/`!` with constant folding, plus `&`).
//! **Chunk 25c**: binary operators ([`Checker::binary`]) with `match_types`,
//! comparisons ([`Checker::comparison`]) and shifts ([`Checker::shift`]), all
//! with constant folding. Remaining kinds stay `// DEFERRED`.
//!
//! `Checker.expr` takes an out-`Operand` it fills in (mode/typ/val), matching
//! Go's `check.expr(T, x, e)` minus the assignment target `T` and the generic
//! hint plumbing (deferred).
//!
//! ## Deferrals (chunk-25a, see §8)
//!
//! - `pendingType` is omitted. `singleValue` landed 2026-08-11 and `exclude`
//!   2026-12-05 (`expr` rejects a built-in, a type and a no-value call;
//!   [`Checker::raw_expr_or_type`] is the `exprOrType` form); `nonGeneric`
//!   and `genericExpr` ([`Checker::generic_expr`], `allowGeneric`) 2026-12-06.
//! - `usedVars`/`addDeclDep` (use & dependency tracking), dot-import marking,
//!   `verifyVersionf` gates on `any`/`comparable`, and the broken-alias check
//!   are omitted.
//! - all non-`Ident` expression kinds are DEFERRED (set the operand invalid):
//!   BasicLit + unary (25b), binary/compare/shift (25c), convertUntyped (25d),
//!   CompositeLit/FuncLit (literals, 25e), Selector (26), Index/Slice (28),
//!   Call (27), and the type-expression forms.

use guff::ast::{BasicLit, BinaryExpr, Expr, Ident, StarExpr, UnaryExpr};
use guff::token::Token;
use guff_constant::{
    binary_op, compare, make_bool, shift, sign, to_int, uint64_val, unary_op, Kind, Value,
};
use guff_types_errors::Code;

use crate::arena::{ObjectData, ObjectId, TypeData, TypeId};
use crate::basic::BasicKind;
use crate::version::go1_13;
use crate::check::Checker;
use crate::object::builtin::ExprKind;
use crate::operand::{composite_kind, Operand, OperandMode};
use crate::conversions::is_pointer;
use crate::exprstring::expr_string;
use crate::pointer::{new_pointer, pointer_elem};
use crate::predicates::{
    all_boolean, all_integer, all_numeric, all_unsigned, all_numeric_or_string, all_ordered, all_string,
    default_type, has_nil, identical, is_complex, is_integer, is_interface,
    is_non_type_param_interface, is_type_param, is_typed, is_unsigned, is_untyped, is_valid,
};

/// The signature an expression is being assigned to, when there is one.
///
/// Go's `target` (`type target struct { sig *Signature; desc string }`) exists
/// for one purpose — inferring a generic function's type arguments from the
/// type it is being assigned to (go1.21 "reverse type inference"). Go's `desc`
/// only names the left-hand side in the error message `infer` builds for a
/// failed reverse inference, which guff does not produce, so it is not carried.
#[derive(Clone, Copy)]
pub(crate) struct Target {
    pub sig: TypeId,
}

/// [`Checker::exclude`] mode bits (`1<<novalue`, `1<<builtin`, `1<<typexpr`).
pub(crate) const EXCLUDE_NOVALUE: u8 = 1;
pub(crate) const EXCLUDE_BUILTIN: u8 = 2;
pub(crate) const EXCLUDE_TYPEXPR: u8 = 4;

impl Checker {
    /// `newTarget`: a target only exists when the type is a signature.
    pub(crate) fn new_target(&mut self, typ: Option<TypeId>) -> Option<Target> {
        let typ = typ?;
        // `commonUnder` (Go 1.27): a type parameter whose core type is a
        // function type is a target too.
        let u = crate::under::common_under(&mut self.types, &self.objects, &self.packages, typ, None).0?;
        matches!(self.types.get(u), TypeData::Signature(_)).then_some(Target { sig: u })
    }

    /// Reject a generic type or function used without instantiation, unless
    /// `t` is a function-typed target a generic function value can have its
    /// type arguments inferred from (`var f func(int) = id`).
    ///
    /// Equivalent to `Checker.nonGeneric`: reports `cannot use generic type G
    /// without instantiation` (a named type or alias with type parameters) or
    /// `cannot use generic function f without instantiation` at `e`, and
    /// invalidates `x` (mode and type).
    pub(crate) fn non_generic(&mut self, x: &mut Operand, e: &Expr, t: Option<Target>) {
        if x.mode == OperandMode::Invalid || x.mode == OperandMode::NoValue {
            return;
        }
        let Some(typ) = x.typ else { return };
        // `isGeneric` holds only for a named type or an alias.
        let what = if crate::predicates::is_generic(&self.types, typ) {
            "type"
        } else if matches!(self.types.get(typ), TypeData::Signature(s)
            if s.type_params().is_some_and(|l| !l.is_empty()))
        {
            if let Some(t) = t {
                self.func_inst(x, e, &[], e.pos().0 as u32, e.pos().0 as u32, true, Some(t));
                return;
            }
            "function"
        } else {
            return;
        };
        let es = crate::exprstring::expr_string(e);
        self.error(
            e.pos().0 as u32,
            Code::WrongTypeArgCount,
            format!("cannot use generic {what} {es} without instantiation"),
        );
        x.mode = OperandMode::Invalid;
        x.typ = Some(self.invalid_type());
    }

    /// Type-check the expression `e`, recording the result in `x`.
    ///
    /// Equivalent to `Checker.expr` (without the assignment target).
    pub fn expr<'a>(&mut self, x: &mut Operand<'a>, e: &'a Expr) -> ExprKind {
        let kind = self.raw_expr(x, e, None, None, false);
        self.exclude(x, EXCLUDE_NOVALUE | EXCLUDE_BUILTIN | EXCLUDE_TYPEXPR);
        self.single_value(x);
        kind
    }

    /// `Checker.exprOrType` as its callers inside expression checking use it
    /// (`call.Fun`, the operand of `x.f`, `*x` and `x[i]`): the operand may
    /// be a type or a built-in, and only a no-value operand is rejected
    /// (`f() (no value) used as value or type`).
    ///
    /// Unlike [`Checker::expr_or_type`] it does not probe `e` as a type first,
    /// so a composite type literal is left to the caller; it is the shape of
    /// the old `expr` before `exclude` was ported, minus nothing but the
    /// no-value case.
    ///
    /// `allow_generic` is go/types' parameter of the same name: set for the
    /// callee of a call and the operand of an index expression, where a
    /// generic type or function is about to be instantiated; otherwise
    /// [`Checker::non_generic`] rejects one.
    pub(crate) fn raw_expr_or_type<'a>(
        &mut self,
        x: &mut Operand<'a>,
        e: &'a Expr,
        allow_generic: bool,
    ) -> ExprKind {
        let kind = self.raw_expr(x, e, None, None, allow_generic);
        self.exclude(x, EXCLUDE_NOVALUE);
        self.single_value(x);
        kind
    }

    /// Report an error if `x.mode` is in `modeset` and invalidate `x`.
    /// `modeset` is a union of [`EXCLUDE_NOVALUE`], [`EXCLUDE_BUILTIN`] and
    /// [`EXCLUDE_TYPEXPR`].
    ///
    /// Equivalent to `Checker.exclude`.
    pub(crate) fn exclude(&mut self, x: &mut Operand<'_>, modeset: u8) {
        let (bit, msg, code) = match x.mode {
            OperandMode::NoValue if modeset & EXCLUDE_TYPEXPR != 0 => {
                (EXCLUDE_NOVALUE, "used as value", Code::TooManyValues)
            }
            OperandMode::NoValue => (EXCLUDE_NOVALUE, "used as value or type", Code::TooManyValues),
            OperandMode::Builtin => (EXCLUDE_BUILTIN, "must be called", Code::UncalledBuiltin),
            OperandMode::TypeExpr => (EXCLUDE_TYPEXPR, "is not an expression", Code::NotAnExpr),
            _ => return,
        };
        if modeset & bit == 0 {
            return;
        }
        let xs = self.operand_string_of(x);
        self.error(x.pos() as u32, code, format!("{xs} {msg}"));
        // `x.invalidate()` only resets the mode: the type stays, and
        // `too many arguments … have (int)` prints it for an excluded `int`.
        x.mode = OperandMode::Invalid;
    }

    /// [`Checker::expr`] with the assignment target that `e` is being checked
    /// against, so a generic function value can have its type arguments
    /// inferred from it.
    pub(crate) fn expr_with_target<'a>(
        &mut self,
        x: &mut Operand<'a>,
        e: &'a Expr,
        t: Option<Target>,
    ) -> ExprKind {
        let kind = self.raw_expr(x, e, None, t, false);
        self.exclude(x, EXCLUDE_NOVALUE | EXCLUDE_BUILTIN | EXCLUDE_TYPEXPR);
        self.single_value(x);
        kind
    }

    /// Type-check `e` where the result may also be a generic function value
    /// (it is left to the following `assignment` to infer its type arguments
    /// or reject it). `hint`, when set, is the element type of the enclosing
    /// composite literal (so a typeless inner `{...}` picks it up).
    ///
    /// Equivalent to `Checker.genericExpr` (composite-literal elements and
    /// keys, a map index, a send's value, call arguments). Only a bare
    /// `CompositeLit` consumes the hint; every other expression form ignores
    /// it.
    pub fn generic_expr<'a>(
        &mut self,
        x: &mut Operand<'a>,
        e: &'a Expr,
        hint: Option<TypeId>,
    ) -> ExprKind {
        let kind = self.raw_expr(x, e, hint, None, true);
        self.exclude(x, EXCLUDE_NOVALUE | EXCLUDE_BUILTIN | EXCLUDE_TYPEXPR);
        self.single_value(x);
        kind
    }

    /// Reduce a multi-valued operand to a single value, reporting
    /// `multiple-value f() in single-value context` when it cannot be.
    ///
    /// Equivalent to `Checker.singleValue`. Every context that legitimately
    /// consumes a tuple (`a, b := f()`, `g(f())`, `return f()`) goes through
    /// [`Checker::raw_expr`] instead, exactly as Go's `multiExpr` / `exprList`
    /// do — so reaching here with a tuple *is* the error.
    pub(crate) fn single_value(&mut self, x: &mut Operand<'_>) {
        if x.mode != OperandMode::Value {
            return;
        }
        // Tuple types are never named, so there is no need to go through the
        // underlying type here.
        let Some(t) = x.typ else { return };
        if !matches!(self.types.get(t), TypeData::Tuple(_)) {
            return;
        }
        let what = match x.expr {
            Some(e) => format!(
                "{} (value of type {})",
                crate::exprstring::expr_string(e),
                self.type_str(t)
            ),
            None => format!("value of type {}", self.type_str(t)),
        };
        self.error(
            x.pos() as u32,
            Code::WrongResultCount,
            format!("multiple-value {} in single-value context", what),
        );
        x.mode = OperandMode::Invalid;
    }

    /// Type-check `e` as a type expression when possible, otherwise as a value.
    ///
    /// Equivalent to `Checker.exprOrType` with `allowGeneric` (its only use
    /// here is the callee of a call): a bare generic type is left to the
    /// conversion, which rejects it.
    pub(crate) fn expr_or_type<'a>(&mut self, x: &mut Operand<'a>, e: &'a Expr) {
        // Probing as a type is not free: `typ` *reports* on the way, so
        // `(*p)()` — a call through a `*func()` variable, which is syntactically
        // a pointer conversion — left "p is not a type" behind even though the
        // value path below then handled it, and the whole package went
        // ill-typed for it. Nothing in a finding-set diff shows that
        // (`compat/health.py`); rclone's `lib/atexit` and `fs/rc/jobs` are two
        // packages of exactly this shape. Roll the probe's diagnostics back,
        // the way `builtin_new` already does for `new(x)`.
        if !may_denote_type(e) {
            self.raw_expr_or_type(x, e, true);
            return;
        }
        let mark = self.errors_mark();
        let delayed_mark = self.delayed.len();
        let t = self.typ_probe(e);
        // A type literal is a type even when it is broken (`[-1]int(nil)`):
        // keep what `typ` reported rather than evaluate it a second time
        // through `expr_internal`, which would repeat the diagnostics that
        // `typ` queued for later (embedded fields, type-argument bounds,
        // function-literal bodies in an array length).
        if is_valid(&self.types, t) || is_type_literal(e) {
            x.mode = OperandMode::TypeExpr;
            x.typ = Some(t);
            x.expr = Some(e);
            self.record_type_and_value(e, OperandMode::TypeExpr, t, None);
        } else {
            self.rollback_errors(mark);
            // The value path below re-evaluates `e` and queues its own
            // delayed actions; the probe's (`validVarType`, type-argument
            // verification) would report a second time.
            self.delayed.truncate(delayed_mark);
            self.raw_expr_or_type(x, e, true);
        }
    }

    /// The dispatch wrapper around [`Checker::expr_internal`].
    ///
    /// Equivalent to `Checker.rawExpr` (minus `pendingType`, which is
    /// deferred). `hint`, when set, is the composite literal element type
    /// threaded to a bare inner `{...}`. Unless `allow_generic`, a generic
    /// type or function value is rejected ([`Checker::non_generic`]; `t` may
    /// instantiate the function instead). Returns the expression's
    /// [`ExprKind`] (conversion/expression/statement).
    pub(crate) fn raw_expr<'a>(
        &mut self,
        x: &mut Operand<'a>,
        e: &'a Expr,
        hint: Option<TypeId>,
        t: Option<Target>,
        allow_generic: bool,
    ) -> ExprKind {
        let kind = self.expr_internal(x, e, hint, t);
        // Go's `rawExpr` tail sets `x.expr = e` before recording, so the
        // delayed-untyped machinery (`update_expr_type`, which keys on the
        // operand's expr) sees the full source node. Mirror that here.
        x.expr = Some(e);
        if !allow_generic {
            self.non_generic(x, e, t);
        }
        // Record the type (and constant value) of `e` in `Info.Types`
        // (Go's `rawExpr` tail `check.record(x)`, chunk 50).
        self.record(x, e);
        // DEFERRED: pendingType(x).
        self.expand_unexpanded(x.typ);
        kind
    }

    /// Expand the type of an operand (or its pointer base) if it is one of the
    /// instances whose endless expansion was cut short: a selector or an index
    /// on the operand needs the underlying. go/types gets there through
    /// `Named.Underlying`.
    pub(crate) fn expand_unexpanded(&mut self, typ: Option<TypeId>) {
        let Some(typ) = typ.filter(|_| !self.ctxt.unexpanded.is_empty()) else {
            return;
        };
        let typ = crate::alias::unalias_readonly(&self.types, typ);
        let typ = match self.types.get(typ) {
            TypeData::Pointer(p) => crate::alias::unalias_readonly(&self.types, p.elem()),
            _ => typ,
        };
        crate::instantiate::expand_unexpanded(
            &mut self.types,
            &mut self.objects,
            &mut self.ctxt,
            typ,
        );
    }

    /// The core expression dispatch.
    ///
    /// Equivalent to `Checker.exprInternal` (chunk-25a subset).
    fn expr_internal<'a>(
        &mut self,
        x: &mut Operand<'a>,
        e: &'a Expr,
        hint: Option<TypeId>,
        t: Option<Target>,
    ) -> ExprKind {
        // Ensure a valid invalid-state on bailout (Go's go.dev/issue/5770).
        x.mode = OperandMode::Invalid;
        x.typ = Some(self.invalid_type());

        // All expression forms yield `Expression` except calls (which yield the
        // call's kind — conversion/expression/statement) and parentheses (which
        // pass the inner kind straight through). Go's `exprInternal` ends with
        // `return expression` for everything it doesn't hand off to `callExpr`.
        match e {
            Expr::BadExpr(_) => { /* error reported before — leave invalid */ }
            Expr::Ident(id) => self.ident(x, id, false),
            Expr::BasicLit(lit) => self.basic_lit(x, lit),
            // Type inference doesn't go past parentheses (go.dev/issue/29316),
            // so the composite-literal `hint` is dropped here. The inner kind
            // propagates, so `(f())` is still a valid statement.
            //
            // This recurses through `raw_expr`, not `expr_internal`, exactly as
            // Go does — the inner node needs its own `Info.Types` entry. Going
            // straight to `expr_internal` records only the `ParenExpr`, and a
            // consumer that looks the inner node up by itself finds nothing:
            // `(func(input bool) *bool { return &input })(false)` left the SSA
            // builder with a signature-less function literal, whose parameters
            // then could not be declared, so `input` looked like a captured
            // free variable.
            //
            // The target is dropped too: `var f func(int) int = (id)` is
            // `cannot use generic function id without instantiation`.
            Expr::ParenExpr(p) => return self.raw_expr(x, &p.x, None, None, false),
            Expr::StarExpr(st) => self.star_expr(x, st),
            // Channel receive `<-ch` is a valid statement (select case / bare
            // ExprStmt). Go's exprInternal returns `statement` for `token.ARROW`.
            Expr::UnaryExpr(u) => {
                self.unary(x, u);
                if u.op == Token::ARROW {
                    return ExprKind::Statement;
                }
            }
            Expr::BinaryExpr(b) => self.binary(x, e, b),
            Expr::SelectorExpr(_) => self.selector(x, e, false),
            Expr::CallExpr(_) => return self.call_expr(x, e),
            Expr::IndexExpr(ie) => {
                // A generic function value `f[targs]` used as a value: `index_expr`
                // signals it, then `func_inst` instantiates the signature.
                if self.index_expr(x, ie) {
                    // Value position: there is no argument list to learn the
                    // remaining type arguments from, so `infer` is true and a
                    // partial instantiation is an error here (Go: `funcInst`
                    // with a nil target).
                    self.func_inst(
                        x,
                        &ie.x,
                        std::slice::from_ref(&*ie.index),
                        ie.x.pos().0 as u32,
                        ie.lbrack.0 as u32,
                        true,
                        t,
                    );
                }
            }
            Expr::IndexListExpr(ie) => {
                // Multi-argument explicit instantiation `f[T1, T2]` as a value,
                // a type instantiation `T[A, B]`, or an ordinary index written
                // with several indices (`s[i, j]` — "more than one index").
                // Go routes both forms through one `indexExpr`.
                if self.indexed_expr(x, &ie.x, ie.lbrack, &ie.indices) {
                    self.func_inst(x, &ie.x, &ie.indices, ie.x.pos().0 as u32, ie.lbrack.0 as u32, true, t);
                }
            }
            Expr::SliceExpr(se) => self.slice_expr(x, se),
            Expr::FuncLit(fl) => self.func_lit(x, fl),
            Expr::CompositeLit(cl) => self.composite_lit(x, cl, hint),
            Expr::TypeAssertExpr(ta) => self.type_assert(x, ta, e),
            // A type literal is a type operand (`typexpr`), even when the type
            // itself is broken: `expr`'s `exclude` then reports `[]int (type)
            // is not an expression` after whatever `typ` reported, and a
            // conversion `[]byte(s)` reaching here through `exprOrType` gets
            // its type.
            Expr::ArrayType(_)
            | Expr::StructType(_)
            | Expr::FuncType(_)
            | Expr::InterfaceType(_)
            | Expr::MapType(_)
            | Expr::ChanType(_) => {
                x.mode = OperandMode::TypeExpr;
                x.typ = Some(self.typ(e));
            }

            // Go's `exprInternal` reports `no key:value expected` for a stray
            // `KeyValueExpr` (the parser never produces one outside a
            // composite literal) and panics on anything else; both leave the
            // operand invalid here.
            _ => {}
        }
        ExprKind::Expression
    }

    /// Type-check a pointer dereference `*x` — or the pointer *type* `*T`.
    ///
    /// When the operand denotes a type, `*T` is the pointer type — that is how
    /// a method expression on a pointer receiver (`(*T).Foo`) is spelled.
    /// Without this branch the type case fell through to the indirection path
    /// and was rejected outright with "invalid indirect of T (Type)".
    fn star_expr<'a>(&mut self, x: &mut Operand<'a>, e: &'a StarExpr) {
        self.raw_expr_or_type(x, &e.x, false);
        if x.mode == OperandMode::Invalid {
            return;
        }
        if x.mode == OperandMode::TypeExpr {
            let elem = x.typ.unwrap_or_else(|| self.invalid_type());
            // go/types: `check.validVarType(e.X, x.typ())`.
            self.valid_var_type(e.x.pos().0 as u32, elem);
            x.typ = Some(crate::pointer::new_pointer(&mut self.types, elem));
            return;
        }
        let typ = x.typ.unwrap_or_else(|| self.invalid_type());
        // go/types walks the *type set*, not the type: `underIs(x.typ, …)`.
        // For an ordinary type that is one call with its underlying type, but
        // for a **type parameter** it is one call per term, and each has to be
        // a pointer with the same base. That is how the constraint
        //
        //     func Error[T ErrorConfig, PT interface{ *T; setMsg(string) }](…) T {
        //         pt := PT(new(T))
        //         …
        //         return *pt
        //     }
        //
        // type-checks: `pt` is a `PT`, whose only term is `*T`. Asking
        // `is_pointer` about the type parameter itself answers no, and
        // minio's `internal/config` was one ill-typed package because of it.
        // The bases are collected first and compared afterwards: `identical`
        // needs the object and package arenas alongside a `&mut TypeArena`,
        // which `under_is` is already holding for the duration of the walk.
        // go/types reports at the first failing term, in type-set order: a
        // non-pointer term is "cannot indirect", a pointer whose base differs
        // from an earlier term's is "pointers of … must have identical base
        // types" (`~*int | ~*string | ~int` reports the latter). The walk
        // here only collects; the checks run after it, in the same order.
        // `under_is` holds `&mut TypeArena` for its duration, and
        // `is_pointer` / `pointer_elem` / `identical` all need the arenas too.
        let mut terms: Vec<Option<TypeId>> = Vec::new();
        crate::under::under_is(
            &mut self.types,
            &self.objects,
            &self.packages,
            typ,
            |u| {
                terms.push(u);
                true
            },
        );
        // An empty type set calls the predicate once with no type, which is
        // not a pointer.
        if terms.is_empty() {
            terms.push(None);
        }
        let mut base: Option<TypeId> = None;
        for u in terms {
            let elem = match u {
                Some(u) if is_pointer(&self.types, u) => pointer_elem(&self.types, u),
                _ => {
                    let xs = self.operand_string_of(x);
                    self.error(
                        crate::util::start_pos(&e.x).0 as u32,
                        Code::InvalidIndirection,
                        format!("invalid operation: cannot indirect {}", xs),
                    );
                    x.mode = OperandMode::Invalid;
                    return;
                }
            };
            if let Some(b) = base {
                if !identical(&mut self.types, &self.objects, &self.packages, elem, b) {
                    let xs = self.operand_string_of(x);
                    self.error(
                        crate::util::start_pos(&e.x).0 as u32,
                        Code::InvalidIndirection,
                        format!(
                            "invalid operation: pointers of {} must have identical base types",
                            xs
                        ),
                    );
                    x.mode = OperandMode::Invalid;
                    return;
                }
            }
            base = Some(elem);
        }
        // A pointer indirection is addressable **whatever the pointer
        // expression was** — the spec lists it alongside "a variable" and "a
        // slice indexing operation", and go/types sets `x.mode = variable`
        // unconditionally here. Requiring the operand itself to be addressable
        // rejected `*(*Sample)(ptr) = …` (deref of a conversion) and
        // `*getPtrFunc(app) = …` (deref of a call result), which are five
        // ill-typed packages across thanos, argo-cd and cli.
        let base = base.unwrap_or_else(|| pointer_elem(&self.types, typ));
        // We cannot dereference a pointer with an incomplete base type; make
        // sure it's complete (go1.27).
        if !self.is_complete(base) {
            x.mode = OperandMode::Invalid;
            return;
        }
        x.mode = OperandMode::Variable;
        x.typ = Some(base);
    }

    /// Reports a numeric literal whose spelling needs go1.13.
    ///
    /// Equivalent to `Checker.langCompat`.
    pub(crate) fn lang_compat(&mut self, lit: &BasicLit, kind: Token) {
        let s = lit.value.as_bytes();
        if s.len() <= 2 {
            return;
        }
        let feature = match (s[0], s[1]) {
            _ if s.contains(&b'_') => "underscore in numeric literal",
            (b'0', b'b' | b'B') => "binary literal",
            (b'0', b'o' | b'O') => "0o/0O-style octal literal",
            (b'0', b'x' | b'X') if kind != Token::INT => "hexadecimal floating-point literal",
            _ => return,
        };
        self.verify_versionf(lit.value_pos.0 as u32, &crate::version::go1_13(), feature);
    }

    /// Type-check a basic literal (int/float/imag/char/string).
    ///
    /// Equivalent to `Checker.basicLit`.
    fn basic_lit<'a>(&mut self, x: &mut Operand<'a>, e: &BasicLit) {
        let kind = match e.kind {
            Some(k) => k,
            None => {
                x.mode = OperandMode::Invalid;
                return;
            }
        };
        if matches!(kind, Token::INT | Token::FLOAT | Token::IMAG) {
            self.lang_compat(e, kind);
        }
        // Cap absurdly long constants (go/constant would choke).
        if matches!(kind, Token::INT | Token::FLOAT | Token::IMAG) && e.value.len() > 10000 {
            self.error(
                e.value_pos.0 as u32,
                Code::InvalidConstVal,
                "excessively long constant",
            );
            x.mode = OperandMode::Invalid;
            return;
        }
        x.set_const(&self.typ, kind, &e.value);
        if x.mode == OperandMode::Invalid {
            self.error(
                e.value_pos.0 as u32,
                Code::InvalidConstVal,
                format!("malformed constant: {}", e.value),
            );
            return;
        }
        // expr set by raw_expr
        self.overflow(x, e.value_pos.0 as u32, "");
    }

    /// Type-check a type assertion `x.(T)`.
    ///
    /// Equivalent to the `*syntax.AssertExpr` case in `Checker.exprInternal`.
    /// The `.(type)` form (`ty == None`) is only legal inside a type switch
    /// guard, which is handled directly in `stmt.rs`; reaching it here is a
    /// syntax error.
    fn type_assert<'a>(
        &mut self,
        x: &mut Operand<'a>,
        e: &'a guff::ast::TypeAssertExpr,
        whole: &'a Expr,
    ) {
        self.expr(x, &e.x);
        if x.mode == OperandMode::Invalid {
            return;
        }
        // x.(type) expressions are encoded with a nil type and only valid in a
        // type switch.
        let ty = match &e.ty {
            Some(t) => t,
            None => {
                // go/types: `BadTypeKeyword` on the whole assertion, not
                // `InvalidSyntaxTree` — go/parser produces this AST
                // (`f[x.(type)]()`, go.dev/issue/58612).
                self.error(
                    whole.pos().0 as u32,
                    Code::BadTypeKeyword,
                    "use of .(type) outside type switch",
                );
                x.mode = OperandMode::Invalid;
                return;
            }
        };

        let xtyp = x.typ.unwrap_or_else(|| self.invalid_type());
        if is_type_param(&self.types, xtyp) {
            let xs = self.operand_string_of(x);
            self.error(
                crate::util::start_pos(&e.x).0 as u32,
                Code::InvalidAssert,
                format!(
                    "invalid operation: cannot use type assertion on type parameter value {}",
                    xs
                ),
            );
            x.mode = OperandMode::Invalid;
            return;
        }
        let xu = xtyp.underlying(&self.types);
        if !is_interface(&self.types, xu) {
            let xs = self.operand_string_of(x);
            self.error(
                crate::util::start_pos(&e.x).0 as u32,
                Code::InvalidAssert,
                format!("invalid operation: {} is not an interface", xs),
            );
            x.mode = OperandMode::Invalid;
            return;
        }

        let t = self.var_type(ty);
        if !is_valid(&self.types, t) {
            x.mode = OperandMode::Invalid;
            return;
        }
        // We cannot assert to an incomplete type; make sure it's complete
        // (go1.27).
        if !self.is_complete(t) {
            x.mode = OperandMode::Invalid;
            return;
        }
        self.type_assertion(whole, x, t, false);
        x.mode = OperandMode::CommaOk;
        x.typ = Some(t);
        // expr set by raw_expr
    }

    /// Type-check a unary expression.
    ///
    /// Equivalent to `Checker.unary` for the value/constant operators
    /// (`+`, `-`, `^`, `!`) and address-of (`&`). The channel receive (`<-`,
    /// needs `chanElem`) and `~` (type-constraint only) cases are DEFERRED.
    fn unary<'a>(&mut self, x: &mut Operand<'a>, e: &'a UnaryExpr) {
        self.expr(x, &e.x);
        if x.mode == OperandMode::Invalid {
            return;
        }
        let op = e.op;
        let typ = x.typ.unwrap_or_else(|| self.invalid_type());

        match op {
            // Address-of: &x yields *typeof(x).
            Token::AND => {
                // spec: "As an exception to the addressability requirement, x
                // may also be a (possibly parenthesized) composite literal."
                // (Go: `check.unary`, `token.AND`.)
                let mut operand = e.x.as_ref();
                while let Expr::ParenExpr(p) = operand {
                    operand = p.x.as_ref();
                }
                let is_composite_lit = matches!(operand, Expr::CompositeLit(_));
                let is_star_deref = matches!(operand, Expr::StarExpr(_));
                if !is_composite_lit && !is_star_deref && x.mode != OperandMode::Variable {
                    // The compiler's parser drops the parentheses of `&(x)`.
                    if !self.conf.go_types_positions {
                        x.expr = Some(operand);
                    }
                    let xs = self.operand_string_of(x);
                    self.error(
                        x.pos() as u32,
                        Code::UnaddressableOperand,
                        format!("invalid operation: cannot take address of {}", xs),
                    );
                    x.mode = OperandMode::Invalid;
                    return;
                }
                x.mode = OperandMode::Value;
                x.typ = Some(new_pointer(&mut self.types, typ));
                return;
            }
            // Channel receive: `<-ch` yields the channel's element type.
            Token::ARROW => {
                // `Checker.chanElem` reaches the channel through `commonUnder`,
                // so `<-c` works when `c`'s type parameter has a single common
                // channel underlying type. Errors are reported at the operand.
                let pos = x.pos() as u32;
                let Some(elem) = self.chan_elem(pos, x, true) else {
                    x.mode = OperandMode::Invalid;
                    return;
                };
                // We cannot receive a value with an incomplete type; make
                // sure it's complete (go1.27).
                if !self.is_complete(elem) {
                    x.mode = OperandMode::Invalid;
                    return;
                }
                // A receive yields a comma-ok operand: in a 2-valued context
                // (`v, ok := <-ch`) it unpacks to (elem, bool) via eval_multi;
                // in a single-valued context it behaves as a plain value of the
                // element type. (Go: `x.mode = commaok`.)
                x.mode = OperandMode::CommaOk;
                x.typ = Some(elem);
                self.env.has_call_or_recv = true;
                return;
            }
            _ => {}
        }

        // Validate the operator against the operand's type.
        if !unary_op_ok(&mut self.types, &self.objects, &self.packages, op, typ) {
            self.undefined_op(x, op);
            x.mode = OperandMode::Invalid;
            return;
        }

        // Constant folding.
        if x.mode == OperandMode::Constant {
            match &x.val {
                Some(Value::Unknown) | None => return,
                Some(v) => {
                    // Bitwise complement (`^`) of a *typed unsigned* constant
                    // must be masked to the type's bit width, matching Go's
                    // `constant.UnaryOp(XOR, x, prec)`. Without this, `^uint(0)`
                    // folds to the bignum `-1` instead of `2^64-1`; a later
                    // `-1 >> k` then stays `-1`, and reading it as a shift count
                    // yields `u64::MAX`, producing an astronomically large
                    // shift (e.g. runtime's `1 << (^uintptr(0) >> 63)`), which
                    // exhausts memory. Untyped constants keep prec 0 (arbitrary
                    // precision), as Go does.
                    let prec = if op == Token::XOR && is_unsigned(&self.types, typ) {
                        (self.conf_sizeof(typ) * 8).max(0) as usize
                    } else {
                        0
                    };
                    x.val = Some(unary_op(op, v.clone(), prec));
                    // expr set by raw_expr
                    self.overflow(x, e.op_pos.0 as u32, op_name_unary(op));
                    return;
                }
            }
        }

        x.mode = OperandMode::Value;
        // x.typ remains unchanged.
    }

    /// Type-check a binary expression (`x op y`).
    ///
    /// Equivalent to `Checker.binary`. Comparison and shift are delegated;
    /// constant operands are folded.
    ///
    /// The left operand is *not* reached by recursing into [`Checker::expr`]:
    /// `a + b + c + …` parses left-associatively, so the chain's depth is the
    /// number of terms, and one link of the recursive form costs four frames
    /// (`binary` → `expr` → `raw_expr` → `expr_internal`). Go's checker has the
    /// same shape but runs on a goroutine stack that grows; guff's lint worker
    /// has a fixed 8 MiB, which measured out at ~11,000 terms — and generated
    /// Go goes far past that. `cloud.google.com/go/compute/apiv1/computepb`
    /// holds its 24,711-term descriptor as one `const … = "" + "\x..." + …`,
    /// and every package that reaches it (elastic/beats `./x-pack/...`, via the
    /// OTel collector) aborted the whole run with "has overflowed its stack" —
    /// no findings, no message a user could act on. So walk the spine into a
    /// vector first and fold it back up, which keeps the stack flat in the one
    /// operand position that can be arbitrarily deep.
    fn binary<'a>(&mut self, x: &mut Operand<'a>, node: &'a Expr, e: &'a BinaryExpr) {
        // The inner nodes of the left spine, outermost first. `e` itself is
        // handled by the caller's `raw_expr`, so it is not in here.
        let mut spine: Vec<(&'a Expr, &'a BinaryExpr)> = Vec::new();
        let mut deepest = e;
        while let Expr::BinaryExpr(inner) = deepest.x.as_ref() {
            spine.push((deepest.x.as_ref(), inner));
            deepest = inner;
        }
        self.expr(x, &deepest.x);
        for (node, bin) in spine.iter().rev() {
            self.binary_rhs(x, Some(node), &bin.x, &bin.y, bin.op, bin.op_pos.0 as u32);
            // What `raw_expr` and `expr` would have done on the way out of
            // this node: stamp the operand with the full source expression,
            // record it, and reject a tuple in a single-value context.
            x.expr = Some(node);
            self.record(x, node);
            self.single_value(x);
        }
        self.binary_rhs(x, Some(node), &e.x, &e.y, e.op, e.op_pos.0 as u32);
    }

    /// The rest of [`Checker::binary`] once the left operand `lhs` is in `x`:
    /// check `rhs`, then combine. Split out so the left spine can be folded
    /// iteratively — see the note on `binary`.
    ///
    /// `e` is the whole expression; it is `None` for an assignment operation
    /// (`x op= y`) and an inc/dec statement, as Go's `binary(x, nil, lhs, rhs,
    /// …)` is called from `assignment`/`stmt`. It only changes how a type
    /// mismatch is reported (Go's `e == nil` branch).
    pub(crate) fn binary_rhs<'a>(
        &mut self,
        x: &mut Operand<'a>,
        e: Option<&'a Expr>,
        lhs: &'a Expr,
        rhs: &'a Expr,
        op: Token,
        op_pos: u32,
    ) {
        let mut y = Operand::invalid();
        self.expr(&mut y, rhs);

        if x.mode == OperandMode::Invalid {
            return;
        }
        if y.mode == OperandMode::Invalid {
            x.mode = OperandMode::Invalid;
            x.expr = y.expr;
            return;
        }

        if is_shift_op(op) {
            self.shift(x, &mut y, e, op_pos, op);
            return;
        }

        self.match_types(x, &mut y);
        if x.mode == OperandMode::Invalid {
            return;
        }

        if is_comparison_op(op) {
            self.comparison(x, &mut y, op, false);
            return;
        }

        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        let yt = y.typ.unwrap_or_else(|| self.invalid_type());
        if !identical(&mut self.types, &self.objects, &self.packages, xt, yt) {
            // Only report an error if we have valid types (otherwise one was
            // reported elsewhere already). Go reports at `e`, or at the left
            // operand when there is no `e`.
            if is_valid(&self.types, xt) && is_valid(&self.types, yt) {
                let (xs, ys) = (self.type_str(xt), self.type_str(yt));
                let (pos, msg) = match e {
                    Some(e) => (
                        crate::util::start_pos(e).0 as u32,
                        format!(
                            "invalid operation: {} (mismatched types {} and {})",
                            expr_string(e),
                            xs,
                            ys
                        ),
                    ),
                    None => (
                        x.pos() as u32,
                        format!(
                            "invalid operation: {} {}= {} (mismatched types {} and {})",
                            expr_string(lhs),
                            op.as_str(),
                            expr_string(rhs),
                            xs,
                            ys
                        ),
                    ),
                };
                self.error(pos, Code::MismatchedTypes, msg);
            }
            x.mode = OperandMode::Invalid;
            return;
        }

        if !binary_op_ok(&mut self.types, &self.objects, &self.packages, op, xt) {
            self.undefined_op(x, op);
            x.mode = OperandMode::Invalid;
            return;
        }

        // Division/remainder by zero.
        if matches!(op, Token::QUO | Token::REM) {
            let x_intish = x.mode == OperandMode::Constant
                || all_integer(&mut self.types, &self.objects, &self.packages, xt);
            if x_intish && y.mode == OperandMode::Constant {
                if let Some(yv) = &y.val {
                    if sign(yv) == 0 {
                        // Go reports at the divisor.
                        self.error(
                            y.pos() as u32,
                            Code::DivByZero,
                            "invalid operation: division by zero",
                        );
                        x.mode = OperandMode::Invalid;
                        return;
                    }
                }
            }

            // Divisor underflow in complex division (go.dev/issue/20227):
            // both squared parts of the divisor round to zero.
            if x.mode == OperandMode::Constant
                && y.mode == OperandMode::Constant
                && is_complex(&self.types, xt)
            {
                if let Some(yv) = &y.val {
                    let (re, im) = (guff_constant::real(yv.clone()), guff_constant::imag(yv.clone()));
                    let re2 = guff_constant::binary_op(re.clone(), Token::MUL, re);
                    let im2 = guff_constant::binary_op(im.clone(), Token::MUL, im);
                    if sign(&re2) == 0 && sign(&im2) == 0 {
                        self.error(
                            y.pos() as u32,
                            Code::DivByZero,
                            "invalid operation: division by zero",
                        );
                        x.mode = OperandMode::Invalid;
                        return;
                    }
                }
            }
        }

        // Constant folding.
        if x.mode == OperandMode::Constant && y.mode == OperandMode::Constant {
            let (xv, yv) = match (&x.val, &y.val) {
                (Some(a), Some(b)) => (a.clone(), b.clone()),
                _ => {
                    x.val = Some(Value::Unknown);
                    return;
                }
            };
            if xv.kind() == guff_constant::Kind::Unknown
                || yv.kind() == guff_constant::Kind::Unknown
            {
                x.val = Some(Value::Unknown);
                return;
            }
            // Force integer division for integer operands (Go's QUO_ASSIGN).
            let fold_op = if op == Token::QUO && is_integer(&self.types, xt) {
                Token::QuoAssign
            } else {
                op
            };
            x.val = Some(binary_op(xv, fold_op, yv));
            // expr set by raw_expr
            self.overflow(x, op_pos, op_name_binary(op));
            return;
        }

        x.mode = OperandMode::Value;
        // x.typ is unchanged.
    }

    /// If one operand is untyped, convert it toward the other's type (and vice
    /// versa). Equivalent to `Checker.matchTypes`: the conversion is only
    /// attempted when [`Checker::may_convert`] says the types could match
    /// afterwards; otherwise the operands are left alone and the caller
    /// reports the mismatch (`invalid operation: … (mismatched types …)`).
    pub(crate) fn match_types<'a>(&mut self, x: &mut Operand<'a>, y: &mut Operand<'a>) {
        if !self.may_convert(x, y) {
            return;
        }
        let yt = y.typ.unwrap_or_else(|| self.invalid_type());
        self.convert_untyped(x, yt);
        if x.mode == OperandMode::Invalid {
            return;
        }
        let xt_now = x.typ.unwrap_or_else(|| self.invalid_type());
        self.convert_untyped(y, xt_now);
        if y.mode == OperandMode::Invalid {
            x.mode = OperandMode::Invalid;
        }
    }

    /// Go's `incomparableCause`, folded with the `!Comparable(t)` test that
    /// guards it: `None` when `t` is comparable, else the cause text.
    fn incomparable_cause(&mut self, t: TypeId) -> Option<String> {
        let mut seen = crate::hash::HashSet::default();
        let err = crate::predicates::comparable_type(
            &mut self.types,
            &self.objects,
            &self.packages,
            t,
            true,
            &mut seen,
        )
        .err()?;
        let u = t.underlying(&self.types);
        if matches!(
            self.types.get(u),
            TypeData::Slice(_) | TypeData::Signature(_) | TypeData::Map(_)
        ) {
            return Some(format!(
                "{} can only be compared to nil",
                composite_kind(&self.types, t)
            ));
        }
        // See if we can extract a more specific error.
        Some(err.format_with(|t| self.type_str(t)))
    }

    /// `mayConvert` in Go's `matchTypes`: whether `x` and `y` may possibly
    /// have matching types after converting one untyped operand to the type
    /// of the other. The order of the tests matters (an interface accepts
    /// any untyped operand of matching numeric-ness, before the boolean and
    /// string tests run).
    fn may_convert(&mut self, x: &Operand<'_>, y: &Operand<'_>) -> bool {
        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        let yt = y.typ.unwrap_or_else(|| self.invalid_type());
        let (t, o, p) = (&mut self.types, &self.objects, &self.packages);
        // If both operands are typed, there's no need for an implicit conversion.
        if is_typed(t, xt) && is_typed(t, yt) {
            return false;
        }
        // A numeric type can only convert to another numeric type.
        if all_numeric(t, o, p, xt) != all_numeric(t, o, p, yt) {
            return false;
        }
        // An untyped operand may convert to its default type when paired
        // with an empty interface.
        if is_non_type_param_interface(t, xt) || is_non_type_param_interface(t, yt) {
            return true;
        }
        // A boolean type can only convert to another boolean type.
        if all_boolean(t, o, p, xt) != all_boolean(t, o, p, yt) {
            return false;
        }
        // A string type can only convert to another string type.
        if all_string(t, o, p, xt) != all_string(t, o, p, yt) {
            return false;
        }
        // Untyped nil can only convert to a type that has a nil.
        if x.is_nil() {
            return has_nil(t, o, p, yt);
        }
        if y.is_nil() {
            return has_nil(t, o, p, xt);
        }
        // An untyped operand cannot convert to a pointer.
        if is_pointer(t, xt) || is_pointer(t, yt) {
            return false;
        }
        true
    }

    /// The failure branch of Go's `check.op`: `operator OP not defined on X`,
    /// reported at the operand.
    fn undefined_op(&mut self, x: &Operand<'_>, op: Token) {
        let xs = self.operand_string_of(x);
        self.error(
            x.pos() as u32,
            Code::UndefinedOp,
            format!("invalid operation: operator {} not defined on {}", op.as_str(), xs),
        );
    }

    /// Type-check a comparison (`x op y`). The result is an untyped boolean.
    ///
    /// Spec: "In any comparison, the first operand must be assignable to the
    /// type of the second operand, or vice versa." Channel direction narrowing
    /// (`chan T` vs `<-chan T`) relies on that assignability check — identity
    /// alone rejects valid comparisons (vault `helper/fairshare`).
    ///
    /// With `switch_case`, `x` is a case value and `y` the switch tag, and a
    /// failure reads `invalid case X in switch on Y (cause)` at the case.
    pub(crate) fn comparison<'a>(
        &mut self,
        x: &mut Operand<'a>,
        y: &mut Operand<'a>,
        op: Token,
        switch_case: bool,
    ) {
        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        let yt = y.typ.unwrap_or_else(|| self.invalid_type());
        // Avoid spurious errors if any of the operands has an invalid type
        // (go.dev/issue/54405).
        if !is_valid(&self.types, xt) || !is_valid(&self.types, yt) {
            x.mode = OperandMode::Invalid;
            return;
        }
        let op = if switch_case { Token::EQL } else { op };

        // Go's `errOp` (true: the error is reported at `y`) and `cause`, filled
        // in by the first failing test below.
        let failure: Option<(Code, bool, String)> = 'check: {
            // spec: "In any comparison, the first operand must be assignable
            // to the type of the second operand, or vice versa."
            let ok = self.assignable_to(x, yt).ok || self.assignable_to(y, xt).ok;
            if !ok {
                // Reported on the 2nd operand: only after seeing it do we know
                // there is a mismatch.
                let (xs, ys) = (self.type_str(xt), self.type_str(yt));
                break 'check Some((
                    Code::MismatchedTypes,
                    true,
                    format!("mismatched types {} and {}", xs, ys),
                ));
            }
            match op {
                Token::EQL | Token::NEQ => {
                    if x.is_nil() || y.is_nil() {
                        // Comparison against nil requires that the other
                        // operand's type has nil ("nil == nil" fails here).
                        let typ = if x.is_nil() { yt } else { xt };
                        if !has_nil(&mut self.types, &self.objects, &self.packages, typ) {
                            break 'check Some((Code::UndefinedOp, true, String::new()));
                        }
                    } else if let Some(cause) = self.incomparable_cause(xt) {
                        break 'check Some((Code::UndefinedOp, false, cause));
                    } else if let Some(cause) = self.incomparable_cause(yt) {
                        break 'check Some((Code::UndefinedOp, true, cause));
                    }
                }
                Token::LSS | Token::LEQ | Token::GTR | Token::GEQ => {
                    if !all_ordered(&mut self.types, &self.objects, &self.packages, xt) {
                        break 'check Some((Code::UndefinedOp, false, String::new()));
                    }
                    if !all_ordered(&mut self.types, &self.objects, &self.packages, yt) {
                        break 'check Some((Code::UndefinedOp, true, String::new()));
                    }
                }
                _ => unreachable!("comparison with non-comparison operator {op:?}"),
            }
            None
        };

        if let Some((code, mut at_y, mut cause)) = failure {
            if cause.is_empty() {
                if is_type_param(&self.types, xt) || is_type_param(&self.types, yt) {
                    if !is_type_param(&self.types, xt) {
                        at_y = true;
                    }
                    let et = if at_y { yt } else { xt };
                    cause = format!(
                        "type parameter {} cannot use operator {}",
                        self.type_str(et),
                        op.as_str()
                    );
                } else {
                    // Catch-all: neither x nor y is a type parameter.
                    let et = if at_y { yt } else { xt };
                    let what = match composite_kind(&self.types, et) {
                        "" => self.type_str(et),
                        k => k.to_string(),
                    };
                    cause = format!("operator {} not defined on {}", op.as_str(), what);
                }
            }
            // A tag-less switch compares against Go's synthesized `true` ident.
            let text = |o: &Operand<'_>| o.expr.map(expr_string).unwrap_or_else(|| "true".into());
            let (xs, ys) = (text(x), text(y));
            if switch_case {
                // The error position is always at the case value.
                self.error(
                    x.pos() as u32,
                    code,
                    format!("invalid case {xs} in switch on {ys} ({cause})"),
                );
            } else {
                let pos = if at_y { y.pos() } else { x.pos() };
                self.error(
                    pos as u32,
                    code,
                    format!("invalid operation: {xs} {} {ys} ({cause})", op.as_str()),
                );
            }
            x.mode = OperandMode::Invalid;
            return;
        }

        // Constant folding.
        if x.mode == OperandMode::Constant && y.mode == OperandMode::Constant {
            match (&x.val, &y.val) {
                (Some(a), Some(b)) => {
                    x.val = Some(make_bool(compare(a.clone(), op, b.clone())));
                }
                _ => x.val = Some(Value::Unknown),
            }
            // The operands are never materialized; no need to update them.
        } else {
            x.mode = OperandMode::Value;
            // The operands now have their final (runtime) types. If they are
            // still untyped, that type is the respective default type. Pin them
            // so the recorded types reflect the materialized form.
            let dx = default_type(&self.types, &self.typ, xt);
            let dy = default_type(&self.types, &self.typ, yt);
            if let Some(xe) = x.expr {
                self.update_expr_type(xe, dx, true);
            }
            if let Some(ye) = y.expr {
                self.update_expr_type(ye, dy, true);
            }
        }

        // spec: comparisons yield an untyped boolean value.
        x.typ = Some(self.basic(BasicKind::UntypedBool));
    }

    /// Type-check a shift (`x << y` / `x >> y`).
    ///
    /// Equivalent to `Checker.shift` (go1.27 expr.go). `e` is the whole shift
    /// expression; it is `None` for an assignment operation (`x <<= y`), where
    /// `x` is addressable and so never a constant.
    ///
    /// An untyped constant lhs under a non-constant count keeps its untyped
    /// type and is marked `is_lhs` in the untyped map; `update_expr_type`
    /// reports it once the final type is known to be a non-integer.
    fn shift<'a>(
        &mut self,
        x: &mut Operand<'a>,
        y: &mut Operand<'a>,
        e: Option<&'a Expr>,
        op_pos: u32,
        op: Token,
    ) {
        let xt = x.typ.unwrap_or_else(|| self.invalid_type());

        // `constant.ToInt`: an untyped constant such as `2.0` is still a
        // valid shifted operand.
        let xval = match (&x.mode, &x.val) {
            (OperandMode::Constant, Some(v)) => Some(to_int(v.clone())),
            _ => None,
        };

        let lhs_ok = all_integer(&mut self.types, &self.objects, &self.packages, xt)
            || (is_untyped(&self.types, xt)
                && xval.as_ref().is_some_and(|v| v.kind() == Kind::Int));
        if !lhs_ok {
            // shift has no chance
            let xs = self.operand_string_of(x);
            self.error(
                x.pos() as u32,
                Code::InvalidShiftOperand,
                format!("invalid operation: shifted operand {xs} must be integer"),
            );
            x.mode = OperandMode::Invalid;
            return;
        }

        // spec: "The right operand in a shift expression must have integer
        // type or be an untyped constant representable by a value of type
        // uint." Constants are checked for representability, but not
        // converted (go.dev/issue/47243).
        let yt = y.typ.unwrap_or_else(|| self.invalid_type());
        let mut yval = None;
        if y.mode == OperandMode::Constant {
            // Provide a good error message for negative shift counts:
            // consider -1 and 1.0, but not -1.1.
            let yv = y.val.clone().map(to_int).unwrap_or(Value::Unknown);
            if yv.kind() == Kind::Int && sign(&yv) < 0 {
                let ys = self.operand_string_of(y);
                self.error(
                    y.pos() as u32,
                    Code::InvalidShiftCount,
                    format!("invalid operation: negative shift count {ys}"),
                );
                x.mode = OperandMode::Invalid;
                return;
            }
            yval = Some(yv);

            if is_untyped(&self.types, yt) {
                // Check representability here rather than below: is_integer
                // includes untyped integers (go.dev/issue/43697).
                let uint = self.basic(BasicKind::Uint);
                self.representable(y, uint);
                if y.mode == OperandMode::Invalid {
                    x.mode = OperandMode::Invalid;
                    return;
                }
            }
        } else if all_integer(&mut self.types, &self.objects, &self.packages, yt) {
            if !all_unsigned(&mut self.types, &self.objects, &self.packages, yt) {
                let ys = self.operand_string_of(y);
                if !self.verify_versionf(
                    y.pos() as u32,
                    &go1_13(),
                    format!("invalid operation: signed shift count {ys}"),
                ) {
                    x.mode = OperandMode::Invalid;
                    return;
                }
            }
        } else if is_untyped(&self.types, yt) {
            // This is incorrect, but preserves pre-existing behavior
            // (go.dev/issue/47410).
            let uint = self.basic(BasicKind::Uint);
            self.convert_untyped(y, uint);
            if y.mode == OperandMode::Invalid {
                x.mode = OperandMode::Invalid;
                return;
            }
        } else {
            let ys = self.operand_string_of(y);
            self.error(
                y.pos() as u32,
                Code::InvalidShiftCount,
                format!("invalid operation: shift count {ys} must be integer"),
            );
            x.mode = OperandMode::Invalid;
            return;
        }

        if x.mode == OperandMode::Constant {
            if y.mode == OperandMode::Constant {
                // If either x or y has an unknown value, the result is unknown.
                let x_unknown = x.val.as_ref().is_none_or(|v| v.kind() == Kind::Unknown);
                let y_unknown = y.val.as_ref().is_none_or(|v| v.kind() == Kind::Unknown);
                if x_unknown || y_unknown {
                    x.val = Some(Value::Unknown);
                    // Ensure the correct type — see below.
                    if !is_integer(&self.types, xt) {
                        x.typ = Some(self.basic(BasicKind::UntypedInt));
                    }
                    return;
                }
                // The count must be within reasonable bounds in constant
                // shifts, so smallestFloat64 is expressible (go.dev/issue/44057).
                const SHIFT_BOUND: u64 = 1023 - 1 + 52;
                let (s, ok) = uint64_val(yval.as_ref().unwrap_or(&Value::Unknown));
                if !ok || s > SHIFT_BOUND {
                    let ys = self.operand_string_of(y);
                    self.error(
                        y.pos() as u32,
                        Code::InvalidShiftCount,
                        format!("invalid operation: invalid shift count {ys}"),
                    );
                    x.mode = OperandMode::Invalid;
                    return;
                }
                // The lhs is representable as an integer but may not be one
                // (e.g. 2.0, an untyped float): make the result an integer.
                if !is_integer(&self.types, xt) {
                    x.typ = Some(self.basic(BasicKind::UntypedInt));
                }
                // x is a constant, so xval is Some and of Int kind.
                let xv = xval.unwrap_or(Value::Unknown);
                x.val = Some(shift(xv, op, s as u32));
                // Go sets `x.expr = e` even when it is nil (`c <<= 1000` on a
                // constant `c`): the overflow is then reported at nopos with
                // no operator name and no expression.
                x.expr = e;
                match e {
                    Some(_) => self.overflow(x, op_pos, op_name_binary(op)),
                    None => self.overflow(x, 0, ""),
                }
                return;
            }

            // Non-constant shift with constant lhs.
            if is_untyped(&self.types, xt) {
                // spec: "If the left operand of a non-constant shift
                // expression is an untyped constant, the type of the constant
                // is what it would be if the shift expression were replaced by
                // its left operand alone." Delay the check until the final
                // type is known by marking the lhs as a shift operand. The
                // entry may be missing when a declaration cycle evaluates the
                // same expression twice (go.dev/issue/11347).
                if let Some(xe) = x.expr {
                    if let Some(info) = self.untyped.get_mut(&xe.id()) {
                        info.is_lhs = true;
                    }
                }
                // keep x's type
                x.mode = OperandMode::Value;
                return;
            }
        }

        // Non-constant shift: the lhs must be an integer.
        if !all_integer(&mut self.types, &self.objects, &self.packages, xt) {
            let xs = self.operand_string_of(x);
            self.error(
                x.pos() as u32,
                Code::InvalidShiftOperand,
                format!("invalid operation: shifted operand {xs} must be integer"),
            );
            x.mode = OperandMode::Invalid;
            return;
        }

        x.mode = OperandMode::Value;
    }

    /// Resolve an identifier operand.
    ///
    /// Equivalent to `Checker.ident` (`typexpr.go`). `want_type` requests that
    /// the identifier denote a type. The use/dependency-tracking and version
    /// gates are deferred (see module docs).
    pub fn ident<'a>(&mut self, x: &mut Operand<'a>, e: &Ident, want_type: bool) {
        x.mode = OperandMode::Invalid;
        // expr set by raw_expr

        let name = e.name.as_str();
        let (found_scope, obj) = match self.lookup_scope(name) {
            None => {
                let pos = e.pos().0 as u32;
                if name == "_" {
                    self.error(pos, Code::InvalidBlank, "cannot use _ as value or type");
                } else if is_valid_name(name) {
                    self.error(pos, Code::UndeclaredName, format!("undefined: {}", name));
                }
                return;
            }
            Some(o) => o,
        };

        if !self.verify_predeclared(e, obj) {
            return; // avoid follow-on errors
        }
        self.record_use(e, obj);

        let is_type_name = matches!(self.objects.get(obj), ObjectData::TypeName(_));

        // If a type is wanted but the object isn't a type name, stop early with
        // a better error (go.dev/issue/65344).
        if !is_type_name && want_type {
            let pos = e.pos().0 as u32;
            let kind = self.object_kind(obj);
            self.error(
                pos,
                Code::NotAType,
                format!("{} ({}) is not a type", name, kind),
            );
            // Avoid "declared and not used" errors (go/types marks the
            // variable used without evaluating it).
            if matches!(self.objects.get(obj), ObjectData::Var(_))
                && obj.pkg(&self.objects) == Some(self.pkg)
            {
                self.used_vars.insert(obj);
            }
            return;
        }

        // The object may have been dot-imported; mark the package used. As
        // in go/types this happens after the not-a-type early return, so
        // `var _ Println` with `import . "fmt"` still reports the import as
        // unused.
        self.mark_dot_import_use(Some(found_scope), name);

        // Type-check the object. Match go/types `Checker.ident`:
        // - `typ == nil` → force objDecl (TypeName / Func before their decl).
        // - Const/Var still at the resolver's Typ[Invalid] placeholder → same
        //   as Go's nil (not yet checked); force objDecl so forward refs like
        //   `var UTC = &utcLoc` see utcLoc's real type.
        // - TypeName from this package when a type is wanted → force for cycle
        //   detection (go.dev/issue/25790).
        let mut typ = obj.typ(&self.objects);
        let is_const_or_var = matches!(
            self.objects.get(obj),
            ObjectData::Const(_) | ObjectData::Var(_)
        );
        let needs_obj_decl = match typ {
            None => true,
            Some(t)
                if is_const_or_var && t == self.invalid_type() =>
            {
                true
            }
            Some(_)
                if is_type_name
                    && want_type
                    && obj.pkg(&self.objects) == Some(self.pkg) =>
            {
                true
            }
            _ => false,
        };
        if needs_obj_decl {
            self.obj_decl(obj);
            typ = obj.typ(&self.objects);
        }
        let typ = match typ {
            Some(t) => t,
            None => self.invalid_type(),
        };

        // Record a dependency edge from the current package-level declaration
        // to this constant/variable/function (drives init_order). Done before
        // the fill match because that match holds an immutable borrow of
        // `self.objects` while `add_decl_dep` needs `&mut self`.
        if matches!(
            self.objects.get(obj),
            ObjectData::Const(_) | ObjectData::Var(_) | ObjectData::Func(_)
        ) {
            self.add_decl_dep(obj);
        }

        // Fill the operand based on the object kind.
        match self.objects.get(obj) {
            ObjectData::Const(c) => {
                let cval = c.val().clone();
                if !is_valid(&self.types, typ) {
                    x.typ = Some(typ);
                    return;
                }
                // iota special-case: a reference to the predeclared `iota`
                // uses the current const-block iota value.
                if is_iota(name, obj, self) {
                    match &self.env.iota {
                        Some(v) => x.val = Some(v.clone()),
                        None => {
                            let pos = e.pos().0 as u32;
                            self.error(
                                pos,
                                Code::InvalidIota,
                                "cannot use iota outside constant declaration",
                            );
                            return;
                        }
                    }
                } else {
                    x.val = Some(cval);
                }
                x.mode = OperandMode::Constant;
            }
            ObjectData::TypeName(_) => {
                x.mode = OperandMode::TypeExpr;
            }
            ObjectData::Var(_) => {
                // Mark the variable used (so it doesn't trigger a
                // "declared and not used" error). Ignore variables from other
                // packages, matching Go. (addDeclDep is handled above.)
                if obj.pkg(&self.objects) == Some(self.pkg) {
                    self.used_vars.insert(obj);
                }
                if !is_valid(&self.types, typ) {
                    x.typ = Some(typ);
                    return;
                }
                x.mode = OperandMode::Variable;
            }
            ObjectData::Func(_) => {
                x.mode = OperandMode::Value;
            }
            ObjectData::Builtin(b) => {
                x.id = Some(b.id());
                x.mode = OperandMode::Builtin;
            }
            ObjectData::Nil(_) => {
                x.mode = OperandMode::NilValue;
            }
            ObjectData::PkgName(_) => {
                // A package name can only appear in a qualified identifier
                // (`pkg.X`), which `selector` handles before checking `e.X`.
                // Reaching here means a bare package name used as a value.
                let pos = e.pos().0 as u32;
                self.error(
                    pos,
                    Code::InvalidPkgUse,
                    format!("use of package {} not in selector", name),
                );
                return;
            }
        }

        x.typ = Some(typ);
    }
}

/// Reports whether `op` is a shift operator (`<<` / `>>`).
fn is_shift_op(op: Token) -> bool {
    matches!(op, Token::SHL | Token::SHR)
}

/// Reports whether `op` is a comparison operator.
fn is_comparison_op(op: Token) -> bool {
    matches!(
        op,
        Token::EQL | Token::NEQ | Token::LSS | Token::LEQ | Token::GTR | Token::GEQ
    )
}

/// Reports whether binary operator `op` is defined on operands of type `t`.
/// Mirrors `binaryOpPredicates` (non-shift, non-comparison ops).
///
/// The predicates are the type-set-aware `allX` family, so a type parameter
/// whose constraint admits only numeric terms supports `+` and friends.
/// The operator names Go's `opName` puts into a "constant … overflow" message.
/// Anything absent from Go's two tables yields `""`, which drops the word.
fn op_name_unary(op: Token) -> &'static str {
    match op {
        Token::XOR => "bitwise complement",
        _ => "",
    }
}

fn op_name_binary(op: Token) -> &'static str {
    match op {
        Token::ADD => "addition",
        Token::SUB => "subtraction",
        Token::XOR => "bitwise XOR",
        Token::MUL => "multiplication",
        Token::SHL => "shift",
        _ => "",
    }
}

fn binary_op_ok(
    arena: &mut crate::arena::TypeArena,
    objects: &crate::arena::ObjectArena,
    packages: &crate::arena::PackageArena,
    op: Token,
    t: crate::TypeId,
) -> bool {
    match op {
        Token::ADD => all_numeric_or_string(arena, objects, packages, t),
        Token::SUB | Token::MUL | Token::QUO => all_numeric(arena, objects, packages, t),
        Token::REM | Token::AND | Token::OR | Token::XOR | Token::AndNot => {
            all_integer(arena, objects, packages, t)
        }
        Token::LAND | Token::LOR => all_boolean(arena, objects, packages, t),
        _ => false,
    }
}

/// Reports whether unary operator `op` is defined on an operand of type `t`.
/// Mirrors the relevant entries of `unaryOpPredicates`:
/// `+`/`-` require a numeric type, `^` an integer, `!` a boolean —
/// type-set-aware, as upstream's are.
fn unary_op_ok(
    arena: &mut crate::arena::TypeArena,
    objects: &crate::arena::ObjectArena,
    packages: &crate::arena::PackageArena,
    op: Token,
    t: crate::TypeId,
) -> bool {
    match op {
        Token::ADD | Token::SUB => all_numeric(arena, objects, packages, t),
        Token::XOR => all_integer(arena, objects, packages, t),
        Token::NOT => all_boolean(arena, objects, packages, t),
        _ => false,
    }
}

/// Reports whether `name` is a valid identifier name (non-empty, not the
/// numeric blank placeholder). Mirrors `isValidName`.
fn is_valid_name(name: &str) -> bool {
    !name.is_empty() && name != "_"
}

/// Reports whether the object referenced by `name` is the predeclared `iota`.
fn is_iota(name: &str, obj: crate::ObjectId, check: &Checker) -> bool {
    if name != "iota" {
        return false;
    }
    // Predeclared iota lives directly in the universe scope.
    obj.parent(&check.objects) == Some(check.universe_scope)
}

impl Checker {
    /// A description of the object's kind (`package name`, `local variable`,
    /// `defined type`, `built-in function`, …).
    ///
    /// Equivalent to `objectKind` (`object.go`).
    pub(crate) fn object_kind(&self, obj: ObjectId) -> &'static str {
        use crate::object::var::VarKind;
        match self.objects.get(obj) {
            ObjectData::PkgName(_) => "package name",
            ObjectData::Const(_) => "constant",
            ObjectData::TypeName(_) => {
                if self.type_name_is_alias(obj) {
                    "type alias"
                } else if matches!(
                    obj.typ(&self.objects).map(|t| self.types.get(t)),
                    Some(TypeData::TypeParam(_))
                ) {
                    "type parameter"
                } else {
                    "defined type"
                }
            }
            ObjectData::Var(v) => match v.kind() {
                VarKind::Package => "package-level variable",
                VarKind::Local => "local variable",
                VarKind::Recv => "receiver",
                VarKind::Param => "parameter",
                VarKind::Result => "result variable",
                VarKind::Field => "struct field",
                VarKind::Unset => "unknown symbol",
            },
            ObjectData::Func(f) => {
                let has_recv = f.typ().is_some_and(|t| {
                    matches!(self.types.get(t), TypeData::Signature(s) if s.recv().is_some())
                });
                if has_recv {
                    "method"
                } else {
                    "function"
                }
            }
            ObjectData::Builtin(_) => "built-in function",
            ObjectData::Nil(_) => "untyped nil",
        }
    }

    /// `TypeName.IsAlias`.
    pub(crate) fn type_name_is_alias(&self, obj: ObjectId) -> bool {
        let Some(t) = obj.typ(&self.objects) else {
            return false;
        };
        match self.types.get(t) {
            TypeData::Basic(b) => {
                // unsafe.Pointer is not an alias. Predeclared `byte` and
                // `rune` are; any other basic is an alias when renamed or
                // declared in a package.
                let pkg = obj.pkg(&self.objects);
                if pkg.is_some_and(|p| self.packages.get(p).path() == "unsafe") {
                    return false;
                }
                pkg.is_some()
                    || obj.name(&self.objects) != b.name()
                    || b.name() == "byte"
                    || b.name() == "rune"
            }
            TypeData::Named(n) => n.obj() != obj,
            TypeData::TypeParam(tp) => tp.obj() != obj,
            _ => true,
        }
    }
}

/// Reports whether `e`, with parentheses removed, is a type literal
/// (`[N]T`, `[]T`, `struct{…}`, `func(…)`, `interface{…}`, `map[K]V`,
/// `chan T`): a form go/types' `exprInternal` evaluates with `check.typ`
/// alone, so it denotes a type whether or not that type is valid.
pub(crate) fn is_type_literal(e: &Expr) -> bool {
    matches!(
        crate::stmt::unparen(e),
        Expr::ArrayType(_)
            | Expr::StructType(_)
            | Expr::FuncType(_)
            | Expr::InterfaceType(_)
            | Expr::MapType(_)
            | Expr::ChanType(_)
    )
}

/// Whether `typ` could resolve `e` without reaching `typInternal`'s `default`
/// arm: a name, a qualified name, an instantiation, a pointer or a type
/// literal, through parentheses and `*`. That arm reports `%s is not a type`
/// and evaluates `e` as a value (`check.use`), so the speculative `typ` of
/// [`Checker::expr_or_type`] and `new(x)` must not run on any other shape —
/// they roll back the diagnostics but not the evaluation, and the value path
/// after the probe would evaluate `e` a second time (a function literal's
/// body would be checked twice). Upstream's `exprOrType` evaluates once.
///
/// The base of an instantiation and its type arguments are checked too: `typ`
/// resolves them (`generic_type`, `type_list`), so `getFns(f)[0]` or `G[g()]`
/// would reach the arm one level down. A selector names a type only as
/// `pkg.T`; any other base (`getS(f).m`) is evaluated by `selector` itself.
pub(crate) fn may_denote_type(e: &Expr) -> bool {
    match e {
        Expr::ParenExpr(p) => may_denote_type(&p.x),
        Expr::StarExpr(s) => may_denote_type(&s.x),
        Expr::SelectorExpr(s) => matches!(*s.x, Expr::Ident(_)),
        Expr::IndexExpr(ix) => may_denote_type(&ix.x) && may_denote_type(&ix.index),
        Expr::IndexListExpr(ix) => {
            may_denote_type(&ix.x) && ix.indices.iter().all(may_denote_type)
        }
        Expr::BadExpr(_) | Expr::Ident(_) => true,
        _ => is_type_literal(e),
    }
}
