//! Tests for `mono.rs` (chunk 58) — detection of unbounded recursive
//! instantiation (non-monomorphizable packages).
//!
//! The graph-detection core (`MonoGraph::record_instance` + `monomorph`) is
//! exercised directly: we build type parameters in the checker's arenas and
//! feed instantiations to the graph, then assert whether a positive-weight
//! cycle is reported. The tests at the bottom go through source: go/types'
//! `TestMonoGood` / `TestMonoBad`, the positions of a report, and instances
//! whose expansion never ends.

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;

use guff_types::{new_pointer, new_type_name, new_type_param, Checker, Config, TypeId};
use guff_types_errors::Code;

fn parse(src: &str) -> guff::ast::File {
    let fset = FileSet::new();
    parse_file(&fset, "test.go", src.as_bytes(), Mode::NONE).expect("parse should succeed")
}

fn check_src(src: &str) -> Checker {
    let mut check = Checker::new(Config::default());
    check.check_files(vec![parse(src)]);
    check
}

fn has_cycle_error(check: &Checker) -> bool {
    check
        .errors
        .iter()
        .any(|e| e.code == Code::InvalidInstanceCycle)
}

/// Creates a fresh type parameter named `name` belonging to the checker's
/// package (so `assign`'s same-package guard admits it). Returns the
/// `TypeParam` `TypeId`.
fn new_local_tparam(check: &mut Checker, name: &str) -> TypeId {
    let tn = new_type_name(&mut check.objects, name, None);
    let pkg = check.pkg;
    tn.set_pkg(&mut check.objects, pkg);
    new_type_param(&mut check.types, tn, None)
}

/// `T` instantiated as `*T` is a derived type: the self-edge `T <- T` has
/// weight 1, which is a positive-weight cycle (unbounded instantiation).
#[test]
fn pointer_self_instantiation_is_a_cycle() {
    let mut check = Checker::new(Config::default());
    let t = new_local_tparam(&mut check, "T");
    let ptr_t = new_pointer(&mut check.types, t);

    check.mono.record_instance(
        &check.types,
        &check.objects,
        &check.scopes,
        &check.packages,
        check.pkg,
        0,
        &[t],
        &[ptr_t],
        &[],
    );

    check.monomorph();
    assert!(
        has_cycle_error(&check),
        "expected a positive-weight cycle, got: {:?}",
        check.errors
    );
}

/// `T` instantiated as `T` itself is a zero-weight self-edge: allowed,
/// because static instantiation reaches a fixed point.
#[test]
fn identity_self_instantiation_is_not_a_cycle() {
    let mut check = Checker::new(Config::default());
    let t = new_local_tparam(&mut check, "T");

    check.mono.record_instance(
        &check.types,
        &check.objects,
        &check.scopes,
        &check.packages,
        check.pkg,
        0,
        &[t],
        &[t],
        &[],
    );

    check.monomorph();
    assert!(
        !has_cycle_error(&check),
        "zero-weight self-edge should be allowed, got: {:?}",
        check.errors
    );
}

/// `T` instantiated with a concrete `int` produces no flow edges at all.
#[test]
fn concrete_instantiation_has_no_edges() {
    let mut check = Checker::new(Config::default());
    let t = new_local_tparam(&mut check, "T");
    let int_t = check.typ[guff_types::BasicKind::Int as usize];

    check.mono.record_instance(
        &check.types,
        &check.objects,
        &check.scopes,
        &check.packages,
        check.pkg,
        0,
        &[t],
        &[int_t],
        &[],
    );

    check.monomorph();
    assert!(
        !has_cycle_error(&check),
        "concrete instantiation should not cycle, got: {:?}",
        check.errors
    );
}

/// A two-parameter swap (`A := B`, `B := A`) forms only zero-weight edges
/// (each target *is* the other parameter): an allowed fixed-point cycle.
#[test]
fn two_param_swap_is_zero_weight() {
    let mut check = Checker::new(Config::default());
    let a = new_local_tparam(&mut check, "A");
    let b = new_local_tparam(&mut check, "B");

    check.mono.record_instance(
        &check.types,
        &check.objects,
        &check.scopes,
        &check.packages,
        check.pkg,
        0,
        &[a, b],
        &[b, a],
        &[],
    );

    check.monomorph();
    assert!(
        !has_cycle_error(&check),
        "parameter swap is zero-weight, got: {:?}",
        check.errors
    );
}

