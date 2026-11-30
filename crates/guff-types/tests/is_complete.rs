//! go1.27 `Checker.isComplete` (`cycles.go`): a `Named`/`Alias` whose
//! declaration is still on the object path (directly or through the names
//! its RHS leads to) is incomplete; the use sites that would make a value of
//! it out of nothing (or through an implicit dereference) report the cycle
//! and drop the operand.
//!
//! Every expectation was measured with go1.27.1's go/types (a small main that
//! prints every `types.Error`; continuation lines `\tX refers to Y` dropped,
//! guff reports the first line only).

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

/// go1.27 `check/cycles6.go`: one shape per use site (literal, conversion,
/// call result, type assertion, receive, `*p`, selector on a value and
/// through a pointer, slice and index on a value and through a pointer,
/// map index).
#[test]
fn cycles6_every_use_site_reports_the_cycle() {
    let src = r#"package p

import "unsafe"

// Below are the pieces of syntax corresponding to functions which can produce a
// type T without first having a value of type T. Notice that each causes a
// value of type T to be passed to unsafe.Sizeof while T is incomplete.

// literal on type
type T0 [unsafe.Sizeof(T0{})]int
// literal on value                                                             (not applicable)
// literal on pointer                                                           (not applicable)

// call on type
type T1 [unsafe.Sizeof(T1(42))]int
// call on value
func f2() T2
type T2 [unsafe.Sizeof(f2())]int
// call on pointer                                                              (not applicable)

// assert on type
var i3 interface{}
type T3 [unsafe.Sizeof(i3.(T3))]int
// assert on value                                                              (not applicable)
// assert on pointer                                                            (not applicable)

// receive on type                                                              (not applicable)
// receive on value
func f4() <-chan T4
type T4 [unsafe.Sizeof(<-f4())]int
// receive on pointer                                                           (not applicable)

// star on type                                                                 (not applicable)
// star on value                                                                (not applicable)
// star on pointer
func f5() *T5
type T5 [unsafe.Sizeof(*f5())]int

// Below is additional syntax which interacts with incomplete types. Notice that
// each of the below falls into 1 of 3 cases:
//   1. It cannot produce a value of (incomplete) type T.
//   2. It can, but only because it already has a value of type T.
//   3. It can, but only because it performs an implicit dereference.

// select on type                                                               (case 1)
// select on value                                                              (case 2)
type T6 struct {
	f T7
}
type T7 [unsafe.Sizeof(T6{}.f)]int
// select on pointer                                                            (case 3)
type T8 struct {
	f T9
}
type T9 [unsafe.Sizeof(new(T8).f)]int

// slice on type                                                                (not applicable)
// slice on value                                                               (case 2)
type T10 [unsafe.Sizeof(T10{}[:])]int
// slice on pointer                                                             (case 3)
type T11 [unsafe.Sizeof(new(T11)[:])]int

// index on type                                                                (case 1)
// index on value                                                               (case 2)
type T12 [unsafe.Sizeof(T12{}[42])]int
// index on pointer                                                             (case 3)
type T13 [unsafe.Sizeof(new(T13)[42])]int
// index on map                                                                            (case 1)
type T14 [unsafe.Sizeof((*new(map[int]T14))[42])]int
"#;
    assert_eq!(
        errors(src),
        [
            "10:6: invalid recursive type: T0 refers to itself",
            "15:6: invalid recursive type: T1 refers to itself",
            "18:6: invalid recursive type: T2 refers to itself",
            "23:6: invalid recursive type: T3 refers to itself",
            "30:6: invalid recursive type: T4 refers to itself",
            "37:6: invalid recursive type: T5 refers to itself",
            "47:6: invalid recursive type T6",
            "52:6: invalid recursive type T8",
            "59:6: invalid recursive type: T10 refers to itself",
            "61:6: invalid recursive type: T11 refers to itself",
            "65:6: invalid recursive type: T12 refers to itself",
            "67:6: invalid recursive type: T13 refers to itself",
            "69:6: invalid recursive type: T14 refers to itself",
        ]
    );
}

/// go1.27 `fixedbugs/issue79265.go`: an alias (and a chain of aliases)
/// still being declared is incomplete.
#[test]
fn issue79265_alias_on_the_path_is_incomplete() {
    let src = r#"package p

import "unsafe"

type _ A // force type-checking of A first; order is relevant
type A = T
type T [unsafe.Sizeof(A{})]int

// same as above, but through a chain of aliases
type _ A1
type A1 = A2
type A2 = U
type U [unsafe.Sizeof(A1{})]int
"#;
    assert_eq!(
        errors(src),
        [
            "6:6: invalid recursive type A",
            "11:6: invalid recursive type A1",
        ]
    );
}

/// `type A B` whose `B` is still being declared waits for `B`: Go walks
/// `A`'s RHS to `B`, which is on the path. Through `*p` of a pointer
/// alias the base is complete.
#[test]
fn waiting_type_definition_is_incomplete() {
    let src = r#"package p

import "unsafe"



type A B
type B [unsafe.Sizeof(A{})]int

type C D
type D [unsafe.Sizeof(new(C)[0])]int

type E = *F
type F [unsafe.Sizeof(*new(E))]int
"#;
    assert_eq!(
        errors(src),
        [
            "7:6: invalid recursive type A",
            "10:6: invalid recursive type C",
        ]
    );
}

/// Selector through a field of pointer type, map and channel element,
/// conversion to an alias, composite literal under `len`, slice of a value.
#[test]
fn more_use_sites() {
    let src = r#"package p

import "unsafe"

// sel on value where field type is incomplete pointer base
type S struct{ p *S2 }
type S2 [unsafe.Sizeof(S{}.p.x)]int

// map elem
type M [unsafe.Sizeof(map[int]M{}[0])]int

// chan
type Ch [unsafe.Sizeof(<-make(chan Ch))]int

// conversion via alias
type Al = Cv
type Cv [unsafe.Sizeof(Al(nil))]int


// len (no isComplete)
type L [len(L{})]int

// slice of value (no pointer)
type Sl [unsafe.Sizeof(Sl{}[:])]int
"#;
    assert_eq!(
        errors(src),
        [
            "6:6: invalid recursive type S",
            "10:6: invalid recursive type: M refers to itself",
            "13:6: invalid recursive type: Ch refers to itself",
            "17:6: invalid recursive type: Cv refers to itself",
            "21:6: invalid recursive type: L refers to itself",
            "24:6: invalid recursive type: Sl refers to itself",
        ]
    );
}

/// Every use site with complete types (including instances and a
/// defined type over an instance) reports nothing.
#[test]
fn complete_types_are_not_reported() {
    let src = r#"package p

import "unsafe"

type T struct{ a, b int }
type U [unsafe.Sizeof(T{})]int
var x = U{}
var y = T(T{})
type P *Q
type Q struct{ f [unsafe.Sizeof(new(P))]int }
type R = map[int]T
var z = R{}[0].a
func f() <-chan T { return nil }
var w = (<-f()).a
type G[X any] struct{ x X }
var g = G[int]{}.x
type GG G[string]
var gg = GG{}.x
func init() { var i any; _ = i.(T); _ = (*new(*T)).a; _ = new([3]T)[:]; _ = new([3]T)[0] }
"#;
    assert_eq!(errors(src), Vec::<String>::new());
}
