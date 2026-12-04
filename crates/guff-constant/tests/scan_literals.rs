//! `make_from_literal` for number literals against go1.27.1's
//! `constant.MakeFromLiteral`: which spellings scan (math/big's `nat.scan`
//! with base 0 and `scanExponent`: base prefixes, `_` placement, a radix
//! point in any base), the 512-bit `Float.scan` (big.Float's int32 exponent
//! range, one rounding), and when the result is a Float-kind rational
//! (`smallFloat`). `scan_literals.txt` holds one literal per line (`INT:`
//! marks an integer literal, a trailing `i` an imaginary one);
//! `scan_literals.golden` is go/constant's `lit Kind ExactString` for each,
//! long values shortened to their length and last 40 characters.

use guff::token::Token;
use guff_constant::make_from_literal;

fn describe(lit: &str) -> String {
    let (text, tok) = if let Some(l) = lit.strip_prefix("INT:") {
        (l, Token::INT)
    } else if lit.ends_with('i') {
        (lit, Token::IMAG)
    } else {
        (lit, Token::FLOAT)
    };
    let v = make_from_literal(text, tok, 0);
    let mut s = v.exact_string();
    if s.len() > 200 {
        s = format!("<{} chars>{}", s.len(), &s[s.len() - 40..]);
    }
    format!("{} {:?} {}", text, v.kind(), s)
}

#[test]
fn number_literals_match_go_constant() {
    let lits = include_str!("testdata/scan_literals.txt");
    let want = include_str!("testdata/scan_literals.golden");
    let got: Vec<String> = lits.lines().map(describe).collect();
    let want: Vec<&str> = want.lines().collect();
    assert_eq!(got.len(), 119);
    assert_eq!(got, want);
}

/// `Float64Val` / `Float32Val` / `String` round once to the nearest float
/// (ties to even) including subnormals, as big.Float's and big.Rat's
/// `Float64` do. Expected values are go1.27.1's (`%b` of each result).
#[test]
fn float_vals_round_like_go() {
    use guff_constant::{binary_op, float32_val, float64_val};
    let f = |l: &str| make_from_literal(l, Token::FLOAT, 0);
    let bits64 = |l: &str| {
        let (x, exact) = float64_val(&f(l));
        (x.to_bits(), exact)
    };
    let bits32 = |l: &str| {
        let (x, exact) = float32_val(&f(l));
        (x.to_bits(), exact)
    };
    assert_eq!(bits64("0x1.8p-1075"), (1, false));
    assert_eq!(bits64("0x1p-1075"), (0, false));
    assert_eq!(bits64("0x1.0000000000001p-1075"), (1, false));
    assert_eq!(bits64("0x1.fffffffffffff8p-1023"), (1 << 52, false));
    assert_eq!(bits64("0x1.fffffffffffff8p1023"), (f64::INFINITY.to_bits(), false));
    assert_eq!(bits64("1e-400"), (0, false));
    assert_eq!(bits32("0x1.8p-150"), (1, false));
    assert_eq!(bits32("0x1p-150"), (0, false));
    assert_eq!(bits32("0x1.fffffffffffff8p-1023"), (0, false));
    assert_eq!(f("0x1.8p-1075").go_string(), "4.94066e-324");
    assert_eq!(f("0x1p-150").go_string(), "7.00649e-46");
    assert_eq!(f("1e-400").go_string(), "1e-400");
    assert_eq!(f("0x1p-1075").go_string(), "2.47033e-324");
    assert_eq!(f("0x1.8p-150").go_string(), "1.05097e-45");
    // quotToFloat64 below half the smallest subnormal: 0, exact when the
    // quotient fits 53 bits.
    assert_eq!(bits64("0x1p-1076"), (0, true));
    assert_eq!(bits64("0x3p-1077"), (0, true));
    assert_eq!(bits64("0x1p-2000"), (0, true));
    assert_eq!(bits64("0x1p-1075"), (0, false));
    // Integers past 512 bits are rounded to the 512-bit float first.
    let two = |e: usize| dashu::integer::IBig::ONE << e;
    let big = |x: dashu::integer::IBig| {
        let (f, exact) = float64_val(&guff_constant::make(guff_constant::ValRepr::Int(x)));
        (f.to_bits(), exact)
    };
    assert_eq!(big(two(600) + two(547) + two(88)), ((1023u64 + 600) << 52, false));
    assert_eq!(big(two(600) + dashu::integer::IBig::ONE), ((1023u64 + 600) << 52, true));
    // ratVal.String asks IsInt of the rounded float: 1000001 + 2^-600 is
    // the integer 1000001 at 512 bits, so `%.6g` stands.
    let lit = format!("0xf4241.{}1p0", "0".repeat(149));
    assert_eq!(f(&lit).go_string(), "1e+06");
    let prod = binary_op(f("0x1p5000"), Token::MUL, f("0x1.8p-6075"));
    assert_eq!(float64_val(&prod).0.to_bits(), 1);
    assert_eq!(prod.go_string(), "4.94066e-324");
}