/// `A` instantiated as `map[A]A` derives from `A` twice (weight-1 edges):
/// a positive-weight self-cycle.
#[test]
fn map_self_instantiation_is_a_cycle() {
    use guff_types::new_map;

    let mut check = Checker::new(Config::default());
    let a = new_local_tparam(&mut check, "A");
    let map_aa = new_map(&mut check.types, a, a);

    check.mono.record_instance(
        &check.types,
        &check.objects,
        &check.scopes,
        &check.packages,
        check.pkg,
        0,
        &[a],
        &[map_aa],
        &[],
    );

    check.monomorph();
    assert!(
        has_cycle_error(&check),
        "map[A]A derives A: expected a cycle, got: {:?}",
        check.errors
    );
}

/// Imported (other-package) type parameters are ignored: `assign` bails when
/// the type parameter's object does not belong to the package being checked.
#[test]
fn foreign_package_tparam_is_ignored() {
    let mut check = Checker::new(Config::default());
    // A type parameter whose object has no package (not `check.pkg`).
    let tn = new_type_name(&mut check.objects, "T", None);
    let t = new_type_param(&mut check.types, tn, None);
    let ptr_t = new_pointer(&mut check.types, t);

    check.mono.record_instance(
        &check.types,
        &check.objects,
        &check.scopes,
        &check.packages,
        check.pkg,
        0,
        &[t],
        &[ptr_t],
        &[],
    );

    check.monomorph();
    assert!(
        !has_cycle_error(&check),
        "foreign type parameter must be ignored, got: {:?}",
        check.errors
    );
}

// ---------------------------------------------------------------------------
// Whole-package smoke tests: `monomorph` must be a no-op for ordinary code.
// ---------------------------------------------------------------------------

#[test]
fn concrete_generic_call_is_not_a_cycle() {
    let check = check_src(
        "package p\n\
         func id[T any](x T) T { return x }\n\
         func g() { id(0) }\n",
    );
    assert!(
        !has_cycle_error(&check),
        "concrete generic call should not cycle, got: {:?}",
        check.errors
    );
}

#[test]
fn non_generic_package_has_no_cycle() {
    let check = check_src(
        "package p\n\
         type T int\n\
         func f(a int) int { return a }\n",
    );
    assert!(
        !has_cycle_error(&check),
        "non-generic package should not report a cycle: {:?}",
        check.errors
    );
}

/// Checks each source in a package `x` of its own on a thread with the stack
/// of a rayon worker, so an expansion that nests too deep fails here too.
fn check_all(sources: &[&str]) -> Vec<Vec<(Code, String)>> {
    let sources: Vec<String> = sources
        .iter()
        .map(|s| format!("package x; import `unsafe`; var _ unsafe.Pointer;\n{s}\n"))
        .collect();
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            sources
                .iter()
                .map(|s| check_src(s).errors.iter().map(|e| (e.code, e.msg.clone())).collect())
                .collect()
        })
        .unwrap()
        .join()
        .unwrap()
}

/// go/types' `TestMonoGood` (mono_test.go).
#[test]
fn upstream_mono_good() {
    let goods = [
        "func F[T any](x T) { F(x) }",
        "func F[T, U, V any]() { F[U, V, T](); F[V, T, U]() }",
        "type Ring[A, B, C any] struct { L *Ring[B, C, A]; R *Ring[C, A, B] }",
        "func F[T any]() { type U[T any] [unsafe.Sizeof(F[*T])]byte }",
        "func F[T any]() { type U[T any] [unsafe.Sizeof(F[*T])]byte; var _ U[int] }",
        "type U[T any] [unsafe.Sizeof(F[*T])]byte; func F[T any]() { var _ U[U[int]] }",
        "func F[T any]() { type A = int; F[A]() }",
    ];
    for (src, errors) in goods.iter().zip(check_all(&goods)) {
        assert!(
            errors.iter().all(|(c, _)| *c != Code::InvalidInstanceCycle),
            "{src}: {errors:?}"
        );
    }
}

