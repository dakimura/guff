//! Tests for return-value count checking (chunk 80): a `return` whose value
//! count does not match the function's results is reported with
//! `WrongResultCount`. Mirrors Go's returnError (assignments.go).

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;

use guff_types::{Checker, Config};
use guff_types_errors::Code;

fn parse(src: &str) -> guff::ast::File {
    let fset = FileSet::new();
    parse_file(&fset, "test.go", src.as_bytes(), Mode::NONE).expect("parse should succeed")
}

fn check_src(src: &str) -> Checker {
    let mut check = Checker::new(Config::default());
    check.check_files(vec![parse(src)]);
    check
}

fn result_count_errors(check: &Checker) -> Vec<&str> {
    check
        .errors
        .iter()
        .filter(|e| e.code == Code::WrongResultCount)
        .map(|e| e.msg.as_str())
        .collect()
}

#[test]
fn too_many_return_values_is_reported() {
    let check = check_src(
        "package p\n\
         func f() int { return 1, 2 }\n",
    );
    assert_eq!(
        result_count_errors(&check),
        vec!["too many return values\n\thave (number, number)\n\twant (int)"],
        "all errors: {:?}",
        check.errors
    );
}

#[test]
fn not_enough_return_values_is_reported() {
    let check = check_src(
        "package p\n\
         func f() (int, int) { return 1 }\n",
    );
    assert_eq!(
        result_count_errors(&check),
        vec!["not enough return values\n\thave (number)\n\twant (int, int)"],
        "all errors: {:?}",
        check.errors
    );
}

#[test]
fn bare_return_with_unnamed_results_is_reported() {
    // `return` with no values in a function with (unnamed) results is an error.
    let check = check_src(
        "package p\n\
         func f() int { return }\n",
    );
    assert_eq!(
        result_count_errors(&check),
        vec!["not enough return values\n\thave ()\n\twant (int)"],
        "all errors: {:?}",
        check.errors
    );
}

#[test]
fn matching_return_count_is_ok() {
    let check = check_src(
        "package p\n\
         func f() (int, string) { return 1, \"x\" }\n",
    );
    assert!(
        result_count_errors(&check).is_empty(),
        "a matching return must not error: {:?}",
        check.errors
    );
}

#[test]
fn bare_return_with_named_results_is_ok() {
    // Named results allow an empty `return`.
    let check = check_src(
        "package p\n\
         func f() (a int, b string) { return }\n",
    );
    assert!(
        result_count_errors(&check).is_empty(),
        "bare return with named results must be allowed: {:?}",
        check.errors
    );
}

#[test]
fn return_from_multi_value_call_is_ok() {
    // `return g()` where g returns exactly the function's results.
    let check = check_src(
        "package p\n\
         func g() (int, string) { return 1, \"x\" }\n\
         func f() (int, string) { return g() }\n",
    );
    assert!(
        result_count_errors(&check).is_empty(),
        "spreading a matching call must not error: {:?}",
        check.errors
    );
}

fn out_of_scope_errors(check: &Checker) -> Vec<&str> {
    check
        .errors
        .iter()
        .filter(|e| e.code == Code::OutOfScopeResult)
        .map(|e| e.msg.as_str())
        .collect()
}

#[test]
fn bare_return_with_shadowed_named_result_is_reported() {
    // The inner `n` shadows the named result `n`, so a bare `return` there is
    // disallowed (go spec implementation restriction).
    let check = check_src(
        "package p\n\
         func f() (n int) {\n\
             {\n\
                 n := 5\n\
                 _ = n\n\
                 return\n\
             }\n\
         }\n",
    );
    assert_eq!(
        out_of_scope_errors(&check),
        vec!["result parameter n not in scope at return", "\tinner declaration of var n int"],
        "all errors: {:?}",
        check.errors
    );
}

#[test]
fn bare_return_without_shadowing_is_ok() {
    let check = check_src(
        "package p\n\
         func f() (n int) {\n\
             n = 5\n\
             return\n\
         }\n",
    );
    assert!(
        out_of_scope_errors(&check).is_empty(),
        "unshadowed named result must be fine: {:?}",
        check.errors
    );
}

/// `returnError`'s position and full text, as go1.27.1's go/types prints
/// them: at the first extra value (too many), the last value (not enough)
/// or the `return` keyword, followed by `have`/`want` lines from
/// `typesSummary` — untyped numeric values read `number`, a multi-valued
/// call among several values keeps its tuple type. `recover()` is
/// `interface{}`, not `any`.
///
/// Measured with a small main that type-checks the fixture with go1.27.1's
/// go/types (`conf.Check("p", …)`, `GoVersion: "go1.27"`) and prints every
/// `types.Error` verbatim.
#[test]
fn return_count_errors_match_go_types() {
    use guff::position::Pos;
    let fset = FileSet::new();
    let src = include_str!("testdata/types_return_count.go");
    let mut file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let got: Vec<String> = check
        .errors
        .iter()
        .flat_map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            let full = format!("a.go:{}:{}: {}", p.line, p.column, e.msg);
            full.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .collect();
    let want: Vec<String> = include_str!("testdata/types_return_count.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}
