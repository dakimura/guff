//! SA4003 — comparing unsigned values against negative values is pointless
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4003`.

use std::sync::OnceLock;

use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};

use guff::ast::{BinaryExpr, Expr};
use guff::node_mask;
use guff::token::Token;
use guff::walk::NodeRef;
use guff_analysis::code::{
    is_integer_literal, is_integer_literal_syntax, is_integer_literal_value, object_of,
};
use guff_constant::{make_int64, make_uint64, Value};

use guff_types::arena::{TypeData, TypeId};
use guff_types::basic::BasicKind;
use guff_types::typestring::type_string;

use crate::astutil::type_terms;

/// One end of an integer type's range: the constant of package `math` that
/// names it, and its value.
struct Bound {
    name: &'static str,
    value: Value,
}

fn signed(name: &'static str, value: i64) -> Option<Bound> {
    Some(Bound { name, value: make_int64(value) })
}

fn unsigned(name: &'static str, value: u64) -> Option<Bound> {
    Some(Bound { name, value: make_uint64(value) })
}

/// The lowest value of a signed `kind`, and the highest of any. Like upstream,
/// `int` and `uint` are taken to be 64 bits wide on every target. The lower
/// bound of the unsigned types is the comparison with 0, which has its own
/// messages; `uintptr` has only that one.
fn bounds(kind: BasicKind) -> (Option<Bound>, Option<Bound>) {
    match kind {
        BasicKind::Uint8 => (None, unsigned("MaxUint8", u8::MAX.into())),
        BasicKind::Uint16 => (None, unsigned("MaxUint16", u16::MAX.into())),
        BasicKind::Uint32 => (None, unsigned("MaxUint32", u32::MAX.into())),
        BasicKind::Uint64 | BasicKind::Uint => (None, unsigned("MaxUint64", u64::MAX)),
        BasicKind::Int8 => (signed("MinInt8", i8::MIN.into()), signed("MaxInt8", i8::MAX.into())),
        BasicKind::Int16 => {
            (signed("MinInt16", i16::MIN.into()), signed("MaxInt16", i16::MAX.into()))
        }
        BasicKind::Int32 => {
            (signed("MinInt32", i32::MIN.into()), signed("MaxInt32", i32::MAX.into()))
        }
        BasicKind::Int64 | BasicKind::Int => {
            (signed("MinInt64", i64::MIN), signed("MaxInt64", i64::MAX))
        }
        _ => (None, None),
    }
}

fn is_unsigned(kind: BasicKind) -> bool {
    matches!(
        kind,
        BasicKind::Uint
            | BasicKind::Uint8
            | BasicKind::Uint16
            | BasicKind::Uint32
            | BasicKind::Uint64
            | BasicKind::Uintptr
    )
}

/// The basic kind under each term of `typ`'s type set, `None` for a term that
/// is not basic.
fn term_kinds(pass: &Pass<'_>, typ: TypeId) -> Vec<Option<BasicKind>> {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else { return Vec::new() };
    let arena = &artifacts.types;
    type_terms(pass, typ)
        .into_iter()
        .map(|t| match arena.get(t.underlying(arena)) {
            TypeData::Basic(b) => Some(b.kind()),
            _ => None,
        })
        .collect()
}

/// Whether `expr` is the selector `math.<name>`. Parentheses are not looked
/// through: upstream asserts `*ast.SelectorExpr` directly.
fn is_math_const(pass: &Pass<'_>, expr: &Expr, name: &str) -> bool {
    let Expr::SelectorExpr(sel) = expr else { return false };
    if sel.sel.name != name {
        return false;
    }
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else { return false };
    object_of(pass, &sel.sel)
        .and_then(|obj| obj.pkg(&artifacts.objects))
        .is_some_and(|pkg| artifacts.packages.get(pkg).path() == "math")
}

fn check(pass: &Pass<'_>, bin: &BinaryExpr, report: &mut impl FnMut(String)) {
    // `x <= y` is `y >= x`, and `x < y` is `y > x`.
    let (x, y, or_equal) = match bin.op {
        Token::GEQ => (&bin.x, &bin.y, true),
        Token::GTR => (&bin.x, &bin.y, false),
        Token::LEQ => (&bin.y, &bin.x, true),
        Token::LSS => (&bin.y, &bin.x, false),
        _ => return,
    };
    // Every message needs a literal or a selector on one side. We only check
    // for the math constants and integer literals, not for all constant
    // expressions: those may differ under different build tags.
    let candidate = |e: &Expr| matches!(e, Expr::SelectorExpr(_)) || is_integer_literal_syntax(e);
    if !candidate(x) && !candidate(y) {
        return;
    }
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return;
    };
    // The left operand as written, even when it is the constant.
    let Some(tav) = info.types.get(&bin.x.id()) else { return };
    let kinds = term_kinds(pass, tav.typ);
    let Some(&first) = kinds.first() else { return };
    // The message names `tx`, the operand's own type — `example.com/x.Level`
    // for a named type. staticcheck v0.7.0 (golangci-lint 2.12.2) formatted the
    // underlying basic instead (`uint32`); v0.8.1 (2.14.0) formats `tx`.
    let tx = || {
        type_string(&artifacts.types, &artifacts.objects, &artifacts.packages, tav.typ, None)
    };

    let all_unsigned = kinds.iter().all(|k| k.is_some_and(is_unsigned));
    if all_unsigned {
        if !or_equal && is_integer_literal(pass, x, 0) {
            report(format!("no value of type {} is less than 0", tx()));
        }
        if or_equal && is_integer_literal(pass, y, 0) {
            report(format!("every value of type {} is >= 0", tx()));
        }
    }

    // The core type. The rest is only relevant when the type set contains a
    // single underlying type: with `uint8 | uint16` the type checker rejects a
    // constant that does not fit both.
    let Some(kind) = first.filter(|_| kinds.iter().all(|k| *k == first)) else { return };
    let (min, max) = bounds(kind);
    let is = |e: &Expr, b: &Bound| {
        is_math_const(pass, e, b.name) || is_integer_literal_value(pass, e, &b.value)
    };
    if let Some(max) = &max {
        // Upstream says this of `x >= max` as well.
        if is(y, max) {
            report(format!("no value of type {} is greater than math.{}", tx(), max.name));
        }
        if or_equal && is(x, max) {
            report(format!("every value of type {} is <= math.{}", tx(), max.name));
        }
    }
    if let Some(min) = &min {
        if is(x, min) {
            report(format!("no value of type {} is less than math.{}", tx(), min.name));
        }
        if or_equal && is(y, min) {
            report(format!("every value of type {} is >= math.{}", tx(), min.name));
        }
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA4003 requires inspect analyzer".to_string())?
        .clone();
    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(BinaryExpr), pass.files(), |node| {
        let NodeRef::BinaryExpr(bin) = node else { return };
        check(pass, bin, &mut |msg| pending.push((bin.x.pos().0 as u32, msg)));
    });
    for (pos, msg) in pending { pass.report_unless_generated(pos, msg); }
    Ok(None)
}

fn sa4003_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4003",
        doc: "comparing unsigned values against negative values is pointless",
        url: "https://staticcheck.dev/docs/checks/#SA4003",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4003_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4003_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
