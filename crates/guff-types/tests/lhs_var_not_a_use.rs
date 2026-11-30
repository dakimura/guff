//! Assigning to a variable is not a 'use' of it (go1.27.1 `assignments.go`,
//! `lhsVar`): when the lhs is a (possibly parenthesized) identifier denoting
//! a variable of the checked package, the `usedVars` entry is saved before
//! the lhs is evaluated and restored afterwards — also when the lhs turns out
//! invalid. `x++`, `x op= y`, selectors, index and pointer targets, and reads
//! inside the rhs are still uses; a variable redeclared by `:=` is assigned
//! through the same path.
//!
//! Expected lines are go1.27.1's go/types output (`types.Config{Error: …}`
//! collecting every error), sorted by position.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p


var pv int

type T struct{ f int }

func h() int { return 0 }

func _() {
	var a int
	a = 1
	var b int
	b = 1
	_ = b
	var c int
	c++
	var d int
	d += 1
	var e int
	(e) = 1
	var t T
	t.f = 1
	var s []int
	s[0] = 1
	var g int
	func() { g = 1 }()
	pv = 1
	var k int
	_ = k
	k = 2
	var m int
	m = undefined
	var n, o int
	n, o = 1, 2
	var q int
	q, _ = h(), 0
	var r int
	r = r + 1
	var u *int
	*u = 1
	var w map[int]int
	w[0] = 1
	var y, z int
	y, z = z, y
	var aa int
	((aa)) = h()
	var bb int
	bb, cc := 1, 2
	_ = cc
	var dd int
	for dd = 0; dd < 1; {
	}
	var ee int
	for ee = range 3 {
	}
	var ff int
	for ff = range 3 {
		_ = ff
	}
	var gg interface{}
	switch gg = 1; gg.(type) {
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
fn assignment_is_not_a_use_like_go_types() {
    let want = [
        "11:6: declared and not used: a",
        "20:6: declared and not used: e",
        "26:6: declared and not used: g",
        "32:6: declared and not used: m",
        "33:6: undefined: undefined",
        "34:6: declared and not used: n",
        "34:9: declared and not used: o",
        "36:6: declared and not used: q",
        "46:6: declared and not used: aa",
        "48:6: declared and not used: bb",
        "54:6: declared and not used: ee",
    ];
    assert_eq!(check(SRC), want);
}

/// Assignment mismatches evaluate the lhs through `useLHS` (`use1` with
/// `lhs`), which keeps the same 'not a use' rule for identifiers.
const MISMATCH: &str = r#"package p

func two() (int, int) { return 0, 0 }

func _() {
	var a, b int
	a, b = 1
	var c, d int
	c, d = 1, 2, 3
	var e int
	e, _ = 1
	var f, g int
	(f), g = two(), 1
	var h, i int
	h, i = undefined
	var j int
	j = two()
	var k [1]int
	var l int
	k[0], l = 1
	var m int
	m, m = 1
	var n int
	_ = n
	n, _ = 1
}
"#;

#[test]
fn mismatched_assignment_lhs_is_not_a_use_like_go_types() {
    let want = [
        "6:6: declared and not used: a",
        "6:9: declared and not used: b",
        "7:9: assignment mismatch: 2 variables but 1 value",
        "8:6: declared and not used: c",
        "8:9: declared and not used: d",
        "9:9: assignment mismatch: 2 variables but 3 values",
        "10:6: declared and not used: e",
        "11:9: assignment mismatch: 2 variables but 1 value",
        "12:6: declared and not used: f",
        "12:9: declared and not used: g",
        "13:11: multiple-value two() (value of type (int, int)) in single-value context",
        "14:6: declared and not used: h",
        "14:9: declared and not used: i",
        "15:9: undefined: undefined",
        "16:6: declared and not used: j",
        "17:6: assignment mismatch: 1 variable but two returns 2 values",
        "19:6: declared and not used: l",
        "20:12: assignment mismatch: 2 variables but 1 value",
        "21:6: declared and not used: m",
        "22:9: assignment mismatch: 2 variables but 1 value",
        "25:9: assignment mismatch: 2 variables but 1 value",
    ];
    assert_eq!(check(MISMATCH), want);
}

/// The variables a type switch declares act as one: reported once at the
/// lhs (`v declared and not used`) when none was used — also without any
/// clause — and never again by the scope-wise `usage` pass. Assigning to the
/// clause variable is not a use.
const TYPE_SWITCH: &str = r#"package p

func _(x any) {
	switch v := x.(type) {
	case int:
		v = 1
	case string:
	}
}

func _(x any) {
	switch v := x.(type) {
	}
}

func _(x any) {
	switch v := x.(type) {
	case int, string:
		_ = v
	case bool:
	}
}
"#;

#[test]
fn type_switch_variable_reported_once_like_go_types() {
    let want = [
        "4:9: v declared and not used",
        "12:9: v declared and not used",
    ];
    assert_eq!(check(TYPE_SWITCH), want);
}
