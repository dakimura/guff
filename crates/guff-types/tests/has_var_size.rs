//! go1.27 `Checker.hasVarSize` (`builtins.go`): a cycle reached through
//! `unsafe.Sizeof` / `Alignof` / `Offsetof` is reported with `cycleError` and
//! makes the result non-constant; the result is cached per `Named`; type
//! parameters and the portable `simd._simd` type have a variable size.
//!
//! Every expectation was measured with go1.27.1's go/types (a small main that
//! prints every `types.Error`; continuation lines `\tX refers to Y` dropped,
//! guff reports the first line only). Shapes from go1.27's
//! `internal/types/testdata/fixedbugs/issue52915.go`, `issue75918.go`,
//! `issue76478.go` and `issue77382.go`, plus one per branch.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

fn run(src: &str, deps: &[(&str, &str)]) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    for (path, dep) in deps {
        let f = parse_file(&fset, "dep.go", dep.as_bytes(), Mode::NONE).expect("parse dep");
        check.add_dependency_source(*path, vec![f]);
    }
    check.check_files(vec![file]);
    check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect()
}

/// Every error as `line:col: msg`.
fn errors(src: &str) -> Vec<String> {
    run(src, &[])
}

#[test]
fn issue75918_cycle_through_sizeof_is_reported_and_not_constant() {
    let src = r#"package p

import "unsafe"

type A [unsafe.Sizeof(S{})]byte

type S struct {
	a A
}
"#;
    assert_eq!(
        errors(src),
        [
            "5:6: invalid recursive type A",
            "5:9: array length unsafe.Sizeof(S{}) (value of type uintptr) must be constant",
        ]
    );
}

#[test]
fn issue76478_cycle_through_a_generic_call_result() {
    let src = r#"package p

import "unsafe"

type E [unsafe.Sizeof(g[F]())]int

func g[P any]() P {
	panic(0)
}

type F struct {
	f E
}
"#;
    assert_eq!(
        errors(src),
        [
            "5:6: invalid recursive type E",
            "5:9: array length unsafe.Sizeof(g[F]()) (value of type uintptr) must be constant",
        ]
    );
}

#[test]
fn issue52915_instance_cycle_in_a_constant() {
    // Go reports the instance's cycle at the instantiation (`7:25`, `9:26`):
    // every instance has its own TypeName there. guff's instance shares the
    // origin's object, so it is reported at the declaration. The repeated
    // `T[int]` is cached and not reported again; `T[string]` is.
    // Before go1.27 hasVarSize this overflowed the stack.
    let src = r#"package p

import "unsafe"

type T[P any] struct{ T[P] }

const _ = unsafe.Sizeof(T[int]{})
const _ = unsafe.Sizeof(T[int]{})
const _ = unsafe.Alignof(T[string]{})
"#;
    assert_eq!(
        errors(src),
        [
            "5:6: invalid recursive type: T[int] refers to itself",
            "7:11: unsafe.Sizeof(T[int]{}) (value of type uintptr) is not constant",
            "8:11: unsafe.Sizeof(T[int]{}) (value of type uintptr) is not constant",
            "5:6: invalid recursive type: T[string] refers to itself",
            "9:11: unsafe.Alignof(T[string]{}) (value of type uintptr) is not constant",
            "5:6: invalid recursive type: T[P] refers to itself",
        ]
    );
}

#[test]
fn cycles_through_longer_paths() {
    // Named → Named → Named, a nested array of the cycle's start, a
    // `type S B` chain, an alias, a generic instance in the middle, Alignof.
    // The cycle is always reported on its first element in the source.
    let cases = [
        "type A [unsafe.Sizeof(B{})]int\ntype B struct{ c C }\ntype C struct{ a A }\n",
        "type A [unsafe.Sizeof(S{})]byte\ntype S struct{ x X }\ntype X struct{ a [2]A }\n",
        "type A [unsafe.Sizeof(S{})]byte\ntype S B\ntype B struct{ a A }\n",
        "type A [unsafe.Sizeof(S{})]byte\ntype S struct{ a AA }\ntype AA = A\n",
        "type A [unsafe.Sizeof(F{})]int\ntype F struct{ g G[A] }\ntype G[P any] struct{ p P }\n",
    ];
    for body in cases {
        let src = format!("package p\n\nimport \"unsafe\"\n\n{body}");
        let call = body.split(['[', ']']).nth(1).unwrap();
        assert_eq!(
            errors(&src),
            [
                "5:6: invalid recursive type A".to_string(),
                format!("5:9: array length {call} (value of type uintptr) must be constant"),
            ],
            "{body}"
        );
    }

    let alignof = "package p\n\nimport \"unsafe\"\n\n\
                   type A [unsafe.Alignof(S{})]byte\ntype S struct{ a A }\n";
    assert_eq!(
        errors(alignof),
        [
            "5:6: invalid recursive type A",
            "5:9: array length unsafe.Alignof(S{}) (value of type uintptr) must be constant",
        ]
    );
}

