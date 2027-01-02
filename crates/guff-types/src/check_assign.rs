//! Checker wrappers that wire the *real* `implements` / `representable`
//! (chunks 20a/20b) into the structural [`crate::assignments::assignable_to`]
//! and [`crate::conversions::convertible_to`] routines (chunk 20c).
//!
//! The structural free functions accept `implements` / `representable` /
//! `assignable_to` as closures that receive the arenas as parameters (so the
//! same `TypeArena` the routine borrows `&mut` can be threaded into the
//! closure, rather than captured — which the borrow checker forbids). These
//! wrappers build those closures from the genuine implementations and hand
//! `self`'s arenas to the routines. The free functions are untouched and still
//! usable directly (e.g. with stub closures in tests).

use crate::hash::HashSet;

use guff::ast::Expr;
use guff_constant::{make_string, uint64_val};
use guff_types_errors::Code;

use crate::arena::{ObjectArena, ObjectData, PackageArena, TypeArena, TypeData, TypeId};
use crate::assignments::{
    assignable_to as assignable_to_fn, assignable_to_cause as assignable_to_cause_fn,
    AssignableResult, Cause,
};
use crate::basic::BasicKind;
use crate::check::Checker;
use crate::operand::{Dummy, DummyWhat};
use crate::check_expr_const::representable_const;
use crate::check_lookup::{implements as implements_fn, implements_qf};
use crate::conversions::{convertible_to_cause as convertible_to_cause_fn};
use crate::object::var::{new_var, VarKind};
use crate::operand::{Operand, OperandMode};
use crate::predicates::{
    default_type, has_nil, is_boolean, is_const_type, is_integer, is_interface,
    is_non_type_param_interface, is_numeric, is_string, is_type_param, is_untyped, is_valid,
};
use crate::scope::lookup as scope_lookup;
use crate::stmt::unparen;
use crate::ObjectId;

/// The `implements` closure: does `v` implement interface `t` (non-constraint)?
fn implements_closure(
    a: &mut TypeArena,
    o: &ObjectArena,
    p: &PackageArena,
    v: TypeId,
    t: TypeId,
) -> Result<(), String> {
    implements_fn(a, o, p, v, t, false)
}

/// The `representable` closure: is operand `x` representable as `t`?
///
/// This stands in for Go's `check.implicitTypeAndValue(x, T) != nil`, which
/// `assignableTo` calls for *every* untyped operand — not only constants. An
/// untyped **value** has no `x.val`: `v != 0` is an untyped bool that is not a
/// constant, and `implicitTypeAndValue`'s non-constant arm judges it on kind
/// alone (`UntypedBool` → `isBoolean(T)`, and so on). Answering `false` there
/// made `bool(v != 0)` — the shape every `generated.pb.go` unmarshaller emits —
/// fail its conversion, and with it the whole package: 9 of kubernetes'
/// apimachinery ill-typed errors were this one line.
fn representable_closure(
    a: &mut TypeArena,
    o: &ObjectArena,
    pk: &PackageArena,
    x: &Operand,
    t: TypeId,
) -> bool {
    if let Some(v) = &x.val {
        return representable_const(a, v, t).is_some();
    }
    if x.is_nil() {
        return has_nil(a, o, pk, t);
    }
    let Some(xtyp) = x.typ else { return false };
    if !is_untyped(a, xtyp) {
        return false;
    }
    let TypeData::Basic(b) = a.get(xtyp.underlying(a)) else {
        return false;
    };
    let xkind = b.kind();
    // Untyped non-nil → interface: Go converts through the operand's default
    // type. guff is permissive here for the same reason `implicit_type_and_value`
    // is — the concrete cases are validated by the caller's assignability path.
    if is_interface(a, t.underlying(a)) {
        return true;
    }
    match xkind {
        BasicKind::UntypedBool => is_boolean(a, t),
        BasicKind::UntypedInt
        | BasicKind::UntypedRune
        | BasicKind::UntypedFloat
        | BasicKind::UntypedComplex => is_numeric(a, t),
        BasicKind::UntypedString => is_string(a, t),
        BasicKind::UntypedNil => has_nil(a, o, pk, t),
        _ => false,
    }
}

impl Checker {
    /// Is operand `x` assignable to a variable of type `target`?
    ///
    /// Checker-driven wrapper over [`crate::assignments::assignable_to`] with
    /// the real interface-satisfaction and constant-representability logic.
    pub fn assignable_to(&mut self, x: &Operand, target: TypeId) -> AssignableResult {
        self.assignable_to_impl(x, target, false).0
    }

    /// [`Self::assignable_to`], also returning Go's `cause` (empty when there
    /// is none) with types qualified relative to the package being checked.
    pub fn assignable_to_with_cause(&mut self, x: &Operand, target: TypeId) -> (AssignableResult, String) {
        self.assignable_to_impl(x, target, true)
    }

    fn assignable_to_impl(
        &mut self,
        x: &Operand,
        target: TypeId,
        want_cause: bool,
    ) -> (AssignableResult, String) {
        // If either side is a generic instance, expand its methods first so the
        // interface-satisfaction check compares instantiated method signatures
        // (Go's lazy `Named.Method(i)`). No-op for non-instances.
        if let Some(v) = x.typ {
            self.expand_instance_methods(v);
            // Free `implements` cannot call `obj_decl`; resolve method sigs here
            // so `var _ I = (*T)(nil)` before method decls still typechecks.
            self.ensure_method_sigs(v);
        }
        self.expand_instance_methods(target);
        if !want_cause {
            let res = assignable_to_fn(
                &mut self.types,
                &self.objects,
                &self.packages,
                x,
                target,
                &implements_closure,
                &representable_closure,
            );
            return (res, String::new());
        }
        let cur = self.pkg;
        let qf = move |pkg, parena: &PackageArena| crate::format::qualifier(cur, pkg, parena);
        let implements = |a: &mut TypeArena, o: &ObjectArena, p: &PackageArena, v, t| {
            implements_qf(a, o, p, v, t, false, Some(&qf))
        };
        let type_str = |a: &TypeArena, o: &ObjectArena, p: &PackageArena, t| {
            crate::typestring::type_string(a, o, p, t, Some(&qf))
        };
        let mut cause = Cause {
            msg: String::new(),
            type_str: &type_str,
        };
        let res = assignable_to_cause_fn(
            &mut self.types,
            &self.objects,
            &self.packages,
            x,
            target,
            &implements,
            &representable_closure,
            Some(&mut cause),
        );
        (res, cause.msg)
    }

