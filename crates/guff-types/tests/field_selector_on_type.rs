//! Go 1.27: selecting a field from a type expression (`S.x`) is reported as
//! `operand for field selector x must be value of type S` at `e.X` (go1.26
//! reported `S.x undefined (type S has no method x)` at `e.Sel`). Shapes from
//! go1.27's `internal/types/testdata/fixedbugs/issue6814.go`,
//! `check/expr3.go` and `check/issues0.go`.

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

#[test]
fn field_selector_on_type_expression() {
    // issue6814.go: direct, promoted (embedded type name) and promoted
    // lower-case fields; methods and value selections stay silent.
    let src = "package p\n\
\n\
type E struct {\n\
\te int\n\
}\n\
\n\
func (E) m() {}\n\
\n\
type S struct {\n\
\tE\n\
\tx int\n\
}\n\
\n\
func (S) n() {}\n\
\n\
func _() {\n\
\t_ = S.E\n\
\t_ = S.x\n\
\t_ = S.e\n\
\t_ = S.m\n\
\t_ = S.n\n\
\tvar s S\n\
\t_ = s.E\n\
\t_ = s.x\n\
\t_ = s.e\n\
\t_ = s.m\n\
\t_ = s.n\n\
}\n";
    assert_eq!(
        errors(src),
        [
            "17:6: operand for field selector E must be value of type S",
            "18:6: operand for field selector x must be value of type S",
            "19:6: operand for field selector e must be value of type S",
        ]
    );
}

#[test]
fn field_selector_on_parenthesized_and_pointer_types() {
    // expr3.go: `(*T).y` names the pointer type and reports at the `(`;
    // a field promoted through an embedded pointer; a call `T.x()`
    // (issues0.go) reports the same error once.
    let src = "package p\n\
\n\
type B struct{ y int }\n\
\n\
type T struct {\n\
\t*B\n\
\tx int\n\
}\n\
\n\
type F struct{ x func() }\n\
\n\
func _() {\n\
\t_ = T.x\n\
\t_ = T.y\n\
\t_ = (*T).y\n\
\t_ = (T).x\n\
\tF.x()\n\
}\n";
    let got = errors(src);
    assert_eq!(
        got,
        [
            "13:6: operand for field selector x must be value of type T",
            "14:6: operand for field selector y must be value of type T",
            "15:6: operand for field selector y must be value of type *T",
            "16:6: operand for field selector x must be value of type T",
            "17:2: operand for field selector x must be value of type F",
        ]
    );
}

#[test]
fn field_selector_on_type_keeps_missing_field_or_method_code() {
    let fset = FileSet::new();
    let src = "package p\ntype S struct{ x int }\nvar _ = S.x\n";
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    assert_eq!(check.errors.len(), 1, "{:?}", check.errors);
    assert_eq!(check.errors[0].code, Code::MissingFieldOrMethod);
}

#[test]
fn field_selector_on_instantiated_and_alias_types() {
    // go1.27.1 go/types: the type is printed as written (`G[int]`, alias `A`).
    let src = "package p\n\
\n\
type G[P any] struct{ x P }\n\
\n\
type A = G[int]\n\
\n\
func _() {\n\
\t_ = G[int].x\n\
\t_ = A.x\n\
}\n";
    assert_eq!(
        errors(src),
        [
            "8:6: operand for field selector x must be value of type G[int]",
            "9:6: operand for field selector x must be value of type A",
        ]
    );
}
