//! go1.27 diagnostics that print an operand or a constant in
//! `go/types/index.go` (`cannot index %s` on a multi-index call target),
//! `conversions.go` (`cannot convert %s to type %s`), `expr.go`
//! (`typeAssertion`: impossible assertion / type switch case, with the
//! `missingMethod` causes incl. `V.m is a field` and `ambiguous selector V.m`)
//! and `literals.go` (`duplicate key %s in map literal`, which prints `x.val`).
//! Shapes: generic-looking calls on functions, variables, constants, struct
//! values and call results; conversions of variables, untyped constants of
//! each kind, nil, named constants, constant expressions, func values and
//! calls; assertions and type-switch cases (missing method, field, pointer
//! receiver, ambiguous selector, parenthesized operand, pointer case type);
//! duplicate map keys of string/int/float/complex/bool/rune kinds, named
//! string types, `any` keys, a truncated long string and a rounded fraction.
//! Expected lines are go1.27.1's go/types output, sorted by position.
//!
//! The `missingMethod` causes are qualified like the rest of the message
//! (go/types' `check.sprintf`): an imported type prints as `q.T3`, not by
//! its import path.
//!
//! Not covered: the `: cause` suffix of conversion errors — go/types adds it
//! for type-parameter targets (`: cannot convert 1.5 (untyped float constant)
//! to type int (in P)`) and from `convertibleTo` (`int(e)` with `e any`:
//! `: need type assertion`); guff's `convertible_to` does not produce causes
//! yet. `s[0, 1](1)` on a slice: go/types reports `more than one index`.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

type MyInt int
type S struct{ f int }
type G[T any] struct{ t T }
type I interface{ M() }
type J interface{ m() }
type K interface{ M(int) }
type T1 struct{}
type T2 struct{}
type T3 struct{ M int }
type T4 struct{}

func (T2) m()     {}
func (*T4) M()    {}
func (T1) N()     {}
func f() int      { return 0 }
func g(int) int   { return 0 }

const c3 = 3
const cs = "s"

func _(x int, s []int, fn func(int) int, gi G[int]) {
	_ = fn[int, string](1)
	_ = x[int, string](1)
	_ = c3[int, int](1)
	_ = gi[int, int](1)
	_ = f()[int, string](1)
}

func _(x int, s S, fn func(), p *int, b []byte, m map[string]int, ch chan int) {
	_ = int8(300)
	_ = string(s)
	_ = int(fn)
	_ = string(p)
	_ = []int(b)
	_ = int(nil)
	_ = S(x)
	_ = S(1)
	_ = S("a")
	_ = S(1.5)
	_ = int(m)
	_ = (*int)(&s)
	_ = int(ch)
	_ = MyInt(cs)
	_ = string(1.5)
	_ = int(f)
	_ = S(f())
	_ = S(c3)
	_ = S(cs + "x")
}

func _(i I, j J, k K, e any) {
	_ = i.(T1)
	_ = j.(T2)
	_ = k.(T1)
	_ = i.(T3)
	_ = i.(T4)
	_ = (i).(T1)
	_ = e.(T1)
	switch i.(type) {
	case T1, T3:
	case T4:
	}
	switch v := k.(type) {
	case T1:
		_ = v
	}
	switch (i).(type) {
	case *T1:
	}
}

const cf = 1.5
type MS string

