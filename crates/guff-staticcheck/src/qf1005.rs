//! QF1005 — expand call to `math.Pow`.
//!
//! Port of `honnef.co/go/tools/quickfix/qf1005`.
//!
use std::sync::OnceLock;

use guff::ast::Expr;
use guff::node_mask;
use guff::walk::NodeRef;
use guff::token::Token;
use guff_analysis::code::{is_call_to, is_integer_literal_syntax};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_constant::{int64_val, to_int, Kind};
use guff_types::arena::{ObjectData, TypeData};
use guff_types::basic::BasicKind;
use guff_types::TypeId;

use crate::astutil::{binary, call, copyable, ident, simplify_parentheses, unparen};
use crate::render::render_expr;

use crate::sideeffects::may_have_side_effects;

fn is_constant(pass: &Pass<'_>, expr: &Expr) -> bool {
    pass.types_info()
        .and_then(|info| info.types.get(&expr.id()))
        .is_some_and(|tv| tv.val.is_some())
}

/// The basic kind `expr` would have if it were type-checked **on its own**.
///
/// This is the question upstream asks with `types.CheckExpr`, and it is not the
/// same as the type recorded for the expression. A `math.Pow` argument has
/// already been converted to `float64` by the time the checker records it, and
/// so has its constant value (`representable` runs `constant.ToFloat` and
/// writes the result back), so both fields say `float64` for `2` and for `2.0`.
/// That is why the predicate this replaces — "is the recorded type assignable
/// to float64" — answered yes for every argument QF1005 can ever see, and the
/// conversion was never emitted once (COMPAT-HARDENING 続き 73).
///
/// The kind is recomputed from the syntax instead, which for a constant
/// expression is the same walk the checker does: a literal carries its kind in
/// its token, a named constant in its declared type, a shift takes its left
/// operand's, and everything else the wider of its operands'.
fn standalone_kind(pass: &Pass<'_>, expr: &Expr) -> Option<BasicKind> {
    match expr {
        Expr::ParenExpr(p) => standalone_kind(pass, &p.x),
        Expr::UnaryExpr(u) => standalone_kind(pass, &u.x),
        Expr::BasicLit(lit) => match lit.kind? {
            guff::token::Token::INT => Some(BasicKind::UntypedInt),
            guff::token::Token::FLOAT => Some(BasicKind::UntypedFloat),
            guff::token::Token::CHAR => Some(BasicKind::UntypedRune),
            guff::token::Token::IMAG => Some(BasicKind::UntypedComplex),
            _ => None,
        },
        Expr::BinaryExpr(b) => {
            let left = standalone_kind(pass, &b.x)?;
            // A shift takes its left operand's kind alone. That is what makes
            // `1 << 3` untyped int, and so wrapped, while `2.0 * 2` is untyped
            // float and so is not.
            if matches!(b.op, guff::token::Token::SHL | guff::token::Token::SHR) {
                return Some(left);
            }
            combine(left, standalone_kind(pass, &b.y)?)
        }
        Expr::Ident(ident) => const_kind(pass, ident.id),
        Expr::SelectorExpr(sel) => const_kind(pass, sel.sel.id),
        _ => None,
    }
}

/// The declared kind of the constant `id` denotes, if it denotes one.
fn const_kind(pass: &Pass<'_>, id: u32) -> Option<BasicKind> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let obj = info.uses.get(&id).copied()?;
    let ObjectData::Const(c) = artifacts.objects.get(obj) else {
        return None;
    };
    basic_kind(pass, c.typ())
}

fn basic_kind(pass: &Pass<'_>, typ: TypeId) -> Option<BasicKind> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    match artifacts.types.get(typ) {
        TypeData::Basic(b) => Some(b.kind()),
        _ => None,
    }
}

fn is_untyped(kind: BasicKind) -> bool {
    matches!(
        kind,
        BasicKind::UntypedBool
            | BasicKind::UntypedInt
            | BasicKind::UntypedRune
            | BasicKind::UntypedFloat
            | BasicKind::UntypedComplex
            | BasicKind::UntypedString
            | BasicKind::UntypedNil
    )
}

/// Go's `max_type` for a non-shift binary expression: a typed operand wins
/// outright, otherwise the wider untyped kind does.
fn combine(a: BasicKind, b: BasicKind) -> Option<BasicKind> {
    if !is_untyped(a) {
        return Some(a);
    }
    if !is_untyped(b) {
        return Some(b);
    }
    let rank = |k: BasicKind| match k {
        BasicKind::UntypedInt => Some(1),
        BasicKind::UntypedRune => Some(2),
        BasicKind::UntypedFloat => Some(3),
        BasicKind::UntypedComplex => Some(4),
        _ => None,
    };
    Some(if rank(a)? >= rank(b)? { a } else { b })
}

