//! go1.27 `operandString` in expression and type-expression diagnostics
//! (`go/types/expr.go`, `typexpr.go`): every `%s` there is the operand `x`.
//! Shapes: pointer indirection of variables / calls / constants / nil /
//! type parameters (non-pointer term first or last, differing bases, empty
//! type set), type assertions on non-interfaces and type parameters, explicit
//! instantiation of non-generic values, identifiers used as types (each
//! `objectKind`), selectors used as types, and array lengths (undefined,
//! non-constant, negative, overflowing, non-integer, typed constants).
//! Expected lines are go1.27.1's go/types output, sorted by position.
//!
//! Not covered: `[unsafe.Sizeof]int` — go/types reports "must be called" from
//! the `exclude` at the end of `Checker.expr`, which guff does not apply there.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

import "unsafe"

type MyInt int
type S struct{ f int }
type G[T any] struct{ t T }

func f() int { return 0 }
func h()     {}

const c3 = 3
const cf = 1.5
const cs = "s"

var pv int

func _(x int, m MyInt, s S, g G[int], fn func()) {
	_ = f[int, string]
	_ = x[int, string]
	_ = *x
	_ = *m
	_ = *s
	_ = *g
	_ = *f()
	_ = *(x + 1)
	_ = *1
	_ = *c3
	_ = *nil
	_ = *fn
	_ = x.(int)
	_ = m.(int)
	_ = f().(int)
	_ = c3.(int)
	_ = nil.(int)
	_ = (x).(int)
}

func _[P any](x P) {
	_ = *x
	_ = x.(int)
}

func _[P ~*int | ~*string](x P) {
	_ = *x
}

func _[P ~*int | ~int](x P) {
	_ = *x
}

func _[P ~int | ~*int](x P) {
	_ = *x
}

func _[P ~*int | ~*string | ~int](x P) {
	_ = *x
}

func _(v int) {
	var _ v
	var _ pv
	var _ c3
	var _ f
	var _ len
	var _ nil
	var _ unsafe.Sizeof
	var _ unsafe.Pointer
	var _ [v]int
	var _ [pv]int
	var _ [f()]int
	var _ [cf]int
	var _ [cs]int
	var _ [-1]int
	var _ [c3 - 4]int
	var _ [1 << 70]int
	var _ [99999999999999999999]int
	var _ [MyInt(-1)]int
	var _ [1.0]int
	var _ [2.5]int
	var _ [len("ab")]int
	var _ [len(cs) - 3]int
	var _ [undefinedN]int
	var _ [true]int
	var _ [x.y]int
}

type T1 [undefinedM]int
type T2[P any] [P]int
"#;

const SRC2: &str = r#"package p

import "unsafe"

type T struct{ f int }

func (t T) m() {}

type E interface {
	int
	string
}

func _[P E](x P) {
	_ = *x
}

func (t T) _() (r int) {
	var lv int
	var _ lv
	var _ r
	var _ t
	var _ unsafe
	var _ T.m
	var _ t.f
	var _ [lv]int
	var _ [t.f]int
	var _ [unsafe.Sizeof(lv)]int
	var _ [len]int
	var _ [T]int
	var _ [(c)]int
	var _ [byte(300)]int
	return
}

const c = -2

type B = byte

