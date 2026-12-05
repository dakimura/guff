//! go/types paths that report differently from a naive port:
//!
//! - `genericType` does not report "X is not a generic type" itself; it only
//!   fills a cause. `instantiatedType` reports it as
//!   `invalid operation: int[0] (int is not a generic type)` on the whole
//!   index expression (type position, expression position, conversion
//!   callee, composite literal type), and the receiver of a method reports
//!   the bare cause.
//! - `check.use` (`use1`) skips the blank identifier, also when
//!   parenthesized, so `undefinedFn(_)` reports only `undefined:
//!   undefinedFn` — not `cannot use _ as value or type`. `_ + 1` is not an
//!   identifier and still reports, as does an element of a composite literal
//!   whose element type is invalid (that path is `exprWithHint`, not `use`).
//!
//! - `typInternal`'s `default` arm reports `%s is not a type` for any other
//!   expression in type position (`G[f()]{}`, `make(f(), 1)`) and then
//!   `check.use`s it. The speculative `typ` of `exprOrType` / `new(x)` must
//!   not reach that arm: the last function checks that a function literal's
//!   body is reported once, not once per evaluation.
//! - `.(type)` outside a type switch is `BadTypeKeyword` on the assertion.
//!
//! `types_generic_cause_use_blank.errs` is every error go1.27.1's go/types
//! reports for the fixture (`Config.Error`), in report order.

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
            let msg = format!("a.go:{}:{}: {}", p.line, p.column, e.msg);
            msg.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn not_a_generic_type_cause_and_blank_use_match_go_types() {
    let got = errors(include_str!("testdata/types_generic_cause_use_blank.go"));
    let want: Vec<String> = include_str!("testdata/types_generic_cause_use_blank.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
    assert_eq!(got.len(), 70);
}