/// go/types' `TestMonoBad` (mono_test.go).
#[test]
fn upstream_mono_bad() {
    let bads = [
        "func F[T any](x T) { F(&x) }",
        "func F[T any]() { F[*T]() }",
        "func F[T any]() { F[[]T]() }",
        "func F[T any]() { F[[1]T]() }",
        "func F[T any]() { F[chan T]() }",
        "func F[T any]() { F[map[*T]int]() }",
        "func F[T any]() { F[map[error]T]() }",
        "func F[T any]() { F[func(T)]() }",
        "func F[T any]() { F[func() T]() }",
        "func F[T any]() { F[struct{ t T }]() }",
        "func F[T any]() { F[interface{ t() T }]() }",
        "type U[_ any] int; func F[T any]() { F[U[T]]() }",
        "func F[T any]() { type U int; F[U]() }",
        "func F[T any]() { type U int; F[*U]() }",
        "type U[T any] int; func (U[T]) m() { var _ U[*T] }",
        "type U[T any] int; func (*U[T]) m() { var _ U[*T] }",
        "type U[T1 any] [unsafe.Sizeof(F[*T1])]byte; func F[T2 any]() { var _ U[T2] }",
        "func F[A, B, C, D, E any]() { F[B, C, D, E, *A]() }",
        "type U[_ any] int; const X = unsafe.Sizeof(func() { type A[T any] U[A[*T]] })",
        "func F[T any]() { type A = *T; F[A]() }",
        "type A[T any] struct { _ A[*T] }",
        "type T struct{}; func (t T) M[P any]() { t.M[*P]() }",
        "type T struct{}; func (t T) A[P any]() { t.B[*P]() }; func (t T) B[Q any]() { t.A[*Q]() }",
        "type G[T any] int; func (g G[T]) M[P any]() { g.M[*P]() }",
        "type G[T any] int; func (g G[T]) A[P any]() { g.B[*P]() }; func (g G[T]) B[Q any]() { g.A[*Q]() }",
    ];
    for (src, errors) in bads.iter().zip(check_all(&bads)) {
        assert!(!errors.is_empty(), "{src}: unexpected success");
    }
}