func _(b B, p *int, q **int) {
	_ = b.(int)
	_ = **p
	_ = *q
	_ = p.(int)
	_ = *unsafe.Pointer(p)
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
fn expr_and_type_errors_render_the_operand() {
    let want = [
        "19:6: cannot index f (value of type func() int)",
        "20:6: cannot index x (variable of type int)",
        "21:7: invalid operation: cannot indirect x (variable of type int)",
        "22:7: invalid operation: cannot indirect m (variable of int type MyInt)",
        "23:7: invalid operation: cannot indirect s (variable of struct type S)",
        "24:7: invalid operation: cannot indirect g (variable of struct type G[int])",
        "25:7: invalid operation: cannot indirect f() (value of type int)",
        "26:7: invalid operation: cannot indirect (x + 1) (value of type int)",
        "27:7: invalid operation: cannot indirect 1 (untyped int constant)",
        "28:7: invalid operation: cannot indirect c3 (untyped int constant 3)",
        "29:7: invalid operation: cannot indirect nil",
        "30:7: invalid operation: cannot indirect fn (variable of type func())",
        "31:6: invalid operation: x (variable of type int) is not an interface",
        "32:6: invalid operation: m (variable of int type MyInt) is not an interface",
        "33:6: invalid operation: f() (value of type int) is not an interface",
        "34:6: invalid operation: c3 (untyped int constant 3) is not an interface",
        "35:6: invalid operation: nil is not an interface",
        "36:6: invalid operation: (x) (variable of type int) is not an interface",
        "40:7: invalid operation: cannot indirect x (variable of type P constrained by any)",
        "41:6: invalid operation: cannot use type assertion on type parameter value x (variable of type P constrained by any)",
        "45:7: invalid operation: pointers of x (variable of type P constrained by ~*int | ~*string) must have identical base types",
        "49:7: invalid operation: cannot indirect x (variable of type P constrained by ~*int | ~int)",
        "53:7: invalid operation: cannot indirect x (variable of type P constrained by ~int | ~*int)",
        "57:7: invalid operation: pointers of x (variable of type P constrained by ~*int | ~*string | ~int) must have identical base types",
        "61:8: v (parameter) is not a type",
        "62:8: pv (package-level variable) is not a type",
        "63:8: c3 (constant) is not a type",
        "64:8: f (function) is not a type",
        "65:8: len (built-in function) is not a type",
        "66:8: nil (untyped nil) is not a type",
        "67:8: unsafe.Sizeof (built-in) is not a type",
        "69:9: invalid array length v",
        "70:9: invalid array length pv",
        "71:9: array length f() (value of type int) must be constant",
        "72:9: array length cf (untyped float constant 1.5) must be integer",
        "73:9: array length cs (untyped string constant \"s\") must be integer",
        "74:9: invalid array length -1 (untyped int constant)",
        "75:9: invalid array length c3 - 4 (untyped int constant -1)",
        "76:9: invalid array length 1 << 70 (untyped int constant 1180591620717411303424)",
        "77:9: invalid array length 99999999999999999999 (untyped int constant)",
        "78:9: invalid array length MyInt(-1) (constant -1 of int type MyInt)",
        "80:9: array length 2.5 (untyped float constant) must be integer",
        "82:9: invalid array length len(cs) - 3 (constant -2 of type int)",
        "83:9: undefined array length undefinedN or missing type constraint",
        "84:9: array length true (untyped bool constant) must be integer",
        "85:9: undefined: x",
        "88:10: undefined array length undefinedM or missing type constraint",
        "89:17: invalid array length P",
    ];
    assert_eq!(check(SRC), want);
}

#[test]
fn object_kinds_and_more_operand_shapes() {
    let want = [
        "15:7: invalid operation: cannot indirect x (variable of type P constrained by E with empty type set)",
        "20:8: lv (local variable) is not a type",
        "21:8: r (result variable) is not a type",
        "22:8: t (receiver) is not a type",
        "23:8: unsafe (package name) is not a type",
        "24:10: T.m is not a type",
        "25:10: t.f is not a type",
        "26:9: invalid array length lv",
        "27:9: array length t.f (variable of type int) must be constant",
        "29:9: invalid array length len",
        "30:9: invalid array length T",
        "31:9: invalid array length (c) (untyped int constant -2)",
        "32:14: constant 300 overflows byte",
        "41:6: invalid operation: b (variable of byte type B) is not an interface",
        "42:7: invalid operation: cannot indirect *p (variable of type int)",
        "44:6: invalid operation: p (variable of type *int) is not an interface",
        "45:7: invalid operation: cannot indirect unsafe.Pointer(p) (value of type unsafe.Pointer)",
    ];
    assert_eq!(check(SRC2), want);
}

/// go/types marks a dot-import used only after the not-a-type early return.
#[test]
fn dot_imported_non_type_leaves_the_import_unused() {
    let want = [
        "3:8: \"unsafe\" imported and not used",
        "5:7: Sizeof (built-in function) is not a type",
    ];
    assert_eq!(check("package p\n\nimport . \"unsafe\"\n\nvar _ Sizeof\n"), want);
}
