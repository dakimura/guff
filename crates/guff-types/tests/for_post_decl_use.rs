//! The post statement of a `for` must not be a short variable declaration
//! (go1.27.1 `stmt.go`, `*ast.ForStmt`): after "cannot declare in post
//! statement", go/types evaluates the lhs with `check.use` — not `useLHS` —
//! so the variables that erroneous statement declares draw no follow-up
//! "declared and not used". `:=` only redeclares in the for scope, so an
//! outer variable of the same name is shadowed and stays unused.
//!
//! Expected lines are go1.27.1's go/types output (`types.Config{Error: …}`
//! collecting every error), sorted by position.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

func h() (int, int) { return 0, 0 }

func _() {
	for i := 0; i < 3; j := i {
	}
	for i := 0; i < 3; a, b := 1, 2 {
	}
	for i := 0; i < 3; _, c := i, 2 {
	}
	for i := 0; i < 3; d := undefined {
	}
	k := 0
	for i := 0; i < 3; k, l := i, 2 {
	}
	for i := 0; i < 3; m, n := h() {
	}
	for i := 0; i < 3; o := 1, 2 {
	}
	for i := 0; i < 3; i++ {
	}
	for i := 0; i < 3; i = i + 1 {
	}
	var q int
	for i := 0; i < 3; q = i {
	}
	for i := 0; i < 3; i := i {
	}
	for ; ; r := 1 {
		_ = r
	}
	for i := 0; i < 3; (s) := i {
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
fn post_statement_declaration_is_used_like_go_types() {
    let want = [
        "6:21: cannot declare in post statement",
        "8:21: cannot declare in post statement",
        "10:21: cannot declare in post statement",
        "12:21: cannot declare in post statement",
        "12:26: undefined: undefined",
        "14:2: declared and not used: k",
        "15:21: cannot declare in post statement",
        "17:21: cannot declare in post statement",
        "19:21: cannot declare in post statement",
        "19:26: assignment mismatch: 1 variable but 2 values",
        "25:6: declared and not used: q",
        "28:21: cannot declare in post statement",
        "28:23: no new variables on left side of :=",
        "30:10: cannot declare in post statement",
        "33:21: cannot declare in post statement",
        "33:21: non-name (s) on left side of :=",
        "33:22: undefined: s",
        "33:22: undefined: s",
    ];
    assert_eq!(check(SRC), want);
}

/// The same `shortVarDecl` paths outside a `for` post statement: a non-name
/// lhs is evaluated with `useLHS` and printed (`non-name t.f`), and "no new
/// variables" is reported at the `:=` token.
const SHORT: &str = r#"package p

type T struct{ f int }

func _() {
	x := 1
	x := 2
	a, a := 1, 2
	var t T
	t.f := 1
	(y) := 1
	m := map[int]int{}
	m[0] := 1
	_ = x
	_ := 3
	z, (w) := 1, u
	_ = z
}
"#;

#[test]
fn short_var_decl_errors_like_go_types() {
    let want = [
        "7:4: no new variables on left side of :=",
        "8:2: declared and not used: a",
        "8:5: a repeated on left side of :=",
        "10:2: non-name t.f on left side of :=",
        "11:2: non-name (y) on left side of :=",
        "11:3: undefined: y",
        "13:2: non-name m[0] on left side of :=",
        "15:4: no new variables on left side of :=",
        "16:5: non-name (w) on left side of :=",
        "16:6: undefined: w",
        "16:15: undefined: u",
    ];
    assert_eq!(check(SHORT), want);
}
