//! `Checker.conversion`'s `cannot convert x to type T[: cause]` (go1.27.1
//! `conversions.go`): the cause from `assignableTo` (missing / pointer-receiver
//! / wrong-type methods, `need type assertion`, the type-parameter `cannot
//! assign … (in P)` chain), the type-parameter wrapping of `convertibleTo`
//! (`cannot convert V (in Vp) to type T (in Tp)` and the one-sided forms,
//! chained with `\n\t`), the constant-to-type-parameter causes (`overflows`,
//! `cannot convert … (in T)`, `does not contain specific types`) and the
//! slice → array version gates. Imported types are qualified as `q.T`.
//!
//! Expected lines are go1.27.1's go/types output (`types.Config{Error: …}`
//! collecting every error; source importer, module `example.com` with
//! packages `q` and `p`), sorted by position.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const DEP: &str = r#"package q

type T struct{}

func (*T) M() {}

type I interface{ M() }
"#;

const MAIN: &str = r#"package p

import "example.com/q"

type I interface{ M() }

type J interface{ M(int) }

type S struct{}

func (*S) M() {}

type W struct{}

func (W) M(string) {}

type A = q.T

func _(s S, w W, t q.T, a A, f float64, b bool, qi q.I) {
	_ = I(s)
	_ = J(w)
	_ = I(t)
	_ = J(a)
	_ = string(f)
	_ = int(b)
	_ = (*q.T)(qi)
	_ = []int("x")
}

func _[P ~int | ~string, Q ~[]byte | ~float64](p P, x Q) {
	_ = Q(p)
	_ = float64(p)
	_ = P(1.5)
}

func _[P ~int | ~bool](p P) {
	_ = string(p)
}

func _[T ~string](x []int) {
	_ = T(x)
}

func _[T interface{ ~int | ~int8 }]() {
	_ = T(300)
}

func _[T interface{ ~int | ~float64 }, U any]() {
	_ = T("s")
	_ = U(1)
	_ = T(1.5)
}

func _[T ~[]byte | ~[]rune | ~string]() {
	_ = T("ok")
}

func _[T interface{ ~int | ~string }, U interface{ ~[]T | ~float64 }](u U) {
	_ = T(u)
}

func _[T I](x int) {
	_ = T(x)
}

func _[T any](x int) {
	_ = T(x)
}

func _(x []int) {
	_ = [2]string(x)
	_ = struct{ a int }(x)
}
"#;

const VERSIONED: &str = r#"package p

func _(x []int) {
	_ = [2]int(x)
	_ = (*[2]int)(x)
}

func _[T ~[2]int | ~string](x []int) {
	_ = T(x)
}
"#;

fn check(src: &str, version: &str) -> Vec<String> {
    let parse = |fset: &std::sync::Arc<FileSet>, name: &str, src: &str| -> File {
        parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
    };
    let dep_fset = FileSet::new();
    let fset = FileSet::new();
    // The package's version (go.mod's `go` line): a `//go:build` version
    // below go1.21 is raised to go1.21 (`initFiles`), so it cannot gate go1.20.
    let mut check = Checker::new(Config { go_version: version.to_string(), ..Config::default() });
    check.add_dependency_source("example.com/q", vec![parse(&dep_fset, "q.go", DEP)]);
    let file = parse(&fset, "p.go", src);
    check.check_files(vec![file]);
    let mut got: Vec<(usize, usize, String)> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            (p.line as usize, p.column as usize, e.msg.clone())
        })
        .collect();
    got.sort();
    got.into_iter()
        .map(|(l, c, m)| format!("{}:{}: {}", l, c, m))
        .collect()
}

#[test]
fn conversion_errors_carry_go_types_cause() {
    let want = [
        "20:8: cannot convert s (variable of struct type S) to type I: S does not implement I (method M has pointer receiver)",
        "21:8: cannot convert w (variable of struct type W) to type J: W does not implement J (wrong type for method M)\n\t\thave M(string)\n\t\twant M(int)",
        "22:8: cannot convert t (variable of struct type q.T) to type I: q.T does not implement I (method M has pointer receiver)",
        "23:8: cannot convert a (variable of struct type A) to type J: q.T does not implement J (method M has pointer receiver)",
        "24:13: cannot convert f (variable of type float64) to type string",
        "25:10: cannot convert b (variable of type bool) to type int",
        "26:13: cannot convert qi (variable of interface type q.I) to type *q.T: need type assertion",
        "27:12: cannot convert \"x\" (untyped string constant) to type []int",
        "31:8: cannot convert p (variable of type P constrained by ~int | ~string) to type Q: cannot convert int (in P) to type []byte (in Q)",
        "32:14: cannot convert p (variable of type P constrained by ~int | ~string) to type float64: cannot convert string (in P) to type float64",
        "33:8: cannot convert 1.5 (untyped float value) to type P: cannot convert 1.5 (untyped float constant) to type int (in P)",
        "37:13: cannot convert p (variable of type P constrained by ~int | ~bool) to type string: cannot convert bool (in P) to type string",
        "41:8: cannot convert x (variable of type []int) to type T: cannot convert []int to type string (in T)\n\tcannot assign []int to string (in T)",
        "45:8: cannot convert 300 (untyped int value) to type T: constant 300 overflows int8 (in T)",
        "49:8: cannot convert \"s\" (untyped string value) to type T: cannot convert \"s\" (untyped string constant) to type int (in T)",
        "50:8: cannot convert 1 (untyped int value) to type U: U does not contain specific types",
        "51:8: cannot convert 1.5 (untyped float value) to type T: cannot convert 1.5 (untyped float constant) to type int (in T)",
        "59:8: cannot convert u (variable of type U constrained by interface{~[]T | ~float64}) to type T: cannot convert []T (in U) to type int (in T)",
        "63:8: cannot convert x (variable of type int) to type T",
        "67:8: cannot convert x (variable of type int) to type T",
        "71:16: cannot convert x (variable of type []int) to type [2]string",
        "72:22: cannot convert x (variable of type []int) to type struct{a int}",
    ];
    assert_eq!(check(MAIN, ""), want);
}

#[test]
fn slice_to_array_conversions_are_version_gated() {
    let want = [
        "4:13: cannot convert x (variable of type []int) to type [2]int: conversion of slice to array requires go1.20 or later",
        "9:8: cannot convert x (variable of type []int) to type T: cannot convert []int to type [2]int (in T)\n\tconversion of slice to array requires go1.20 or later",
    ];
    assert_eq!(check(VERSIONED, "go1.19"), want);
}