func _() {
	_ = map[string]int{"a": 1, "a": 2}
	_ = map[string]int{cs: 1, "s": 2}
	_ = map[int]int{1: 1, 1: 2, c3: 3, 3: 4}
	_ = map[float64]int{1.5: 1, cf: 2, 3.0: 3, 3: 4}
	_ = map[complex128]int{1i: 1, 1i: 2}
	_ = map[MS]int{"x": 1, MS("x"): 2}
	_ = map[any]int{1: 1, 1: 2, "a": 1, "a": 2, MyInt(1): 1, 1.0: 2}
	_ = map[bool]int{true: 1, true: 2}
	_ = map[rune]int{'a': 1, 'a': 2, 97: 3}
	_ = map[string]int{"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa": 1, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa": 2}
	_ = map[float64]int{1e100: 1, 1e100: 2, 1.0/3: 1, 1.0/3: 2}
}

type A struct{}
type B struct{}
type AB struct {
	A
	B
}

func (A) M() {}
func (B) M() {}

func _(i I, e error) {
	_ = i.(AB)
	switch e.(type) {
	case AB, *AB, T1:
	}
	_ = e.(*T4)
}
"#;

fn check(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let f = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![f]);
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
fn index_conversion_assertion_and_map_key_errors_match_go_types() {
    let want = [
        "24:6: cannot index fn (variable of type func(int) int)",
        "25:6: cannot index x (variable of type int)",
        "26:6: cannot index c3 (untyped int constant 3)",
        "27:6: cannot index gi (variable of struct type G[int])",
        "28:6: cannot index f() (value of type int)",
        "32:11: constant 300 overflows int8",
        "33:13: cannot convert s (variable of struct type S) to type string",
        "34:10: cannot convert fn (variable of type func()) to type int",
        "35:13: cannot convert p (variable of type *int) to type string",
        "36:12: cannot convert b (variable of type []byte) to type []int",
        "37:10: cannot convert nil to type int",
        "38:8: cannot convert x (variable of type int) to type S",
        "39:8: cannot convert 1 (untyped int constant) to type S",
        "40:8: cannot convert \"a\" (untyped string constant) to type S",
        "41:8: cannot convert 1.5 (untyped float constant) to type S",
        "42:10: cannot convert m (variable of type map[string]int) to type int",
        "43:13: cannot convert &s (value of type *S) to type *int",
        "44:10: cannot convert ch (variable of type chan int) to type int",
        "45:12: cannot convert cs (untyped string constant \"s\") to type MyInt",
        "46:13: cannot convert 1.5 (untyped float constant) to type string",
        "47:10: cannot convert f (value of type func() int) to type int",
        "48:8: cannot convert f() (value of type int) to type S",
        "49:8: cannot convert c3 (untyped int constant 3) to type S",
        "50:8: cannot convert cs + \"x\" (untyped string constant \"sx\") to type S",
        "54:6: impossible type assertion: i.(T1)\n\tT1 does not implement I (missing method M)",
        "56:6: impossible type assertion: k.(T1)\n\tT1 does not implement K (missing method M)",
        "57:6: impossible type assertion: i.(T3)\n\tT3 does not implement I (T3.M is a field, not a method)",
        "58:6: impossible type assertion: i.(T4)\n\tT4 does not implement I (method M has pointer receiver)",
        "59:6: impossible type assertion: (i).(T1)\n\tT1 does not implement I (missing method M)",
        "62:7: impossible type switch case: T1\n\ti (variable of interface type I) cannot have dynamic type T1 (missing method M)",
        "62:11: impossible type switch case: T3\n\ti (variable of interface type I) cannot have dynamic type T3 (T3.M is a field, not a method)",
        "63:7: impossible type switch case: T4\n\ti (variable of interface type I) cannot have dynamic type T4 (method M has pointer receiver)",
        "66:7: impossible type switch case: T1\n\tk (variable of interface type K) cannot have dynamic type T1 (missing method M)",
        "70:7: impossible type switch case: *T1\n\t(i) (variable of interface type I) cannot have dynamic type *T1 (missing method M)",
        "78:29: duplicate key \"a\" in map literal",
        "79:28: duplicate key \"s\" in map literal",
        "80:24: duplicate key 1 in map literal",
        "80:37: duplicate key 3 in map literal",
        "81:30: duplicate key 1.5 in map literal",
        "81:45: duplicate key 3 in map literal",
        "82:32: duplicate key (0 + 1i) in map literal",
        "83:25: duplicate key \"x\" in map literal",
        "84:24: duplicate key 1 in map literal",
        "84:38: duplicate key \"a\" in map literal",
        "85:28: duplicate key true in map literal",
        "86:27: duplicate key 97 in map literal",
        "86:35: duplicate key 97 in map literal",
        "87:116: duplicate key \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa... in map literal",
        "88:52: duplicate key 0.333333 in map literal",
        "102:6: impossible type assertion: i.(AB)\n\tAB does not implement I (ambiguous selector AB.M)",
        "104:7: impossible type switch case: AB\n\te (variable of interface type error) cannot have dynamic type AB (missing method Error)",
        "104:11: impossible type switch case: *AB\n\te (variable of interface type error) cannot have dynamic type *AB (missing method Error)",
        "104:16: impossible type switch case: T1\n\te (variable of interface type error) cannot have dynamic type T1 (missing method Error)",
        "106:6: impossible type assertion: e.(*T4)\n\t*T4 does not implement error (missing method Error)",
    ];
    assert_eq!(check(SRC), want);
}

const DEP: &str = r#"package q

type T3 struct{ M int }
type A struct{}
type B struct{}
type AB struct {
	A
	B
}

func (A) M() {}
func (B) M() {}

type W struct{}

func (W) M(int) {}

type G[T any] struct{ M T }
"#;

const MAIN: &str = r#"package p

import "example.com/q"

type I interface{ M() }

type L struct{}

func (L) M(x q.W) {}

func _(i I) {
	_ = i.(q.T3)
	_ = i.(q.AB)
	_ = i.(q.W)
	_ = i.(q.G[q.W])
	switch i.(type) {
	case q.T3:
	}
}

type J interface{ M(q.T3) }

func _(j J) {
	_ = j.(L)
}
"#;

#[test]
fn missing_method_causes_use_the_checker_qualifier() {
    let parse = |fset: &std::sync::Arc<FileSet>, name: &str, src: &str| -> File {
        parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
    };
    let dep_fset = FileSet::new();
    let fset = FileSet::new();
    let mut check = Checker::new(Config::default());
    check.add_dependency_source("example.com/q", vec![parse(&dep_fset, "q.go", DEP)]);
    check.check_files(vec![parse(&fset, "p.go", MAIN)]);
    let mut got: Vec<(usize, usize, String)> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            (p.line as usize, p.column as usize, e.msg.clone())
        })
        .collect();
    got.sort();
    let got: Vec<String> = got
        .into_iter()
        .map(|(l, c, m)| format!("{}:{}: {}", l, c, m))
        .collect();
    let want = [
        "12:6: impossible type assertion: i.(q.T3)\n\tq.T3 does not implement I (q.T3.M is a field, not a method)",
        "13:6: impossible type assertion: i.(q.AB)\n\tq.AB does not implement I (ambiguous selector q.AB.M)",
        "14:6: impossible type assertion: i.(q.W)\n\tq.W does not implement I (wrong type for method M)\n\t\thave M(int)\n\t\twant M()",
        "15:6: impossible type assertion: i.(q.G[q.W])\n\tq.G[q.W] does not implement I (q.G[q.W].M is a field, not a method)",
        "17:7: impossible type switch case: q.T3\n\ti (variable of interface type I) cannot have dynamic type q.T3 (q.T3.M is a field, not a method)",
        "24:6: impossible type assertion: j.(L)\n\tL does not implement J (wrong type for method M)\n\t\thave M(q.W)\n\t\twant M(q.T3)",
    ];
    assert_eq!(got, want);
}

