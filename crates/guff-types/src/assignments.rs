//! Port of the assignability decision `(x *operand) assignableTo` — which Go
//! keeps in `operand.go` — plus a place to grow the rest of
//! `assignments.go` once the `Checker` exists.
//!
//! ## What is ported (chunk 16)
//!
//! [`assignable_to`] — "is `x` assignable to a variable of type `T`?" — the
//! structural core of Go's `operand.assignableTo`, returning `(bool,
//! Option<Code>)` (the `Code` is only meaningful when the bool is `false`;
//! `None` stands in for Go's zero `Code`).
//!
//! ## Decoupling from `Checker` (injected closures)
//!
//! Go's `assignableTo` reaches into the Checker in exactly two places, both
//! injected here as closures so this stays structural and Checker-free
//! (matching the convention from chunks 10–15):
//!
//! - **`implements(v, t)`** — does type `v` implement interface `t`? Go calls
//!   `check.implements`, which rests on `missingMethod` (a chunk-11
//!   deferral). Pass `&|_, _| false` until that lands.
//! - **`representable(x, t)`** — is untyped operand `x` representable as a
//!   value of type `t`? Go calls `check.implicitTypeAndValue(x, t)` and tests
//!   `newType != nil`. That needs the constant machinery + Checker, so it is
//!   injected too.
//!
//! Go's `*cause` out-parameter is [`Cause`]: pass one to receive the
//! explanation `Checker.assignment` appends after `: ` (the `implements`
//! reason, "need type assertion", or the type-parameter `cannot assign … (in
//! P)` chain). `implements` therefore answers `Err(cause)` rather than `false`.
//!
//! ## What is deferred to Tier 4 (`Checker`)
//!
//! The bulk of `assignments.go` proper — `Checker.assignment`, `initConst`,
//! `initVar`, `lhsVar`, `assignVar`, `initVars`, `assignVars`, and the
//! mismatch-error helpers — is deeply Checker-bound (`check.expr`,
//! `check.errorf`, `check.recordDef`, `check.usedVars`, …) and lands with the
//! Checker. See the forward-pointer at the bottom of this file.

use guff_types_errors::Code;

use crate::arena::{ObjectArena, PackageArena, TypeArena, TypeData, TypeId};
use crate::chan::{chan_dir, chan_elem, ChanDir};
use crate::conversions::tparam_terms;
use crate::lookup::is_interface_ptr;
use crate::operand::{Operand, OperandMode};
use crate::predicates::{has_name, identical, is_type_param, is_untyped, is_valid};

/// Result of [`assignable_to`]: assignability plus the error code that
/// explains a `false` result.
///
/// `code` is `None` when `ok` is `true` (Go's zero `Code`), and otherwise
/// carries the `internal/types/errors` code Go would report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssignableResult {
    pub ok: bool,
    pub code: Option<Code>,
}

impl AssignableResult {
    fn ok() -> Self {
        Self {
            ok: true,
            code: None,
        }
    }
    fn no(code: Code) -> Self {
        Self {
            ok: false,
            code: Some(code),
        }
    }
}

/// The injected `implements` predicate: `Ok(())` when `v` implements the
/// interface `t`, otherwise `Err(cause)` (Go's `Checker.implements` cause).
pub type ImplementsFn<'f> =
    dyn Fn(&mut TypeArena, &ObjectArena, &PackageArena, TypeId, TypeId) -> Result<(), String> + 'f;

/// The injected `representable` predicate (see the module docs).
pub type RepresentableFn<'f> =
    dyn Fn(&mut TypeArena, &ObjectArena, &PackageArena, &Operand, TypeId) -> bool + 'f;

/// Go's `cause *string` out-parameter of `assignableTo`, plus the type
/// formatter (`check.sprintf`'s qualifier) its type-parameter messages need.
pub struct Cause<'c> {
    pub msg: String,
    pub type_str: &'c dyn Fn(&TypeArena, &ObjectArena, &PackageArena, TypeId) -> String,
}

impl Cause<'_> {
    /// `assignableTo`'s local `errorf`: the new message wraps the cause so far
    /// on a following, tab-indented line.
    pub(crate) fn wrap(&mut self, msg: String) {
        let mut msg = msg;
        if !self.msg.is_empty() {
            msg.push_str("\n\t");
            msg.push_str(&self.msg);
        }
        self.msg = msg;
    }
}

/// Reports whether operand `x` is assignable to a variable of type `target`.
///
/// See the module docs for the injected `implements` / `representable`
/// closures. Equivalent to `(x *operand) assignableTo` (in Go's `operand.go`).
pub fn assignable_to(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    x: &Operand,
    target: TypeId,
    implements: &ImplementsFn<'_>,
    representable: &RepresentableFn<'_>,
) -> AssignableResult {
    assignable_to_cause(arena, oarena, parena, x, target, implements, representable, None)
}

