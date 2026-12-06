//! go/types `objDecl`'s grey branch: a reference back to a declaration
//! still on the object path is a cycle, and `validCycle` decides whether it
//! is valid. A cycle of type aliases alone (`type A = *A`) would expand
//! forever: it is reported (`cycleError`) and the alias becomes
//! `Typ[Invalid]`; so is a cycle mixing values and types. A cycle of only
//! values is left to `init_order`; one with a type definition, or through a
//! type parameter list (go.dev/issue/68162), is valid. guff reported none of
//! these and kept the alias live, so `type A11 = G2[A11]` overflowed the
//! stack.
//!
//! Every expectation (and its order) was measured with go1.27.1's go/types (a
//! small main that prints every `types.Error`; the `\tX refers to Y`
//! continuation lines are dropped, guff reports the first line only).

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

/// Every error as `line:col: msg`.
fn errors(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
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

/// Invalid cycles: aliases through every type literal, mutual and longer
/// alias chains, a generic alias, an alias instantiating a generic type with
/// itself, values and types mixed, a local alias, the direct-cycle shapes,
/// and uses of the invalidated aliases (no follow-on errors). Valid
/// neighbours (a definition in the cycle) report nothing.
#[test]
fn alias_only_and_value_type_cycles_are_invalid() {
    let src = r#"package p

import "unsafe"

type A1 = *A1
type A2 = []A2
type A3 = [2]A3
type A4 = func(A4)
type A5 = map[string]A5
type A6 = chan A6
type A7 = struct{ f *A7 }
type A8 = interface{ m() A8 }

type B1 = *C1
type C1 = B1

type D1 = *D2
type D2 = []D3
type D3 = map[int]D1

type T1 struct{ f A9 }
type A9 = *T1

type T2 *A10
type A10 = T2

type G1[P any] = *G1[P]

type G2[P any] struct{}
type A11 = G2[A11]

const c1 = len([2]A12{})
type A12 = [c1]int

var v1 A13
type A13 = *A14
type A14 = *A13

var v2 = unsafe.Sizeof(A15(nil))
type A15 = *[unsafe.Sizeof(v2)]int

func f() {
	type L = *L
	_ = L(nil)
}

var x1 A1
var x2 = A1(nil)
var x3 = B1(nil)

func (A1) m() {}

type A16 = A16
type A17 = A18
type A18 = A17
"#;
    assert_eq!(
        errors(src),
        vec![
            "53:6: invalid recursive type: A16 refers to itself",
            "54:6: invalid recursive type A17",
            "5:6: invalid recursive type: A1 refers to itself",
            "6:6: invalid recursive type: A2 refers to itself",
            "7:6: invalid recursive type: A3 refers to itself",
            "8:6: invalid recursive type: A4 refers to itself",
            "9:6: invalid recursive type: A5 refers to itself",
            "10:6: invalid recursive type: A6 refers to itself",
            "11:6: invalid recursive type: A7 refers to itself",
            "12:6: invalid recursive type: A8 refers to itself",
            "14:6: invalid recursive type B1",
            "17:6: invalid recursive type D1",
            "27:6: invalid recursive type: G1 refers to itself",
            "30:6: invalid recursive type: A11 refers to itself",
            "32:7: invalid cycle in declaration of c1",
            "36:6: invalid recursive type A13",
            "39:5: invalid cycle in declaration of v2",
            "43:7: invalid recursive type: L refers to itself",
        ]
    );
}

/// Valid cycles (a type definition on them, values only, a type parameter
/// list) report nothing; a function in a cycle is not counted; a grey
/// function referenced from its own signature is not a cycle; the
/// initialization cycle is reported by `init_order` with go/types' first line.
#[test]
fn valid_cycles_and_function_cycles() {
    let src = r#"package p

import "unsafe"

// valid shapes
type V1 struct{ next *V1 }
type V2 = *V3
type V3 struct{ p V2 }
type V4 = []V5
type V5 []V4
type V6[P any] struct{ f *V6[P] }
type V7 = V6[int]
type V8 interface{ M() V8 }
type V9 = func() V10
type V10 func() V9
var vv1 = len(vv2)
var vv2 [2]int
const k1 = unsafe.Sizeof(V1{})

// type parameter list cycles (go.dev/issue/68162)
type N[P any] struct{}
type T1[P N[T1[P]]] struct{}
type T2[P interface{ *T2[P] }] struct{}
type A2[P any] = N[A2[P]]

// functions in a cycle
type A3 = [unsafe.Sizeof(f3())]int
func f3() A3 { return A3{} }
var w1 = f4()
func f4() int { return w1 }

// value / type mixes
var z1 A4
type A4 = [len(z1)]int
const kk = unsafe.Sizeof(A5{})
type A5 = [kk]int
type T6 [unsafe.Sizeof(T6{})]int
type T7 struct { a [unsafe.Sizeof(x7)]int }
var x7 T7

// uses after invalid
type B = *B
var _ B
var _ = B(nil)
var _ = (*B)(nil)
func (B) m() {}
func g(b B) B { return b }
type S struct{ B }
var _ = S{}.B
"#;
    assert_eq!(
        errors(src),
        vec![
            "37:6: invalid recursive type: T6 refers to itself",
            "38:6: invalid recursive type T7",
            "42:6: invalid recursive type: B refers to itself",
            "24:6: invalid recursive type: A2 refers to itself",
            "27:6: invalid recursive type A3",
            "33:5: invalid cycle in declaration of z1",
            "35:7: invalid cycle in declaration of kk",
            "29:5: initialization cycle for w1",
        ]
    );
}

/// A type name at the head of an expression in value context (`(*T)(nil)`,
/// `new(T)`, `(T)(x)`, `T.m`) is looked up with `wantType = false` in
/// go/types: a grey one is not declared again, so no cycle is checked there.
/// Inside a type literal (`[]G(nil)`, `map[string]*L(nil)`), a composite
/// literal (`H{}`) or a generic instance (`(*J[int])(nil)`) the name is a
/// type and the cycle through the constant is reported.
#[test]
fn value_context_head_names_are_not_declared_again() {
    let src = r#"package p

import "unsafe"

type A = [k]int
const k = unsafe.Sizeof((*A)(nil))

type B = [k2]int
const k2 = unsafe.Sizeof(new(B))

type C struct{ pad [k3]byte }
const k3 = unsafe.Sizeof((*C)(nil))

type D struct{ pad [k4]byte }
const k4 = unsafe.Sizeof(new(D))

type E struct{ pad [k5]byte }
var e E
const k5 = unsafe.Sizeof((E)(e))

type F = [k6]int
const k6 = unsafe.Sizeof((F)(F{}))

type G = [k7]int
const k7 = unsafe.Sizeof([]G(nil))

type H = [k8]int
const k8 = unsafe.Sizeof(H{})

type I struct{ pad [k9]byte }
const k9 = unsafe.Sizeof(I.f)
func (I) f() {}

type J[P any] struct{ pad [k10]byte }
const k10 = unsafe.Sizeof((*J[int])(nil))

type K struct{ pad [k11]byte }
const k11 = unsafe.Sizeof(&K{})

type L = [k12]int
const k12 = unsafe.Sizeof(map[string]*L(nil))
"#;
    assert_eq!(
        errors(src),
        vec![
            "17:6: invalid recursive type E",
            "30:6: invalid recursive type I",
            "34:6: invalid recursive type J",
            "37:6: invalid recursive type K",
            "21:6: invalid recursive type F",
            "24:6: invalid recursive type G",
            "27:6: invalid recursive type H",
            "40:6: invalid recursive type L",
        ]
    );
}

/// The same through the type's own array length: valid (a definition on
/// the cycle) unless the conversion needs the type complete.
#[test]
fn value_context_probe_inside_the_type() {
    let src = r#"package p

import "unsafe"

type node struct {
	next *node
	pad  [64 - ptrSize]byte
}

const ptrSize = unsafe.Sizeof((*node)(nil))

type node2 struct {
	pad [unsafe.Sizeof(new(node2))]byte
}

type node3 struct {
	pad [unsafe.Sizeof((node3)(node3{}))]byte
}

type A = [unsafe.Sizeof((*A)(nil))]int
"#;
    assert_eq!(
        errors(src),
        vec![
            "16:6: invalid recursive type: node3 refers to itself",
        ]
    );
}
