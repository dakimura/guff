//! What follows from three things go/types gets right and guff took for errors:
//! a type declared by an instance of a type still being declared (`bar`), a
//! generic function as the argument of a generic function (`f(g)`), and `iota`
//! in a function literal inside a constant declaration.
//!
//! Expected lines are go1.27.5's `go build -gcflags=-e` output. The valid
//! programs are in the golden case `typecheck-valid-generics-iota`.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const DECLS: &str = "package p
type foo[P any] struct { x *bar[P]; p P }
type bar[Q any] foo[Q]
type slice[P any] []elem[P]
type elem[Q any] slice[Q]
func f[P any](p P) P { return p }
func g[Q int](Q) {}
func h[Q string](Q) {}
func two[P any](P, P) {}
func cmp[P comparable](P) {}
func meth[P interface{ M() }](P) {}
var b *bar[int]
var s elem[int]
";

/// `line:col: message` of each error in `src`, in source order.
fn errors(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let mut out: Vec<(usize, usize, String)> = check
        .errors
        .iter()
        .map(|e| {
            let pos = fset.position(Pos(e.pos.into()));
            (pos.line as usize, pos.column as usize, e.msg.clone())
        })
        .collect();
    out.sort();
    out.into_iter().map(|(line, col, msg)| format!("{line}:{col}: {msg}")).collect()
}

/// Each line on its own after [`DECLS`] gives exactly the error next to it.
fn check(cases: &[(&str, &str)]) {
    let at = DECLS.lines().count() + 1;
    for (line, want) in cases {
        let want: Vec<String> = match *want {
            "" => Vec::new(),
            w => vec![format!("{at}:{w}")],
        };
        assert_eq!(errors(&format!("{DECLS}{line}\n")), want, "{line}");
    }
}

#[test]
fn a_type_waiting_for_an_instance() {
    check(&[
        ("var _ = (*foo[int])(b)", ""),
        ("var _ = foo[int](*b)", ""),
        ("var _ = slice[int](s)", ""),
        ("var _ string = b.p", "16: cannot use b.p (variable of type int) as string value in variable declaration"),
        ("var _ string = b.x.x.p", "16: cannot use b.x.x.p (variable of type int) as string value in variable declaration"),
        ("var _ = b.y", "11: b.y undefined (type *bar[int] has no field or method y)"),
        ("var _ = (*foo[string])(b)", "24: cannot convert b (variable of type *bar[int]) to type *foo[string]"),
        ("var _ = foo[string](*b)", "21: cannot convert *b (variable of struct type bar[int]) to type foo[string]"),
        ("var _ foo[int] = *b", "18: cannot use *b (variable of struct type bar[int]) as foo[int] value in variable declaration"),
        ("var _ int = s[0]", "13: cannot use s[0] (variable of slice type elem[int]) as int value in variable declaration"),
        ("var _ = slice[string](s)", "23: cannot convert s (variable of slice type elem[int]) to type slice[string]"),
    ]);
}

/// An instance made inside its own origin's declaration is expanded late, but a
/// type declared by it afterwards does not wait for that.
#[test]
fn a_type_declared_by_an_instance_made_too_early() {
    for src in [
        "type Foo[P any] struct { a *Foo[int]; p P }
type Z[Q any] Foo[int]
type Y Foo[int]
func _(z Z[string], y *Y) int { return z.p + y.p + z.a.p }",
        "type Z[Q any] Foo[int]
type Foo[P any] struct { a *Foo[int]; p P }
func _(z Z[string]) int { return z.p }",
        "type N struct{ l *L[N]; v int }
type L[T any] struct{ n *L[string]; t T }
type S[Q any] L[string]
func _(t S[int]) string { return t.t + t.n.t }",
        "type F[P any] []*F[int]
type Z[Q any] F[int]
func _(z Z[int]) { for range z { _ = append(z, z[0]) } }",
        // Waiting for a type that is not generic but waits itself.
        "type a struct{ x *G[int] }
type C a
type G[T any] C
type H[T any] G[T]
func _(h *H[string]) *G[int] { return (*a)(h).x.x }",
        // Constants and variables need the underlying as well.
        "type A[T any] func(t *T2, a T) T
type T2 struct{ f A[int] }
var t = T2{f: func(_ *T2, a int) int { return a }}
var _ int = t.f(nil, 1)",
    ] {
        assert_eq!(errors(&format!("package p\n{src}\n")), Vec::<String>::new(), "{src}");
    }
}

/// `n` types that wait for one generic type share its instances' underlying.
/// Each used to get a copy, `n` cubed fields in all: gigabytes for 100.
#[test]
fn many_types_waiting_for_one() {
    let n = 100;
    let fields: String = (0..n).map(|i| format!("b{i} *B{i}[P]; ")).collect();
    let types: String = (0..n).map(|i| format!("type B{i}[P any] Foo[P]\n")).collect();
    let src = format!("package p\ntype Foo[P any] struct {{ {fields}p P }}\n{types}func _(b *B1[int]) int {{ return b.b99.b2.p }}\n");
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    assert!(check.errors.is_empty(), "{:?}", check.errors);
    assert!(check.types.len() < 20 * n * n, "{} types", check.types.len());
}

