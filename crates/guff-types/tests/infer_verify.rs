//! Constraint violations by **inferred** type arguments (go1.27.1
//! `Checker.instantiateSignature`'s deferred `verify`, and `infer`'s
//! method-set step).
//!
//! An inferred instantiation is verified like an explicit one: the error is
//! `X does not satisfy Y (cause)` at the call (`call.Pos()`), or at the written
//! type argument when the violating one was written (`f3[S](…)`). A generic
//! function *argument* (`ap(fn, …)`) is verified with no written list, so it
//! reports at the call too.
//!
//! A known type argument missing a constraint *method* fails earlier upstream,
//! inside `infer` (step 2's `hasAllMethods`): `in call to fm, X (type q.U) does
//! not satisfy q.I (missing method M)`. guff's step 2 ignores that failure
//! (`infer.rs`), so `verify` catches it instead — same position, same cause,
//! but without the `in call to fm, X (type …)` prefix. Those two lines are
//! asserted separately below so the difference stays visible.
//!
//! Expected lines are go1.27.1's go/types output (source importer, module
//! `example.com` with packages `q` and `p`), sorted by position.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const DEP: &str = r#"package q

type T struct{}

func (*T) M() {}

type U struct{}

type Num interface{ ~int | ~float64 }

type I interface{ M() }
"#;

const MAIN: &str = r#"package p

import "example.com/q"

type S string

func fn[X q.Num](x X)                {}
func fc[X comparable](x X)           {}
func fm[X q.I](x X)                  {}
func f2[A any, B q.Num](a A, b B)    {}
func f3[A q.Num, B any](a A, b B)    {}
func ap[X any](f func(X), x X)       {}
func fs[X ~[]E, E q.Num](x X)        {}
func fv[X q.Num](x ...X)             {}

func _() {
	fn(S("s"))
	fn("s")
	fc([]int{})
	fc(func() {})
	fm(q.U{})
	fm(q.T{})
	f2(1, S(""))
	f2[int](1, S(""))
	f3[S](S(""), 1)
	f3(S(""), 1)
	ap(fn, S(""))
	fs([]string{})
	fv(S(""), S(""))
	var _ func(S) = fn
	_ = fn[S]
}
"#;

#[test]
fn inferred_type_arguments_are_verified() {
    let parse = |fset: &std::sync::Arc<FileSet>, name: &str, src: &str| -> File {
        parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
    };
    let dep_fset = FileSet::new();
    let fset = FileSet::new();
    let mut check = Checker::new(Config::default());
    check.add_dependency_source("example.com/q", vec![parse(&dep_fset, "q.go", DEP)]);
    check.check_files(vec![parse(&fset, "p.go", MAIN)]);
    let mut got: Vec<(usize, usize, String)> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            (p.line as usize, p.column as usize, e.msg.clone())
        })
        .collect();
    got.sort();
    let got: Vec<String> = got
        .into_iter()
        .map(|(l, c, m)| format!("{}:{}: {}", l, c, m))
        .collect();
    let want = [
        "17:2: S does not satisfy q.Num (S missing in ~int | ~float64)",
        "18:2: string does not satisfy q.Num (string missing in ~int | ~float64)",
        "19:2: []int does not satisfy comparable",
        "20:2: func() does not satisfy comparable",
        "23:2: S does not satisfy q.Num (S missing in ~int | ~float64)",
        "24:2: S does not satisfy q.Num (S missing in ~int | ~float64)",
        "25:5: S does not satisfy q.Num (S missing in ~int | ~float64)",
        "26:2: S does not satisfy q.Num (S missing in ~int | ~float64)",
        "27:2: S does not satisfy q.Num (S missing in ~int | ~float64)",
        "28:2: string does not satisfy q.Num (string missing in ~int | ~float64)",
        "29:2: S does not satisfy q.Num (S missing in ~int | ~float64)",
        "30:18: S does not satisfy q.Num (S missing in ~int | ~float64)",
        "31:9: S does not satisfy q.Num (S missing in ~int | ~float64)",
    ];
    // DEFERRED: upstream's lines here are `in call to fm, X (type q.U) does
    // not satisfy q.I (missing method M)` and `… X (type q.T) … (method M has
    // pointer receiver)`, reported by `infer`'s method step (see `infer.rs`).
    let method_step = [
        "21:2: q.U does not satisfy q.I (missing method M)",
        "22:2: q.T does not satisfy q.I (method M has pointer receiver)",
    ];
    let (method, rest): (Vec<String>, Vec<String>) =
        got.into_iter().partition(|l| l.starts_with("21:") || l.starts_with("22:"));
    assert_eq!(rest, want);
    assert_eq!(method, method_step);
}