/// One package per shape, with the report of golangci-lint 2.16.0 for it (what
/// the compiler prints): `line:col: message`, the later lines tab-indented.
/// `c09` and `d06` compile.
#[test]
fn cycle_reports_match_the_compiler() {
    let cases: &[(&str, &str)] = &[
        (
            r#"package a01

type U[P any] struct{ u *U[U[P]] }"#,
            "3:8: instantiation cycle:\n\t3:28: P instantiated as U[P]",
        ),
        (
            r#"package a02

type U[P any] struct{ u *U[U[P]] }

func F(u U[int]) { _ = u.u.u }"#,
            "3:8: instantiation cycle:\n\t3:28: P instantiated as U[P]",
        ),
        (
            r#"package a03

type U[P any] struct{ u *U[*P] }

func F(u U[int]) { _ = u.u.u.u.u.u.u.u.u.u }"#,
            "3:8: instantiation cycle:\n\t3:28: P instantiated as *P",
        ),
        (
            r#"package a04

type U[P any] struct{ u []U[[]P] }

type V[P any] struct{ u func(V[map[string]P]) }"#,
            "3:8: instantiation cycle:\n\t3:29: P instantiated as []P",
        ),
        (
            r#"package a05

type U[P any] struct {
	a *U[U[P]]
	b *U[*P]
}

func F(u U[int]) { _, _ = u.b.b.b, u.a.b.a }"#,
            "3:8: instantiation cycle:\n\t4:7: P instantiated as U[P]",
        ),
        (
            r#"package a07

type A[P any] struct{ b *B[A[P]] }

type B[Q any] struct{ a *A[Q] }

func F(a A[int]) { _ = a.b.a }"#,
            "3:8: instantiation cycle:\n\t5:28: P instantiated as Q\n\t3:28: Q instantiated as A[P]",
        ),
        (
            r#"package a09

func f[T any](n int) {
	if n > 0 {
		f[*T](n - 1)
	}
}

func G() { f[int](3) }"#,
            "3:8: instantiation cycle:\n\t5:5: T instantiated as *T",
        ),
        (
            r#"package a10

type T[P any] struct{ v P }

func (t T[P]) M() T[*P] { return T[*P]{} }

func F(t T[int]) { _ = t.M().M() }"#,
            "3:8: instantiation cycle:\n\t5:21: P instantiated as *P",
        ),
        (
            r#"package a12

type List[P any] = []P

type U[P any] struct{ u *U[List[P]] }

func F(u U[string]) { _ = u.u }"#,
            "5:8: instantiation cycle:\n\t5:28: P instantiated as List[P]",
        ),
        (
            r#"package a14

type U[P any] interface{ m() U[*P] }

func F(u U[int]) { _ = u.m().m() }"#,
            "3:8: instantiation cycle:\n\t3:32: P instantiated as *P",
        ),
        (
            r#"package a15

func f[T any](n int) {
	type local struct{ v T }
	if n > 0 {
		f[local](n - 1)
	}
}

func G() { f[int](3) }"#,
            "3:8: instantiation cycle:\n\t6:5: T instantiated as local\n\t4:7: local implicitly parameterized by T",
        ),
        (
            r#"package a16

type U[P any] struct{ u *U[struct{ x P }] }

type W[P any] struct{ u *W[func(P) error] }

func F(u U[int], w W[int]) { _ = u.u.u; _ = w.u.u }"#,
            "3:8: instantiation cycle:\n\t3:28: P instantiated as struct{x P}",
        ),
        (
            r#"package a17

type T[P any] struct{ v P }

func (t T[P]) M() { var x T[*P]; x.M() }"#,
            "3:8: instantiation cycle:\n\t5:29: P instantiated as *P",
        ),
        (
            r#"package a18

func f[T any](v T, n int) {
	if n > 0 {
		f(&v, n-1)
	}
}

func g[A, B any](n int) { h[B, A](n) }

func h[C, D any](n int) { g[[]C, D](n) }

func G() { f(1, 3); g[int, int](1) }"#,
            "9:8: instantiation cycle:\n\t11:29: A instantiated as []C\n\t9:29: C instantiated as B\n\t11:34: B instantiated as D\n\t9:32: D instantiated as A",
        ),
        (
            r#"package b01

func f[T any](v T, n int) {
	if n > 0 {
		f(&v, n-1)
	}
}

func G() { f(1, 3) }"#,
            "3:8: instantiation cycle:\n\t5:4: T instantiated as *T",
        ),
        (
            r#"package b02

type T struct{}

func (t T) M[P any]() { t.M[*P]() }"#,
            "5:14: instantiation cycle:\n\t5:29: P instantiated as *P",
        ),
        (
            r#"package b03

type G[T any] int

func (g G[T]) A[P any]() { g.B[*P]() }

func (g G[T]) B[Q any]() { g.A[*Q]() }"#,
            "5:17: instantiation cycle:\n\t7:32: P instantiated as *Q\n\t5:32: Q instantiated as *P",
        ),
        (
            r#"package b08

type S[P any] []S[*P]

func F(s S[int]) {
	for _, a := range s {
		for _, b := range a {
			for _, c := range b {
				for _, d := range c {
					for _, e := range d {
						for _, f := range e {
							_ = f[0][0][0]
						}
					}
				}
			}
		}
	}
}"#,
            "3:8: instantiation cycle:\n\t3:19: P instantiated as *P",
        ),
        (
            r#"package b09

type Fooer interface{ Foo() }

type Fooable[F Fooer] struct{ ptr F }

func (f *Fooable[F]) Adapter() *Fooable[*FooerImpl[F]] {
	return &Fooable[*FooerImpl[F]]{&FooerImpl[F]{}}
}

type FooerImpl[F Fooer] struct{}

func (fi *FooerImpl[F]) Foo() {}"#,
            "5:14: instantiation cycle:\n\t7:41: F instantiated as *FooerImpl[F]",
        ),
        (
            r#"package b10

type List[P any] struct{}

func (_ List[P]) m() (_ List[List[P]]) { return }"#,
            "3:11: instantiation cycle:\n\t5:30: P instantiated as List[P]",
        ),
        (
            r#"package b11

type T struct{}

func use(n int) { rec(T{}, n) }

func rec[A any](v A, n int) {
	other[A](n)
	rec([]A{v}, n)
}

func other[B any](n int) { third[*B](n) }

func third[C any](n int) { other[C](n) }"#,
            "14:12: instantiation cycle:\n\t12:34: C instantiated as *B\n\t14:34: B instantiated as C",
        ),
        (
            r#"package b14

func f[P *Q, Q any](P, Q) {
	_ = f[P]
}

func f2[P *Q, Q any](P, Q) {
	_ = f2[*P]
}"#,
            "7:9: instantiation cycle:\n\t8:9: P instantiated as *P",
        ),
        (
            r#"package c04

func f[A, B any](a A, b B, n int) {
	f[*A](&a, b, n)
}"#,
            "3:8: instantiation cycle:\n\t4:4: A instantiated as *A",
        ),
        (
            r#"package c05

func f[A, B any](a A, b B, n int) {
	f[A](a, &b, n)
}"#,
            "3:11: instantiation cycle:\n\t4:6: B instantiated as *B",
        ),
        (
            r#"package c06

type r struct{ f func(int) }

func f[A any](a A) {
	var g func(*A) = f
	_ = g
}"#,
            "5:8: instantiation cycle:\n\t6:19: A instantiated as *A",
        ),
        (
            r#"package c08

type W[P any] struct {
	b *W[func(P) P]
	c *W[struct{ x, y P }]
	d *W[[2]P]
	e *W[chan P]
	f *W[interface{ m(P) }]
	g *W[map[string]P]
}

func F(u W[int]) { _ = u.b.c.d.e.f.b.c.d.e.f.g }"#,
            "3:8: instantiation cycle:\n\t4:11: P instantiated as func(P) P",
        ),
        (
            r#"package c09

func ap[T any](g func(T), v T) { g(v) }

func f[A any](a A) {
	ap(f, &a)
}"#,
            "",
        ),
        (
            r#"package c10

type W[P any] struct{ w *W[[]P] }

func f[A any](a A, n int) {
	f(&a, n)
}

func g[B any](n int) {
	g[[]B](n)
}"#,
            "3:8: instantiation cycle:\n\t3:28: P instantiated as []P",
        ),
        (
            r#"package c11

func g[B, C any](c C, n int) {
	g[[]B](c, n)
	h(&c, n)
}

func h[D any](d D, n int) {
	g[D](d, n)
	h[*D](nil, n)
}

type T[P any] struct{}

func (t *T[P]) m(n int) {
	h(t, n)
	var u T[T[P]]
	u.m(n)
}"#,
            "8:8: instantiation cycle:\n\t10:4: D instantiated as *D",
        ),
        (
            r#"package c12

type U[P any] struct{ u *U[U[P]] }

func F(u U[int]) { _ = u }

func f[T any]() { type local struct{ v T }; f[map[string]local]() }"#,
            "7:24: instantiation cycle:\n\t7:24: local implicitly parameterized by T\n\t7:47: T instantiated as map[string]local",
        ),
        (
            r#"package a06

type U[P, Q any] struct{ u *U[Q, []P] }

func F(u U[int, string]) { _ = u.u.u }"#,
            "3:8: instantiation cycle:\n\t3:31: P instantiated as Q\n\t3:34: Q instantiated as []P",
        ),
        (
            r#"package c13

type T[P any] struct{ p P }

func (t T[P]) M[Q any](q Q) { t.N[*Q](nil) }
func (t T[P]) N[Q any](q Q) { T[Q]{}.M(t) }"#,
            "5:17: instantiation cycle:\n\t6:39: Q instantiated as T[P]\n\t6:33: P instantiated as Q\n\t5:35: Q instantiated as *Q",
        ),
        (
            r#"package d02

type T[P any] struct{ p P }

func (t T[P]) M[Q any](q Q) { t.N[*Q](nil) }
func (t T[P]) N[Q any](q Q) { T[Q]{}.M(t) }

func ap[A, B any](a A, f func(A) B) {}
func id[A any](a A) A { ap([]A{a}, id); return a }"#,
            "6:17: instantiation cycle:\n\t5:35: Q instantiated as *Q\n\t6:39: Q instantiated as T[P]\n\t6:33: P instantiated as Q",
        ),
        (
            r#"package d06

func ap[A, B any](a A, f func(A) B) {}
func id[A any](a A) A { ap([]A{a}, id); return a }"#,
            "",
        ),
    ];
    for (src, want) in cases {
        let check = check_src(src);
        let got: Vec<String> = check
            .errors
            .iter()
            .map(|e| {
                let before = &src[..e.pos as usize - 1];
                let line = before.matches('\n').count() + 1;
                let col = before.len() - before.rfind('\n').map_or(0, |i| i + 1) + 1;
                match e.msg.strip_prefix('\t') {
                    Some(step) => format!("\t{line}:{col}: {step}"),
                    None => format!("{line}:{col}: {}", e.msg),
                }
            })
            .collect();
        assert_eq!(got.join("\n"), *want, "{src}");
    }
}

