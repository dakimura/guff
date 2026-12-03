//! go/types `callExpr`: when the callee was generic and the call leaves a
//! non-generic signature (`wasGeneric && sig.TypeParams().Len() == 0`), the
//! recorded type of `call.Fun` is updated to the instantiated signature. So
//! `Info.Types[F]` in `F(1)` is `func(x int) int`, not `func[X any](x X) X`;
//! for a partial instantiation `F2[int](1, "x")` the `IndexExpr` is updated
//! and its base `F2` keeps the generic signature.
//!
//! An indexed callee is recorded as soon as it is evaluated (`x.expr =
//! call.Fun; check.record(x)` after `indexExpr`): the element of `fs[0](1)`,
//! the instantiated generic type of a conversion `Box[int](f)`, the generic
//! signature of `F[int]` before it is instantiated.
//!
//! Every expectation was measured with go1.27.1's go/types (a small main that
//! prints `Info.Types[call.Fun]` for each call, and for a parenthesised or
//! indexed callee the type of its operand too).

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
fn inferred_and_partial_calls_record_the_instantiated_signature() {
    let got = call_funs(include_str!("testdata/types_call_fun.go"), false);
    let want: Vec<String> = include_str!("testdata/types_call_fun.want")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}

/// Calls with type errors: an explicitly instantiated callee keeps its
/// instantiated type through argument-count / `...` / argument errors (and
/// a failed inference of an argument's own type parameters); an invalid type
/// argument or a failed inference of the callee leaves the generic signature
/// recorded by `indexExpr`.
#[test]
fn calls_with_errors_record_like_go_types() {
    let got = call_funs(include_str!("testdata/types_call_fun_errors.go"), true);
    let want: Vec<String> = include_str!("testdata/types_call_fun_errors.want")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}
