//! Untyped-constant representability, ported from `const.go`
//! (`representableConst`, `representable`, `representation`,
//! `invalidConversion`) plus the float-rounding helpers.
//!
//! This is the chunk-20b recovery of the `representable` closure that
//! `assignments.rs` (chunk 16) accepts. [`representable_const`] is the pure
//! decision-and-rounding routine; [`Checker::representable`] is the in-place
//! operand driver that rounds the value or reports an error.
//!
//! ## Sizes assumption (chunk-20b)
//!
//! Go consults `conf.sizeof` for the width of `int`/`uint`/`uintptr`. We have
//! no `Sizes` yet (deferred, D14), so those are treated as **64-bit**
//! (matching `SizesFor("gc", "amd64")`, Go's default). When `sizes.go` lands
//! (chunk 36) this should consult the configured sizes.
//!
//! ## Deferrals (chunk-20b)
//!
//! - `updateExprType`/`updateExprVal` (rewriting the recorded type/value of
//!   sub-expressions) are not called — they need `Info` recording, deferred to
//!   chunk-25d / chunk-37.

use guff::token::Token;
use guff_constant::{
    binary_op, float32_val, float64_val, imag, make_float64, make_imag, real, string_len,
    to_complex, to_float, to_int, Kind, Value,
};
use guff_types_errors::Code;

use crate::arena::{TypeArena, TypeData, TypeId};
use crate::basic::BasicKind;
use crate::check::Checker;
use crate::operand::{Operand, OperandMode};
use crate::predicates::{
    default_type, has_nil, is_boolean, is_integer, is_interface, is_numeric, is_string, is_type_param, is_typed,
    is_untyped, is_valid, max_type,
};

/// Round `x` (a float-kind constant) to the nearest `float32`, returning the
/// rounded value as a `Float` constant, or `None` if it overflows to infinity.
///
/// Equivalent to `roundFloat32`.
fn round_float32(x: &Value) -> Option<Value> {
    let (f32v, _) = float32_val(x);
    let f = f32v as f64;
    if f.is_infinite() {
        None
    } else {
        Some(make_float64(f))
    }
}

/// Round `x` (a float-kind constant) to the nearest `float64`.
///
/// Equivalent to `roundFloat64`.
fn round_float64(x: &Value) -> Option<Value> {
    let (f, _) = float64_val(x);
    if f.is_infinite() {
        None
    } else {
        Some(make_float64(f))
    }
}

/// Reports whether constant `x` can be represented as a value of basic type
/// `typ`, returning the *rounded* value to use on success (and `None` on
/// failure).
///
/// For integer targets the result is `x` converted to an integer; for float
/// and complex targets it is the rounded value; for `string`/`bool`/untyped
/// targets it is `x` unchanged. This bundles Go's `representableConst`
/// boolean result with its `*rounded` out-parameter.
///
/// `typ` must be (or have an underlying) `Basic`.
///
/// Equivalent to `representableConst(x, check, typ, &rounded)`.
pub fn representable_const(arena: &TypeArena, x: &Value, typ: TypeId) -> Option<Value> {
    if x.kind() == Kind::Unknown {
        return Some(x.clone()); // avoid follow-up errors
    }

    let kind = match arena.get(typ.underlying(arena)) {
        TypeData::Basic(b) => b.kind(),
        _ => return None,
    };

    // The numeric branches feed `x` through `to_int`/`to_float`/`to_complex`,
    // which require a numeric `x`. Go's `constant.ToInt` etc. return Unknown
    // for non-numeric values (so the branch yields false); our conversions
    // panic on string/bool, so guard here: a non-numeric constant can only
    // represent a string/bool target.
    let x_numeric = matches!(x.kind(), Kind::Int | Kind::Float | Kind::Complex);

    if x_numeric && is_integer(arena, typ) {
        let xi = to_int(x.clone());
        if xi.kind() != Kind::Int {
            return None;
        }
        let ok = representable_int(&xi, kind);
        return if ok { Some(xi) } else { None };
    }

    if x_numeric && is_float_basic(kind) {
        let xf = to_float(x.clone());
        if xf.kind() != Kind::Float {
            return None;
        }
        return match kind {
            BasicKind::Float32 => round_float32(&xf),
            BasicKind::Float64 => round_float64(&xf),
            BasicKind::UntypedFloat => Some(x.clone()),
            _ => None,
        };
    }

    if x_numeric && is_complex_basic(kind) {
        let xc = to_complex(x.clone());
        if xc.kind() != Kind::Complex {
            return None;
        }
        return match kind {
            BasicKind::Complex64 => round_complex(&xc, true),
            BasicKind::Complex128 => round_complex(&xc, false),
            BasicKind::UntypedComplex => Some(x.clone()),
            _ => None,
        };
    }

    // string / bool targets.
    match kind {
        BasicKind::String | BasicKind::UntypedString => {
            (x.kind() == Kind::String).then(|| x.clone())
        }
        BasicKind::Bool | BasicKind::UntypedBool => (x.kind() == Kind::Bool).then(|| x.clone()),
        _ => None,
    }
}

