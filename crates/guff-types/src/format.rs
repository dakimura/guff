//! Port of (error and trace) message-formatting support from
//! `cmd/compile/internal/types2/format.go`.
//!
//! ## What maps, and what doesn't
//!
//! Go's `sprintf(qf, tpSubscripts, format, args...)` is a `fmt.Sprintf`
//! wrapper that pre-renders each `any` argument (an `*operand`, `Type`,
//! `Object`, `syntax.Pos`, `[]Type`, `[]*TypeParam`, …) to a string before the
//! `%s` substitution. Rust has no variadic `printf`, so callers already build
//! messages with `format!` and render type names with
//! [`Checker::type_str`](crate::check::Checker::type_str) (see the chunk-19
//! note in `errors.rs`). We therefore do **not** port `sprintf` verbatim;
//! instead we provide the per-argument renderers it relied on so call sites can
//! drop them straight into `format!`:
//!
//! - [`Checker::qualifier`] — the package qualifier (`format.go`'s
//!   `(*Checker).qualifier`), now also threaded into `type_str` so foreign
//!   packages render as `pkg.T` while same-package types stay bare `T`.
//! - [`Checker::type_list_str`] / [`Checker::operand_list_str`] — the bracketed
//!   `[]Type` / `[]*operand` cases.
//! - [`strip_annotations`] — `stripAnnotations`, for cleaning internal
//!   subscript annotations out of a finished message.
//! - [`ndigits`] — the `trace` helper.
//!
//! ## Deferrals (chunk-59, see §8)
//!
//! - `qualifier`'s `pkgPathMap`/`markImports` de-duplication (display the full
//!   quoted import path when two imported packages share a name) needs the
//!   importer (D16); until then a foreign package renders with its bare name.
//! - `trace`/`dump` (debug tracing to stdout) need real `syntax.Pos` (D07) and
//!   the `check.indent` counter; omitted. `ndigits` is ported because it is a
//!   pure helper and trivially testable.
//! - `tpSubscripts` type-parameter subscripts are already dropped by
//!   `typestring.rs` (its non-hashing path), so the flag has no analogue here.

use crate::arena::{PackageArena, PackageId};
use crate::check::Checker;
use crate::alias::unalias_readonly;
use crate::arena::TypeData;
use crate::basic::{BasicKind, IS_UNTYPED};
use crate::exprstring::expr_string;
use crate::object::builtin::PREDECLARED_FUNCS;
use crate::operand::{composite_kind, operand_string, Operand, OperandMode};
use crate::predicates::{has_empty_typeset, is_generic, is_valid};
use crate::typestring::{type_string, Qualifier};

/// The lowest subscript digit, `'₀'` (U+2080). `stripAnnotations` strips the
/// ten code points `'₀'..='₉'`.
const SUBSCRIPT_ZERO: char = '\u{2080}';

/// Free-function form of [`Checker::qualifier`]: returns the qualifier string
/// for `pkg` when the package being checked is `cur`.
///
/// Mirrors `(*Checker).qualifier`: the empty string for the package under
/// check (so its own objects render unqualified), otherwise the package name.
/// The `pkgPathMap` path-disambiguation branch is deferred (D16).
pub fn qualifier(cur: PackageId, pkg: PackageId, parena: &PackageArena) -> String {
    if pkg != cur {
        parena.get(pkg).name().to_string()
    } else {
        String::new()
    }
}

/// `stripAnnotations` — remove internal subscript-digit annotations from `s`.
///
/// Faithful to the Go source: a rune is kept unless it is a subscript digit
/// `'₀'..='₉'` (U+2080..U+2089). (The Go comment also mentions `#`, but the
/// guard `r < '₀' || '₀'+10 <= r` keeps `#`, so we do too.) Returns `s`
/// unchanged when nothing was stripped.
pub fn strip_annotations(s: &str) -> String {
    let mut buf = String::with_capacity(s.len());
    for r in s.chars() {
        if r < SUBSCRIPT_ZERO || (SUBSCRIPT_ZERO as u32 + 10) <= r as u32 {
            buf.push(r);
        }
    }
    // Go returns the original when the length is unchanged; for our purposes
    // the rebuilt string is equal in that case, so just return it.
    buf
}

/// `ndigits` — the number of decimal digits in `x`, capped at 3.
///
/// Used by `trace` to align the `:` after a position. Ported as a pure helper
/// even though `trace` itself is deferred.
pub fn ndigits(x: u32) -> usize {
    match x {
        0..=9 => 1,
        10..=99 => 2,
        _ => 3,
    }
}

impl Checker {
    /// The package qualifier for `pkg` (`format.go`'s `(*Checker).qualifier`).
    ///
    /// Empty for the package under check, otherwise the package name. See the
    /// free [`qualifier`] for the deferred `pkgPathMap` branch.
    pub fn qualifier(&self, pkg: PackageId) -> String {
        qualifier(self.pkg, pkg, &self.packages)
    }

