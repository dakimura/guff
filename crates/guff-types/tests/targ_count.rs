//! Type instances with the wrong number of type arguments (`G2[C]` for
//! `G2[P, Q any]`). go/types builds a *named* instance regardless — its
//! underlying is `Typ[Invalid]` (`Named.expandRHS`) — and checks the count
//! in `instantiatedType`'s deferred closure, so the use of the instance is
//! checked (and reported) first: `G2[C](nil)` is `cannot convert nil to type
//! G2[C]`, then `not enough type arguments for type G2: have 1, want 2`. An
//! *alias* instance checks the count eagerly and is `Typ[Invalid]`. guff made
//! every such instance `Typ[Invalid]` and reported the count at once, which
//! dropped the use's error and reordered the rest.
//!
//! Substituting into such an instance yields `Typ[Invalid]` (`subst`'s
//! `*Named` case), so a constraint that mentions one fails `verify` only
//! with a follow-on (`invalid type`) error, which is dropped; explicit
//! function instantiation verifies lazily (`instantiateSignature`), as type
//! instantiation does.
//!
//! Every expectation was measured with go1.27.1's go/types (a small main that
//! prints every `types.Error`; first line of each message); the positions
//! of failed inferences are the compiler's, a call's `(`.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

/// Every error as `line:col: msg` (first line of the message).
fn errors(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg.split('\n').next().unwrap())
        })
        .collect()
}

/// The instance in each position: conversion (nil and a value, too few and
/// too many), variable type, composite literal, `new`, `*G`, result type,
/// type switch case, struct field; a non-generic type indexed; an alias
/// instance (eager); a generic function with too many type arguments; and
/// the valid neighbours (right count), which report nothing.
#[test]
fn wrong_count_in_each_context() {
    let src = r#"package p

type C int
type G2[P, Q any] int
type G1[P any] struct{ f P }
type N int
type A2[P, Q any] = []P

func f1[P any]() {}

var x int

func _() {
	_ = G2[C](nil)
	_ = G2[C](x)
	_ = G1[C, C](x)
	_ = G2[C, C, C](nil)
	var _ G2[C]
	_ = G1[C, C]{}
	_ = new(G2[C])
	_ = N[int](x)
	var _ N[int]
	var _ A2[C]
	_ = A2[C, C, C]{}
	_ = (*G2[C])(nil)
	f1[C, C]()
	_ = f1[C, C]
	var _ G2[C, C]
	_ = G2[C, C](x)
}

func r1() G2[C] { return 0 }



func _(v any) {
	switch v.(type) {
	case G2[C]:
	}
}

type S struct{ a G1[C, C] }
"#;
    assert_eq!(
        errors(src),
        vec![
            "42:18: too many type arguments for type G1: have 2, want 1",
            "14:12: cannot convert nil to type G2[C]",
            "14:6: not enough type arguments for type G2: have 1, want 2",
            "15:12: cannot convert x (variable of type int) to type G2[C]",
            "15:6: not enough type arguments for type G2: have 1, want 2",
            "16:15: cannot convert x (variable of type int) to type G1[C, C]",
            "16:6: too many type arguments for type G1: have 2, want 1",
            "17:18: cannot convert nil to type G2[C, C, C]",
            "17:6: too many type arguments for type G2: have 3, want 2",
            "18:8: not enough type arguments for type G2: have 1, want 2",
            "19:6: too many type arguments for type G1: have 2, want 1",
            "20:10: not enough type arguments for type G2: have 1, want 2",
            "21:6: invalid operation: N[int] (N is not a generic type)",
            "22:8: invalid operation: N[int] (N is not a generic type)",
            "23:8: not enough type arguments for type A2: have 1, want 2",
            "24:6: too many type arguments for type A2: have 3, want 2",
            "25:8: not enough type arguments for type G2: have 1, want 2",
            "26:8: got 2 type arguments but want 1",
            "27:12: got 2 type arguments but want 1",
            "32:11: not enough type arguments for type G2: have 1, want 2",
            "32:26: cannot use 0 (untyped int constant) as G2[C] value in return statement",
            "38:7: not enough type arguments for type G2: have 1, want 2",
        ]
    );
}

