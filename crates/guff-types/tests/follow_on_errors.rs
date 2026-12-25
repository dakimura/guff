//! go/types `error_.report`'s "cheap trick": once an error has been
//! reported, a message containing "invalid operand" or "invalid type"
//! anywhere but at its start is a follow-on error and is dropped — and does
//! not count as reported. guff reported every such message, and the type
//! probes it runs (`new(x)`, a parenthesised or selector callee) left their
//! rolled-back errors' `first_err` behind, which switched off the
//! instantiation-cycle check (go/types runs `monomorph` only when no error has
//! been reported).
//!
//! Every expectation was measured with go1.27.1's go/types (a small main that
//! prints every `types.Error`).

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};
use guff_types_errors::Code;

/// Every error as `line:col: msg`.
fn errors(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect()
}

/// A method whose signature mentions an undefined type has `invalid type` in
/// its `have`/`want` lines: the `does not implement` that follows the
/// `undefined` is dropped — in a parameter, a result, and a constraint's
/// method. The `invalid type` is on a continuation line of the same
/// sub-error (one `errorf` upstream), so the whole message is searched.
#[test]
fn implements_cause_with_an_invalid_type_is_a_follow_on() {
    let src = r#"package p

type I interface{ m(undef1) }
type T struct{}

func (*T) m(int) {}

var _ I = new(T)

type J interface{ n() undef2 }
type U struct{}

func (U) n() int { return 0 }

var _ J = U{}

type K[P interface{ M() K[P, int] }] int
type X int

func (X) M() K[X] { return 0 }
"#;
    assert_eq!(
        errors(src),
        vec![
            "3:21: undefined: undef1",
            "10:23: undefined: undef2",
            "17:25: too many type arguments for type K: have 2, want 1",
        ]
    );
}

/// Undefined operands everywhere an operand is used: only the `undefined`
/// errors (go/types and guff agreed here before; kept as a guard that the
/// drop does not swallow first errors).
#[test]
fn undefined_operands_report_once() {
    let src = r#"package p

func f(int, int) int { return 0 }

func g() {
	var x int
	_ = undefinedA + x
	_ = -undefinedB
	var t1 undefT1
	_ = t1.f
	_ = t1 + 1
	_ = undefT2{}
	_ = f(undefinedC, 1, 2)
	x += undefinedD
	_ = undefinedE.(int)
	go undefinedF()
	_ = x
}
"#;
    assert_eq!(
        errors(src),
        vec![
            "7:6: undefined: undefinedA",
            "8:7: undefined: undefinedB",
            "9:9: undefined: undefT1",
            "12:6: undefined: undefT2",
            "13:8: undefined: undefinedC",
            "13:23: too many arguments in call to f\n\thave (unknown type, number, number)\n\twant (int, int)",
            "14:7: undefined: undefinedD",
            "15:6: undefined: undefinedE",
            "16:5: undefined: undefinedF",
        ]
    );
}

/// The argument and return-value count errors are three sub-errors in
/// go/types (`err.addf`): only the head line decides, so `want ([]invalid
/// type)` does not drop them.
#[test]
fn count_errors_are_judged_by_their_head_line() {
    let src = r#"package p

func f(x []undef) {}
func g() { f() }
func h() ([]undef, int) { return nil }
func k() (int, []undef) { return 1, 2, 3 }
func m(int, []undef) {}
func n() { m(1, nil, 2) }
"#;
    assert_eq!(
        errors(src),
        vec![
            "3:12: undefined: undef",
            "5:13: undefined: undef",
            "6:18: undefined: undef",
            "7:15: undefined: undef",
            "4:12: not enough arguments in call to f\n\thave ()\n\twant ([]invalid type)",
            "5:34: not enough return values\n\thave (nil)\n\twant ([]invalid type, int)",
            "6:40: too many return values\n\thave (number, number, number)\n\twant (int, []invalid type)",
            "8:22: too many arguments in call to m\n\thave (number, nil, number)\n\twant (int, []invalid type)",
        ]
    );
}

/// With no error reported yet, nothing is a follow-on.
#[test]
fn nothing_is_dropped_before_the_first_error() {
    let src = r#"package p

func k() {
	var a [2]int
	_ = a[1.5]
	_ = 1 + "a"
}
"#;
    assert_eq!(
        errors(src),
        vec![
            "5:8: 1.5 (untyped float constant) truncated to int",
            "6:6: invalid operation: 1 + \"a\" (mismatched types untyped int and untyped string)",
        ]
    );
}

/// The probes that try an expression as a type first and roll back must
/// leave no error behind — `first_err` included. Otherwise the package looks
/// erroneous, and `monomorph` (run only on an error-free package) misses the
/// instantiation cycle. `new(f)` (go1.26 `new(expr)`), `new(s.f)` and a
/// parenthesised callee `(f)(1)` each lost it.
#[test]
fn rolled_back_type_probes_do_not_count_as_errors() {
    for body in ["_ = new(f)", "_ = new(s.f)", "(f)(1)", "_ = new(fs[0])", "fs[0](1)"] {
        let src = format!(
            "package p\n\nfunc F[T any]() {{ F[*T]() }}\n\nvar f = func(int) {{}}\nvar fs = []func(int){{f}}\n\ntype S struct{{ f func(int) }}\n\nvar s S\n\nfunc g() {{\n\t{body}\n}}\n"
        );
        let errs = errors(&src);
        assert_eq!(
            errs,
            ["3:8: instantiation cycle:", "3:21: \tT instantiated as *T"],
            "{body}"
        );
    }
}

/// The drop rule itself: a match at the start of the message is kept, one
/// later in the message is dropped once an error has been reported, and a
/// dropped message leaves `first_err` alone.
#[test]
fn drop_rule() {
    let mut c = Checker::new(Config::default());
    c.error(0, Code::IncompatibleAssign, "x (invalid operand) is the first error");
    c.error(1, Code::IncompatibleAssign, "invalid type: kept, the match is at the start");
    c.error(2, Code::IncompatibleAssign, "invalid operand: kept too");
    c.error(3, Code::IncompatibleAssign, "dropped: y (invalid operand)");
    c.error(4, Code::IncompatibleAssign, "dropped: invalid type here");
    c.error(5, Code::IncompatibleAssign, "kept: no match");
    let msgs: Vec<&str> = c.errors.iter().map(|e| e.msg.as_str()).collect();
    assert_eq!(
        msgs,
        vec![
            "x (invalid operand) is the first error",
            "invalid type: kept, the match is at the start",
            "invalid operand: kept too",
            "kept: no match",
        ]
    );
    assert_eq!(c.first_err.as_deref(), Some("x (invalid operand) is the first error"));
}