/// Rounds a complex constant to `complex64` (`f32` parts) or `complex128`
/// (`f64` parts), reassembling `re + im*i`. `None` if either part overflows.
fn round_complex(xc: &Value, f32_parts: bool) -> Option<Value> {
    let re = real(xc.clone());
    let im = imag(xc.clone());
    let (rr, ri) = if f32_parts {
        (round_float32(&re), round_float32(&im))
    } else {
        (round_float64(&re), round_float64(&im))
    };
    match (rr, ri) {
        (Some(rr), Some(ri)) => Some(binary_op(rr, Token::ADD, make_imag(ri))),
        _ => None,
    }
}

fn is_float_basic(k: BasicKind) -> bool {
    matches!(
        k,
        BasicKind::Float32 | BasicKind::Float64 | BasicKind::UntypedFloat
    )
}

fn is_complex_basic(k: BasicKind) -> bool {
    matches!(
        k,
        BasicKind::Complex64 | BasicKind::Complex128 | BasicKind::UntypedComplex
    )
}

/// The integer-range portion of `representableConst`. `xi` is the value after
/// `to_int`; `kind` is the target basic kind. Sizes for `int`/`uint`/`uintptr`
/// are 64-bit (see module docs).
fn representable_int(xi: &Value, kind: BasicKind) -> bool {
    use guff_constant::{bit_len, int64_val, sign};

    if let (x, true) = int64_val(xi) {
        // x fits in i64.
        match kind {
            // int/int64/untyped int: 64-bit signed → any i64 fits.
            BasicKind::Int | BasicKind::Int64 | BasicKind::UntypedInt | BasicKind::UntypedRune => {
                true
            }
            BasicKind::Int8 => (-(1i64 << 7)..=(1i64 << 7) - 1).contains(&x),
            BasicKind::Int16 => (-(1i64 << 15)..=(1i64 << 15) - 1).contains(&x),
            BasicKind::Int32 => (-(1i64 << 31)..=(1i64 << 31) - 1).contains(&x),
            // uint/uintptr/uint64: 64-bit unsigned → only sign matters.
            BasicKind::Uint | BasicKind::Uintptr | BasicKind::Uint64 => x >= 0,
            BasicKind::Uint8 => (0..=(1i64 << 8) - 1).contains(&x),
            BasicKind::Uint16 => (0..=(1i64 << 16) - 1).contains(&x),
            BasicKind::Uint32 => (0..=(1i64 << 32) - 1).contains(&x),
            _ => false,
        }
    } else {
        // x does not fit in i64.
        let n = bit_len(xi);
        match kind {
            BasicKind::Uint | BasicKind::Uintptr | BasicKind::Uint64 => sign(xi) >= 0 && n <= 64,
            BasicKind::UntypedInt => true,
            _ => false,
        }
    }
}

/// The longest untyped string constant go/types accepts: `maxLen` in
/// `Checker.overflow` (go1.27 const.go), which is `cmd/internal/obj.MaxSymSize`.
pub(crate) const MAX_CONST_STRING_LEN: i64 = 2_000_000_000;

impl Checker {
    /// Check that the constant operand `x` is representable in basic type
    /// `typ`. On success the operand's value is replaced with the rounded
    /// value; on failure an error is recorded and `x` becomes invalid.
    ///
    /// Equivalent to `Checker.representable` (via `representation`).
    pub fn representable(&mut self, x: &mut Operand, typ: TypeId) {
        debug_assert_eq!(x.mode, OperandMode::Constant);
        let val = match &x.val {
            Some(v) => v.clone(),
            None => return,
        };

        match representable_const(&self.types, &val, typ) {
            Some(v) => {
                x.val = Some(v);
            }
            None => {
                let code = self.representation_error_code(x.typ, typ);
                let msg = self.invalid_conversion_msg(code, x, typ);
                self.error(x.pos() as u32, code, msg);
                x.mode = OperandMode::Invalid;
            }
        }
    }