/// A named instance with the wrong count is still a type: its methods are
/// found, fields are not (invalid underlying), assignment to and from it is
/// checked, and it can be a type argument, an embedded field, a type
/// definition's RHS and an alias target. Each spelling reports its count
/// once, in source order of the deferred checks.
#[test]
fn wrong_count_instance_flows_on() {
    let src = r#"package p

type C int
type G2[P, Q any] struct{ f P }
type G1[P any] struct{ f P }

func (G2[P, Q]) m() int { return 0 }
func (*G1[P]) n() P { var z P; return z }

type I interface{ m() int }

type T1 G2[C]
type T2 struct{ G2[C] }
type T3 = G2[C]
type T4 []G1[C, C]

func g[P any](P) {}

func _() {
	var v G2[C]
	_ = v.m()
	_ = v.f
	var w G1[C, C]
	_ = w.n()
	_ = w == w
	var _ I = v
	var t T1
	_ = t.f
	var t2 T2
	_ = t2.m()
	_ = t2.f
	var t3 T3
	t3 = v
	_ = t3
	g(v)
	g[G2[C]](v)
	var u G2[C, C]
	v = u
	for range w {
	}
	_ = T4{}
	_ = len(T4{})
	_ = *new(G2[C])
	_ = &G2[C]{}
	_ = &G2[C]{f: 1}
	_ = []G2[C]{{}, {f: 1}}
	_ = map[G2[C]]int{}
}

func h[P any]() {
	var _ G2[P]
	_ = G1[P, P](nil)
}

func (G2[P]) k() {}
"#;
    assert_eq!(
        errors(src),
        vec![
            "55:7: receiver declares 1 type parameter, but receiver base type declares 2",
            "12:9: not enough type arguments for type G2: have 1, want 2",
            "13:17: not enough type arguments for type G2: have 1, want 2",
            "15:11: too many type arguments for type G1: have 2, want 1",
            "14:11: not enough type arguments for type G2: have 1, want 2",
            "20:8: not enough type arguments for type G2: have 1, want 2",
            "23:8: too many type arguments for type G1: have 2, want 1",
            "31:9: t2.f undefined (type T2 has no field or method f)",
            "36:4: not enough type arguments for type G2: have 1, want 2",
            "38:6: cannot use u (variable of struct type G2[C, C]) as G2[C] value in assignment",
            "43:11: not enough type arguments for type G2: have 1, want 2",
            "44:7: not enough type arguments for type G2: have 1, want 2",
            "45:7: not enough type arguments for type G2: have 1, want 2",
            "46:8: not enough type arguments for type G2: have 1, want 2",
            "47:10: not enough type arguments for type G2: have 1, want 2",
            "51:8: not enough type arguments for type G2: have 1, want 2",
            "52:15: cannot convert nil to type G1[P, P]",
            "52:6: too many type arguments for type G1: have 2, want 1",
        ]
    );
}

/// A constraint that mentions a wrong-count instance substitutes it to
/// `invalid type`, so a type argument that fails it is not reported (named
/// generic constraint, inline constraint, generic function). A non-generic
/// constraint is not substituted and reports the failure. A composite
/// literal of a named type with an invalid underlying reports nothing more.
#[test]
fn wrong_count_in_a_constraint_is_a_follow_on() {
    let src = r#"package p

type T2[A any] int

type Y int

func (Y) M() int { return 0 }

type K1[U interface{ M() T2[U, int] }] int

var _ K1[Y]

type I[U any] interface{ M() T2[U, int] }
type K2[U I[U]] int

var _ K2[Y]

func f[U interface{ M() T2[int, int] }]() {}

var _ = f[Y]

type J interface{ M() T2[int, int] }
type K3[U J] int

var _ K3[Y]

type Z int

func (Z) M() T2[int] { return 0 }

var _ J = Z(0)

type U1 undefined
type L struct{}

var _ = U1{}
var _ = L{}
"#;
    assert_eq!(
        errors(src),
        vec![
            "33:9: undefined: undefined",
            "31:11: cannot use Z(0) (constant 0 of int type Z) as J value in variable declaration: Z does not implement J (wrong type for method M)",
            "9:26: too many type arguments for type T2: have 2, want 1",
            "13:30: too many type arguments for type T2: have 2, want 1",
            "22:23: too many type arguments for type T2: have 2, want 1",
            "18:25: too many type arguments for type T2: have 2, want 1",
            "25:10: Y does not satisfy J (wrong type for method M)",
        ]
    );
}

/// Calls whose type arguments are (partly) inferred check the constraint
/// during inference, at once: the failure against a constraint with a
/// wrong-count instance is reported (it is the first error) with
/// `invalid type` in place of the instance, before the deferred count error.
/// A generic function passed as an argument reports nothing; constraint
/// failures without such an instance keep their place.
#[test]
fn wrong_count_constraint_in_inferred_calls() {
    let src = r#"package p

type T2[A any] int
type Y int

func (Y) M() int { return 0 }

var _ = f(Y(0))

func f[U interface{ M() T2[int, int] }](U) int { return 0 }

func h(func(Y) int) {}

func _() { h(f) }

func g[P interface{ M() int }](P) int { return 0 }

type Z int

var _ = g(Z(0))

func k(func(Z) int) {}

func _() { k(g) }
"#;
    assert_eq!(
        errors(src),
        vec![
            "8:10: in call to f, U (type Y) does not satisfy interface{M() invalid type} (wrong type for method M)",
            "20:10: in call to g, P (type Z) does not satisfy interface{M() int} (missing method M)",
            "10:25: too many type arguments for type T2: have 2, want 1",
            "24:13: in call to k, P (type Z) does not satisfy interface{M() int} (missing method M)",
        ]
    );
}

/// Fully explicit instantiation (`f[Y](…)`, `f[Y]` as an argument, `f2[Y, int]`)
/// verifies lazily, after the count error, so the failure is dropped; a
/// partial list (`f2[Y](…)`) infers the rest and reports at once.
#[test]
fn wrong_count_constraint_in_explicit_instantiations() {
    let src = r#"package p

type T2[A any] int
type Y int

func (Y) M() int { return 0 }

var _ = f[Y](Y(0))

var _ = f2[Y](Y(0), 1)

func f[U interface{ M() T2[int, int] }](U) int { return 0 }

func f2[U interface{ M() T2[int, int] }, V any](U, V) int { return 0 }

func h(func(Y) int) {}

func _() { h(f[Y]) }

func _() { _ = f2[Y, int] }
"#;
    assert_eq!(
        errors(src),
        vec![
            "10:14: in call to f2[Y], U (type Y) does not satisfy interface{M() invalid type} (wrong type for method M)",
            "12:25: too many type arguments for type T2: have 2, want 1",
            "14:26: too many type arguments for type T2: have 2, want 1",
        ]
    );
}
