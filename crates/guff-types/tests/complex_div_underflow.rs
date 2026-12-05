//! Complex constant division: `binary`'s divisor-underflow check
//! (go.dev/issue/20227). A constant complex divisor whose squared real and
//! imaginary parts both round to zero is reported as a division by zero.
//!
//! Every fixture was produced by go1.27.1's go/types: `.errs` is each
//! reported error (`Config.Error`, `GoVersion` "go1.27"), `.types` the
//! recorded type and value (`Info.Types`) of each binary expression.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff::walk::{inspect, NodeRef};

use guff_types::{Checker, Config};

fn check(src: &str) -> (Checker, std::sync::Arc<FileSet>, File) {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);
    (check, fset, file)
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

#[test]
fn complex_divisor_underflow_matches_go_types() {
    assert_matches_go_types(
        include_str!("testdata/types_complex_div.go"),
        include_str!("testdata/types_complex_div.errs"),
        include_str!("testdata/types_complex_div.types"),
    );
}

/// big.Float's exponent is an int32: a constant float product past it
/// underflows to 0 or overflows to an unknown value (`constant result is
/// not representable`), which is what makes the divisor above vanish.
#[test]
fn float_exponent_range_matches_go_types() {
    assert_matches_go_types(
        include_str!("testdata/types_float_exp_range.go"),
        include_str!("testdata/types_float_exp_range.errs"),
        include_str!("testdata/types_float_exp_range.types"),
    );
}

/// Float literals parse as go/constant's `makeFloatFromLiteral` does: a
/// 512-bit big.Float first (`Float.scan`: exact mantissa, one rounding of
/// the `5^exp` product or quotient), an exact rational only when that float
/// is small, and `0` for one that underflowed (issue 20228). A literal past
/// the exponent range is a malformed constant.
#[test]
fn float_literals_match_go_types() {
    assert_matches_go_types(
        include_str!("testdata/types_float_literal.go"),
        include_str!("testdata/types_float_literal.errs"),
        include_str!("testdata/types_float_literal.types"),
    );
}

/// Hex floats and prefixed numbers scan as math/big does (`nat.scan` with
/// base 0, `scanExponent`): `0x1i`, `0b101i`, `0o17i` and a `_` right after
/// the base prefix (`0x_1f`, `0_17`) are numbers, not malformed constants.
/// A hex float goes through the same 512-bit `Float.scan` as a decimal one:
/// big.Float's int32 exponent range, one rounding of a long mantissa, and a
/// Float-kind rational only when the float is small (`smallFloat`'s
/// `MantExp`, so `0x1p4095` stays a float that cannot be shifted).
#[test]
fn hex_float_and_prefixed_literals_match_go_types() {
    assert_matches_go_types(
        include_str!("testdata/types_hex_float_literal.go"),
        include_str!("testdata/types_hex_float_literal.errs"),
        include_str!("testdata/types_hex_float_literal.types"),
    );
}

/// `constant.ToInt` of a float that is not an integer at 512 bits retries
/// at 508 bits, rounding toward zero and then away from zero, and takes the
/// first integer it gets: `3 + 5*2^-509` is 3, `3 - 7*2^-509` is 3, and
/// `2^511 - 1/2` truncates to `2^511 - 8`. Constant conversions, shift
/// operands and counts, and array lengths all go through it.
#[test]
fn to_int_directed_rounding_matches_go_types() {
    assert_matches_go_types(
        include_str!("testdata/types_to_int_round.go"),
        include_str!("testdata/types_to_int_round.errs"),
        include_str!("testdata/types_to_int_round.types"),
    );
}

fn assert_matches_go_types(src: &str, errs: &str, types: &str) {
    let (check, fset, file) = check(src);
    let got_errs: Vec<String> = check
        .errors
        .iter()
        .map(|e| {
            if e.pos == 0 {
                return format!("-: {}", e.msg);
            }
            let p = fset.position(Pos(e.pos as i64));
            format!("a.go:{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    assert_eq!(got_errs, lines(errs));

    let mut got = Vec::new();
    inspect(NodeRef::File(&file), |n| {
        let Some(NodeRef::BinaryExpr(b)) = n else {
            return true;
        };
        let p = fset.position(b.x.pos());
        let s = match check.info.types.get(&b.id) {
            Some(tv) => {
                let mut s = check.type_str(tv.typ);
                if let Some(v) = &tv.val {
                    s.push_str(" = ");
                    s.push_str(&v.exact_string());
                }
                s
            }
            None => "<none>".to_string(),
        };
        got.push(format!("{}:{} {}", p.line, p.column, s));
        true
    });
    assert_eq!(got, lines(types));
}
