//! Names declared twice, against the compiler: parameters, fields and methods,
//! interface methods, and the `other declaration of x` line of each.
//!
//! Expected lines are go1.27.5's `go build -gcflags=-e` output (module
//! `go 1.27`, file name dropped), as `line:col: message`; a line that starts
//! with a tab belongs to the error above it. `package p` is line 1.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const CASES: &[(&str, &[&str])] = &[
    (
        "var x int
var x string",
        &[
            "3:5: x redeclared in this block",
            "\t2:5: other declaration of x",
        ],
    ),
    (
        "func f() {}
func f() {}
func f(int) {}",
        &[
            "3:6: f redeclared in this block",
            "\t2:6: other declaration of f",
            "4:6: f redeclared in this block",
            "\t2:6: other declaration of f",
        ],
    ),
    (
        "type T int
type T string
const T = 1",
        &[
            "3:6: T redeclared in this block",
            "\t2:6: other declaration of T",
            "4:7: T redeclared in this block",
            "\t2:6: other declaration of T",
        ],
    ),
    (
        "const a, a = 1, 2
var b, b = 1, 2",
        &[
            "2:10: a redeclared in this block",
            "\t2:7: other declaration of a",
            "3:8: b redeclared in this block",
            "\t3:5: other declaration of b",
        ],
    ),
    (
        "func f() { var x int; var x string; _ = x }",
        &[
            "2:27: x redeclared in this block",
            "\t2:16: other declaration of x",
        ],
    ),
    (
        "func f() { type L int; const L = 1 }",
        &[
            "2:30: L redeclared in this block",
            "\t2:17: other declaration of L",
        ],
    ),
    (
        "func f() { const c, c = 1, 2; var d, d int }",
        &[
            "2:21: c redeclared in this block",
            "\t2:18: other declaration of c",
            "2:35: declared and not used: d",
            "2:38: d redeclared in this block",
            "\t2:35: other declaration of d",
        ],
    ),
    (
        "type S struct { a int; a string; b, b int }",
        &[
            "2:24: a redeclared",
            "\t2:17: other declaration of a",
            "2:37: b redeclared",
            "\t2:34: other declaration of b",
        ],
    ),
    (
        "type E struct{}
type S struct { E; E int; *E }",
        &[
            "3:20: E redeclared",
            "\t3:17: other declaration of E",
        ],
    ),
    (
        "func f() { a, a := 1, 2 }",
        &[
            "2:12: declared and not used: a",
            "2:15: a repeated on left side of :=",
        ],
    ),
    (
        "func f() { a, b, a := 1, 2, 3; _ = b }",
        &[
            "2:12: declared and not used: a",
            "2:18: a repeated on left side of :=",
        ],
    ),
    (
        "type T int
func (T) m() {}
func (*T) m() {}
func (T) m(int) {}",
        &[
            "4:11: method T.m already declared at 3:10",
            "5:10: method T.m already declared at 3:10",
        ],
    ),
    (
        "func f() { switch x := any(1).(type) { case int: var x int; var x int; _ = x } }",
        &[
            "2:54: x redeclared in this block",
            "\t2:19: other declaration of x",
        ],
    ),
    (
        "func f() { for i := 0; i < 1; i++ { i := 1; var i int } }",
        &[
            "2:37: declared and not used: i",
            "2:49: i redeclared in this block",
            "\t2:37: other declaration of i",
        ],
    ),
    (
        "func init() {}
func init() {}
var _, _ int
var init int",
        &[
            "5:5: cannot declare init - must be func",
        ],
    ),
    (
        "func f(a int) { var a int; _ = a }",
        &[
            "2:21: a redeclared in this block",
            "\t2:8: other declaration of a",
        ],
    ),
    (
        "func f() (e error) { var e error; return e }",
        &[
            "2:26: e redeclared in this block",
            "\t2:11: other declaration of e",
        ],
    ),
    (
        "type T[P any] int
func (T[P]) m() {}
func (T[Q]) m() {}",
        &[
            "4:13: method T.m already declared at 3:13",
        ],
    ),
    (
        "type T int; type T int; var T int",
        &[
            "2:18: T redeclared in this block",
            "\t2:6: other declaration of T",
        ],
    ),
    (
        "func f() { for a, a := range []int{} {} }",
        &[
            "2:16: declared and not used: a",
            "2:19: a redeclared in this block",
            "\t2:16: other declaration of a",
        ],
    ),
    (
        "func f() { const (a = iota; a) }
const (z = iota; z)",
        &[
            "2:29: a redeclared in this block",
            "\t2:19: other declaration of a",
            "3:18: z redeclared in this block",
            "\t3:8: other declaration of z",
        ],
    ),
    (
        "type T struct { f int }
func (T) f() {}",
        &[
            "3:10: field and method with the same name f",
            "\t2:17: other declaration of f",
        ],
    ),
    (
        "type T struct { f int }
func (*T) f() {}",
        &[
            "3:11: field and method with the same name f",
            "\t2:17: other declaration of f",
        ],
    ),
    (
        "type T[P any] struct { f P }
func (*T[P]) f() {}
var x T[int]
var y T[string]",
        &[
            "3:14: field and method with the same name f",
            "\t2:24: other declaration of f",
        ],
    ),
    (
        "type E struct{}
type T struct { E }
func (T) E() {}",
        &[
            "4:10: field and method with the same name E",
            "\t3:17: other declaration of E",
        ],
    ),
    (
        "type E struct{ f int }
type T struct { E }
func (T) f() {}",
        &[],
    ),
    (
        "type T struct { a, b, c int }
func (T) c() {}
func (T) a() {}
func (T) b() {}",
        &[
            "3:10: field and method with the same name c",
            "\t2:23: other declaration of c",
            "4:10: field and method with the same name a",
            "\t2:17: other declaration of a",
            "5:10: field and method with the same name b",
            "\t2:20: other declaration of b",
        ],
    ),
    (
        "type U struct { f int }
type T U
func (T) f() {}",
        &[
            "4:10: field and method with the same name f",
            "\t2:17: other declaration of f",
        ],
    ),
    (
        "type T struct { f, f int }
func (T) f() {}",
        &[
            "2:20: f redeclared",
            "\t2:17: other declaration of f",
            "3:10: field and method with the same name f",
            "\t2:17: other declaration of f",
        ],
    ),
    (
        "type T struct { f int }
func (T) f() {}
func (T) f() {}",
        &[
            "3:10: field and method with the same name f",
            "\t2:17: other declaration of f",
            "4:10: method T.f already declared at 3:10",
        ],
    ),
    (
        "type T struct { _ int }
func (T) _() {}",
        &[],
    ),
    (
        "type A = T
type T struct { f int }
func (A) f() {}",
        &[
            "4:10: field and method with the same name f",
            "\t3:17: other declaration of f",
        ],
    ),
    (
        "type T struct { F func() }
func (T) F() {}
type I interface{ F() }
var _ I = T{}",
        &[
            "3:10: field and method with the same name F",
            "\t2:17: other declaration of F",
        ],
    ),
    (
        "func (T) f() {}
type T struct { f int }
func g() { var x int }",
        &[
            "2:10: field and method with the same name f",
            "\t3:17: other declaration of f",
            "4:16: declared and not used: x",
        ],
    ),
    (
        "type I interface { M(); M() }",
        &[
            "2:25: duplicate method M",
            "\t2:20: other declaration of method M",
        ],
    ),
    (
        "type I interface { M(); M(int); M() }",
        &[
            "2:25: duplicate method M",
            "\t2:20: other declaration of method M",
        ],
    ),
    (
        "type A interface { M() }
type B interface { M(int) }
type I interface { A; B }",
        &[
            "4:23: duplicate method M",
            "\t4:20: other declaration of method M",
        ],
    ),
    (
        "type A interface { M() }
type B interface { M() }
type I interface { A; B }",
        &[],
    ),
    (
        "type A interface { M() }
type I interface { A; M() }",
        &[],
    ),
    (
        "type A interface { M() }
type I interface { M(int); A }",
        &[
            "3:28: duplicate method M",
            "\t3:20: other declaration of method M",
        ],
    ),
    (
        "type A interface { M() }
type I interface { A; A }",
        &[],
    ),
    (
        "type A interface { M() }
type B interface { M(int) }
type C interface { M(string) }
type I interface { A; B; C }",
        &[
            "5:23: duplicate method M",
            "\t5:20: other declaration of method M",
        ],
    ),
    (
        "type A interface { M() }
type B interface { M(int) }
type X interface { A }
type I interface { X; B }
type J interface { I }",
        &[
            "5:23: duplicate method M",
            "\t5:20: other declaration of method M",
        ],
    ),
    (
        "var x interface { M(); M() }
func f(y interface { N(); N() }) {}",
        &[
            "2:24: duplicate method M",
            "\t2:19: other declaration of method M",
            "3:27: duplicate method N",
            "\t3:22: other declaration of method N",
        ],
    ),
    (
        "func f[T interface { M(); M() }](x T) { x.M() }",
        &[
            "2:27: duplicate method M",
            "\t2:22: other declaration of method M",
        ],
    ),
    (
        "type I[P any] interface { M(P); M(P) }
var x I[int]
var y I[string]",
        &[
            "2:33: duplicate method M",
            "\t2:27: other declaration of method M",
        ],
    ),
    (
        "type A[P any] interface { M(P) }
type B interface { M(int) }
type I[P any] interface { A[P]; B }
var x I[int]",
        &[
            "4:33: duplicate method M",
            "\t4:27: other declaration of method M",
        ],
    ),
    (
        "type A[P any] interface { M(P) }
type I interface { A[int]; A[int] }
type J interface { A[int]; A[string] }",
        &[
            "4:28: duplicate method M",
            "\t4:20: other declaration of method M",
        ],
    ),
    (
        "type I interface { error; Error() string }",
        &[],
    ),
    (
        "type I interface { error; Error() int }",
        &[
            "2:20: duplicate method Error",
            "\t2:27: other declaration of method Error",
        ],
    ),
    (
        "type A interface { M(undefined) }
type B interface { M(int) }
type I interface { A; B }",
        &[
            "2:22: undefined: undefined",
            "4:23: duplicate method M",
            "\t4:20: other declaration of method M",
        ],
    ),
    (
        "type I interface { a(); b(); c(); d(); e(); f(); g(); h(); i(); j(); k(); l(); m(); n(); a(); n() }",
        &[
            "2:20: duplicate method a",
            "\t2:90: other declaration of method a",
            "2:95: duplicate method n",
            "\t2:85: other declaration of method n",
        ],
    ),
    (
        "type I interface { M(); M() }
type T struct{}
func (T) M() {}
var _ I = T{}
func g(i I) { i.M() }",
        &[
            "2:25: duplicate method M",
            "\t2:20: other declaration of method M",
        ],
    ),
    (
        "type A interface { M() }
type I interface { (A); interface { M(int) } }",
        &[
            "3:25: duplicate method M",
            "\t3:21: other declaration of method M",
        ],
    ),
    (
        "type A interface { ~int; M() }
type B interface { M(int) }
func f[T interface { A; B }](t T) {}",
        &[
            "4:25: duplicate method M",
            "\t4:22: other declaration of method M",
        ],
    ),
    (
        "func f(x any) { _ = x.(interface { M(); M() }); type L interface { N(); N() } }",
        &[
            "2:41: duplicate method M",
            "\t2:36: other declaration of method M",
            "2:73: duplicate method N",
            "\t2:68: other declaration of method N",
        ],
    ),
    (
        "type I interface { M(a, a int); M() }",
        &[
            "2:25: a redeclared in this block",
            "\t2:22: other declaration of a",
            "2:33: duplicate method M",
            "\t2:20: other declaration of method M",
        ],
    ),
    (
        "func f(a int, a string) {}",
        &[
            "2:15: a redeclared in this block",
            "\t2:8: other declaration of a",
        ],
    ),
    (
        "func f(a, a int) { _ = a }",
        &[
            "2:11: a redeclared in this block",
            "\t2:8: other declaration of a",
        ],
    ),
    (
        "func f(a int) (a int) { return }",
        &[
            "2:16: a redeclared in this block",
            "\t2:8: other declaration of a",
            "2:25: result parameter a not in scope at return",
            "\t2:8: inner declaration of var a int",
        ],
    ),
    (
        "func f(a int) (a int) { return a }",
        &[
            "2:16: a redeclared in this block",
            "\t2:8: other declaration of a",
        ],
    ),
    (
        "func f() (a, a int) { return }",
        &[
            "2:14: a redeclared in this block",
            "\t2:11: other declaration of a",
            "2:23: result parameter a not in scope at return",
            "\t2:11: inner declaration of var a int",
        ],
    ),
    (
        "type T int
func (a T) f(a int) {}",
        &[
            "3:14: a redeclared in this block",
            "\t3:7: other declaration of a",
        ],
    ),
    (
        "type T int
func (a *T) f() (a int) { return 1 }",
        &[
            "3:18: a redeclared in this block",
            "\t3:7: other declaration of a",
        ],
    ),
    (
        r#"type T int
func (a T) f(a int) (a string) { return "" }"#,
        &[
            "3:14: a redeclared in this block",
            "\t3:7: other declaration of a",
        ],
    ),
    (
        "func f[a any](a int) {}",
        &[
            "2:15: a redeclared in this block",
            "\t2:8: other declaration of a",
        ],
    ),
    (
        "func f[P any](P P) {}",
        &[
            "2:15: P redeclared in this block",
            "\t2:8: other declaration of P",
        ],
    ),
    (
        "func f[P, P any](x P) {}",
        &[
            "2:11: P redeclared in this block",
            "\t2:8: other declaration of P",
        ],
    ),
    (
        "type T[P any] struct{}
func (P T[P]) f() {}",
        &[
            "3:7: P redeclared in this block",
            "\t3:11: other declaration of P",
        ],
    ),
    (
        "type T[P any] struct{}
func (t T[P]) f(P int, t int) {}",
        &[
            "3:17: P redeclared in this block",
            "\t3:11: other declaration of P",
            "3:24: t redeclared in this block",
            "\t3:7: other declaration of t",
        ],
    ),
    (
        "type T[P, Q any] struct{}
func (t T[P, P]) f() {}",
        &[
            "3:14: P redeclared in this block",
            "\t3:11: other declaration of P",
        ],
    ),
    (
        "var g = func(a, a int) {}",
        &[
            "2:17: a redeclared in this block",
            "\t2:14: other declaration of a",
        ],
    ),
    (
        "func f() { _ = func(b int) (b int) { return 1 }; go func(c, c int) {}(1, 2) }",
        &[
            "2:29: b redeclared in this block",
            "\t2:21: other declaration of b",
            "2:61: c redeclared in this block",
            "\t2:58: other declaration of c",
        ],
    ),
    (
        "type F func(a, a int) (a string)",
        &[
            "2:16: a redeclared in this block",
            "\t2:13: other declaration of a",
        ],
    ),
    (
        "type I interface { M(a, a int) (b, b int) }",
        &[
            "2:25: a redeclared in this block",
            "\t2:22: other declaration of a",
            "2:36: b redeclared in this block",
            "\t2:33: other declaration of b",
        ],
    ),
    (
        "type S struct { F func(x, x int) }
var m map[string]func(y, y int)",
        &[
            "2:27: x redeclared in this block",
            "\t2:24: other declaration of x",
            "3:26: y redeclared in this block",
            "\t3:23: other declaration of y",
        ],
    ),
    (
        "func f(a int, b ...int) (b int) { return 1 }",
        &[
            "2:26: b redeclared in this block",
            "\t2:15: other declaration of b",
        ],
    ),
    (
        "func f(a int, a undefined) {}",
        &[
            "2:15: a redeclared in this block",
            "\t2:8: other declaration of a",
            "2:17: undefined: undefined",
        ],
    ),
    (
        "func f(a, a int) { var b int }",
        &[
            "2:11: a redeclared in this block",
            "\t2:8: other declaration of a",
            "2:24: declared and not used: b",
        ],
    ),
    (
        "func f[P any](a int, a P) (P int) { return 1 }",
        &[
            "2:22: a redeclared in this block",
            "\t2:15: other declaration of a",
            "2:28: P redeclared in this block",
            "\t2:8: other declaration of P",
        ],
    ),
    (
        "func f(g func(a, a int), g int) {}",
        &[
            "2:18: a redeclared in this block",
            "\t2:15: other declaration of a",
            "2:26: g redeclared in this block",
            "\t2:8: other declaration of g",
        ],
    ),
    (
        "type T[P, P any] struct{}",
        &[
            "2:11: P redeclared in this block",
            "\t2:8: other declaration of P",
        ],
    ),
    (
        "func f(len, len int) {}",
        &[
            "2:13: len redeclared in this block",
            "\t2:8: other declaration of len",
        ],
    ),
    (
        "type T struct{ a int }
func (t T) a(t int) { t.a = 1 }",
        &[
            "3:12: field and method with the same name a",
            "\t2:16: other declaration of a",
            "3:14: t redeclared in this block",
            "\t3:7: other declaration of t",
            "3:23: cannot assign to t.a (neither addressable nor a map index expression)",
        ],
    ),
    (
        "type T struct{ f int; F int }
func (T) F() {}
func (T) f() {}",
        &[
            "3:10: field and method with the same name F",
            "\t2:23: other declaration of F",
            "4:10: field and method with the same name f",
            "\t2:16: other declaration of f",
        ],
    ),
    (
        "type P[X any] struct{ v X }
type T P[int]
func (T) v() {}",
        &[
            "4:10: field and method with the same name v",
            "\t2:23: other declaration of v",
        ],
    ),
    (
        "func f() { type T struct { a, a int; b interface { M(); M() } } }",
        &[
            "2:31: a redeclared",
            "\t2:28: other declaration of a",
            "2:57: duplicate method M",
            "\t2:52: other declaration of method M",
        ],
    ),
    (
        "type T struct { T }
func (T) T() {}",
        &[
            "2:6: invalid recursive type: T refers to itself",
        ],
    ),
    (
        "type I interface { M(); N(); M(); N() }
type J interface { I; M(); N(int) }",
        &[
            "2:30: duplicate method M",
            "\t2:20: other declaration of method M",
            "2:35: duplicate method N",
            "\t2:25: other declaration of method N",
            "3:20: duplicate method N",
            "\t3:28: other declaration of method N",
        ],
    ),
    (
        "type A interface { m() }
type I interface { A; m(int) }",
        &[
            "3:20: duplicate method m",
            "\t3:23: other declaration of method m",
        ],
    ),
    (
        "type A = interface { M() }
type B = interface { M(int) }
type I interface { A; B }
type J = interface { I }",
        &[
            "4:23: duplicate method M",
            "\t4:20: other declaration of method M",
        ],
    ),
    (
        "type A interface { M(x int) (y string) }
type B interface { M(int) string }
type I interface { A; B }",
        &[],
    ),
    (
        "type A interface { M() I }
type B interface { M() I }
type I interface { A; B }",
        &[],
    ),
    (
        "type A interface { M(...int) }
type B interface { M([]int) }
type I interface { A; B }",
        &[
            "4:23: duplicate method M",
            "\t4:20: other declaration of method M",
        ],
    ),
    (
        "type A[P any] interface { M(P) }
type I[P, Q any] interface { A[P]; A[Q] }
var _ I[int, int]",
        &[
            "3:36: duplicate method M",
            "\t3:30: other declaration of method M",
        ],
    ),
    (
        "type A[P any] interface { M(P) }
type I[P any] interface { A[P]; A[P]; M(P) }
var x I[int]",
        &[],
    ),
    (
        "func f[T interface { ~int; String() string }, U interface { T2; T2 }](t T, u U, t U) {}
type T2 interface { X() }",
        &[
            "2:81: t redeclared in this block",
            "\t2:71: other declaration of t",
        ],
    ),
    (
        r#"func f(a int) { func(a int, a string) { func(a int, a int) {}(1, 2) }(1, "") }"#,
        &[
            "2:29: a redeclared in this block",
            "\t2:22: other declaration of a",
            "2:53: a redeclared in this block",
            "\t2:46: other declaration of a",
        ],
    ),
    (
        "func f(a int) (a, b int) { return }",
        &[
            "2:16: a redeclared in this block",
            "\t2:8: other declaration of a",
            "2:28: result parameter a not in scope at return",
            "\t2:8: inner declaration of var a int",
        ],
    ),
    (
        "type T struct{}
func g() (r T, e error) { { r := 1; _ = r; return } }",
        &[
            "3:44: result parameter r not in scope at return",
            "\t3:29: inner declaration of var r T",
        ],
    ),
    (
        "func g() (r int) { { const r = 1; return } }",
        &[
            "2:35: result parameter r not in scope at return",
            "\t2:28: inner declaration of var r int",
        ],
    ),
    (
        "func g() (r int) { { type r int; return } }
func h() (e error) { if e := g(); e > 0 { return }; return }",
        &[
            "2:34: result parameter r not in scope at return",
            "\t2:27: inner declaration of var r int",
            "3:43: result parameter e not in scope at return",
            "\t3:25: inner declaration of var e error",
        ],
    ),
    (
        "type T struct{ m int }
type I interface{ m() }
func (t *T) m() {}
var _ I = &T{}
var _ = T{m: 1}",
        &[
            "4:13: field and method with the same name m",
            "\t2:16: other declaration of m",
        ],
    ),
    (
        "type S struct { *S; S int }
type U struct { E[int]; E[string] }
type E[P any] struct{}",
        &[
            "2:21: S redeclared",
            "\t2:18: other declaration of S",
            "3:25: E redeclared",
            "\t3:17: other declaration of E",
        ],
    ),
    (
        r#"type T int
func (T) String() string { return "" }
func (T) String() string { return "" }
func (t T) x(t int) {}
const (A T = iota; A)"#,
        &[
            "4:10: method T.String already declared at 3:10",
            "5:14: t redeclared in this block",
            "\t5:7: other declaration of t",
            "6:20: A redeclared in this block",
            "\t6:8: other declaration of A",
        ],
    ),
];