/// Types whose instances mention ever larger instances of themselves. Go
/// expands them on demand; guff's eager expansion overflowed the stack and
/// took the whole process down.
#[test]
fn endless_expansion_is_a_cycle_error() {
    let use_it = |ty: &str| format!("{ty}; func F(u U[int]) {{ _ = u }}");
    for ty in [
        "type U[P any] struct{ u *U[U[P]] }",
        "type U[P any] struct{ u *U[*P] }",
        "type U[P any] struct{ u []U[[]P] }",
        "type U[P any] struct{ u func(U[map[string]P]) }",
        "type U[P any] struct{ a *U[U[P]]; b *U[*P]; c *U[chan P] }",
        "type U[P any] struct{ u *U[struct{ x P }] }",
        "type U[P any] struct{ u *U[func(P) error] }",
        "type U[P any] interface{ m() U[*P] }",
        "type List[P any] = []P; type U[P any] struct{ u *U[List[P]] }",
        "type V[P, Q any] struct{ u *V[Q, []P] }; type U[P any] struct{ v V[P, P] }",
        "type U[P any] struct{ b *B[U[P]] }; type B[Q any] struct{ a *U[Q] }",
    ] {
        let used = use_it(ty);
        for (src, errors) in [ty, used.as_str()].iter().zip(check_all(&[ty, &used])) {
            let heads = errors.iter().filter(|(_, m)| m == "instantiation cycle:").count();
            assert_eq!(heads, 1, "{src}: {errors:?}");
            assert!(
                errors.iter().all(|(c, _)| *c == Code::InvalidInstanceCycle),
                "{src}: {errors:?}"
            );
        }
    }
}