    /// Recheck a just-folded constant against its own type, and stop untyped
    /// integers growing without bound.
    ///
    /// Go's rule is that a **typed** constant must be representable in its type
    /// after *every* operation, not merely where it is finally used — so a
    /// float64 product is rounded back to float64 the moment it folds.
    /// Skipping the round leaves the exact rational, which generally carries
    /// more precision than the type can hold, and the difference is visible to
    /// anything that asks a later yes/no question about the value:
    ///
    /// ```go
    /// int64(4.8 * float64(time.Hour))   // thanos pkg/promclient
    /// ```
    ///
    /// `4.8` rounds to float64 as 5404319552844595/2^50, so the exact product
    /// is 2374945115996159912109375/2^37 — **not** an integer, and converting
    /// *that* to `int64` is a truncation error. Rounded to float64 the product
    /// is exactly 17280000000000, and the conversion is fine. Go takes the
    /// second reading; before this, guff took the first and the whole package
    /// went ill-typed. `2.0 * float64(time.Hour)` was unaffected, because a
    /// coefficient that is already exact in binary needs no rounding — which is
    /// why this looked like it depended on the literal rather than on the type.
    ///
    /// Equivalent to `Checker.overflow`. `op_name` names the operator for the
    /// untyped-overflow message (Go's `opName`); pass `""` where Go would.
    pub fn overflow(&mut self, x: &mut Operand, op_pos: u32, op_name: &str) {
        debug_assert_eq!(x.mode, OperandMode::Constant);

        let val = match &x.val {
            Some(v) => v.clone(),
            None => return,
        };
        if val.kind() == Kind::Unknown {
            self.error(
                op_pos,
                Code::InvalidConstVal,
                "constant result is not representable",
            );
            return;
        }

        // Typed constants: `representable` rounds `x.val` in place, or reports
        // the overflow. A type parameter cannot be a constant type, and every
        // other typed constant has a Basic underlying — guard rather than
        // assert, since a malformed type here would otherwise be read as "not
        // representable" and turn into a spurious error.
        let xt = x.typ.unwrap_or_else(|| self.invalid_type());
        if is_typed(&self.types, xt) {
            let under = xt.underlying(&self.types);
            if matches!(self.types.get(under), TypeData::Basic(_)) {
                // Go checks against `under(x.typ)`: `I8(1) << 7` for a
                // named int8 reads `… overflows int8`.
                self.representable(x, under);
            }
            return;
        }

        // Untyped integers must not grow arbitrarily. Go's constant precision.
        const PREC: usize = 512;
        if val.kind() == Kind::Int && guff_constant::bit_len(&val) > PREC {
            let sep = if op_name.is_empty() { "" } else { " " };
            self.error(
                op_pos,
                Code::InvalidConstVal,
                format!("constant {op_name}{sep}overflow"),
            );
            x.val = Some(Value::Unknown);
            return;
        }

        // String values must not become arbitrarily long (go.dev/issue/78346).
        if val.kind() == Kind::String {
            self.string_too_long(x, op_pos, string_len(&val));
        }
    }

    /// The length half of `overflow` for an untyped string constant of `len`
    /// bytes: report it and make `x` unknown if `len` exceeds
    /// [`MAX_CONST_STRING_LEN`]. Returns whether it did.
    ///
    /// Also called by the `+` fold *before* concatenating. go/constant's
    /// `stringVal` is a lazy rope, so `constant.BinaryOp` costs nothing and
    /// `overflow` reads the length off the tree. guff's `Value::String` is a
    /// flat byte vector, and building the over-long result first would
    /// allocate more than 2 GB — the go.dev/issue/78346 test file doubles a
    /// one-byte string 31 times. Checking `len(x) + len(y)` before the fold
    /// reports the same length at the same position without that allocation.
    pub(crate) fn string_too_long(&mut self, x: &mut Operand, op_pos: u32, len: i64) -> bool {
        if len <= MAX_CONST_STRING_LEN {
            return false;
        }
        self.error(
            op_pos,
            Code::InvalidConstVal,
            format!("constant string too long ({len} bytes > {MAX_CONST_STRING_LEN} bytes)"),
        );
        x.val = Some(Value::Unknown);
        true
    }