/// As the compiler prints them: an error with its parts, one equal to the one
/// before it on the same line dropped (`base.ErrorfAt`), sorted by position.
fn errors(src: &str, go_version: &str) -> Vec<String> {
    let src = format!("package p\n{src}\n");
    let fset = FileSet::new();
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config { go_version: go_version.into(), ..Config::default() });
    check.check_files(vec![file]);
    let at = |pos: u32| {
        let p = fset.position(Pos(i64::from(pos)));
        (p.line, p.column)
    };
    let mut errs: Vec<((i64, i64), String)> = Vec::new();
    for e in &check.errors {
        let (line, col) = at(e.pos);
        let mut msg = e.msg.clone();
        if e.at != 0 {
            let (l, c) = at(e.at);
            msg += &format!(" at {l}:{c}");
        }
        match msg.strip_prefix('\t') {
            Some(part) => {
                let last = errs.last_mut().expect("a part follows an error");
                last.1 += &format!("\n\t{line}:{col}: {part}");
            }
            None => errs.push(((line, col), msg)),
        }
    }
    errs.dedup_by(|b, a| a.0 .0 == b.0 .0 && a.1 == b.1);
    errs.sort_by_key(|e| e.0);
    errs.iter()
        .flat_map(|((line, col), msg)| format!("{line}:{col}: {msg}").split('\n').map(str::to_string).collect::<Vec<_>>())
        .collect()
}

#[test]
fn redeclarations_match_the_compiler() {
    let mut bad = String::new();
    for (src, want) in CASES {
        let got = errors(src, "go1.27");
        if got != *want {
            bad += &format!("{src}\n  got  {got:#?}\n  want {want:#?}\n");
        }
    }
    assert!(bad.is_empty(), "\n{bad}");
}

/// Before go1.14 an interface could not get a method from two places at all.
#[test]
fn overlapping_embeds_need_go1_14() {
    let src = "type A interface { M() }\ntype B interface { A; M() }\ntype I interface { A; A }";
    assert_eq!(errors(src, "go1.14"), [""; 0]);
    assert_eq!(
        errors(src, "go1.13"),
        [
            "3:20: duplicate method M",
            "\t3:23: other declaration of method M",
            "4:23: duplicate method M",
            "\t4:20: other declaration of method M",
        ]
    );
}