/// [`assignable_to`], also filling in Go's `cause` when one is given.
#[allow(clippy::too_many_arguments)]
pub fn assignable_to_cause(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    x: &Operand,
    target: TypeId,
    implements: &ImplementsFn<'_>,
    representable: &RepresentableFn<'_>,
    mut cause: Option<&mut Cause<'_>>,
) -> AssignableResult {
    // An invalid operand or invalid target avoids spurious errors.
    if x.mode == OperandMode::Invalid || !is_valid(arena, target) {
        return AssignableResult::ok();
    }

    let x_typ = match x.typ {
        Some(t) => t,
        None => return AssignableResult::ok(), // invalid-ish; mirror "avoid spurious errors"
    };

    let v = crate::alias::unalias(arena, x_typ);
    let t = crate::alias::unalias(arena, target);

    // x's type is identical to T.
    if identical(arena, oarena, parena, v, t) {
        return AssignableResult::ok();
    }

    let vu = v.underlying(arena);
    let tu = t.underlying(arena);
    let vp = is_type_param(arena, v);
    let tp = is_type_param(arena, t);

    // x is an untyped value representable by a value of type T.
    if is_untyped(arena, vu) {
        debug_assert!(!vp, "untyped value cannot be a type parameter");
        if tp {
            // T is a type parameter: x must be representable by each specific
            // type in T's type set.
            let terms = tparam_terms(arena, oarena, parena, t);
            let ok = terms_all(&terms, |tt| representable(arena, oarena, parena, x, tt));
            return AssignableResult {
                ok,
                code: if ok {
                    None
                } else {
                    Some(Code::IncompatibleAssign)
                },
            };
        }
        // T is an interface: Go does not ask whether the untyped value is
        // *representable* as an interface — nothing is — it converts through
        // the operand's **default type** (`implicitTypeAndValue`'s `*Interface`
        // arm), and accepts when the interface is empty. `any("key")` and
        // `interface{}("bug-fix")` are that conversion, and rejecting them took
        // gitea's `cmd/cmdtest` and cli's `pkg/cmd/pr/list` with them.
        //
        // A *non-empty* interface is still refused: an untyped constant has no
        // methods, so there is nothing for it to implement.
        if matches!(arena.get(tu), TypeData::Interface(_)) && !x.is_nil() {
            // `Interface.Empty()` is `typeSet().IsAll()` — the *set of all
            // types* — not `is_empty()`, which is the set nothing satisfies.
            crate::interface::interface_compute_typeset(arena, oarena, parena, tu);
            let empty = match arena.get(tu) {
                TypeData::Interface(i) => i.cached_typeset().is_some_and(|ts| ts.is_all()),
                _ => false,
            };
            return AssignableResult {
                ok: empty,
                code: if empty {
                    None
                } else {
                    Some(Code::IncompatibleAssign)
                },
            };
        }
        let ok = representable(arena, oarena, parena, x, t);
        return AssignableResult {
            ok,
            code: if ok {
                None
            } else {
                Some(Code::IncompatibleAssign)
            },
        };
    }
    // Vu is typed.

    // V and T have identical underlying types, at least one is unnamed, and
    // neither is a type parameter.
    if !vp
        && !tp
        && identical(arena, oarena, parena, vu, tu)
        && (!has_name(arena, v) || !has_name(arena, t))
    {
        return AssignableResult::ok();
    }

    // T is an interface (not a type parameter) and V implements T; also the
    // pointer-to-interface case (for the would-be Checker.implements cause).
    if (matches!(arena.get(tu), TypeData::Interface(_)) && !tp) || is_interface_ptr(arena, tu) {
        match implements(arena, oarena, parena, v, t) {
            Ok(()) => return AssignableResult::ok(),
            Err(msg) => {
                if let Some(c) = cause.as_deref_mut() {
                    c.msg = msg;
                }
            }
        }
        // V doesn't implement T; if V isn't a type parameter that's a hard no.
        if !vp {
            return AssignableResult::no(Code::InvalidIfaceAssign);
        }
        // else: fall through (a tparam V may still be assignable).
        if let Some(c) = cause.as_deref_mut() {
            c.msg.clear();
        }
    }

    // If V is an interface, a missing type assertion may be the problem.
    if matches!(arena.get(vu), TypeData::Interface(_))
        && !vp
        && implements(arena, oarena, parena, t, v).is_ok()
    {
        if let Some(c) = cause.as_deref_mut() {
            c.msg = "need type assertion".to_string();
        }
        return AssignableResult::no(Code::IncompatibleAssign);
    }

    // x is a bidirectional channel value, T is a channel with an identical
    // element type, and at least one of V or T is unnamed.
    if matches!(arena.get(vu), TypeData::Chan(_)) && chan_dir(arena, vu) == ChanDir::SendRecv {
        if matches!(arena.get(tu), TypeData::Chan(_)) {
            let v_elem = chan_elem(arena, vu);
            let t_elem = chan_elem(arena, tu);
            if identical(arena, oarena, parena, v_elem, t_elem) {
                let ok = !has_name(arena, v) || !has_name(arena, t);
                return AssignableResult {
                    ok,
                    code: if ok {
                        None
                    } else {
                        Some(Code::InvalidChanAssign)
                    },
                };
            }
        }
    }

    // optimization: no type parameters ⇒ done.
    if !vp && !tp {
        return AssignableResult::no(Code::IncompatibleAssign);
    }

    // V is not a named type and T is a type parameter: x must be assignable to
    // each specific type in T's type set.
    if !has_name(arena, v) && tp {
        let terms = tparam_terms(arena, oarena, parena, t);
        // `cannot assign %s to %s (in %s)`, x.typ(), T.typ, Tp — `x.typ()`
        // keeps an alias (`A`, not `[]int`); only the local `V` is unaliased.
        return assign_over_terms(
            arena,
            oarena,
            parena,
            &terms,
            implements,
            representable,
            cause,
            |tt| (x.clone(), tt),
            |ts, tt| format!("cannot assign {} to {} (in {})", ts(x_typ), ts(tt), ts(t)),
        );
    }

    // V is a type parameter and T is not a named type: each specific type in
    // V's type set must be assignable to T.
    if vp && !has_name(arena, t) {
        let terms = tparam_terms(arena, oarena, parena, v);
        return assign_over_terms(
            arena,
            oarena,
            parena,
            &terms,
            implements,
            representable,
            cause,
            |vt| {
                let mut xx = x.clone(); // don't clobber outer x
                xx.typ = Some(vt);
                (xx, t)
            },
            // `cannot assign %s (in %s) to %s`, V.typ, Vp, origT
            |ts, vt| format!("cannot assign {} (in {}) to {}", ts(vt), ts(v), ts(target)),
        );
    }

    AssignableResult::no(Code::IncompatibleAssign)
}

