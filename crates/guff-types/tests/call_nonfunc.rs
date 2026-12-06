//! go/types' `callExpr` paths that report before the arguments are checked:
//!
//! - A callee whose (common) underlying type is not a signature reports
//!   `invalid operation: cannot call x (…): T is not a function` — or
//!   commonUnder's own cause for a type parameter without one underlying
//!   type (`no specific type`, `func() and func(int) have different
//!   underlying types`) — and does **not** `check.use` the arguments:
//!   `i(undefinedZ)` reports only the call, and a function literal argument's
//!   body is never checked.
//! - Too many explicit type arguments on a callee (`f[A, B, C](x)`) are
//!   reported at the first one too many (`xlist[want]`), and the arguments
//!   are used; on a function value (`g := f[A, B, C]`) `funcInst` reports at
//!   the last one (`ix.indices[got-1]`).
//!
//! `types_call_nonfunc.errs` is every error go1.27.1's go/types reports for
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
            let msg = format!("a.go:{}:{}: {}", p.line, p.column, e.msg);
            msg.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn non_function_callee_and_type_argument_count_match_go_types() {
    let got = errors(include_str!("testdata/types_call_nonfunc.go"));
    let want: Vec<String> = include_str!("testdata/types_call_nonfunc.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
    assert_eq!(got.len(), 43);
}
