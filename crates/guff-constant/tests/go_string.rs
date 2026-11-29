//! `Value::go_string` is Go's `constant.Value.String()`: floats and
//! fractions print with `%.6g`, falling back to the shortest `%g` when a
//! non-integer would otherwise look like one. Expected strings are go1.27.1's
//! `constant.MakeFromLiteral(lit, token.FLOAT, 0).String()` (and its negation).

use guff::token::Token;
use guff_constant::{binary_op, make_from_literal, make_int64, unary_op};

#[test]
fn float_literals_print_like_go() {
    let cases: &[(&str, &str)] = &[
        ("1.5", "1.5"),
        ("-1.5", "-1.5"),
        ("1e30", "1e+30"),
        ("-1e30", "-1e+30"),
        ("2.5e-3", "0.0025"),
        ("-2.5e-3", "-0.0025"),
        ("0.1", "0.1"),
        ("-0.1", "-0.1"),
        ("123456.7", "123456.7"),
        ("-123456.7", "-123456.7"),
        ("1234567.0", "1.23457e+06"),
        ("-1234567.0", "-1.23457e+06"),
        ("1000000.5", "1.0000005e+06"),
        ("-1000000.5", "-1.0000005e+06"),
        ("1e-5", "1e-05"),
        ("-1e-5", "-1e-05"),
        ("0.0001", "0.0001"),
        ("-0.0001", "-0.0001"),
        ("123456789.0", "1.23457e+08"),
        ("-123456789.0", "-1.23457e+08"),
        ("3.14159265358979", "3.14159"),
        ("-3.14159265358979", "-3.14159"),
        ("1e300", "1e+300"),
        ("-1e300", "-1e+300"),
        ("1e-300", "1e-300"),
        ("-1e-300", "-1e-300"),
        ("7.0", "7"),
        ("-7.0", "-7"),
        ("100000.0", "100000"),
        ("-100000.0", "-100000"),
        ("1000000.0", "1e+06"),
        ("-1000000.0", "-1e+06"),
        ("0.00001234", "1.234e-05"),
        ("-0.00001234", "-1.234e-05"),
        ("999999.5", "999999.5"),
        ("-999999.5", "-999999.5"),
        ("9999995.0", "1e+07"),
        ("-9999995.0", "-1e+07"),
        ("0.0", "0"),
        ("-0.0", "0"),
        ("1e6", "1e+06"),
        ("-1e6", "-1e+06"),
        ("12345.678901", "12345.7"),
        ("-12345.678901", "-12345.7"),
    ];
    let mut bad = Vec::new();
    for &(lit, want) in cases {
        let v = match lit.strip_prefix('-') {
            Some(l) => unary_op(Token::SUB, make_from_literal(l, Token::FLOAT, 0), 0),
            None => make_from_literal(lit, Token::FLOAT, 0),
        };
        let got = v.go_string();
        if got != want {
            bad.push(format!("{lit}: got {got}, want {want}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn fractions_and_complex_print_like_go() {
    let third = binary_op(make_int64(1), Token::QUO, make_int64(3));
    assert_eq!(third.go_string(), "0.333333");
    let c = binary_op(
        make_from_literal("1.5", Token::FLOAT, 0),
        Token::ADD,
        make_from_literal("2.5i", Token::IMAG, 0),
    );
    assert_eq!(c.go_string(), "(1.5 + 2.5i)");
}
