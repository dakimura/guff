//! Code the compiler accepts and guff rejected: generic types declared through
//! each other, a generic function passed to a generic function, and `iota` in a
//! function literal inside a constant declaration. Measured against
//! golangci-lint 2.16.0 and go1.27.5.

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_types::{Checker, Config};

fn check(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "test.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    check.errors.iter().map(|e| e.msg.clone()).collect()
}

/// Every order of `decls`.
fn orders(decls: &[&str]) -> Vec<String> {
    if decls.is_empty() {
        return vec![String::new()];
    }
    let mut all = Vec::new();
    for i in 0..decls.len() {
        let mut rest = decls.to_vec();
        let first = rest.remove(i);
        all.extend(orders(&rest).into_iter().map(|o| format!("{first}\n{o}")));
    }
    all
}

#[test]
fn a_type_that_waits_for_an_instance_gets_its_underlying() {
    let uses = r#"
func _[T any](a *A[T], b *B[T], c *C[T]) {
	_ = (*A[T])(b)
	_ = (*A[T])(c)
	_ = (*B[T])(c)
	_ = (*C[T])(a)
	_ = b.n
	_ = c.b.b.n
}
var n int = B[int]{n: 1}.n
"#;
    let decls = ["type A[P any] struct{ b *B[P]; n P }", "type B[P any] C[P]", "type C[P any] A[P]"];
    for order in orders(&decls) {
        let src = format!("package p\n{order}{uses}");
        assert_eq!(check(&src), Vec::<String>::new(), "{src}");
    }
}

#[test]
fn only_one_of_the_two_types_is_generic() {
    for (decls, uses) in [
        (
            ["type U struct{ x *V[int]; N int }", "type V[P any] U"],
            "func _(v *V[int]) { _ = (*U)(v); _ = v.x.x.N }",
        ),
        (
            ["type F[P any] struct{ x *G; N P }", "type G F[int]"],
            "func _(v *G) { _ = (*F[int])(v); _ = v.x.x.N + 1 }",
        ),
    ] {
        for order in orders(&decls) {
            let src = format!("package p\n{order}{uses}\n");
            assert_eq!(check(&src), Vec::<String>::new(), "{src}");
        }
    }
}

/// An array length is evaluated while types are still being declared.
#[test]
fn a_completed_type_can_be_used_in_an_array_length() {
    for (decls, lengths) in [
        (
            ["type A[P any] struct{ b *B[P]; n [3]P }", "type B[P any] A[P]"],
            "type C [len(B[int]{}.n)]int
type D struct{ seen [len(tbl)]bool }
var tbl = [...]B[string]{{}, {}}
var _ [3]int = C{}
var _ [2]bool = D{}.seen\n",
        ),
        (
            ["type A struct{ b *B[int]; n [3]int }", "type B[P any] A"],
            "type C [len(B[int]{}.n)]int\nvar _ [3]int = C{}\n",
        ),
    ] {
        for order in orders(&decls) {
            let src = format!("package p\n{order}{lengths}");
            assert_eq!(check(&src), Vec::<String>::new(), "{src}");
        }
    }
}

/// More declarations in a row than `resolve_deferred_instances` makes
/// passes.
#[test]
fn a_long_chain_of_declarations_is_completed() {
    let mut src = "package p\ntype D0[P any] struct{ d *D20[P]; V P }\n".to_string();
    for i in (1..=20).rev() {
        src.push_str(&format!("type D{i}[P any] D{}[P]\n", i - 1));
    }
    src.push_str("func _(d *D20[int]) { _ = (*D0[int])(d); _ = d.d.d.V + 1; _ = D10[int](*d) }\n");
    assert_eq!(check(&src), Vec::<String>::new());
}

#[test]
fn instances_with_other_type_arguments_still_do_not_convert() {
    let msgs = check(
        r#"package p
type Foo[P any] struct{ _ *Bar[P] }
type Bar[Q any] Foo[Q]
func (v *Foo[R]) M() { _ = (*Bar[int])(v) }
func _(w *Foo[int], e Bar[int]) { _ = (*Bar[string])(w); _ = e.zz }
"#,
    );
    assert_eq!(
        msgs,
        vec![
            "cannot convert v (variable of type *Foo[R]) to type *Bar[int]",
            "cannot convert w (variable of type *Foo[int]) to type *Bar[string]",
            "e.zz undefined (type Bar[int] has no field or method zz)",
        ]
    );
}

#[test]
fn a_generic_argument_is_instantiated_with_its_parameter() {
    let decls = r#"package p
func f[P any](P)                                   {}
func h[P any](P, P)                                {}
func g[Q int](Q)                                   {}
func g2[Q, R int](Q, R)                            {}
func id[T any](x T) T                              { return x }
func pair[K comparable, V any](k K, v V) map[K]V   { return nil }
func wrap[F any](f F) F                            { return f }
func ints[F interface{ func(int) int }](f F) F     { return f }
func mk[F interface{ func(int) R }, R any](f F) R  { return f(1) }
"#;
    let valid = "func _() { f(g); f(g2[int]); h(g, g); h(id[int], id); h(id, id[int]); x := f[func(int)]; x(g) }
func _() { _ = wrap(ints(id))(1) + 1; _ = mk(id) + 1 }\n";
    assert_eq!(check(&format!("{decls}{valid}")), Vec::<String>::new());

    let invalid = "func _() { var _ string = wrap(ints(id)); h(id, pair); h(id[int], id[string]) }\n";
    assert_eq!(
        check(&format!("{decls}{invalid}")),
        vec![
            "cannot use wrap(ints(id)) (value of type func(x int) int) as string value in variable declaration",
            "in call to h, type func[K comparable, V any](k K, v V) map[K]V of pair does not match inferred type func[T any](x T) T for P",
            "in call to h, type func(x string) string of id[string] does not match inferred type func(x int) int for P",
        ]
    );
}

#[test]
fn a_function_literal_uses_the_iota_of_its_constant() {
    let msgs = check(
        r#"package p
const (
	_ = iota
	_ = len([1]func(){func() {
		var x [1]int = [iota]int{}
		const (
			zero = iota
			one
			two
		)
		var _ [2]int = [two]int{}
		x = [iota]int{}
		func() { defer func() { x = [iota]int{} }() }()
		type _ [iota]byte
		_ = x
	}})
	two = iota
)
var _ [2]int = [two]int{}
func f() {
	const ( _ = iota; _ = len([iota]func(){func() { var _ [1]int = [iota]int{} }}) )
}
"#,
    );
    assert_eq!(msgs, Vec::<String>::new());
}

#[test]
fn iota_outside_a_constant_declaration_is_still_an_error() {
    let msgs = check(
        r#"package p
var _ = func() int { return iota }
var _ = len([1]func(){func() { const _ = iota; _ = iota }})
func f() {
	const _ = len([1]func(){func() { _ = iota }})
	_ = iota
	func() { _ = iota }()
}
"#,
    );
    assert_eq!(msgs, vec!["cannot use iota outside constant declaration"; 4]);
}
