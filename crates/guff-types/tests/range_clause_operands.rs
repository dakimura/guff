//! The iteration variables of a range clause (go1.27.1 `range.go`,
//! `rangeStmt`): a non-integer range assigns a value operand whose expression
//! is the iteration variable itself (`cannot use s (value of type int) as
//! string value in assignment`, positioned at the variable), a range over an
//! integer assigns the range expression (`… in range clause`) and then
//! rejects a non-integer result (`cannot use iteration variable of type
//! float64`, go.dev/issue/67027), a string range yields `rune` (not `int32`),
//! and a `:=` variable of an invalid range is not reported as unused.
//!
//! Expected lines are go1.27.1's go/types output (`types.Config{Error: …}`
//! collecting every error), sorted by position.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const ASSIGN: &str = r#"package p

type N int
type T struct{ f string }

func g() int { return 0 }

func _() {
	var f float64
	var s string
	var n N
	var b uint8
	for f = range 10 {
	}
	for s = range 10 {
	}
	for n = range 10 {
	}
	for b = range 300 {
	}
	for f = range g() {
	}
	for f = range n {
	}
	for i := range 300 {
		_ = i
	}
	var u8 uint8
	for u8 = range 'a' {
	}
	for f = range 1.0 {
	}
	for range 1.5 {
	}
	_, _, _, _ = f, s, b, u8
}

func _(t *T, a []string, p *string, m map[string]int, c chan int, str string) {
	var s string
	var i int
	for _, s = range []int{1} {
	}
	for s = range []int{1} {
	}
	for s, i = range m {
	}
	for i, s = range m {
	}
	for s = range c {
	}
	for _, s = range str {
	}
	for t.f = range []int{1} {
	}
	for _, a[0] = range []int{1} {
	}
	for _, *p = range []int{1} {
	}
	for _, _ = range []int{1} {
	}
	_, _ = i, s
}

func _(seq func(func(int, float64) bool)) {
	var s string
	for s = range seq {
	}
	for _, s = range seq {
	}
	_ = s
}

func _[P ~int](x P) {
	var f float64
	for f = range x {
	}
	var s string
	for s = range x {
	}
	_, _ = f, s
}

func _() {
	var f float64
	for f, f = range 1.5 {
	}
	for a, b := range 1.5 {
		_, _ = a, b
	}
	for a, b := range 10 {
		_, _ = a, b
	}
	for f, _ = range 10 {
	}
	_ = f
}
"#;

const DECLARE: &str = r#"package p

func _(c chan<- int, s []string) {
	for a, b := range 1.5 {
	}
	for a := range c {
	}
	for i := range 300 {
	}
	for i := range int8(3) {
		var s string = i
		_ = s
	}
	for i, x := range s {
		var n int = x
		_, _ = i, n
	}
	for _, r := range "ab" {
		var n string = r
		_ = n
	}
	for k, v := range map[string]int{} {
		var n bool = k
		var m bool = v
		_, _ = n, m
	}
	for x, y := range 10 {
		_ = x
	}
}
"#;

fn check(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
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
fn range_assignment_operands_match_go_types() {
    let want = [
        "13:6: cannot use iteration variable of type float64",
        "15:16: cannot use 10 (untyped int constant) as string value in range clause",
        "19:16: cannot use 300 (untyped int constant) as uint8 value in range clause (overflows)",
        "21:16: cannot use g() (value of type int) as float64 value in range clause",
        "23:16: cannot use n (variable of int type N) as float64 value in range clause",
        "31:16: cannot range over 1.0 (untyped float constant 1)",
        "33:12: cannot range over 1.5 (untyped float constant)",
        "41:9: cannot use s (value of type int) as string value in assignment",
        "43:6: cannot use s (value of type int) as string value in assignment",
        "47:6: cannot use i (value of type string) as int value in assignment",
        "47:9: cannot use s (value of type int) as string value in assignment",
        "49:6: cannot use s (value of type int) as string value in assignment",
        "51:9: cannot use s (value of type rune) as string value in assignment",
        "53:6: cannot use t.f (value of type int) as string value in assignment",
        "55:9: cannot use a[0] (value of type int) as string value in assignment",
        "57:9: cannot use *p (value of type int) as string value in assignment",
        "66:6: cannot use s (value of type int) as string value in assignment",
        "68:9: cannot use s (value of type float64) as string value in assignment",
        "75:6: cannot use f (value of type P constrained by ~int) as float64 value in assignment",
        "78:6: cannot use s (value of type P constrained by ~int) as string value in assignment",
        "85:19: cannot range over 1.5 (untyped float constant)",
        "87:20: cannot range over 1.5 (untyped float constant)",
        "90:9: range over 10 (untyped int constant) permits only one iteration variable",
        "93:6: cannot use iteration variable of type float64",
        "93:9: range over 10 (untyped int constant) permits only one iteration variable",
    ];
    assert_eq!(check(ASSIGN), want);
}

#[test]
fn range_declaration_operands_match_go_types() {
    let want = [
        "4:20: cannot range over 1.5 (untyped float constant)",
        "6:17: cannot range over c (variable of type chan<- int): receive from send-only channel chan<- int",
        "8:6: declared and not used: i",
        "11:18: cannot use i (variable of type int8) as string value in variable declaration",
        "15:15: cannot use x (variable of type string) as int value in variable declaration",
        "19:18: cannot use r (variable of type rune) as string value in variable declaration",
        "23:16: cannot use k (variable of type string) as bool value in variable declaration",
        "24:16: cannot use v (variable of type int) as bool value in variable declaration",
        "27:9: range over 10 (untyped int constant) permits only one iteration variable",
    ];
    assert_eq!(check(DECLARE), want);
}