/// The position is the declaration's, not the instance's as in go/types, and
/// the `refers to` lines are missing (see `valid_type_cycle_error`). What
/// matters here is that the program does not pass.
#[test]
fn a_cycle_of_instances_is_reported() {
    for src in [
        "package p\ntype A[P any] A[P]\n",
        "package p\ntype A[P any] B[P]\ntype B[P any] A[P]\n",
        "package p\ntype A[P any] B[P]\ntype B[P any] C[P]\ntype C[P any] A[P]\n",
    ] {
        let got = errors(src);
        assert_eq!(got.len(), 1, "{src}: {got:?}");
        assert!(got[0].contains("invalid recursive type"), "{src}: {got:?}");
    }
    assert_eq!(errors("package p\ntype A[P any] *B[P]\ntype B[P any] *A[P]\n"), Vec::<String>::new());
}

#[test]
fn a_generic_function_as_argument() {
    check(&[
        ("var _ = func() { f(g)(1) }", ""),
        ("var _ = func() { two(g, g) }", ""),
        ("var _ string = f(g)", "16: cannot use f(g) (value of type func(int)) as string value in variable declaration"),
        ("var _ string = f(f(g))", "16: cannot use f(f(g)) (value of type func(int)) as string value in variable declaration"),
        ("var _ = func() { f(g)(\"\") }", "23: cannot use \"\" (untyped string constant) as int value in argument to f(g)"),
        ("var _ = func() { two(g, h) }", "21: in call to two, Q (type int) does not satisfy string"),
        ("var _ = func() { cmp(g) }", "21: func(int) does not satisfy comparable"),
        ("var _ = func() { meth(g) }", "22: func(int) does not satisfy interface{M()} (missing method M)"),
        ("var _ = f[func(string)](g)", "24: in call to f[func(string)], Q (type string) does not satisfy int"),
    ]);
}

#[test]
fn iota_in_a_function_literal() {
    check(&[
        ("const _ = len([1]func(){func() { _ = iota }})", ""),
        ("const _ = len([1]func(){func() { _ = func() int { return iota } }})", ""),
        ("var _ = iota", "9: cannot use iota outside constant declaration"),
        ("var _ = []func(){func() { _ = iota }}", "31: cannot use iota outside constant declaration"),
        ("func _() { _ = iota }", "16: cannot use iota outside constant declaration"),
        // Nor in a declaration that a constant leads to.
        ("const _ = len(x); var x = [1]int{iota}", "34: cannot use iota outside constant declaration"),
        ("const _ = len(x); var x = [1]func(){func() { _ = iota }}", "50: cannot use iota outside constant declaration"),
        // Not after the constant declaration either.
        ("func _() { const _ = len([1]func(){func() {}}); _ = iota }", "53: cannot use iota outside constant declaration"),
        ("const _ = len([1]func(){func() { _ = [iota - 1]int{} }})", "39: invalid array length iota - 1 (untyped int constant -1)"),
        ("const _ = len([1]func(){func() { var _ [1]int = [iota]int{} }})", "49: cannot use [iota]int{} (value of type [0]int) as [1]int value in variable declaration"),
        ("const _ = len([1]func(){func() { var _ string = iota }})", "49: cannot use iota (untyped int constant 0) as string value in variable declaration"),
    ]);
}

/// Types that lead to ever larger instances of each other, by several branches.
/// An expansion that does not end stops, but each declaration starts one, and
/// each used to make thousands of instances: seconds for four declarations.
#[test]
fn endless_expansions_of_waiting_types_stay_small() {
    for (src, want) in [
        (
            "package p
type T1[P any] struct{ F11 [2]*T0[T2[P]] }
type T3[P any] struct{ F30 *T1[T3[P]] }
type T0[P any] struct{ F00 map[string]T3[P]; F01 T2[*P] }
type T2[P any] T0[T3[P]]
",
            "invalid recursive type T2[*P]",
        ),
        (
            "package p
type T1[P any] T2[*P]
type T0[P any] struct{ F00 map[string]T2[T2[P]]; F01 []T3[P]; F02 *T0[T2[P]] }
type T2[P any] T0[P]
type T3[P any] T1[P]
",
            "instantiation cycle:",
        ),
    ] {
        let fset = FileSet::new();
        let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
        let mut check = Checker::new(Config::default());
        check.check_files(vec![file]);
        assert_eq!(check.errors[0].msg, want, "{src}");
        assert!(check.types.len() < 50_000, "{} types\n{src}", check.types.len());
    }
}
