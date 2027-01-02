//! A call with an error in its arguments still has the callee's result type:
//! go/types' `arguments` returns with `rsig = sig` from each of its errors, and
//! `callExpr` types the call from it. Only a result that mentions a type
//! parameter which was not inferred is invalid (`same`).
//!
//! Expected lines are go1.27.5's `go build -gcflags=-e` output, sorted by
//! position. A type argument nothing determines (`noinf`) has guff's own wording,
//! so of a failed inference only the error that follows from the result is compared there.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Code, Config};

const DECLS: &str = "package p
func count[P any](p, q P) int { return 0 }
func same[P any](p, q P) P { return p }
func pair[P any](p, q P) (int, string) { return 0, \"\" }
func none[P any](p, q P) {}
func noinf[P any](n int) int { return 0 }
func two[P, Q any](p P, q Q) int { return 0 }
func plain(a, b int) int { return 0 }
func vari(a ...int) int { return 0 }
func mr() (int, int) { return 0, 0 }
func ap[T any](x T, f func(T) bool) int { return 0 }
func gen[T any](x T) bool { return true }
";

/// `col: message` of each error on the line after [`DECLS`], sorted.
fn errors(line: &str) -> Vec<String> {
    let fset = FileSet::new();
    let src = format!("{DECLS}{line}\n");
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let mut out: Vec<(usize, String)> = check
        .errors
        .iter()
        .filter(|e| e.code != Code::CannotInferTypeArgs)
        .map(|e| {
            let pos = fset.position(Pos(e.pos.into()));
            assert_eq!(pos.line as usize, DECLS.lines().count() + 1, "{}", e.msg);
            (pos.column as usize, e.msg.lines().next().unwrap_or_default().to_string())
        })
        .collect();
    out.sort();
    out.into_iter().map(|(col, msg)| format!("{col}: {msg}")).collect()
}

fn assigned(call: &str) -> String {
    format!("16: cannot use {call} (value of type int) as string value in variable declaration")
}

#[test]
fn an_invalid_argument() {
    for (call, col) in [
        ("count(missing, 1)", 22),
        ("two[int](1, missing)", 28),
        ("two[int, int](1, missing)", 33),
        ("ap(missing, gen)", 19),
        ("plain(missing, 1)", 22),
    ] {
        assert_eq!(
            errors(&format!("var _ string = {call}")),
            [assigned(call), format!("{col}: undefined: missing")],
            "{call}"
        );
    }
    assert_eq!(errors("var _ string = same(missing, 1)"), ["21: undefined: missing"]);
    assert_eq!(
        errors("var _, _ string = pair(missing, 1)"),
        [
            "19: cannot use 1st function result (value of type int) as string value in multiple assignment",
            "24: undefined: missing"
        ]
    );
}

#[test]
fn the_result_is_used_later() {
    assert_eq!(
        errors("func f() { n := count(missing, 1); n.foo() }"),
        ["23: undefined: missing", "38: n.foo undefined (type int has no field or method foo)"]
    );
    assert_eq!(
        errors("func f() { _ = none(missing, 1) }"),
        ["16: none(missing, 1) (no value) used as value", "21: undefined: missing"]
    );
}

#[test]
fn a_wrong_argument_count() {
    for (call, error) in [
        ("plain(1)", "22: not enough arguments in call to plain"),
        ("plain(1, 2, 3)", "28: too many arguments in call to plain"),
        ("count(1)", "22: not enough arguments in call to count"),
        ("count[int](1)", "27: not enough arguments in call to count[int]"),
    ] {
        assert_eq!(errors(&format!("var _ string = {call}")), [assigned(call), error.to_string()], "{call}");
    }
    assert_eq!(errors("var _ string = same(1)"), ["21: not enough arguments in call to same"]);
}

#[test]
fn a_misplaced_ellipsis() {
    assert_eq!(
        errors("var _ string = plain([]int{1}...)"),
        ["16: cannot use ... in call to non-variadic plain".to_string(), assigned("plain([]int{…}...)")]
    );
    assert_eq!(
        errors("var _ string = vari(mr()...)"),
        ["16: cannot use ... with 2-valued mr()".to_string(), assigned("vari(mr()...)")]
    );
}

#[test]
fn a_failed_inference() {
    for call in ["noinf(1)", "count(1, \"x\")"] {
        assert_eq!(errors(&format!("var _ string = {call}")), [assigned(call)], "{call}");
    }
}

/// `invalidate` leaves the type alone, and an enclosing call prints it.
#[test]
fn an_invalid_result_in_a_call() {
    let fset = FileSet::new();
    let src = format!("{DECLS}var _ = plain(same(missing, 1))\n");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse")]);
    let msgs: Vec<&str> = check.errors.iter().map(|e| e.msg.as_str()).collect();
    assert_eq!(msgs, ["undefined: missing", "not enough arguments in call to plain\n\thave (P)\n\twant (int, int)"]);
}