/// A type parameter is always an interface to `assertableTo` (`under(R)` is
/// `tpar.iface()`), even when its constraint is a bare type: `case R:` and
/// `x.(R)` are never impossible. guff used to see the type parameter itself
/// for a non-interface constraint and reported every such case, making the
/// package ill-typed. Measured with go1.27.1 (`go vet`): only the T1 case.
const TPARAM_SRC: &str = r#"package p

type t1 struct{}
type t2 int
type t3 = t1

type I interface{ m() }

func f1[R t1](i I) {
	switch i.(type) {
	case R:
	}
	_ = i.(R)
}

func f2[R *t1](i I) {
	switch i.(type) {
	case R:
	}
}

func f3[R t2](i I) { _ = i.(R) }

func f4[R t3](i I) {
	switch i.(type) {
	case R:
	}
}

func f5[R []int](i any) { _, _ = i.(R) }

type G[R t2] struct{}

func (G[R]) g(i I) {
	switch i.(type) {
	case R:
	}
}

type T1 struct{}

func f6[R t1](i I) {
	switch i.(type) {
	case R, T1:
	}
}
"#;

#[test]
fn type_parameter_with_non_interface_constraint_is_assertable() {
    assert_eq!(
        check(TPARAM_SRC),
        vec!["44:10: impossible type switch case: T1\n\ti (variable of interface type I) cannot have dynamic type T1 (missing method m)".to_string()]
    );
}