    /// Choose the error code for a failed representation, mirroring
    /// `representation`'s numeric-conversion classification.
    fn representation_error_code(&self, x_typ: Option<TypeId>, typ: TypeId) -> Code {
        if let Some(xt) = x_typ {
            if is_numeric(&self.types, xt) && is_numeric(&self.types, typ) {
                // float → integer: truncated; otherwise: overflow.
                if !is_integer(&self.types, xt) && is_integer(&self.types, typ) {
                    return Code::TruncatedFloat;
                }
                return Code::NumericOverflow;
            }
        }
        Code::InvalidConstVal
    }

    /// Build the message for `invalidConversion`.
    fn invalid_conversion_msg(&self, code: Code, x: &Operand, target: TypeId) -> String {
        let target_str = self.type_str(target);
        let x_str = self.operand_string_of(x);
        match code {
            Code::TruncatedFloat => format!("{} truncated to {}", x_str, target_str),
            Code::NumericOverflow => format!("{} overflows {}", x_str, target_str),
            _ => format!("cannot convert {} to type {}", x_str, target_str),
        }
    }

    /// The constant-representation half of `representation` (`const.go`):
    /// returns the rounded value, or an error code on failure. `x.mode` must
    /// be `Constant`.
    fn representation(&self, x: &Operand, typ: TypeId) -> (Option<Value>, Option<Code>) {
        let val = match &x.val {
            Some(v) => v.clone(),
            None => return (None, Some(Code::InvalidConstVal)),
        };
        match representable_const(&self.types, &val, typ) {
            Some(v) => (Some(v), None),
            None => (None, Some(self.representation_error_code(x.typ, typ))),
        }
    }

    /// The implicit type (and, for constants, value) of untyped `x` in a
    /// context expecting `target`. Returns `(new_type, new_val, error_code)`;
    /// `error_code` is `None` on success.
    ///
    /// Equivalent to `Checker.implicitTypeAndValue`.
    pub(crate) fn implicit_type_and_value(
        &mut self,
        x: &Operand,
        target: TypeId,
    ) -> (Option<TypeId>, Option<Value>, Option<Code>) {
        let xtyp = x.typ.unwrap_or_else(|| self.invalid_type());
        if x.mode == OperandMode::Invalid
            || is_typed(&self.types, xtyp)
            || !is_valid(&self.types, target)
        {
            return (x.typ, None, None);
        }

        // x is untyped.
        if is_untyped(&self.types, target) {
            return match max_type(&self.types, xtyp, target) {
                Some(m) => (Some(m), None, None),
                None => (None, None, Some(Code::InvalidUntypedConversion)),
            };
        }

        let u = target.underlying(&self.types);
        // Asking whether the target has nil may need to compute a type
        // parameter's constraint type set, which borrows the arena mutably —
        // so it happens before the match below takes a reference into it.
        let target_has_nil =
            x.is_nil() && has_nil(&mut self.types, &self.objects, &self.packages, target);
        match self.types.get(u) {
            TypeData::Basic(_) => {
                if x.mode == OperandMode::Constant {
                    let (v, code) = self.representation(x, u);
                    if code.is_some() {
                        return (None, None, code);
                    }
                    return (Some(target), v, None);
                }
                // Non-constant untyped value: check kind compatibility.
                let xkind = match self.types.get(xtyp.underlying(&self.types)) {
                    TypeData::Basic(b) => b.kind(),
                    _ => return (None, None, Some(Code::InvalidUntypedConversion)),
                };
                let ok = match xkind {
                    BasicKind::UntypedBool => is_boolean(&self.types, target),
                    BasicKind::UntypedInt
                    | BasicKind::UntypedRune
                    | BasicKind::UntypedFloat
                    | BasicKind::UntypedComplex => is_numeric(&self.types, target),
                    BasicKind::UntypedString => is_string(&self.types, target),
                    BasicKind::UntypedNil => {
                        if !has_nil(&mut self.types, &self.objects, &self.packages, target) {
                            return (None, None, Some(Code::InvalidUntypedConversion));
                        }
                        // Preserve nil as UntypedNil (go.dev/issue/13061).
                        return (Some(self.basic(BasicKind::UntypedNil)), None, None);
                    }
                    _ => false,
                };
                if !ok {
                    return (None, None, Some(Code::InvalidUntypedConversion));
                }
                (Some(target), None, None)
            }
            // Untyped (non-nil) → interface: Go converts via the default type
            // of the untyped operand (empty interface always accepts; non-empty
            // requires the default type to implement the interface). Needed for
            // `iface == ""` / `iface == 0` (vault helper/random FieldData.Raw).
            other if is_interface(&self.types, u) => {
                if target_has_nil {
                    return (Some(self.basic(BasicKind::UntypedNil)), None, None);
                }
                if is_type_param(&self.types, target) {
                    // Go: the operand must convert to *every* underlying type
                    // in the constraint's type set; it then takes the type
                    // parameter itself, with no rounded constant value. A
                    // term-less set (`any`) calls the predicate once with
                    // `nil` and so never converts.
                    //
                    // Without this, `var total T` / `total += 1` / `a++` all
                    // fail with "cannot convert untyped int to type T" and the
                    // package goes ill-typed.
                    let mut unders: Vec<Option<TypeId>> = Vec::new();
                    crate::under::under_is(
                        &mut self.types,
                        &self.objects,
                        &self.packages,
                        target,
                        |u| {
                            unders.push(u);
                            true
                        },
                    );
                    let ok = unders.iter().all(|u| match u {
                        Some(u) => self.implicit_type_and_value(x, *u).0.is_some(),
                        None => false,
                    });
                    if !ok {
                        return (None, None, Some(Code::InvalidUntypedConversion));
                    }
                    return (Some(target), None, None);
                }
                let _ = other;
                // Values must have concrete dynamic types: an untyped operand
                // takes its default type, not the interface (nil, kept untyped,
                // was handled above). Untyped values cannot be assigned to a
                // non-empty interface.
                let empty = match self.types.get(u) {
                    TypeData::Interface(_) => crate::interface::interface_empty(
                        &mut self.types,
                        &self.objects,
                        &self.packages,
                        u,
                    ),
                    _ => true,
                };
                if !empty {
                    return (None, None, Some(Code::InvalidUntypedConversion));
                }
                (Some(default_type(&self.types, &self.typ, xtyp)), None, None)
            }
            TypeData::Pointer(_)
            | TypeData::Signature(_)
            | TypeData::Slice(_)
            | TypeData::Map(_)
            | TypeData::Chan(_) => {
                if !x.is_nil() {
                    return (None, None, Some(Code::InvalidUntypedConversion));
                }
                // Keep nil untyped (go.dev/issue/13061), as for interfaces.
                (Some(self.basic(BasicKind::UntypedNil)), None, None)
            }
            _ => (None, None, Some(Code::InvalidUntypedConversion)),
        }
    }

