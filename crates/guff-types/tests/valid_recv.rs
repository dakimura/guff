//! go/types' `validRecv` and `collectRecv`'s instantiated / generic-alias
//! receiver checks:
//!
//! - A receiver whose base type (after one `*` and aliases) is predeclared or
//!   declared in another package reports `cannot define new methods on
//!   non-local type T`; so does a local type whose name starts with `_Ctype_`
//!   (a cgo type).
//! - A local defined type whose underlying is a pointer or interface reports
//!   `invalid receiver type T (pointer or interface type)`; `unsafe.Pointer`
//!   underneath reports `(unsafe.Pointer)`.
//! - Any other receiver type (`[]int`, `*[]int`, `**T`, `struct{}`, …)
//!   reports `invalid receiver type <receiver type>`.
//! - These come from a delayed action (`check.later`), so after the immediate
//!   errors of the file, at the receiver base type expression (after `*`).
//! - A non-generic receiver naming an instance through an alias (`type IA =
//!   G[int]`, also behind pointers) reports `cannot define new methods on
//!   instantiated type G[int]`; a parameterized receiver on a generic alias
//!   reports `cannot define new methods on generic alias type GA[X any]`. Both
//!   are immediate and leave the receiver invalid (no follow-on validRecv).
//! - Also from `collectRecv`/`unpackRecv`/`collectObjects`: `func () f()`
//!   reports `method has no receiver`; several receiver names report `method
//!   has multiple receivers` at the last one; a non-identifier receiver type
//!   parameter names the expression (`receiver type parameter []int must be
//!   an identifier`); a count mismatch says `1 type parameter` (singular).
//!
//! Not covered (not ported): go/types also treats a type declared in a file
//! whose name starts with `_cgo_` as non-local; guff-types has no file names.
//!
//! `types_valid_recv.errs` is every error go1.27.1's go/types reports for the
//! fixture (`Config.Error`, source importer, the dependency below as
//! `example.com/q`), in report order.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};

use guff_types::{Checker, Config};

const DEP: &str = "package q\n\ntype T struct{}\ntype I interface{ m() }\n";

fn parse(fset: &std::sync::Arc<FileSet>, name: &str, src: &str) -> File {
    let mut f = parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse");
    f.go_version = "go1.27".to_string();
    f
}

fn errors(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse(&fset, "a.go", src);
    let dep = parse(&fset, "q.go", DEP);
    let mut check = Checker::new(Config::default());
    check.add_dependency_source("example.com/q", vec![dep]);
    check.check_files(vec![file]);
    check
        .errors
        .iter()
        .flat_map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            let msg = format!("{}:{}:{}: {}", p.filename, p.line, p.column, e.msg);
            msg.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn receiver_errors_match_go_types() {
    let got = errors(include_str!("testdata/types_valid_recv.go"));
    let want: Vec<String> = include_str!("testdata/types_valid_recv.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
    assert_eq!(got.len(), 51);
}

/// Valid receivers report nothing: a local defined type (also behind `*`, an
/// alias of one, an alias of a pointer to one), a generic type with receiver
/// type parameters (also behind `*`, and an unused `_` parameter).
#[test]
fn valid_receivers_report_nothing() {
    let src = "package p\n\
        type T struct{}\n\
        type N int\n\
        type F func()\n\
        type S []int\n\
        type AT = T\n\
        type AP = *T\n\
        type G[X any] struct{}\n\
        type H[X, Y any] []X\n\
        func (T) a()\n\
        func (*T) b()\n\
        func (N) c()\n\
        func (*N) d()\n\
        func (F) e()\n\
        func (S) f()\n\
        func (AT) g()\n\
        func (*AT) h()\n\
        func (AP) i()\n\
        func (G[X]) j()\n\
        func (*G[_]) k()\n\
        func (H[A, B]) l()\n\
        func (t *T) m() { _ = t }\n";
    assert_eq!(errors(src), Vec::<String>::new());
}

/// A receiver through an alias that refers to itself (`type A = *A`) is
/// invalid: go/types invalidates the alias when it declares it, so the
/// receiver gets no error of its own; only the cycle is reported
/// (`validCycle`). Without the cycle check the instantiated-type walk
/// followed `A -> *A` forever.
#[test]
fn receivers_through_cyclic_aliases_report_only_the_cycle() {
    let src = "package p\n\
        type A = *A\n\
        type B = *C\n\
        type C = B\n\
        type D = []D\n\
        type E = map[int]*E\n\
        type F = *[2]F\n\
        func (A) a()\n\
        func (*A) b()\n\
        func (B) c()\n\
        func (*C) d()\n\
        func (D) e()\n\
        func (*E) f()\n\
        func (F) g()\n";
    assert_eq!(
        errors(src),
        vec![
            "a.go:2:6: invalid recursive type: A refers to itself",
            "a.go:3:6: invalid recursive type B",
            "a.go:5:6: invalid recursive type: D refers to itself",
            "a.go:6:6: invalid recursive type: E refers to itself",
            "a.go:7:6: invalid recursive type: F refers to itself",
        ]
    );
}

/// An alias of a non-cyclic slice is still checked (`type S = []T` reports
/// `invalid receiver type S`), and an alias of an alias of `*T` is valid.
#[test]
fn acyclic_alias_chains_are_still_checked() {
    let src = "package p\n\
        type T struct{}\n\
        type A = *T\n\
        type B = A\n\
        func (B) m()\n\
        type S = []T\n\
        func (S) n()\n";
    assert_eq!(errors(src), vec!["a.go:7:7: invalid receiver type S".to_string()]);
}
