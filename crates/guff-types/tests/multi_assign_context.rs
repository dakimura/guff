//! Assignments with more than one left-hand side (go1.27.1
//! `assignments.go`, `expr.go` `multiExpr`): the context of the message is
//! `multiple assignment` (not `assignment`), and each value of a
//! multi-valued right-hand side is named by go/types' dummy expression —
//! `2nd function result`, `ok value of (comma, ok) expression` — while the
//! first value of a comma-ok expression keeps its own mode (`map index
//! expression`, `comma, ok expression`). The ok value is an *untyped* bool,
//! so it is assignable to a named boolean type, and the recorded comma-ok
//! tuple carries the type it was converted to. `multiExpr` also excludes
//! no-value, built-in and type operands (`f0() (no value) used as value`).
//!
//! A single-valued left-hand side keeps `assignment`, a return statement
//! keeps `return statement`, and a `var` declaration with one name per value
//! keeps `variable declaration` (go/types `varDecl`).
//!
//! The source extends `internal/types/testdata/fixedbugs/issue78884.go` and
//! the `i, s = mi, ms` line of `spec/range.go`. Expected lines are go1.27.1's
//! go/types output (`types.Config.Check`, every error), sorted.
//!
//! Not covered (an existing difference outside this path): `var _ string =
//! f0()` goes through `Checker::expr`, which does not run `exclude` yet.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff::walk::{inspect, NodeRef};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

func f0()                         { return }
func f1() (_ int)                 { return }
func f2() (_ string, _ int)       { return }
func f3() (_, _ string, _ int)    { return }
func f4() (_, _, _ string, _ int) { return }
func f5() (int, bool)             { return 1, false }

type B bool
type MyInt int32
type MyString string

var pa, pb string = f2()
var pc, pd string = 1, "x"

func _() {
	var s0 string
	s0 = f0()
	s0, s0 = len
	s0, s0 = int
	s0, s0 = f0()
	var _, _ = f0()
	_ = f0()
	x0 := f0()
	_ = s0
	var _ string = f1()
	var _, _ string = f2()
	var _, _, _ string = f3()
	var _, _, _, _ string = f4()
	var v1, v2 string = 1, 2
	_, _ = v1, v2
}

func _() {
	var (
		m  map[string]int
		s  string
		i  int
		b  bool
		nb B
		x  any
		ch chan int
		mi MyInt
		ms MyString
	)
	_, _, _, _, _, _, _ = m, s, i, b, nb, x, ch
	s = m[s]
	s, b = m[s]
	i, s = m[s]
	_, nb = m[s]
	s, b = x.(int)
	i, s = x.(int)
	_, nb = x.(int)
	s, b = <-ch
	i, s = <-ch
	_, nb = <-ch
	i, s = mi, ms
	_, s = 1, 2
	_, _ = nil, 1
	_ = nil
	s = f1()
	s, i = f5()
	i, i, s = f3()
	var w, ok string = m[s]
	_, _ = w, ok
	var w2, ok2 = m[s]
	_, _ = w2, ok2
	var w3, ok3 B = x.(B)
	_, _ = w3, ok3
	_ = mi
}

func g() {
	var s string
	s, b := f5()
	_, _ = s, b
	t, u := 1, "a"
	t, u = "b", 2
	_, _ = t, u
}

func r1() (string, int) { return f5() }
func r2() (string, int) { return 1, "a" }
func r3() string { return f1() }
"#;