    /// Set the type of an untyped operand `x` to `target`, rounding a constant
    /// value as needed. On failure reports a conversion error and invalidates
    /// `x`.
    ///
    /// Equivalent to `Checker.convertUntyped`. The narrowed type/value are
    /// propagated into the untyped-expression map via
    /// [`update_expr_val`](Checker::update_expr_val) /
    /// [`update_expr_type`](Checker::update_expr_type) (chunk 51).
    pub fn convert_untyped(&mut self, x: &mut Operand, target: TypeId) {
        let (new_type, val, code) = self.implicit_type_and_value(x, target);
        if let Some(code) = code {
            // Go reports against safeUnderlying(target) for non-type-params:
            // `err == "x"` reads `… to type interface{Error() string}`, and
            // `v == 1000` for a named int8 `… overflows int8`.
            let t = if is_type_param(&self.types, target) {
                target
            } else {
                target.underlying(&self.types)
            };
            let msg = self.invalid_conversion_msg(code, x, t);
            self.error(x.pos() as u32, code, msg);
            x.mode = OperandMode::Invalid;
            return;
        }
        self.apply_implicit_type_and_value(x, new_type, val);
    }

    /// The success tail of `convertUntyped` / `assignment`'s untyped branch:
    /// record the rounded constant and the new type on `x` and its expression.
    pub(crate) fn apply_implicit_type_and_value(
        &mut self,
        x: &mut Operand,
        new_type: Option<TypeId>,
        val: Option<Value>,
    ) {
        if let Some(v) = val {
            x.val = Some(v.clone());
            if let Some(xe) = x.expr {
                self.update_expr_val(xe, v);
            }
        }
        if let Some(nt) = new_type {
            if Some(nt) != x.typ {
                x.typ = Some(nt);
                if let Some(xe) = x.expr {
                    self.update_expr_type(xe, nt, false);
                }
            }
        }
    }

    /// Boolean convenience wrapper for the `representable` closure that
    /// `assignments.rs` / `conversions.rs` accept (chunk 20c). Does not mutate
    /// or report — it only answers "is this constant representable as `typ`?".
    pub fn representable_bool(&self, x: &Operand, typ: TypeId) -> bool {
        match &x.val {
            Some(v) => representable_const(&self.types, v, typ).is_some(),
            None => false,
        }
    }
}