#[test]
fn a_cycle_is_reported_once_per_named() {
    // The first Sizeof(S{}) reports the cycle and caches S; the second reads
    // the cache.
    let src = r#"package p

import "unsafe"

type A [unsafe.Sizeof(S{}) + unsafe.Sizeof(S{})]byte
type S struct{ a A }
"#;
    assert_eq!(
        errors(src),
        [
            "5:6: invalid recursive type A",
            "5:9: array length unsafe.Sizeof(S{}) + unsafe.Sizeof(S{}) (value of type uintptr) must be constant",
        ]
    );
}

#[test]
fn no_cycle_through_a_pointer_and_plain_types_stay_constant() {
    let src = r#"package p

import "unsafe"

type A [unsafe.Sizeof(S{})]byte
type S struct{ a *A }

type T struct{ a int }

const c = unsafe.Sizeof(T{})

var _ [c]int
"#;
    assert_eq!(errors(src), Vec::<String>::new());
}

#[test]
fn type_parameters_make_the_size_variable() {
    // issue77382.go: an instance whose size depends on the type parameter
    // only through another instance is not constant either (and is fine in
    // a non-constant context).
    let src = r#"package p

import "unsafe"

type G[P any] struct{ p P }

type T1[T any] [42]T2[T]

type T2[T any] [42]T

func _[P any]() {
	_ = unsafe.Sizeof(T1[P]{})
	const _ = unsafe.Sizeof(G[P]{})
	const _ = unsafe.Sizeof(G[int]{})
	const _ = unsafe.Sizeof([2]P{})
	const _ = unsafe.Alignof(struct{ a P }{})
	var x struct {
		a int
		b P
	}
	const _ = unsafe.Offsetof(x.b)
	const _ = unsafe.Sizeof(T1[P]{})
}
"#;
    assert_eq!(
        errors(src),
        [
            "13:12: unsafe.Sizeof(G[P]{}) (value of type uintptr) is not constant",
            "15:12: unsafe.Sizeof([2]P{}) (value of type uintptr) is not constant",
            "16:12: unsafe.Alignof(struct{a P}{}) (value of type uintptr) is not constant",
            "21:12: unsafe.Offsetof(x.b) (value of type uintptr) is not constant",
            "22:12: unsafe.Sizeof(T1[P]{}) (value of type uintptr) is not constant",
        ]
    );
}

#[test]
fn portable_simd_type_has_a_variable_size() {
    // Only `_simd` of the package with path exactly "simd" is special; a
    // look-alike struct in the same package keeps a constant size.
    let simd = "package simd\n\n\
                type _simd struct{ a [4]float32 }\n\n\
                type Vec struct{ v _simd }\n\n\
                type Plain struct{ a [4]float32 }\n";
    let src = r#"package p

import (
	"simd"
	"unsafe"
)

const a = unsafe.Sizeof(simd.Vec{})
const b = unsafe.Alignof(simd.Vec{})
const c = unsafe.Sizeof(simd.Plain{})
const d = unsafe.Sizeof([2]simd.Vec{})
"#;
    assert_eq!(
        run(src, &[("simd", simd)]),
        [
            "8:11: unsafe.Sizeof(simd.Vec{}) (value of type uintptr) is not constant",
            "9:11: unsafe.Alignof(simd.Vec{}) (value of type uintptr) is not constant",
            "11:11: unsafe.Sizeof([2]simd.Vec{}) (value of type uintptr) is not constant",
        ]
    );
    // Any other path: constant.
    let src = src.replace("\"simd\"", "simd \"other/simd\"");
    assert_eq!(run(&src, &[("other/simd", simd)]), Vec::<String>::new());
}

#[test]
fn non_constant_initializer_is_rendered_with_the_operand() {
    // `initConst`: `%s is not constant`; `Checker.expr` first excludes
    // types, built-ins and no-value calls (check/constdecl.go).
    let src = r#"package p

var v int

func f() {}

const _ = v
const _ = int
const _ = len
const _ = f()
const _ = []int{}

func _() {
	const _ = int
	const _ = v
}
"#;
    assert_eq!(
        errors(src),
        [
            "7:11: v (variable of type int) is not constant",
            "8:11: int (type) is not an expression",
            "9:11: len (built-in) must be called",
            "10:11: f() (no value) used as value",
            "11:11: []int{} (value of type []int) is not constant",
            "14:12: int (type) is not an expression",
            "15:12: v (variable of type int) is not constant",
        ]
    );
}