#[test]
fn multiple_assignment_context_and_dummy_operands() {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", SRC.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let mut got: Vec<String> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    // go/types' output sorted as strings, as the probe printed it.
    got.sort();
    let want = [
        "14:21: cannot use 2nd function result (value of type int) as string value in multiple assignment",
        "15:21: cannot use 1 (untyped int constant) as string value in variable declaration",
        "19:7: f0() (no value) used as value",
        "20:11: len (built-in) must be called",
        "21:11: int (type) is not an expression",
        "22:11: f0() (no value) used as value",
        "23:13: f0() (no value) used as value",
        "24:6: f0() (no value) used as value",
        "25:2: declared and not used: x0",
        "25:8: f0() (no value) used as value",
        "27:17: cannot use f1() (value of type int) as string value in variable declaration",
        "28:20: cannot use 2nd function result (value of type int) as string value in multiple assignment",
        "29:23: cannot use 3rd function result (value of type int) as string value in multiple assignment",
        "30:26: cannot use 4th function result (value of type int) as string value in multiple assignment",
        "31:22: cannot use 1 (untyped int constant) as string value in variable declaration",
        "31:25: cannot use 2 (untyped int constant) as string value in variable declaration",
        "48:6: cannot use m[s] (map index expression of type int) as string value in assignment",
        "49:9: cannot use m[s] (map index expression of type int) as string value in multiple assignment",
        "50:9: cannot use ok value of (comma, ok) expression (untyped bool value) as string value in multiple assignment",
        "52:9: cannot use x.(int) (comma, ok expression of type int) as string value in multiple assignment",
        "53:9: cannot use ok value of (comma, ok) expression (untyped bool value) as string value in multiple assignment",
        "55:9: cannot use <-ch (comma, ok expression of type int) as string value in multiple assignment",
        "56:9: cannot use ok value of (comma, ok) expression (untyped bool value) as string value in multiple assignment",
        "58:13: cannot use ms (variable of string type MyString) as string value in multiple assignment",
        "58:9: cannot use mi (variable of int32 type MyInt) as int value in multiple assignment",
        "59:12: cannot use 2 (untyped int constant) as string value in multiple assignment",
        "60:9: use of untyped nil in multiple assignment",
        "61:6: use of untyped nil in assignment to _ identifier",
        "62:6: cannot use f1() (value of type int) as string value in assignment",
        "63:9: cannot use 1st function result (value of type int) as string value in multiple assignment",
        "63:9: cannot use 2nd function result (value of type bool) as int value in multiple assignment",
        "64:12: cannot use 1st function result (value of type string) as int value in multiple assignment",
        "64:12: cannot use 2nd function result (value of type string) as int value in multiple assignment",
        "64:12: cannot use 3rd function result (value of type int) as string value in multiple assignment",
        "65:21: cannot use m[s] (map index expression of type int) as string value in multiple assignment",
        "65:21: cannot use ok value of (comma, ok) expression (untyped bool value) as string value in multiple assignment",
        "76:10: cannot use 1st function result (value of type int) as string value in multiple assignment",
        "79:14: cannot use 2 (untyped int constant) as string value in multiple assignment",
        "79:9: cannot use \"b\" (untyped string constant) as int value in multiple assignment",
        "83:34: cannot use 1st function result (value of type int) as string value in return statement",
        "83:34: cannot use 2nd function result (value of type bool) as int value in return statement",
        "84:34: cannot use 1 (untyped int constant) as string value in return statement",
        "84:37: cannot use \"a\" (untyped string constant) as int value in return statement",
        "85:27: cannot use f1() (value of type int) as string value in return statement",
    ];
    assert_eq!(got, want);
}

const REC: &str = r#"package p

type B bool

func _(m map[string]int, x any, ch chan int) {
	var nb B
	var i int
	_, nb = m[""]
	_, _ = m[""]
	i, _ = x.(int)
	_, nb = <-ch
	v1, ok1 := m[""]
	var v2, ok2 B = x.(B)
	var v3, ok3 = <-ch
	_, _, _, _, _, _, _, _ = nb, i, v1, ok1, v2, ok2, v3, ok3
}
"#;

/// The comma-ok tuple recorded for the right-hand side holds the types the
/// two values were *assigned as*: the untyped ok value becomes the named
/// boolean `B` it is assigned to, and `bool` when assigned to `_` or to a
/// new variable. go1.27.1 records the same tuples (with `p.B` for `B`: the
/// package path of `Config::default()` is empty).
#[test]
fn comma_ok_tuple_records_the_converted_types() {
    let fset = FileSet::new();
    let file: File = parse_file(&fset, "p.go", REC.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);
    assert!(check.errors.is_empty(), "unexpected errors: {:?}", check.errors);
    let mut got: Vec<String> = Vec::new();
    inspect(NodeRef::File(&file), |n| {
        let (id, pos) = match n {
            Some(NodeRef::IndexExpr(x)) => (x.id, x.x.pos()),
            Some(NodeRef::TypeAssertExpr(x)) => (x.id, x.x.pos()),
            Some(NodeRef::UnaryExpr(x)) => (x.id, x.op_pos),
            _ => return true,
        };
        let line = fset.position(pos).line;
        let typ = check.info.types.get(&id).map(|tv| check.type_str(tv.typ));
        got.push(format!("{}: {}", line, typ.unwrap_or_default()));
        true
    });
    let want = [
        "8: (int, B)",
        "9: (int, bool)",
        "10: (int, bool)",
        "11: (int, B)",
        "12: (int, bool)",
        "13: (B, B)",
        "14: (int, bool)",
    ];
    assert_eq!(got, want);
}