/// Whether the expanded product has to be wrapped in `float64(...)`.
///
/// `None` means the base is a constant whose standalone kind could not be
/// determined. Upstream `continue`s on the equivalent failure and drops the
/// finding; so does the caller here, because guessing writes bytes that either
/// do not compile or silently change the expression's type.
fn needs_conversion(pass: &Pass<'_>, x: &Expr) -> Option<bool> {
    if !is_constant(pass, x) {
        return Some(false);
    }
    let kind = standalone_kind(pass, x)?;
    Some(!matches!(kind, BasicKind::UntypedFloat | BasicKind::Float64))
}

/// The expansion, as upstream builds it: a tree of `*` over the base, run
/// through `astutil.SimplifyParentheses` and printed. The printer supplies the
/// parentheses the precedences need; the simplifier, which despite its name
/// also rotates `a OP (b OP c)` into `(a OP b) OP c`, is why `x*y` cubed is
/// `x * y * x * y * x * y`.
///
/// `None` when upstream reports nothing: `astutil.CopyExpr` fails on a
/// function literal or type in the base of a square or a cube.
fn expand_pow(pass: &Pass<'_>, x: &Expr, n: i64) -> Option<String> {
    let x = unparen(x);
    let wrap = needs_conversion(pass, x)?;
    let product = match n {
        // `1.0` is already an untyped float, so the conversion is skipped for
        // n == 0 and only for n == 0.
        0 => return Some("1.0".into()),
        1 => x.clone(),
        2 | 3 => {
            if !copyable(x) {
                return None;
            }
            let mut r = binary(x.clone(), Token::MUL, x.clone());
            if n == 3 {
                r = binary(r, Token::MUL, x.clone());
            }
            simplify_parentheses(r)
        }
        _ => return None,
    };
    // The conversion goes around the whole product, never around each factor.
    Some(render_expr(
        pass,
        &if wrap { call(ident("float64"), vec![product]) } else { product },
    ))
}

/// `(IntegerLiteral n)`: a literal, signs and parentheses aside. A constant
/// (`2.0`, `two`, `1+1`) is not one, whatever its value.
fn pow_exponent(pass: &Pass<'_>, expr: &Expr) -> Option<i64> {
    if !is_integer_literal_syntax(expr) {
        return None;
    }
    // The checker converted the argument, so the value is a float's.
    let val = pass.types_info()?.types.get(&expr.id())?.val.clone()?;
    let as_int = to_int(val);
    if as_int.kind() == Kind::Unknown {
        return None;
    }
    let (n, exact) = int64_val(&as_int);
    exact.then_some(n)
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "QF1005 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<(u32, u32, String)> = Vec::new();
    inspect.preorder_typed(node_mask!(CallExpr), pass.files(), |node| {
        let NodeRef::CallExpr(call) = node else {
            return;
        };
        if !is_call_to(pass, call, "math.Pow") {
            return;
        }
        if call.args.len() != 2 {
            return;
        }
        let x = &call.args[0];
        // Before the exponent, exactly as upstream does it. Gating on `n >= 2`
        // instead — because only n >= 2 repeats the base — reads as harmless
        // and is not: `math.Pow(g(), 0)` becomes `1.0` and the call is gone.
        // Upstream does not even report these (COMPAT-HARDENING 続き 73).
        if may_have_side_effects(x) {
            return;
        }
        let Some(n) = pow_exponent(pass, &call.args[1]) else {
            return;
        };
        let Some(replacement) = expand_pow(pass, x, n) else {
            return;
        };
        pending.push((
            call.pos().0 as u32,
            call.end().0 as u32,
            replacement,
        ));
    });

    for (pos, end, replacement) in pending {
        pass.report(Diagnostic {
            pos,
            end,
            message: "could expand call to math.Pow".into(),
            suggested_fixes: vec![SuggestedFix {
                message: "Expand call to math.Pow".into(),
                text_edits: vec![TextEdit {
                    pos,
                    end,
                    new_text: replacement,
                    empty_non_nil: false,
                }],
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

fn qf1005_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "QF1005",
        doc: "expand call to math.Pow",
        url: "https://staticcheck.dev/docs/checks/#QF1005",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(qf1005_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn qf1005_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