    /// Is the conversion `target(x)` valid?
    ///
    /// Checker-driven wrapper over [`crate::conversions::convertible_to_cause`]
    /// (with the Checker's version gates for the slice conversions).
    pub fn convertible_to(&mut self, x: &Operand, target: TypeId) -> bool {
        self.convertible_to_impl(x, target, false).0
    }

    /// [`Self::convertible_to`], also returning Go's `cause` (empty when there
    /// is none) with types qualified relative to the package being checked.
    pub fn convertible_to_with_cause(&mut self, x: &Operand, target: TypeId) -> (bool, String) {
        self.convertible_to_impl(x, target, true)
    }

    fn convertible_to_impl(&mut self, x: &Operand, target: TypeId, want_cause: bool) -> (bool, String) {
        // A conversion's first question is "is x assignable to T", so it needs
        // the same lazy completion `assignable_to` does. Without it a
        // conversion to an interface written *above* the method that satisfies
        // it fails — `var _ = net.RoundTripperWrapper(&Transport{})` on the line
        // before `func (rt *Transport) WrappedRoundTripper()`, which is how
        // kubernetes' `util/proxy` spells its compile-time assertion, and the
        // package went ill-typed for it.
        if let Some(v) = x.typ {
            self.prepare_method_set(v);
        }
        self.prepare_method_set(target);
        // `check.allowVersion`, evaluated only on the slice → array paths.
        let env_version = &self.env.version;
        let allow_version = |want: &crate::version::GoVersion| {
            let v = crate::version::as_go_version(env_version);
            !v.is_valid() || v.cmp(want) >= 0
        };
        if !want_cause {
            let assignable = |a: &mut TypeArena,
                              o: &ObjectArena,
                              p: &PackageArena,
                              x: &Operand,
                              t: TypeId,
                              _: Option<&mut Cause<'_>>| {
                assignable_to_fn(a, o, p, x, t, &implements_closure, &representable_closure).ok
            };
            let ok = convertible_to_cause_fn(
                &mut self.types,
                &self.objects,
                &self.packages,
                x,
                target,
                &assignable,
                Some(&allow_version),
                None,
            );
            return (ok, String::new());
        }
        let cur = self.pkg;
        let qf = move |pkg, parena: &PackageArena| crate::format::qualifier(cur, pkg, parena);
        let implements = |a: &mut TypeArena, o: &ObjectArena, p: &PackageArena, v, t| {
            implements_qf(a, o, p, v, t, false, Some(&qf))
        };
        let type_str = |a: &TypeArena, o: &ObjectArena, p: &PackageArena, t| {
            crate::typestring::type_string(a, o, p, t, Some(&qf))
        };
        let assignable = |a: &mut TypeArena,
                          o: &ObjectArena,
                          p: &PackageArena,
                          x: &Operand,
                          t: TypeId,
                          c: Option<&mut Cause<'_>>| {
            assignable_to_cause_fn(a, o, p, x, t, &implements, &representable_closure, c).ok
        };
        let mut cause = Cause {
            msg: String::new(),
            type_str: &type_str,
        };
        let ok = convertible_to_cause_fn(
            &mut self.types,
            &self.objects,
            &self.packages,
            x,
            target,
            &assignable,
            Some(&allow_version),
            Some(&mut cause),
        );
        (ok, cause.msg)
    }

    /// Type-check the conversion `T(x)` in place (the result is left in `x`).
    ///
    /// Equivalent to `Checker.conversion` (`conversions.go`). Handles constant
    /// conversions (with representability rounding and integer→string codepoint
    /// folding), the non-constant structural case via [`Self::convertible_to`],
    /// and the untyped-argument final-type update (so e.g. `[]byte("foo")`
    /// records the constant `"foo"` as `string`, not `[]byte`).
    ///
    /// DEFERRED: the `allString` check for the integer→string final-type case
    /// looks only at the target's underlying type (type-parameter targets are
    /// approximated).
    pub fn conversion(&mut self, x: &mut Operand, t: TypeId) {
        let const_arg = x.mode == OperandMode::Constant;
        let x_typ = x.typ.unwrap_or_else(|| self.invalid_type());
        let t_const = is_const_type(&self.types, t);

        let mut ok = false;
        let mut cause = String::new();

        if const_arg && t_const {
            // constant conversion
            ok = self.const_convertible_to(x, t);
            // An integer-constant → integer-type conversion can only fail on
            // overflow; give a concise error. (go.dev/issue/63563)
            if !ok && is_integer(&self.types, x_typ) && is_integer(&self.types, t) {
                let vs = x.val.as_ref().map(|v| v.to_string()).unwrap_or_default();
                let ts = self.type_str(t);
                self.error(
                    x.pos() as u32,
                    Code::InvalidConversion,
                    format!("constant {} overflows {}", vs, ts),
                );
                x.mode = OperandMode::Invalid;
                return;
            }
        } else if const_arg && is_type_param(&self.types, t) {
            // x is convertible to T if it is convertible to each specific type
            // in the type set of T. If T's type set is empty, or if it doesn't
            // have specific types, constant x cannot be converted.
            let mut terms: Vec<Option<TypeId>> = Vec::new();
            crate::under::under_is(&mut self.types, &self.objects, &self.packages, t, |u| {
                terms.push(u);
                true
            });
            ok = true;
            for u in terms {
                // u is None if there are no specific type terms
                let Some(u) = u else {
                    cause = format!("{} does not contain specific types", self.type_str(t));
                    ok = false;
                    break;
                };
                if is_string(&self.types, x_typ)
                    && crate::conversions::is_bytes_or_runes(&self.types, u)
                {
                    continue;
                }
                let mut probe = x.clone(); // `constConvertibleTo(u, nil)`: x.val is not updated
                if !self.const_convertible_to(&mut probe, u) {
                    cause = if is_integer(&self.types, x_typ) && is_integer(&self.types, u) {
                        // see comment above on constant conversion
                        let vs = x.val.as_ref().map(|v| v.go_string()).unwrap_or_default();
                        format!("constant {} overflows {} (in {})", vs, self.type_str(u), self.type_str(t))
                    } else {
                        format!(
                            "cannot convert {} to type {} (in {})",
                            self.operand_string_of(x),
                            self.type_str(u),
                            self.type_str(t)
                        )
                    };
                    ok = false;
                    break;
                }
            }
            x.mode = OperandMode::Value; // type parameters are not constants
        } else if self.convertible_to(x, t) {
            // non-constant conversion
            ok = true;
            x.mode = OperandMode::Value;
        } else {
            // Only a failed conversion needs Go's cause: build it on this
            // (rare) path rather than formatting types on every conversion.
            cause = self.convertible_to_with_cause(x, t).1;
        }

        if !ok {
            let (xs, ts) = (self.operand_string_of(x), self.type_str(t));
            let msg = if cause.is_empty() {
                format!("cannot convert {} to type {}", xs, ts)
            } else {
                format!("cannot convert {} to type {}: {}", xs, ts, cause)
            };
            self.error(x.pos() as u32, Code::InvalidConversion, msg);
            x.mode = OperandMode::Invalid;
            return;
        }

        // For untyped values the conversion provides the type (spec: "A
        // constant may be given a type explicitly by a conversion"). Update the
        // recorded type of the argument expression accordingly.
        if is_untyped(&self.types, x_typ) {
            let untyped_nil = self.basic(BasicKind::UntypedNil);
            let mut final_ = t;
            if x_typ == untyped_nil || x.is_nil() {
                // go/types (`!isTypes2 && x.isNil()`) keeps untyped nil: the
                // default type of untyped nil is untyped nil.
                final_ = untyped_nil;
            } else if is_non_type_param_interface(&self.types, t) || (const_arg && !t_const) {
                // default type (e.g. []byte("foo") records "foo" as string).
                final_ = default_type(&self.types, &self.typ, x_typ);
            } else if x.mode == OperandMode::Constant
                && is_integer(&self.types, x_typ)
                && self.all_string(t)
            {
                final_ = x_typ; // integer→string keeps the argument type
            }
            if let Some(e) = x.expr {
                self.update_expr_type(e, final_, true);
            }
        }

        x.typ = Some(t);
    }

    /// Reports whether the constant operand `x` is convertible to `t`'s (basic)
    /// underlying type, rounding `x.val` into that type in place. Equivalent to
    /// the inner `constConvertibleTo` closure of `Checker.conversion`.
    fn const_convertible_to(&mut self, x: &mut Operand, t: TypeId) -> bool {
        let tu = t.underlying(&self.types);
        if !matches!(self.types.get(tu), TypeData::Basic(_)) {
            return false;
        }
        if let Some(v) = &x.val {
            if let Some(rounded) = representable_const(&self.types, v, tu) {
                x.val = Some(rounded);
                return true;
            }
        }
        let x_typ = x.typ.unwrap_or_else(|| self.invalid_type());
        if is_integer(&self.types, x_typ) && is_string(&self.types, tu) {
            // integer → string: the value is a Unicode code point.
            const REPLACEMENT_CHAR: u32 = 0xFFFD;
            const MAX_RUNE: u64 = 0x0010_FFFF;
            let mut codepoint = REPLACEMENT_CHAR;
            if let Some(v) = &x.val {
                let (i, exact) = uint64_val(v);
                if exact && i <= MAX_RUNE {
                    codepoint = i as u32;
                }
            }
            let s = char::from_u32(codepoint).unwrap_or('\u{FFFD}').to_string();
            x.val = Some(make_string(s));
            return true;
        }
        false
    }

    /// Reports whether the target type's underlying type is a string type.
    /// Simplified `allString` (type-parameter targets are not walked).
    fn all_string(&self, t: TypeId) -> bool {
        is_string(&self.types, t.underlying(&self.types))
    }

    /// Check that operand `x` is assignable to type `target`, converting an
    /// untyped `x` to its target (or default) type along the way.
    ///
    /// Equivalent to `Checker.assignment`. `target == None` means the blank
    /// identifier `_`. `singleValue`, generic-function rejection, and `Info`
    /// recording are deferred.
    pub fn assignment(&mut self, x: &mut Operand, target: Option<TypeId>, context: &str) {
        self.assignment_in(x, target, &|| context.to_string());
    }

    /// [`Self::assignment`] with the context rendered on demand — for a call's
    /// `argument to f(…)`, which is only needed when an error is reported.
    pub(crate) fn assignment_in(
        &mut self,
        x: &mut Operand,
        target: Option<TypeId>,
        context: &dyn Fn() -> String,
    ) {
        // DEFERRED: singleValue(x).
        match x.mode {
            OperandMode::Invalid => return,
            OperandMode::NilValue
            | OperandMode::Constant
            | OperandMode::Variable
            | OperandMode::MapIndex
            | OperandMode::Value
            | OperandMode::CommaOk
            | OperandMode::CommaErr => {}
            _ => {
                let ts = target.map(|t| self.type_str(t)).unwrap_or_default();
                self.error(
                    x.pos() as u32,
                    guff_types_errors::Code::IncompatibleAssign,
                    format!("cannot assign to {} in {}", ts, context()),
                );
                x.mode = OperandMode::Invalid;
                return;
            }
        }

        // `check.nonGeneric(newTarget(T, context), x)` (Go 1.27): a generic
        // function assigned to a function type in any assignment context —
        // a composite-literal element, a map key, a send — has its type
        // arguments inferred from it.
        // Without a function-typed target (`var _ any = id`, `[]any{id}`)
        // a generic function value is rejected.
        // A generic target is no target: guff types `g := id` by giving `g`
        // `id`'s own (generic) type before this check, where go/types has
        // none yet. (`id` itself was already rejected by `expr` then.)
        let generic_target = target.is_some_and(|t| {
            matches!(self.types.get(t), TypeData::Signature(s)
                if s.type_params().is_some_and(|l| !l.is_empty()))
        });
        if let (Some(e), false) = (x.expr, generic_target) {
            let tg = self.new_target(target);
            self.non_generic(x, e, tg);
            if x.mode == OperandMode::Invalid {
                return;
            }
        }

        let xtyp = x.typ.unwrap_or_else(|| self.invalid_type());
        if is_untyped(&self.types, xtyp) {
            // Determine the conversion target.
            let conv_target = match target {
                None => Some(self.default_for(xtyp, x, context)),
                Some(t) if is_non_type_param_interface_t(self, t) => {
                    if xtyp == self.basic(BasicKind::UntypedNil) || x.is_nil() {
                        // Untyped nil → interface is a typed nil of the target
                        // interface (not default_for, which rejects nil).
                        Some(t)
                    } else {
                        Some(self.default_for(xtyp, x, context))
                    }
                }
                Some(t) => Some(t),
            };
            if x.mode == OperandMode::Invalid {
                return; // untyped nil without a target, already reported
            }
            let conv_target = match conv_target {
                Some(t) => t,
                None => {
                    x.mode = OperandMode::Invalid;
                    return;
                }
            };
            // Go inlines `implicitTypeAndValue` here (not `convertUntyped`), so
            // a failure reads as an assignment error naming the context, with
            // the representation problem as a suffix.
            let (new_type, val, code) = self.implicit_type_and_value(x, conv_target);
            if let Some(code) = code {
                let mut msg = format!(
                    "cannot use {} as {} value in {}",
                    self.operand_string_of(x),
                    self.type_str(conv_target),
                    context()
                );
                let code = match code {
                    Code::TruncatedFloat => {
                        msg.push_str(" (truncated)");
                        code
                    }
                    Code::NumericOverflow => {
                        msg.push_str(" (overflows)");
                        code
                    }
                    _ => Code::IncompatibleAssign,
                };
                self.error(x.pos() as u32, code, msg);
                x.mode = OperandMode::Invalid;
                return;
            }
            self.apply_implicit_type_and_value(x, new_type, val);
        }

        // x.typ is now typed. If target is the blank identifier, we're done.
        let target = match target {
            Some(t) => t,
            None => return,
        };

        let (res, cause) = self.assignable_to_with_cause(x, target);
        if !res.ok {
            let (xs, ts) = (self.operand_string_of(x), self.type_str(target));
            let code = res
                .code
                .unwrap_or(guff_types_errors::Code::IncompatibleAssign);
            let msg = if cause.is_empty() {
                format!("cannot use {} as {} value in {}", xs, ts, context())
            } else {
                format!("cannot use {} as {} value in {}: {}", xs, ts, context(), cause)
            };
            self.error(x.pos() as u32, code, msg);
            x.mode = OperandMode::Invalid;
        }
    }

    /// The default type for an untyped operand being assigned without a target
    /// (or to an interface). Reports `UntypedNilUse` for untyped nil.
    fn default_for(&mut self, xtyp: TypeId, x: &mut Operand, context: &dyn Fn() -> String) -> TypeId {
        if xtyp == self.basic(BasicKind::UntypedNil) || x.is_nil() {
            self.error(
                x.pos() as u32,
                guff_types_errors::Code::UntypedNilUse,
                format!("use of untyped nil in {}", context()),
            );
            // go/types: `x.invalidate(); return`.
            x.mode = OperandMode::Invalid;
            return self.invalid_type();
        }
        default_type(&self.types, &self.typ, xtyp)
    }

    /// Initialize a package-level (or local) constant from operand `x`.
    ///
    /// Equivalent to `Checker.initConst`.
    pub fn init_const(&mut self, lhs: ObjectId, x: &mut Operand) {
        let lhs_typ = lhs.typ(&self.objects);
        let xtyp = x.typ.unwrap_or_else(|| self.invalid_type());
        // The lhs always exists with a Typ[Invalid] placeholder (resolver), so
        // treat "invalid placeholder" as "no type yet".
        let lhs_has_type = lhs_typ.map(|t| is_valid(&self.types, t)).unwrap_or(false);

        if x.mode == OperandMode::Invalid || !is_valid(&self.types, xtyp) {
            self.set_const_typ(lhs, self.invalid_type());
            return;
        }
        if x.mode != OperandMode::Constant {
            let xs = self.operand_string_of(x);
            self.error(
                x.pos() as u32,
                guff_types_errors::Code::InvalidConstInit,
                format!("{} is not constant", xs),
            );
            self.set_const_typ(lhs, self.invalid_type());
            return;
        }

        // If the lhs has no explicit type yet, adopt x's type.
        let target = if lhs_has_type {
            lhs_typ.unwrap()
        } else {
            self.set_const_typ(lhs, xtyp);
            xtyp
        };

        self.assignment(x, Some(target), "constant declaration");
        if x.mode == OperandMode::Invalid {
            return;
        }
        if let Some(v) = x.val.clone() {
            if let ObjectData::Const(c) = self.objects.get_mut(lhs) {
                c.set_val(v);
            }
        }
    }

    /// The `!isValid(lhs.typ)` of `Checker.initVar`, for a variable with a
    /// declared type. An undeclared one has the invalid type here where go/types
    /// has nil, so [`Self::init_var`] cannot tell the two apart.
    pub(crate) fn invalidate_for(&self, lhs: ObjectId, declared: bool, x: &mut Operand) {
        if declared && lhs.typ(&self.objects).is_some_and(|t| !is_valid(&self.types, t)) {
            x.mode = OperandMode::Invalid;
        }
    }

    /// Initialize a variable from operand `x`.
    ///
    /// Equivalent to `Checker.initVar`.
    pub fn init_var(&mut self, lhs: ObjectId, x: &mut Operand, context: &str) {
        let lhs_typ = lhs.typ(&self.objects);
        let xtyp = x.typ.unwrap_or_else(|| self.invalid_type());
        let lhs_has_type = lhs_typ.map(|t| is_valid(&self.types, t)).unwrap_or(false);

        // Match Go: only assign Typ[Invalid] when lhs has no type yet (nil in
        // go/types). If varDecl already set an explicit type (e.g. time.UTC's
        // `*Location`), keep it — a forward-ref init like `&utcLoc` must not
        // clobber the declared type (go/types assignments.go initVar).
        if x.mode == OperandMode::Invalid || !is_valid(&self.types, xtyp) {
            if !lhs_has_type {
                self.set_var_typ(lhs, self.invalid_type());
            }
            x.mode = OperandMode::Invalid;
            return;
        }

        let target = if lhs_has_type {
            lhs_typ.unwrap()
        } else {
            // Adopt x's type, converting untyped to its default.
            let mut t = xtyp;
            if is_untyped(&self.types, t) {
                if t == self.basic(BasicKind::UntypedNil) {
                    self.error(
                        x.pos() as u32,
                        guff_types_errors::Code::UntypedNilUse,
                        format!("use of untyped nil in {}", context),
                    );
                    self.set_var_typ(lhs, self.invalid_type());
                    x.mode = OperandMode::Invalid;
                    return;
                }
                t = default_type(&self.types, &self.typ, t);
            }
            self.set_var_typ(lhs, t);
            t
        };

        self.assignment(x, Some(target), context);
    }

    /// The variable `name` denotes and whether it is currently used, when it
    /// is a variable of the checked package — the part of `lhsVar` and of
    /// `use1`'s lhs arm that keeps an assignment from counting as a 'use'.
    /// Variables of other packages are ignored, as go/types does (to avoid
    /// races on dot-imported variables). Pair with
    /// [`Self::restore_lhs_var_used`] around the lhs evaluation.
    fn save_lhs_var_used(&self, name: &str) -> Option<(ObjectId, bool)> {
        let obj = self.lookup(name)?;
        if matches!(self.objects.get(obj), ObjectData::Var(_))
            && obj.pkg(&self.objects) == Some(self.pkg)
        {
            Some((obj, self.used_vars.contains(&obj)))
        } else {
            None
        }
    }

    /// Restore what [`Self::save_lhs_var_used`] saved (`usedVars[v] = v_used`).
    fn restore_lhs_var_used(&mut self, saved: Option<(ObjectId, bool)>) {
        if let Some((obj, false)) = saved {
            self.used_vars.remove(&obj);
        }
    }

    /// Determine the type of an assignment's left-hand side and check that it
    /// is assignable to. Returns `None` for the blank identifier `_`,
    /// `Some(Typ[Invalid])` on error, and `Some(t)` for a valid target.
    ///
    /// Equivalent to `Checker.lhsVar`.
    fn lhs_var(&mut self, lhs: &Expr) -> Option<TypeId> {
        // The blank identifier is not evaluated.
        let ident = match unparen(lhs) {
            Expr::Ident(id) => Some(id),
            _ => None,
        };
        if let Some(id) = ident {
            if id.name == "_" {
                return None;
            }
        }

        // If the lhs is an identifier denoting a variable v, this reference is
        // not a 'use' of v: remember whether v was used and restore that after
        // evaluating the lhs.
        let saved = ident.and_then(|id| self.save_lhs_var_used(&id.name));

        let mut x = Operand::invalid();
        self.expr(&mut x, lhs);

        self.restore_lhs_var_used(saved);

        let xtyp = x.typ.unwrap_or_else(|| self.invalid_type());
        if x.mode == OperandMode::Invalid || !is_valid(&self.types, xtyp) {
            return Some(self.invalid_type());
        }

        // spec: "Each left-hand side operand must be addressable, a map index
        // expression, or the blank identifier."
        match x.mode {
            OperandMode::Variable | OperandMode::MapIndex => Some(xtyp),
            _ => {
                // Upstream prints `x.expr`, not the operand.
                let xs = x.expr.map(crate::exprstring::expr_string).unwrap_or_default();
                self.error(
                    x.pos() as u32,
                    Code::UnassignableOperand,
                    format!(
                        "cannot assign to {} (neither addressable nor a map index expression)",
                        xs
                    ),
                );
                Some(self.invalid_type())
            }
        }
    }

    /// Check the assignment `lhs = rhs` (when `x` is `None`), or `lhs = x` (when
    /// `x` is the already-evaluated rhs operand; `rhs` is then ignored).
    ///
    /// Equivalent to `Checker.assignVar`. Go updates the caller's operand in
    /// place; here the type it ends up with is returned instead (`None` when
    /// the operand is invalid afterwards), which is what `assignVars` reads
    /// back for `recordCommaOkTypes`.
    pub fn assign_var(
        &mut self,
        lhs: &Expr,
        rhs: Option<&Expr>,
        x: Option<Operand>,
        context: &str,
    ) -> Option<TypeId> {
        let t = self.lhs_var(lhs); // None = blank `_`
        if let Some(tid) = t {
            if !is_valid(&self.types, tid) {
                // lhs is invalid; still evaluate rhs for its errors.
                if x.is_none() {
                    if let Some(r) = rhs {
                        // go/types: `check.use(rhs)`.
                        self.use_n(std::slice::from_ref(r), false);
                    }
                }
                return None;
            }
        }

        let mut xop = match x {
            Some(x) => x,
            None => {
                let mut xx = Operand::invalid();
                if let Some(r) = rhs {
                    // The left-hand side is the assignment *target*: a generic
                    // function on the right learns its type arguments from it.
                    let target = self.new_target(t);
                    self.expr_with_target(&mut xx, r, target);
                }
                xx
            }
        };

        let ctx = if t.is_none() && context == "assignment" {
            "assignment to _ identifier"
        } else {
            context
        };
        self.assignment(&mut xop, t, ctx);
        if xop.mode == OperandMode::Invalid {
            None
        } else {
            xop.typ
        }
    }

    /// Type-check assignments of `rhs` expressions to `lhs` expressions.
    ///
    /// Equivalent to `Checker.assignVars`.
    pub fn assign_vars(&mut self, lhs: &[Expr], rhs: &[Expr]) {
        let (l, r) = (lhs.len(), rhs.len());
        let context = if l > 1 {
            "multiple assignment"
        } else {
            "assignment"
        };

        // A single call on the right is *never* handled as an n:n mapping,
        // even when `l == r == 1`: the call may yield a tuple, and routing it
        // through `eval_multi` is what turns `x = f()` (with `f` returning two
        // values) into "assignment mismatch: 1 variable but f returns 2
        // values" instead of silently type-checking. Go's `isCall`.
        let is_call = r == 1 && matches!(unparen(&rhs[0]), Expr::CallExpr(_));

        // n:1 — a single, possibly multi-valued, right-hand side
        // (e.g. `a, b = f()`).
        if r == 1 && (l != 1 || is_call) {
            let (mut values, comma_ok) = self.eval_multi(&rhs[0], l == 2);
            if values.len() == l {
                let mut typs: [Option<TypeId>; 2] = [None, None];
                for (i, x) in values.iter_mut().enumerate() {
                    let t = self.assign_var(&lhs[i], None, Some(std::mem::take(x)), context);
                    if i < 2 {
                        typs[i] = t;
                    }
                }
                // Only record the comma-ok 2-tuple if both assignments
                // succeeded (go.dev/issue/59371), with the types the values
                // were converted to (the ok value starts out untyped).
                if comma_ok {
                    if let [Some(t0), Some(t1)] = typs {
                        self.record_comma_ok_types(&rhs[0], t0, t1);
                    }
                }
                return;
            }
            // Only report a mismatch if the rhs itself was fine — otherwise
            // the count is a consequence of an error already reported.
            if values[0].mode != OperandMode::Invalid {
                self.assign_error(rhs, l, values.len());
            }
            self.use_n(lhs, true);
            return;
        }

        if l == r {
            for i in 0..l {
                self.assign_var(&lhs[i], Some(&rhs[i]), None, context);
            }
            return;
        }

        // l != r and r != 1: a genuine count mismatch. Only report it if
        // neither side had an error of its own.
        let ok_lhs = self.use_n(lhs, true);
        let ok_rhs = self.use_n(rhs, false);
        if ok_lhs && ok_rhs {
            self.assign_error(rhs, l, r);
        }
    }

    /// Evaluate `args` for their side effects — errors, and marking
    /// identifiers used — discarding the values. `lhs` marks them as
    /// assignment left-hand sides: a variable named directly there is not
    /// marked used. Reports whether all were valid.
    ///
    /// Equivalent to `Checker.useN` / `Checker.use` / `Checker.useLHS`. The
    /// blank identifier is skipped either way, as Go does.
    pub(crate) fn use_n(&mut self, args: &[Expr], lhs: bool) -> bool {
        let mut ok = true;
        for e in args {
            if !self.use_1(e, lhs) {
                ok = false;
            }
        }
        ok
    }

    /// Equivalent to `Checker.use1`.
    ///
    /// Go's identifier arm calls `exprOrType`, which is `rawExpr` plus two
    /// filters; guff's `expr_or_type` instead *probes* the name as a type and
    /// reports "x is not a type" when it is a value, so `raw_expr` is used
    /// directly here — the operand is discarded either way, and only the
    /// diagnostics differ.
    fn use_1(&mut self, e: &Expr, lhs: bool) -> bool {
        let mut x = Operand::invalid();
        x.mode = OperandMode::Value; // anything but invalid
        match unparen(e) {
            // Evaluating blank is not an error.
            Expr::Ident(id) if id.name == "_" => {}
            Expr::Ident(id) => {
                // An identifier denoting a variable on the lhs is not a 'use'.
                let saved = if lhs { self.save_lhs_var_used(&id.name) } else { None };
                // go/types evaluates the unparenthesized identifier
                // (`exprOrType(n, true)`): `(id)` is no generic-function
                // error here.
                self.raw_expr(&mut x, unparen(e), None, None, true);
                self.restore_lhs_var_used(saved);
            }
            _ => {
                self.raw_expr(&mut x, e, None, None, true);
            }
        }
        x.mode != OperandMode::Invalid
    }

    /// Type-check assignments of initialization expressions `rhs` to the
    /// (already-created) variables `lhs`. If `is_return`, this is the implicit
    /// assignment of result expressions to result parameters.
    ///
    /// Equivalent to `Checker.initVars`.
    ///
    /// `return_stmt` is the position of the `return` keyword when this is a
    /// return statement (Go's `returnStmt` argument): a count mismatch with no
    /// result expressions is reported there.
    ///
    /// `declared` says that the variables were given a type, which go/types sees
    /// from `lhs.typ != nil`: an invalid one is an error reported before, and
    /// nothing is assigned to it. Results are always declared.
    pub fn init_vars(
        &mut self,
        lhs: &[ObjectId],
        rhs: &[Expr],
        return_stmt: Option<u32>,
        declared: bool,
    ) {
        let is_return = return_stmt.is_some();
        let declared = declared || is_return;
        let (l, r) = (lhs.len(), rhs.len());
        let context = if is_return {
            "return statement"
        } else if l > 1 {
            "multiple assignment"
        } else {
            "assignment"
        };

        // See `assign_vars`: a single call is never an n:n mapping, so that
        // `x := f()` with a two-valued `f` is a mismatch and not a silent pass.
        let is_call = r == 1 && matches!(unparen(&rhs[0]), Expr::CallExpr(_));

        // n:1 — a single, possibly multi-valued, right-hand side (e.g. a call
        // returning a tuple: `a, b := f()`).
        if r == 1 && (l != 1 || is_call) {
            let (mut values, comma_ok) = self.eval_multi(&rhs[0], l == 2 && !is_return);
            if values.len() == l {
                for (i, x) in values.iter_mut().enumerate() {
                    self.invalidate_for(lhs[i], declared, x);
                    self.init_var(lhs[i], x, context);
                }
                // Only record the comma-ok 2-tuple if both initializations
                // succeeded (go.dev/issue/59371).
                if comma_ok
                    && values[0].mode != OperandMode::Invalid
                    && values[1].mode != OperandMode::Invalid
                {
                    let t0 = values[0].typ.unwrap_or_else(|| self.invalid_type());
                    let t1 = values[1].typ.unwrap_or_else(|| self.invalid_type());
                    self.record_comma_ok_types(&rhs[0], t0, t1);
                }
                return;
            }
            let got = values.len();
            // Only report a mismatch if the rhs itself was fine.
            if values[0].mode != OperandMode::Invalid {
                if let Some(at) = return_stmt {
                    let have: Vec<(u32, Option<TypeId>)> =
                        values.iter().map(|x| (x.pos() as u32, x.typ)).collect();
                    self.return_error(at, lhs, &have);
                } else {
                    self.assign_error(rhs, l, got);
                }
            }
            // Vars keep their `Typ[Invalid]` placeholder.
            return;
        }

        if l == r {
            for i in 0..l {
                let mut x = Operand::invalid();
                // `var f func(*Dep) bool = objMatches`, and the same for a
                // `return` of a generic function value: the declared type is
                // the target the type arguments come from.
                let target = self.new_target(lhs[i].typ(&self.objects));
                self.expr_with_target(&mut x, &rhs[i], target);
                self.invalidate_for(lhs[i], declared, &mut x);
                self.init_var(lhs[i], &mut x, context);
            }
            return;
        }

        // l != r and r != 1: a genuine count mismatch. Only report it if the
        // rhs had no error of its own.
        if self.use_n(rhs, false) {
            if let Some(at) = return_stmt {
                // Go's `check.exprList(orig_rhs)`: the values are evaluated
                // again, as single values, for the have/want lines — so a
                // multi-valued call among them reports "multiple-value ... in
                // single-value context" and keeps its tuple type.
                let have = self.expr_list_types(rhs);
                self.return_error(at, lhs, &have);
            } else {
                self.assign_error(rhs, l, r);
            }
        }
    }

    /// Evaluate a single expression that may yield multiple values, returning
    /// one operand per value. A call (or other expression) whose type is a
    /// tuple is unpacked into one `Value` operand per tuple element; any other
    /// expression yields a single operand.
    ///
    /// Equivalent to `Checker.multiExpr`: returns the per-value operands plus a
    /// `comma_ok` flag. When `allow_comma_ok`, a comma-ok-able operand (a map
    /// index, type assertion, or channel receive) is expanded to `(x, ok
    /// value)` — `x` itself and an untyped bool — and the flag is `true`; a
    /// tuple-valued expression (e.g. a multi-return call) is unpacked with the
    /// flag `false`. Values other than `x` itself are [`Dummy`] operands.
    fn eval_multi<'e>(&mut self, e: &'e Expr, allow_comma_ok: bool) -> (Vec<Operand<'e>>, bool) {
        let mut x = Operand::invalid();
        // `raw_expr`, not `expr`: this is the one context that *may* yield a
        // tuple, so `single_value` must not run (Go's `multiExpr` calls
        // `rawExpr` for the same reason).
        self.raw_expr(&mut x, e, None, None, false);
        self.exclude(
            &mut x,
            crate::expr::EXCLUDE_NOVALUE | crate::expr::EXCLUDE_BUILTIN | crate::expr::EXCLUDE_TYPEXPR,
        );
        if x.mode == OperandMode::Invalid {
            return (vec![x], false);
        }
        let pos = crate::util::start_pos(e).0;
        if let Some(t) = x.typ {
            if matches!(self.types.get(t), TypeData::Tuple(_)) {
                // One dummy operand per result, named `nth(i+1, "function
                // result")` for error messages.
                let n = crate::tuple::tuple_len(&self.types, Some(t));
                let mut out = Vec::with_capacity(n);
                for i in 0..n {
                    let v = crate::tuple::tuple_at(&self.types, t, i);
                    let mut op = Operand::invalid();
                    op.mode = OperandMode::Value;
                    op.typ = v.typ(&self.objects);
                    op.dummy = Some(Dummy {
                        what: DummyWhat::FunctionResult(i as u32 + 1),
                        pos,
                    });
                    out.push(op);
                }
                return (out, false);
            }
        }
        // Comma-ok form: `v, ok := m[k]` / `v, ok := x.(T)` / `v, ok := <-ch`.
        // The first value is the operand itself (its mode still reads `map
        // index expression` / `comma, ok expression`); the second is an
        // untyped bool (an `error` for comma-err), named by a dummy.
        if allow_comma_ok
            && matches!(
                x.mode,
                OperandMode::MapIndex | OperandMode::CommaOk | OperandMode::CommaErr
            )
        {
            let (what, typ) = if x.mode == OperandMode::CommaErr {
                (DummyWhat::ErrValue, self.universe_error)
            } else {
                (DummyWhat::OkValue, self.basic(BasicKind::UntypedBool))
            };
            let mut ok = Operand::invalid();
            ok.mode = OperandMode::Value;
            ok.typ = Some(typ);
            ok.dummy = Some(Dummy { what, pos });
            return (vec![x, ok], true);
        }
        (vec![x], false)
    }

    /// Type-check a short variable declaration `lhs := rhs`.
    ///
    /// Equivalent to `Checker.shortVarDecl`; `tok_pos` is the position of
    /// the `:=` token (go/types' `inNode(s, s.TokPos)`).
    pub fn short_var_decl(&mut self, tok_pos: u32, lhs: &[Expr], rhs: &[Expr]) {
        let top = self.delayed.len();
        let scope = match self.env.scope {
            Some(s) => s,
            None => return,
        };

        let mut seen: HashSet<String> = HashSet::default();
        let mut lhs_vars: Vec<ObjectId> = Vec::with_capacity(lhs.len());
        let mut new_vars: Vec<ObjectId> = Vec::new();
        let mut has_err = false;

        for l in lhs {
            let ident = match l {
                Expr::Ident(id) => Some(id),
                _ => None,
            };
            let id = match ident {
                Some(id) => id,
                None => {
                    self.use_n(std::slice::from_ref(l), true);
                    self.error(
                        crate::util::start_pos(l).0 as u32,
                        Code::BadDecl,
                        format!(
                            "non-name {} on left side of :=",
                            crate::exprstring::expr_string(l)
                        ),
                    );
                    has_err = true;
                    let invalid = self.invalid_type();
                    lhs_vars.push(new_var(&mut self.objects, "_", invalid));
                    continue;
                }
            };

            let name = id.name.clone();
            if name != "_" {
                if seen.contains(&name) {
                    self.error(
                        l.pos().0 as u32,
                        Code::RepeatedDecl,
                        format!("{} repeated on left side of :=", name),
                    );
                    has_err = true;
                    let invalid = self.invalid_type();
                    lhs_vars.push(new_var(&mut self.objects, "_", invalid));
                    continue;
                }
                seen.insert(name.clone());
            }

            // Redeclaration: the variable's scope starts after the declaration,
            // so use a same-scope lookup and declare (insert) later.
            if let Some(alt) = scope_lookup(&self.scopes, scope, &name) {
                self.record_use(id, alt);
                if matches!(self.objects.get(alt), ObjectData::Var(_)) {
                    lhs_vars.push(alt);
                } else {
                    self.error(
                        l.pos().0 as u32,
                        Code::UnassignableOperand,
                        format!("cannot assign to {}", name),
                    );
                    has_err = true;
                    let invalid = self.invalid_type();
                    lhs_vars.push(new_var(&mut self.objects, "_", invalid));
                }
                continue;
            }

            // Declare a new variable.
            let invalid = self.invalid_type();
            let obj = new_var(&mut self.objects, name.clone(), invalid);
            obj.set_pkg(&mut self.objects, self.pkg);
            obj.set_pos(&mut self.objects, id.pos().0 as u32);
            if let ObjectData::Var(v) = self.objects.get_mut(obj) {
                v.set_kind(VarKind::Local);
            }
            lhs_vars.push(obj);
            if name != "_" {
                new_vars.push(obj);
            }
            // Record the definition eagerly (Go's shortVarDecl records the def
            // here, then declares with a nil id below). Recorded for `_` too,
            // matching Go's `recordDef`.
            self.record_def(id, Some(obj));
        }

        self.init_vars(&lhs_vars, rhs, None, false);

        // Process function literals in rhs expressions before scope changes.
        self.process_delayed(top);

        if new_vars.is_empty() && !has_err {
            self.error(tok_pos, Code::NoNewVar, "no new variables on left side of :=");
            return;
        }

        // spec: the scope of a short-var-declared identifier begins at the end
        // of the ShortVarDecl.
        let scope_pos = rhs.last().map(|e| e.end().0 as u32).unwrap_or(0);
        for obj in new_vars {
            self.declare(scope, obj, scope_pos);
        }
    }

    /// Report an assignment-count mismatch (`l` variables but `r` values).
    ///
    /// Equivalent to `Checker.assignError`, including the single-call form
    /// (`... but f returns 2 values`), which is the message `go build` prints
    /// for `_ = f()` when `f` is multi-valued.
    fn assign_error(&mut self, rhs: &[Expr], l: usize, r: usize) {
        let pos = rhs.first().map(|e| crate::util::start_pos(e).0 as u32).unwrap_or(0);
        let vars = measure(l, "variable");
        let vals = measure(r, "value");
        if rhs.len() == 1 {
            if let Expr::CallExpr(call) = unparen(&rhs[0]) {
                let fun = crate::exprstring::expr_string(&call.fun);
                self.error(
                    pos,
                    Code::WrongAssignCount,
                    format!("assignment mismatch: {} but {} returns {}", vars, fun, vals),
                );
                return;
            }
        }
        self.error(
            pos,
            Code::WrongAssignCount,
            format!("assignment mismatch: {} but {}", vars, vals),
        );
    }

    /// The `(position, type)` of each value of Go's `check.exprList(rhs)`:
    /// a single expression goes through `multiExpr` (a tuple is spread, one
    /// entry per result at the call), several through `expr` one by one.
    fn expr_list_types(&mut self, rhs: &[Expr]) -> Vec<(u32, Option<TypeId>)> {
        if rhs.len() == 1 {
            let (values, _) = self.eval_multi(&rhs[0], false);
            return values.iter().map(|x| (x.pos() as u32, x.typ)).collect();
        }
        rhs.iter()
            .map(|e| {
                let mut x = Operand::invalid();
                // `expr` excludes novalue|builtin|typexpr — `g() (no value)
                // used as value`, `int (type) is not an expression` — and,
                // like go/types' `invalidate`, keeps the type, which the
                // have list prints (`(func(), …)`).
                self.expr(&mut x, e);
                (crate::util::start_pos(e).0 as u32, x.typ)
            })
            .collect()
    }

    /// Report a return-value-count mismatch: the results `lhs` against the
    /// values `rhs` (`(position, type)` each). `at` is the `return` keyword.
    ///
    /// Equivalent to `Checker.returnError`: reported at the first extra
    /// value (too many), the last value (not enough, when there is one) or
    /// the `return`, with `have`/`want` lines from `typesSummary`.
    fn return_error(&mut self, at: u32, lhs: &[ObjectId], rhs: &[(u32, Option<TypeId>)]) {
        let (l, r) = (lhs.len(), rhs.len());
        let mut at = at;
        let qualifier = if r > l {
            at = rhs[l].0; // report at first extra value
            "too many"
        } else {
            if r > 0 {
                at = rhs[r - 1].0; // report at last value
            }
            "not enough"
        };
        let have: Vec<Option<TypeId>> = rhs.iter().map(|&(_, t)| t).collect();
        let want: Vec<Option<TypeId>> = lhs.iter().map(|&v| v.typ(&self.objects)).collect();
        let have = self.types_summary(&have, false, false);
        let want = self.types_summary(&want, false, false);
        // go/types: three `err.addf` sub-errors (`have`/`want` lines).
        self.error_with_lines(
            at,
            Code::WrongResultCount,
            format!("{} return values", qualifier),
            &[format!("have {}", have), format!("want {}", want)],
        );
    }

    fn set_const_typ(&mut self, obj: ObjectId, typ: TypeId) {
        if let ObjectData::Const(c) = self.objects.get_mut(obj) {
            c.set_typ(typ);
        }
    }

    pub(crate) fn set_var_typ(&mut self, obj: ObjectId, typ: TypeId) {
        if let ObjectData::Var(v) = self.objects.get_mut(obj) {
            v.set_typ(typ);
        }
    }
}

/// `"1 variable"` / `"2 variables"`.
///
/// Equivalent to `measure`.
fn measure(x: usize, unit: &str) -> String {
    if x == 1 {
        format!("{} {}", x, unit)
    } else {
        format!("{} {}s", x, unit)
    }
}

/// Helper: is `t` a non-type-parameter interface? (Kept free to avoid borrow
/// gymnastics inside the `assignment` match.)
fn is_non_type_param_interface_t(check: &Checker, t: TypeId) -> bool {
    crate::predicates::is_non_type_param_interface(&check.types, t)
}