    /// Build a [`Qualifier`] closure bound to the package under check, and run
    /// `f` with it. Centralises the closure so the lifetime juggling lives in
    /// one place.
    fn with_qualifier<R>(&self, f: impl FnOnce(Qualifier<'_>) -> R) -> R {
        let cur = self.pkg;
        let qf = move |pkg: PackageId, parena: &PackageArena| qualifier(cur, pkg, parena);
        f(Some(&qf))
    }

    /// Render `[T1, T2, …]` for a slice of types, qualified for the package
    /// under check. The `[]Type` case of `sprintf`.
    pub fn type_list_str(&self, ts: &[crate::arena::TypeId]) -> String {
        self.with_qualifier(|qf| {
            let mut out = String::from("[");
            for (i, &t) in ts.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&type_string(
                    &self.types,
                    &self.objects,
                    &self.packages,
                    t,
                    qf,
                ));
            }
            out.push(']');
            out
        })
    }

    /// Render `[op1, op2, …]` for a slice of operands. The `[]*operand` case of
    /// `sprintf`.
    pub fn operand_list_str(&self, xs: &[Operand]) -> String {
        let mut out = String::from("[");
        for (i, x) in xs.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&operand_string(
                &self.types,
                &self.objects,
                &self.packages,
                x,
            ));
        }
        out.push(']');
        out
    }

    /// Render operand `x` for an error message the way go/types'
    /// `operandString` does with the checker's qualifier:
    /// `expr (<untyped kind> <mode> <val> of <desc>type T)`, e.g.
    /// `x (variable of int type MyInt)`, `1 (untyped int constant)`,
    /// `x (variable of type T constrained by any)`.
    ///
    /// This is the `%s`-of-an-operand case of `sprintf`; prefer it over
    /// `expr_string` wherever upstream passes the operand `x`
    /// (not `x.expr`) to `errorf`.
    ///
    /// guff marks the predeclared `nil` with [`OperandMode::NilValue`]
    /// (types2's representation); go/types uses `value` mode, so a `nil`
    /// operand renders as go/types renders it: `nil` while untyped, else as a
    /// value of its type.
    ///
    /// Equivalent to `operandString` (go/types branch).
    pub(crate) fn operand_string_of(&self, x: &Operand<'_>) -> String {
        let mut mode = x.mode;
        if mode == OperandMode::NilValue {
            if x.typ.is_none_or(|t| {
                matches!(self.types.get(t), TypeData::Basic(b) if b.kind() == BasicKind::UntypedNil)
            }) {
                return "nil".to_string();
            }
            mode = OperandMode::Value;
        }

        let expr = match x.expr {
            Some(e) => expr_string(e),
            None if x.dummy.is_some() => x.dummy.map(|d| d.what.to_string()).unwrap_or_default(),
            None => match mode {
                OperandMode::Builtin => x
                    .id
                    .map(|id| PREDECLARED_FUNCS[id as usize].name.to_string())
                    .unwrap_or_default(),
                OperandMode::TypeExpr => x.typ.map(|t| self.type_str(t)).unwrap_or_default(),
                OperandMode::Constant => x.val.as_ref().map(|v| v.go_string()).unwrap_or_default(),
                _ => String::new(),
            },
        };

        let mut buf = String::new();
        // <expr> (
        if !expr.is_empty() {
            buf.push_str(&expr);
            buf.push_str(" (");
        }

        // <untyped kind>
        let mut has_type = false;
        match mode {
            OperandMode::Invalid
            | OperandMode::NoValue
            | OperandMode::Builtin
            | OperandMode::TypeExpr => {}
            _ => {
                if let Some(t) = x.typ {
                    match self.types.get(t) {
                        TypeData::Basic(b) if (b.info().0 & IS_UNTYPED.0) != 0 => {
                            buf.push_str(b.name());
                            buf.push(' ');
                        }
                        _ => has_type = true,
                    }
                }
            }
        }

        // <mode>
        buf.push_str(mode.as_str());

        // <val>
        if mode == OperandMode::Constant {
            if let Some(v) = &x.val {
                let s = v.go_string();
                if s != expr {
                    buf.push(' ');
                    buf.push_str(&s);
                }
            }
        }

        // <typ>
        if has_type {
            let t = x.typ.expect("has_type implies a type");
            if is_valid(&self.types, t) {
                let mut desc = String::new();
                if is_generic(&self.types, t) {
                    desc.push_str("generic ");
                }
                // Describe the structure of an *Alias or *Named type (the
                // basic type's name for a renamed basic type); for a type
                // parameter, describe the constraint instead.
                let tpar = match self.types.get(unalias_readonly(&self.types, t)) {
                    TypeData::TypeParam(tp) => Some(tp.constraint()),
                    _ => None,
                };
                if tpar.is_none() && matches!(self.types.get(t), TypeData::Alias(_) | TypeData::Named(_)) {
                    let mut what = composite_kind(&self.types, t);
                    if what.is_empty() {
                        if let TypeData::Basic(b) = self.types.get(t.underlying(&self.types)) {
                            what = b.name();
                        }
                    }
                    desc.push_str(what);
                    desc.push(' ');
                }
                buf.push_str(" of ");
                buf.push_str(&desc);
                buf.push_str("type ");
                buf.push_str(&self.type_str(t));
                if let Some(bound) = tpar {
                    buf.push_str(" constrained by ");
                    if let Some(b) = bound {
                        buf.push_str(&self.type_str(b));
                    }
                    if has_empty_typeset(&self.types, t) {
                        buf.push_str(" with empty type set");
                    }
                }
            } else {
                buf.push_str(" with invalid type");
            }
        }

        // )
        if !expr.is_empty() {
            buf.push(')');
        }
        buf
    }
}