/// `true` iff every term has a specific type (`Some`) and `f` holds for it.
/// A `None` term (Go's "no specific types") makes the whole thing `false`.
fn terms_all(terms: &[(bool, Option<TypeId>)], mut f: impl FnMut(TypeId) -> bool) -> bool {
    for &(_, typ) in terms {
        match typ {
            None => return false,
            Some(t) => {
                if !f(t) {
                    return false;
                }
            }
        }
    }
    true
}

/// Drive the type-parameter recursion shared by the last two `assignableTo`
/// branches. For each term, `make` builds the `(operand, target)` pair to
/// recurse on; the first failing (or specifc-type-less) term short-circuits,
/// matching Go's `Tp.is`/`Vp.is` early-return semantics. Returns the last
/// evaluated `(ok, code)` — `(true, None)` when all terms pass. A failing term
/// wraps the cause with `msg` (given a type formatter and the term's type).
#[allow(clippy::too_many_arguments)]
fn assign_over_terms<'a>(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    terms: &[(bool, Option<TypeId>)],
    implements: &ImplementsFn<'_>,
    representable: &RepresentableFn<'_>,
    mut cause: Option<&mut Cause<'_>>,
    mut make: impl FnMut(TypeId) -> (Operand<'a>, TypeId),
    msg: impl Fn(&dyn Fn(TypeId) -> String, TypeId) -> String,
) -> AssignableResult {
    let mut result = AssignableResult::no(Code::IncompatibleAssign);
    for &(_, typ) in terms {
        match typ {
            None => {
                result = AssignableResult::no(Code::IncompatibleAssign);
                break;
            }
            Some(term_typ) => {
                let (xx, tgt) = make(term_typ);
                result = assignable_to_cause(
                    arena,
                    oarena,
                    parena,
                    &xx,
                    tgt,
                    implements,
                    representable,
                    cause.as_deref_mut(),
                );
                if !result.ok {
                    if let Some(c) = cause.as_deref_mut() {
                        let ts = |t: TypeId| (c.type_str)(arena, oarena, parena, t);
                        let m = msg(&ts, term_typ);
                        c.wrap(m);
                    }
                    break;
                }
            }
        }
    }
    result
}

// ---------------------------------------------------------------------------
// Forward pointer for the Checker chunk (Tier 4) — the rest of assignments.go.
//
// `assignments.go` proper is the Checker's assignment driver and is NOT ported
// here. When the Checker lands it will own these, calling `assignable_to`
// with real `implements` (via `missingMethod`) and `representable` (via
// `implicitTypeAndValue`) closures:
//
//   - Checker.assignment(x, T, context)
//   - Checker.initConst / initVar / lhsVar / assignVar
//   - Checker.initVars / assignVars  (multi-assignment, tuple spreading)
//   - the assignment-count mismatch error helpers
//
// At that point `convertible_to`'s injected `assignable_to` closure can be
// backed by this function instead of the `&|_,_| false` stub.
