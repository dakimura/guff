//! `Checker.verify` / `Checker.implements`' `X does not satisfy Y (cause)`
//! names imported types with the checker's qualifier (go/types'
//! `check.sprintf`): in the type argument, the constraint and the cause
//! (missing / pointer-receiver / wrong-type methods with their
//! `have`/`want` signatures, type-set terms, comparability). An imported type
//! prints as `q.T`, not by its import path.
//!
//! The type-set branch renders its detail like upstream: `possibly missing ~
//! for T in C`, `C mentions V, but V is not in the type set of C`, or `V
//! missing in <terms>` — and the term list, which `check.sprintf` has no case
//! for, goes through `termlist.String` with a nil qualifier, so imported
//! types there keep their full import path.
//!
//! Expected lines are go1.27.5's `go build -gcflags=-e` output (module
//! `example.com` with packages `q` and `p`), sorted by position. The messages
//! are go/types' too; the positions of a call (its `(`) and of a function type
//! used as a type argument (its `(` as well) are the compiler's, which is what
//! golangci-lint prints.
//!
//! Not covered here: a constraint violated by an *inferred* type argument
//! (`tests/infer_verify.rs`) and, where guff differs, a constraint interface
//! used as a type argument (`cannot use type q.Num outside a type
//! constraint`).

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const DEP: &str = r#"package q

type T struct{}

func (*T) M() {}

type U struct{}

func (U) N(x T) {}

type Num interface{ ~int | ~float64 }

type I interface{ M() }

type Item[X any] struct{}

func (*Item[X]) Clone() *Item[X] { return nil }

type C interface{ comparable }
"#;

const MAIN: &str = r#"package p

import "example.com/q"

type I interface{ M() }

type N interface{ N(int) }

type L interface{ ~int | ~string }

type Cloner[X any] interface{ Clone() X }

func f[X I]()            {}
func g[X N]()            {}
func h[X q.Num]()        {}
func k[X L]()            {}
func c[X Cloner[X]]()    {}
func m[X q.I]()          {}
func cmp[X comparable]() {}
func pi[X any]()          {}

type S[X q.Num] struct{}

var _ = f[q.T]
var _ = g[q.U]
var _ = h[string]
var _ = k[q.T]
var _ = c[q.Item[int]]
var _ = m[q.U]
var _ = cmp[func(q.T)]
var _ S[q.T]
var _ = f[*q.Item[int]]
var _ = h[[]q.T]
var _ = m[*q.T]

type L2 interface{ q.T | ~string }

type Mn interface {
	int | q.T
	int
}

type MyInt int

type W struct{ x int }

func k2[X L2]()           {}
func mn[X Mn]()           {}
func pm[X int | string]() {}
func pq[X q.T | []int]()  {}

var _ = k2[int]
var _ = mn[q.T]
var _ = pm[MyInt]
var _ = pq[W]
var _ = cmp[any]
"#;

#[test]
fn instantiation_causes_use_the_checker_qualifier() {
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
        "24:11: q.T does not satisfy I (method M has pointer receiver)",
        "25:11: q.U does not satisfy N (wrong type for method N)\n\t\thave N(q.T)\n\t\twant N(int)",
        "26:11: string does not satisfy q.Num (string missing in ~int | ~float64)",
        "27:11: q.T does not satisfy L (q.T missing in ~int | ~string)",
        "28:11: q.Item[int] does not satisfy Cloner[q.Item[int]] (method Clone has pointer receiver)",
        "29:11: q.U does not satisfy q.I (missing method M)",
        "30:17: func(q.T) does not satisfy comparable",
        "31:9: q.T does not satisfy q.Num (q.T missing in ~int | ~float64)",
        "32:11: *q.Item[int] does not satisfy I (missing method M)",
        "33:11: []q.T does not satisfy q.Num ([]q.T missing in ~int | ~float64)",
        "52:12: int does not satisfy L2 (int missing in example.com/q.T | ~string)",
        "53:12: q.T does not satisfy Mn (Mn mentions q.T, but q.T is not in the type set of Mn)",
        "54:12: MyInt does not satisfy int | string (possibly missing ~ for int in int | string)",
        "55:12: W does not satisfy q.T | []int (W missing in example.com/q.T | []int)",
    ];
    assert_eq!(got, want);
}
