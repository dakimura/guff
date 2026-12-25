//! go1.27 `operandString` in index and slice diagnostics (`go/types/index.go`):
//! every `%s` there is the operand `x`, rendered as `expr (mode of type T)`.
//! Shapes: variables of basic / named / struct / func / alias / pointer / chan /
//! interface / generic-instance types, call results, untyped constants, nil,
//! parenthesised and binary expressions, literals, func values, unaddressable
//! arrays, constant indices (negative, non-integer, overflow, long strings,
//! floats) and type parameters (no core type, different underlying types,
//! empty type set). Expected lines are go1.27.1's go/types output.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

type MyInt int
type S struct{ f int }
type F func()
type A = MyInt
type G[T any] struct{ t T }

func f() int { return 0 }

const big = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

func ar() [3]int { return [3]int{} }

func _(x int, m MyInt, s S, fn F, a A, p *int, c chan int, i interface{}, b bool, g G[int]) {
	_ = x[0]
	_ = m[0]
	_ = s[0]
	_ = fn[0]
	_ = a[0]
	_ = p[0]
	_ = c[0]
	_ = i[0]
	_ = b[0]
	_ = g[0]
	_ = f()[0]
	_ = 1[0]
	_ = 1.5[0]
	_ = true[0]
	_ = nil[0]
	_ = (x + 1)[0]
	_ = struct{}{}[0]
	_ = func() {}[0]
	_ = f[0]
	_ = x[1:2]
	_ = m[1:2]
	_ = s[1:]
	_ = ar()[1:2]
	_ = f()[:]
	_ = 1[:]
	_ = (x)[:]
	_ = p[:]
}

const c3 = 3

func _(a []int, s string, arr [3]int, m map[string]int, fl float64) {
	_ = a[1.5]
	_ = a["s"]
	_ = a[-1]
	_ = a[fl]
	_ = a[c3-4]
	_ = a[1<<70]
	_ = a[true]
	_ = a[big]
	_ = s[-1]
	_ = a[-1:]
	_ = a[:"x"]
	_ = a[1.5:]
	_ = arr[-1]
	_ = a[1e30]
	_ = a[2.5e-3]
	_ = a[3/2.0]
	_ = make([]int, -1)
}

func _[T any](x T) {
	_ = x[0]
	_ = x[:]
}

func _[T ~int | ~string](x T) {
	_ = x[0]
	_ = x[:]
}

func _[T ~[]int | ~string](x T) {
	_ = x[:]
}

func _[T ~[]int | ~[]string](x T) {
	_ = x[0]
	_ = x[:]
}

func _[T interface{ ~[]int; M() }](x T) {
	_ = x[1.5]
}

func _[T int | string](x T) {
	_ = x[:]
}

type E interface{ int; string }

func _[T E](x T) {
	_ = x[0]
	_ = x[:]
}

func _[T ~[3]int | ~[]int](x T) {
	_ = x[:]
}

func _[T ~[3]int](x T) {
	_ = x[:]
}
"#;

fn parse(fset: &std::sync::Arc<FileSet>, name: &str, src: &str) -> File {
    parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
}

#[test]
fn index_and_slice_errors_render_the_operand() {
    let fset = FileSet::new();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![parse(&fset, "p.go", SRC)]);
    let got: Vec<String> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    let want = [
        "16:7: cannot index x (variable of type int)",
        "17:7: cannot index m (variable of int type MyInt)",
        "18:7: cannot index s (variable of struct type S)",
        "19:8: cannot index fn (variable of func type F)",
        "20:7: cannot index a (variable of int type A)",
        "21:7: cannot index p (variable of type *int)",
        "22:7: cannot index c (variable of type chan int)",
        "23:7: cannot index i (variable of type interface{})",
        "24:7: cannot index b (variable of type bool)",
        "25:7: cannot index g (variable of struct type G[int])",
        "26:9: cannot index f() (value of type int)",
        "27:7: cannot index 1 (untyped int constant)",
        "28:9: cannot index 1.5 (untyped float constant)",
        "29:10: cannot index true (untyped bool constant)",
        "30:9: cannot index nil",
        "31:13: cannot index (x + 1) (value of type int)",
        "32:16: cannot index struct{}{} (value of type struct{})",
        "33:15: cannot index (func() literal) (value of type func())",
        "34:7: cannot index f (value of type func() int)",
        "35:6: cannot slice x (variable of type int)",
        "36:6: cannot slice m (variable of int type MyInt)",
        "37:6: cannot slice s (variable of struct type S)",
        "38:6: cannot slice unaddressable value ar() (value of type [3]int)",
        "39:6: cannot slice f() (value of type int)",
        "40:6: cannot slice 1 (untyped int constant)",
        "41:6: cannot slice (x) (variable of type int)",
        "42:6: cannot slice p (variable of type *int)",
        "48:8: 1.5 (untyped float constant) truncated to int",
        "49:8: cannot convert \"s\" (untyped string constant) to type int",
        "50:8: invalid argument: index -1 (constant of type int) must not be negative",
        "51:8: invalid argument: index fl (variable of type float64) must be integer",
        "52:8: invalid argument: index c3 - 4 (constant -1 of type int) must not be negative",
        "53:8: 1 << 70 (untyped int constant 1180591620717411303424) overflows int",
        "54:8: cannot convert true (untyped bool constant) to type int",
        "55:8: cannot convert big (untyped string constant \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa...) to type int",
        "56:8: invalid argument: index -1 (constant of type int) must not be negative",
        "57:8: invalid argument: index -1 (constant of type int) must not be negative",
        "58:9: cannot convert \"x\" (untyped string constant) to type int",
        "59:8: 1.5 (untyped float constant) truncated to int",
        "60:10: invalid argument: index -1 (constant of type int) must not be negative",
        "61:8: 1e30 (untyped float constant 1e+30) truncated to int",
        "62:8: 2.5e-3 (untyped float constant 0.0025) truncated to int",
        "63:8: 3 / 2.0 (untyped float constant 1.5) truncated to int",
        "64:18: invalid argument: index -1 (constant of type int) must not be negative",
        "68:7: cannot index x (variable of type T constrained by any)",
        "69:6: cannot slice x (variable of type T constrained by any): no specific type in T",
        "73:7: cannot index x (variable of type T constrained by ~int | ~string)",
        "74:6: cannot slice x (variable of type T constrained by ~int | ~string): int and string have different underlying types",
        "78:6: cannot slice x (variable of type T constrained by ~[]int | ~string): []int and string have different underlying types",
        "82:7: cannot index x (variable of type T constrained by ~[]int | ~[]string)",
        "83:6: cannot slice x (variable of type T constrained by ~[]int | ~[]string): []int and []string have different underlying types",
        "87:8: 1.5 (untyped float constant) truncated to int",
        "91:6: cannot slice x (variable of type T constrained by int | string): int and string have different underlying types",
        "97:7: cannot index x (variable of type T constrained by E with empty type set)",
        "98:6: cannot slice x (variable of type T constrained by E with empty type set): no specific type in T",
        "102:6: cannot slice x (variable of type T constrained by ~[3]int | ~[]int): [3]int and []int have different underlying types",
    ];
    assert_eq!(got, want);
}
