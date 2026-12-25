//! go/types `recordBuiltinType`: a call to a built-in records the signature
//! of that particular call on `call.Fun` (and on every parenthesised operand
//! inside it) — `len` in `len(s)` is `func([]int) int`, `append` in
//! `append(b, s...)` is `func([]byte, string...) []byte`, `panic` is
//! `func(interface{})`. Untyped constant arguments take their default type
//! (`makeSig` applies `Default`). A call whose result is a constant —
//! `len("abc")`, `len` of an array without calls or receives,
//! `unsafe.Sizeof` of a fixed-size type, `complex(1, 2)` — records nothing,
//! so `call.Fun` keeps the `invalid type` every built-in identifier gets.
//! `len(arr())` and `len(<-ch)` are not constants (`hasCallOrRecv`).
//!
//! Every expectation was measured with go1.27.1's go/types: a small main that
//! type-checks the fixture (`conf.Check("p", …)` with `GoVersion: "go1.27"`)
//! and prints, for each call in source order sorted as strings,
//! `line:col fun=<TypeString(Types[call.Fun], qualifier dropping p)>`, plus
//! `recv=… tparams=N` when that is a `*types.Signature`, plus
//! `inner=<type>` for the operand of a parenthesised or indexed callee.

use guff::ast::Expr;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff::walk::{inspect, NodeRef};
use guff_types::{Checker, Config};

fn call_funs(src: &str, want_errors: bool) -> Vec<String> {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut calls: Vec<(_, i64, Option<_>)> = Vec::new();
    inspect(NodeRef::File(&file), |n| {
        if let Some(NodeRef::CallExpr(c)) = n {
            let inner = match c.fun.as_ref() {
                Expr::ParenExpr(p) => Some(p.x.id()),
                Expr::IndexExpr(ie) => Some(ie.x.id()),
                Expr::IndexListExpr(ie) => Some(ie.x.id()),
                _ => None,
            };
            calls.push((c.fun.id(), c.fun.pos().0, inner));
        }
        true
    });
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    assert_eq!(!check.errors.is_empty(), want_errors, "errors: {:?}", check.errors);
    let mut out: Vec<String> = calls
        .iter()
        .map(|&(id, pos, inner)| {
            let p = fset.position(Pos(pos));
            let Some(tv) = check.info.types.get(&id) else {
                return format!("{}:{} fun=<none>", p.line, p.column);
            };
            let mut s = format!("{}:{} fun={}", p.line, p.column, check.type_str(tv.typ));
            if matches!(check.types.get(tv.typ), guff_types::TypeData::Signature(_)) {
                let recv = match guff_types::signature::signature_recv(&check.types, tv.typ) {
                    Some(r) => r.typ(&check.objects).map(|t| check.type_str(t)).unwrap_or_default(),
                    None => "nil".to_string(),
                };
                let nt = guff_types::signature::signature_type_params(&check.types, tv.typ)
                    .map(|l| l.list().len())
                    .unwrap_or(0);
                s += &format!(" recv={} tparams={}", recv, nt);
            }
            if let Some(itv) = inner.and_then(|i| check.info.types.get(&i)) {
                s += &format!(" inner={}", check.type_str(itv.typ));
            }
            s
        })
        .collect();
    out.sort();
    out
}

#[test]
fn builtin_calls_record_the_signature_of_the_call() {
    let got = call_funs(include_str!("testdata/types_builtin_fun.go"), false);
    let want: Vec<String> = include_str!("testdata/types_builtin_fun.want")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}

/// A built-in call that fails records nothing — except `append`, which
/// records its signature even when `check.arguments` rejected an argument,
/// and `make`, whose size argument is recorded as `invalid type` when it is
/// not a valid index.
#[test]
fn failing_builtin_calls_record_like_go_types() {
    let got = call_funs(include_str!("testdata/types_builtin_fun_errors.go"), true);
    let want: Vec<String> = include_str!("testdata/types_builtin_fun_errors.want")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}


/// `append(bytes, y...)`: go/types takes the special case when the first
/// argument is assignable to `[]byte` and every term of y's type set is a
/// `[]byte` or a string, at least one being a string — so a type parameter
/// constrained by `~[]byte | ~string` is spread as bytes, while `~[]byte`
/// alone goes through the general `...byte` signature.
#[test]
fn append_bytes_special_case_follows_the_type_set() {
    let got = call_funs(include_str!("testdata/types_builtin_append.go"), false);
    let want: Vec<String> = include_str!("testdata/types_builtin_append.want")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}

#[test]
fn append_bytes_special_case_rejects_like_go_types() {
    let got = call_funs(include_str!("testdata/types_builtin_append_errors.go"), true);
    let want: Vec<String> = include_str!("testdata/types_builtin_append_errors.want")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}

/// `Info.Types` of every call argument, `line:col arg=<type>` in source
/// order — measured with the same go1.27.1 main, printing
/// `TypeString(Types[arg])` for each `call.Args` element.
fn call_args(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut args: Vec<(_, i64)> = Vec::new();
    inspect(NodeRef::File(&file), |n| {
        if let Some(NodeRef::CallExpr(c)) = n {
            for a in &c.args {
                args.push((a.id(), a.pos().0));
            }
        }
        true
    });
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    args.iter()
        .map(|&(id, pos)| {
            let p = fset.position(Pos(pos));
            match check.info.types.get(&id) {
                Some(tv) => format!("{}:{} arg={}", p.line, p.column, check.type_str(tv.typ)),
                None => format!("{}:{} arg=<none>", p.line, p.column),
            }
        })
        .collect()
}

/// The special case does not run `check.arguments`, so an untyped string
/// constant spread into it keeps its untyped type.
#[test]
fn append_bytes_special_case_leaves_arguments_untyped() {
    let got = call_args(include_str!("testdata/types_builtin_append.go"));
    let want: Vec<String> = include_str!("testdata/types_builtin_append.args")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}

/// The type errors of the ill-typed append forms, `a.go:line:col: msg` (a
/// multi-line message spans several lines) — what go1.27.1's go/types
/// prints through `Config.Error`, with the positions of go1.27.5's
/// `go build -gcflags=-e`.
#[test]
fn append_bytes_special_case_errors_read_like_go_types() {
    let src = include_str!("testdata/types_builtin_append_errors.go");
    let fset = FileSet::new();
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
    let want: Vec<String> = include_str!("testdata/types_builtin_append_errors.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}
