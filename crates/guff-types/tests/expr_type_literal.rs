//! A type literal (`[]int`, `map[K]V`, `chan T`, `func(…)`, `struct{…}`,
//! `interface{…}`) in expression position is a type operand: go/types'
//! `exprInternal` evaluates it with `check.typ` and gives it mode `typexpr`,
//! so `expr`'s `exclude` reports `[]int (type) is not an expression`, after
//! whatever the type itself reported (`undefined: undefined`, `invalid use
//! of [...] array`).
//!
//! Before the port, guff's `expr_internal` had no arm for these forms and
//! left the operand silently invalid: none of the fixture's "is not an
//! expression" lines were reported, nor the errors inside the broken types.
//!
//! `types_type_literal_expr.errs` is every error go1.27.1's go/types reports
//! for the fixture (`Config.Error`). Its neighbour-conversion function holds
//! one error (`func()(nil)` is a signature with result type `nil`); the last
//! function holds broken type literals in type position (`new([-1]int)`,
//! `[-1]struct{ P }(nil)`), which go/types reports once each and never as
//! "not an expression". `types_type_literal_expr_valid.go` holds the legal
//! forms (conversions, composite literals, `new`/`make`, method expressions
//! on type literals, type arguments, type switches): no errors on either side.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};

use guff_types::{Checker, Config};

fn errors(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    check
        .errors
        .iter()
        .flat_map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            let msg = format!("a.go:{}:{}: {}", p.line, p.column, e.msg);
            msg.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn type_literals_in_expression_position_are_not_expressions() {
    let got = errors(include_str!("testdata/types_type_literal_expr.go"));
    let want: Vec<String> = include_str!("testdata/types_type_literal_expr.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
    assert_eq!(got.len(), 79);
}

#[test]
fn type_literals_in_legal_positions_are_accepted() {
    let got = errors(include_str!("testdata/types_type_literal_expr_valid.go"));
    assert!(got.is_empty(), "{got:#?}");
}
