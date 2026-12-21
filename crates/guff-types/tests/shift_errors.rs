//! Shift expressions: `Checker.shift`'s operand and count checks, its
//! constant-shift bound, and the delayed check of an untyped constant lhs
//! under a non-constant count.
//!
//! Every fixture was produced by go1.27.1's go/types: `.errs` is each
//! reported error (`Config.Error`; `GoVersion` "go1.27", or "go1.12" for the
//! signed-count file), `.types` the recorded type and value (`Info.Types`)
//! of each shift expression and its lhs.

use guff::parser::{parse_file, Mode};
use guff::ast::File;
use guff::position::{FileSet, Pos};
use guff::walk::{inspect, NodeRef};
use guff::token::Token;

use guff_types::{Checker, Config};

fn check(src: &str, go_version: &str) -> (Checker, std::sync::Arc<FileSet>, File) {
    let fset = FileSet::new();
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    // The package's version: a `//go:build` version below go1.21 is raised
    // to go1.21 (`initFiles`).
    let mut check = Checker::new(Config { go_version: go_version.to_string(), ..Config::default() });
    check.check_files(vec![file.clone()]);
    (check, fset, file)
}

fn errors(src: &str, go_version: &str) -> Vec<String> {
    let (check, fset, _) = check(src, go_version);
    render_errors(&check, &fset)
}

fn render_errors(check: &Checker, fset: &FileSet) -> Vec<String> {
    check
        .errors
        .iter()
        .map(|e| {
            if e.pos == 0 {
                return format!("-: {}", e.msg);
            }
            let p = fset.position(Pos(e.pos as i64));
            format!("a.go:{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect()
}

#[test]
fn shift_errors_match_go_types() {
    let got = errors(include_str!("testdata/types_shift.go"), "go1.27");
    assert_eq!(got, lines(include_str!("testdata/types_shift.errs")));
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

/// A signed count needs go1.13, in a shift expression and in `<<=` alike.
#[test]
fn signed_shift_count_requires_go1_13() {
    let got = errors(include_str!("testdata/types_shift_go112.go"), "go1.12");
    assert_eq!(got, lines(include_str!("testdata/types_shift_go112.errs")));
}

/// A constant shift of an untyped float lhs (`2.0 << 3`) is an untyped int,
/// so `x := 2.0 << 3` is an `int`; counts past the width fold to the sign.
#[test]
fn shift_types_and_values_match_go_types() {
    let (check, fset, file) = check(include_str!("testdata/types_shift_types.go"), "go1.27");
    let got_errs = render_errors(&check, &fset);
    let want_errs: Vec<String> = include_str!("testdata/types_shift_types.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got_errs, want_errs);

    let mut got = Vec::new();
    inspect(NodeRef::File(&file), |n| {
        let Some(NodeRef::BinaryExpr(b)) = n else {
            return true;
        };
        if b.op != Token::SHL && b.op != Token::SHR {
            return true;
        }
        for (id, pos) in [(b.id, b.x.pos()), (b.x.id(), b.x.pos())] {
            let p = fset.position(pos);
            let s = match check.info.types.get(&id) {
                Some(tv) => {
                    let mut s = check.type_str(tv.typ);
                    if let Some(v) = &tv.val {
                        s.push_str(" = ");
                        s.push_str(&v.exact_string());
                    }
                    s
                }
                None => "<none>".to_string(),
            };
            got.push(format!("{}:{} {}", p.line, p.column, s));
        }
        true
    });
    assert_eq!(got, lines(include_str!("testdata/types_shift_types.types")));
}

/// `c <<= n` on a constant `c`: Go's shift sets `x.expr = e`, which is nil
/// for an assignment operation, so an overflow has no position and prints
/// no expression; the invalid operand then suppresses the assignment error.
#[test]
fn constant_lhs_assign_op_overflow_matches_go_types() {
    let got = errors(include_str!("testdata/types_shift_assign_const.go"), "go1.27");
    assert_eq!(got, lines(include_str!("testdata/types_shift_assign_const.errs")));
}