/// Selecting past the depth that is expanded eagerly still finds the field,
/// and another error in the package is reported alone, as upstream does.
#[test]
fn endless_expansion_continues_on_demand() {
    let errors = check_all(&[
        "type U[P any] struct{ u *U[*P]; v []U[[]P] }\n\
         func F(u U[int]) { _ = u.u.u.u.u.u.u.v[0].v[0].v[0].v[0].v[0].u.u.u.u.u.u }",
        "type U[P any] struct{ u *U[U[P]] }; func F(u U[int]) int { return `x` }",
    ]);
    assert_eq!(errors[0].len(), 2, "{errors:?}");
    assert_eq!(errors[0][0].1, "instantiation cycle:");
    assert_eq!(errors[1].len(), 1, "{errors:?}");
    assert_ne!(errors[1][0].0, Code::InvalidInstanceCycle);
}

/// Valid programs. An expansion ends when the instances repeat, and they
/// repeat only if equal type arguments are recognized although substitution
/// made them anew (`Ignore`, `Node`, `Fixed`) — and `Seven` has 5040.
#[test]
fn valid_recursive_instances_check_cleanly() {
    let sources = [
        "type Ignore[P any] = int; type U[P any] struct{ u *U[Ignore[P]]; n int }\n\
         func (u *U[P]) M() *U[Ignore[P]] { return u.u }\n\
         func F(u *U[string]) int { return u.u.u.u.u.u.u.u.u.M().M().M().u.n }",
        "type Ignore[P any] = int; type U[P, Q, R any] struct {\n\
         \ta *U[Ignore[P], Q, R]; b *U[P, Ignore[Q], R]; c *U[Q, R, P]; p P }\n\
         func F(u U[int, string, bool]) (string, bool) { return u.c.p, u.a.b.c.c.p }",
        "type Node[K, V any] struct { Val V; Stats *Node[K, func(K) error] }\n\
         func New[K, V any](v V) *Node[K, V] { return &Node[K, V]{Val: v} }\n\
         func F() error { return New[int](`s`).Stats.Stats.Stats.Stats.Stats.Stats.Stats.Val(1) }",
        "type Fixed[P, Q any] struct {\n\
         \ta *Fixed[[]Q, Q]; b *Fixed[map[string]Q, Q]; c *Fixed[struct{ x Q; y chan<- Q }, Q]\n\
         \td *Fixed[interface{ m(Q) [3]Q }, Q]; p P }\n\
         func F(u Fixed[int, int]) []int { return u.a.b.c.d.d.c.b.a.p }",
        "type Ignore[P any] = int\n\
         type V[P any] struct { n int; u *U[Ignore[P]] }\n\
         type U[P any] struct { V[P]; k int }\n\
         func F(v V[string]) int { return v.u.u.u.u.u.u.n }",
        "type Ignore[P any] = int; type SS[P any] []SS[Ignore[P]]\n\
         func F(s SS[string]) { s[0][0][0] = SS[int]{{}, {{}}, {{{{{{{}}}}}}}} }",
        "type Ignore[P any] = int; type U[P any] struct { u *U[Ignore[P]]; n int }\n\
         func f[P any, Q interface{ *U[P] }](p P) (q Q) { return }\n\
         func F() int { x := f(`s`); return x.u.u.u.u.u.u.u.n }",
        "type Seven[A, B, C, D, E, F, G any] struct {\n\
         \tl *Seven[B, C, D, E, F, G, A]; s *Seven[B, A, C, D, E, F, G]; a A }\n\
         func H(r Seven[int, string, bool, uint, byte, int8, int16]) (bool, string) {\n\
         \treturn r.l.l.a, r.l.l.l.l.l.l.l.s.a }",
        // Type arguments that get deeper, but only until they have moved
        // through all type parameters.
        "type V[A, B, C, D, E, F any] struct { W[A, B, C, D, E, F]; K int }\n\
         type W[A, B, C, D, E, F any] struct { N *V[*B, *C, *D, *E, *F, int]; X A }\n\
         func F(w W[int, int, int, int, int, int]) (****int, bool) {\n\
         \treturn w.N.N.N.N.X, *w.N.W.N.W.N.W.N == *w.N.N.N.N }",
        "type S[A, B, C, D, E, F, G, H any] []S[[]B, []C, []D, []E, []F, []G, []H, int]\n\
         var _ = S[int, int, int, int, int, int, int, int]{{{{{{{{{{}}}}}}}}}}",
        "type L[P any] struct{ v []P }\n\
         func F(l L[L[L[L[L[L[L[L[int]]]]]]]]) int { return l.v[0].v[0].v[0].v[0].v[0].v[0].v[0].v[0] }",
    ];
    for (src, errors) in sources.iter().zip(check_all(&sources)) {
        assert!(errors.is_empty(), "{src}: {errors:?}");
    }
}

/// A type parameter that receives no other type parameter is not in the flow
/// graph. Counting it moved the report to another vertex of the cycle.
#[test]
fn unrelated_instances_do_not_move_the_report() {
    let errors = check_all(&["type List[P any] struct{ V []P }\nvar L List[int]\n\
         func G[A any](a A) { H(func() A { return a }) }\n\
         func H[B any](b B) { G[func() B](nil) }"]);
    let msgs: Vec<&str> = errors[0].iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(
        msgs,
        [
            "instantiation cycle:",
            "\tA instantiated as func() B",
            "\tB instantiated as func() A",
        ]
    );
}
