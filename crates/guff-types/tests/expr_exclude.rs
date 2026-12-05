//! `Checker.exclude` on the expression evaluators: `expr`, `genericExpr`
//! (guff's `expr_with_hint` / `expr_with_target`) and `multiExpr` reject a
//! built-in, a type and a no-value call (`len (built-in) must be called`,
//! `int (type) is not an expression`, `f() (no value) used as value`), while
//! `exprOrType` (`call.Fun`, the operand of `x.f`, `*x`, `x[i]` and `new`)
//! rejects only the no-value call (`… used as value or type`), and
//! `check.use` / a lone call argument evaluate with `rawExpr`.
//!
//! Before the port, `expr` left those operands alone and every caller
//! produced its own, different complaint (`non-boolean condition in if
//! statement`, `cannot assign to int in send`, `cannot range over len
//! (built-in)`, …) — 155 of the fixture's lines disagreed.
//!
//! `types_exclude.errs` is every error go1.27.1's go/types reports for the
//! fixture (`Config.Error`). `types_exclude_valid.go` has the legal neighbours
//! of each form (conversions, method expressions, instantiations, `new(x)`,
//! spread calls, builtins) and go/types reports nothing for it.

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
            // A multi-line message (`have (…)` / `want (…)`) is printed by
            // go/types with its continuation lines as they are.
            let msg = format!("a.go:{}:{}: {}", p.line, p.column, e.msg);
            msg.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn excluded_operands_are_reported_as_go_types_does() {
    let got = errors(include_str!("testdata/types_exclude.go"));
    let want: Vec<String> = include_str!("testdata/types_exclude.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got.len(), 116);
    assert_eq!(got, want);
}

#[test]
fn types_builtins_and_calls_in_legal_positions_are_not_excluded() {
    let got = errors(include_str!("testdata/types_exclude_valid.go"));
    assert!(got.is_empty(), "{got:#?}");
}
