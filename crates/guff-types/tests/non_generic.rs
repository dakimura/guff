//! go/types' `nonGeneric`: a generic type (named or alias) or a generic
//! function used without instantiation where a value or a non-generic type
//! is required reports `cannot use generic type G without instantiation` /
//! `cannot use generic function f without instantiation` at the expression,
//! and leaves the operand invalid (no follow-on errors).
//!
//! `types_non_generic.errs` is every error go1.27.1's go/types reports for
//! the fixture (`Config.Error`), in report order.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};

use guff_types::{Checker, Config};

fn errors(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    check
        .errors
        .iter()
        .flat_map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            let msg = format!("{}:{}:{}: {}", p.filename, p.line, p.column, e.msg);
            msg.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn non_generic_errors_match_go_types() {
    let got = errors(include_str!("testdata/types_non_generic.go"));
    let want: Vec<String> = include_str!("testdata/types_non_generic.errs")
        .lines()
        .map(str::to_string)
        .collect();
    if got != want {
        for l in &got {
            eprintln!("GOT {l}");
        }
    }
    assert_eq!(got, want);
}

/// The contexts: a parenthesized generic function loses its target (`var f
/// func(int) int = (id)`), built-in arguments are `expr` (rejected) while
/// call arguments, composite-literal elements, map keys and a send's value
/// are `genericExpr` (left to `assignment`, or `… (type) is not an
/// expression` for a type).
#[test]
fn non_generic_contexts_match_go_types() {
    let got = errors(include_str!("testdata/types_non_generic_ctx.go"));
    let want: Vec<String> = include_str!("testdata/types_non_generic_ctx.errs")
        .lines()
        .map(str::to_string)
        .collect();
    if got != want {
        for l in &got {
            eprintln!("GOT {l}");
        }
    }
    assert_eq!(got, want);
}

/// Generic types and functions that are instantiated, or whose type
/// arguments are inferred (a function-typed target in any assignment
/// context, a generic callee's argument, a method of an instance), report
/// nothing.
#[test]
fn instantiated_and_inferred_uses_report_nothing() {
    let got = errors(include_str!("testdata/types_non_generic_valid.go"));
    assert_eq!(got, Vec::<String>::new());
}

/// A package-level variable or constant whose initializer fails keeps its
/// `Typ[Invalid]`; using it does not check the declaration again (go/types
/// colors it black), so its errors are reported once.
#[test]
fn failed_package_initializers_report_once() {
    let src = "package p\n\
        func f1[P any](P) {}\n\
        var v1 = f1\n\
        var v2 = undef\n\
        var a, b = two()\n\
        const c = 1 + \"a\"\n\
        func _() {\n\
        \t_, _, _, _, _ = v1, v2, a, b, c\n\
        \tv1 = f1\n\
        }\n";
    assert_eq!(
        errors(src),
        vec![
            "a.go:3:10: cannot use generic function f1 without instantiation",
            "a.go:4:10: undefined: undef",
            "a.go:5:12: undefined: two",
            "a.go:6:11: invalid operation: 1 + \"a\" (mismatched types untyped int and untyped string)",
        ]
    );
}

/// A parenthesized generic function in a count-mismatched return or
/// assignment is reported once, at the identifier.
#[test]
fn parenthesized_generic_in_mismatch_matches_go_types() {
    let src = "package p\n\
        func id[T any](x T) T { return x }\n\
        func f() func(int) int { return (id), 1 }\n\
        func g() { var a int; a, b := (id), 2; _ = a }\n";
    assert_eq!(
        errors(src),
        vec![
            "a.go:3:34: cannot use generic function id without instantiation",
            "a.go:3:39: too many return values",
            "\thave (unknown type, number)",
            "\twant (func(int) int)",
            "a.go:4:32: cannot use generic function id without instantiation",
            "a.go:4:26: declared and not used: b",
        ]
    );
}
