//! Constraint violations found by `infer`'s **step 2** (go1.27.1
//! `infer.go`): a known type argument that does not unify with its
//! constraint's core term, `X (type T) does not satisfy C`, or lacks one of
//! its methods, `X (type T) does not satisfy C (cause)`. Upstream's `infer`
//! returns nil there, `arguments` wraps the message in `in call to f, …` at
//! the call, and nothing is instantiated or verified afterwards. Reverse
//! inference (`var _ func(T) = f`) reports it bare at the function operand.
//!
//! The call is still typed from the generic signature, as upstream's
//! `arguments` returns with `rsig = sig`: a non-parameterized result keeps its
//! type (`var _ string = fr(q.U{})` reports the assignment too) and a
//! parameterized one is invalidated (`frx`). A spurious unifier failure on an
//! earlier type parameter (`hc`: interfaces disagreeing on `comparable`) does
//! not hide a real one on a later parameter, and a method that only mentions a
//! type parameter (`Get() V` in `q.Getter2`) does not take the blame for the
//! one that is missing.
//!
//! A type argument that *does* unify with the core term but is outside the
//! type set (`fcore(L{})`) is not step 2's business: `verify` reports it.
//!
//! Expected lines are go1.27.5's `go build -gcflags=-e` output (module
//! `example.com` with packages `q` and `p`), sorted by position. The messages
//! are go/types' too; the positions of a call (its `(`) and of a function type
//! used as a type argument (its `(` as well) are the compiler's, which is what
//! golangci-lint prints.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const DEP: &str = r#"package q

type T struct{}

func (*T) M() {}

type U struct{}

type W struct{}

func (W) M(int) {}

type Num interface{ ~int | ~float64 }

type I interface{ M() }

type Getter[V any] interface{ Get() V }

type G struct{}

func (G) Get() int { return 0 }

type Getter2[V any] interface {
	Get() V
	M()
}
"#;

const MAIN: &str = r#"package p

import "example.com/q"

type S string

type L []int

type IntSlice []int

type Cl[T any] interface{ Clone() T }

type C struct{}

func (C) Clone() C { return C{} }

type D struct{}

func (D) Clone() int { return 0 }

func fm[X q.I](x X)                         {}
func fcore[X interface{ []int }](x X)       {}
func ftil[X interface{ ~[]int }](x X)       {}
func fmap[X interface{ map[int]int }](x X)  {}
func fcl[X Cl[X]](x X)                      {}
func fget[X q.Getter[V], V any](x X) V      { var v V; return v }
func fpart[A any, X interface{ ~[]int }](a A, x X) {}
func ap[X any](f func(X), x X)              {}
func gen[X interface{ ~[]int }](x X)        {}
func two[X q.I, Y interface{ []int }](x X, y Y) {}
func fg2[X q.Getter2[V], V any](x X)        {}
func fg2v[X q.Getter2[V], V any](x X, v V)  {}
func fr[X q.I](x X) int                     { return 0 }
func frx[X q.I](x X) X                      { return x }
func hc[X interface{ comparable; M() }, Y q.I](x X, y Y) {}

func _() {
	fm(q.U{})
	fm(q.T{})
	fm(q.W{})
	fm(&q.T{})
	fcore(map[int]int{})
	fcore(L{})
	fcore([]string{})
	ftil([]string{})
	ftil(IntSlice{})
	ftil(S(""))
	fmap([]int{})
	fcl(C{})
	fcl(D{})
	_ = fget(q.G{})
	fget(q.U{})
	fpart[int](1, []string{})
	fpart(1, []string{})
	ap(gen, []string{})
	two(q.U{}, map[int]int{})
	var _ func([]string) = gen
	var _ func(q.U) = fm
	fg2(q.G{})
	fg2v(q.G{}, 1)
	var _ string = fr(q.U{})
	var _ string = frx(q.U{})
	hc(q.I(nil), q.U{})
}
"#;

#[test]
fn infer_step2_failures_are_reported_with_their_cause() {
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
        "38:4: in call to fm, X (type q.U) does not satisfy q.I (missing method M)",
        "39:4: in call to fm, X (type q.T) does not satisfy q.I (method M has pointer receiver)",
        "40:4: in call to fm, X (type q.W) does not satisfy q.I (wrong type for method M)\n\t\thave M(int)\n\t\twant M()",
        "42:7: in call to fcore, X (type map[int]int) does not satisfy interface{[]int}",
        "43:7: L does not satisfy interface{[]int} (possibly missing ~ for []int in interface{[]int})",
        "44:7: in call to fcore, X (type []string) does not satisfy interface{[]int}",
        "45:6: in call to ftil, X (type []string) does not satisfy interface{~[]int}",
        "47:6: in call to ftil, X (type S) does not satisfy interface{~[]int}",
        "48:6: in call to fmap, X (type []int) does not satisfy interface{map[int]int}",
        "50:5: in call to fcl, X (type D) does not satisfy Cl[X] (wrong type for method Clone)\n\t\thave Clone() int\n\t\twant Clone() X",
        "52:6: in call to fget, X (type q.U) does not satisfy q.Getter[V] (missing method Get)",
        "53:12: in call to fpart[int], X (type []string) does not satisfy interface{~[]int}",
        "54:7: in call to fpart, X (type []string) does not satisfy interface{~[]int}",
        "55:4: in call to ap, X (type []string) does not satisfy interface{~[]int}",
        "56:5: in call to two, X (type q.U) does not satisfy q.I (missing method M)",
        "57:25: X (type []string) does not satisfy interface{~[]int}",
        "58:20: X (type q.U) does not satisfy q.I (missing method M)",
        "59:5: in call to fg2, X (type q.G) does not satisfy q.Getter2[V] (missing method M)",
        "60:6: in call to fg2v, X (type q.G) does not satisfy q.Getter2[V] (missing method M)",
        "61:17: cannot use fr(q.U{}) (value of type int) as string value in variable declaration",
        "61:19: in call to fr, X (type q.U) does not satisfy q.I (missing method M)",
        "62:20: in call to frx, X (type q.U) does not satisfy q.I (missing method M)",
        "63:4: in call to hc, Y (type q.U) does not satisfy q.I (missing method M)",
    ];
    assert_eq!(got, want);
}
