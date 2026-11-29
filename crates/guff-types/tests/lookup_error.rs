//! go1.27 `lookupError` (`go/types/errsupport.go`): when a selector or a
//! struct literal key is not found, a case-folded lookup names an alternative
//! spelling. Every row of upstream's case table (same/other package ×
//! exported/unexported selector × alternative spelling), fields and methods,
//! promotion through embedding, pointer receivers (addressable or not), a
//! same-depth collision, a type expression, a pointer type and a type
//! parameter. Expected lines are go1.27.1's go/types output for these sources.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const DEP: &str = r#"package q

type A1 struct{ FoO int }
type A2 struct{ foo int }
type A3 struct{ foO int }
type A4 struct{ Foo int }

type M int

func (M) foo() {}

type I interface{ foo() }

type E struct{ A1 }

type P struct{}

func (*P) BaR() {}

func MkP() P { return P{} }

type Two struct {
	FoO int
	FOO int
}

type SM struct{}

func (SM) Foo() {}
"#;

const MAIN: &str = r#"package p

import "q"

type L1 struct{ FoO int }
type L2 struct{ foo int }
type L3 struct{ Foo int }
type L4 int

func (L4) foO() {}

func _() {
	var a1 q.A1
	var a2 q.A2
	var a3 q.A3
	var a4 q.A4
	var m q.M
	var i q.I
	var e q.E
	var pp q.P
	var two q.Two
	_ = a1.Foo
	_ = a2.Foo
	_ = a3.Foo
	_ = a4.foo
	_ = a1.foo
	_ = a2.foo
	_ = a3.foo
	_ = m.Foo
	_ = m.foo
	_ = i.Foo
	_ = e.Foo
	_ = pp.Bar
	_ = q.MkP().Bar
	_ = two.Foo
	_ = q.A4.foo
	var l1 L1
	var l2 L2
	var l3 L3
	var l4 L4
	_ = l1.Foo
	_ = l2.Foo
	_ = l3.foo
	_ = l4.Foo
	_ = L4.Foo
	_ = (&l1).Foo
}

func _[T interface{ Foo() }](x T) {
	_ = x.foo
}

func _() {
	_ = q.A1{Foo: 1}
	_ = q.A2{Foo: 1}
	_ = q.A2{foo: 1}
	_ = q.A3{Foo: 1}
	_ = q.A4{foo: 1}
	_ = q.A1{foo: 1}
	_ = L3{foo: 1}
	_ = L2{Foo: 1}
	_ = q.SM{foo: 1}
	_ = q.E{Foo: 1}
	_ = &q.A1{Foo: 1}
}
"#;

fn parse(fset: &std::sync::Arc<FileSet>, name: &str, src: &str) -> File {
    parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
}

#[test]
fn lookup_error_names_the_alternative_spelling() {
    let dep_fset = FileSet::new();
    let fset = FileSet::new();
    let mut check = Checker::new(Config::default());
    check.add_dependency_source("q", vec![parse(&dep_fset, "q.go", DEP)]);
    check.check_files(vec![parse(&fset, "p.go", MAIN)]);
    let got: Vec<String> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    assert_eq!(
        got,
        [
            "22:9: a1.Foo undefined (type q.A1 has no field or method Foo, but does have field FoO)",
            "23:9: a2.Foo undefined (type q.A2 has no field or method Foo, but does have unexported field foo)",
            "24:9: a3.Foo undefined (type q.A3 has no field or method Foo)",
            "25:9: a4.foo undefined (type q.A4 has no field or method foo, but does have field Foo)",
            "26:9: a1.foo undefined (type q.A1 has no field or method foo)",
            "27:9: a2.foo undefined (cannot refer to unexported field foo)",
            "28:9: a3.foo undefined (type q.A3 has no field or method foo)",
            "29:8: m.Foo undefined (type q.M has no field or method Foo, but does have unexported method foo)",
            "30:8: m.foo undefined (cannot refer to unexported method foo)",
            "31:8: i.Foo undefined (type q.I has no field or method Foo, but does have unexported method foo)",
            "32:8: e.Foo undefined (type q.E has no field or method Foo, but does have field FoO)",
            "33:9: pp.Bar undefined (type q.P has no field or method Bar, but does have method BaR)",
            "34:14: q.MkP().Bar undefined (type q.P has no field or method Bar)",
            "35:10: two.Foo undefined (type q.Two has no field or method Foo)",
            "36:11: q.A4.foo undefined (type q.A4 has no field or method foo, but does have field Foo)",
            "41:9: l1.Foo undefined (type L1 has no field or method Foo, but does have field FoO)",
            "42:9: l2.Foo undefined (type L2 has no field or method Foo, but does have field foo)",
            "43:9: l3.foo undefined (type L3 has no field or method foo, but does have field Foo)",
            "44:9: l4.Foo undefined (type L4 has no field or method Foo, but does have method foO)",
            "45:9: L4.Foo undefined (type L4 has no field or method Foo, but does have method foO)",
            "46:12: (&l1).Foo undefined (type *L1 has no field or method Foo, but does have field FoO)",
            "50:8: x.foo undefined (type T has no field or method foo, but does have method Foo)",
            "54:11: unknown field Foo in struct literal of type q.A1, but does have FoO",
            "55:11: unknown field Foo in struct literal of type q.A2, but does have unexported foo",
            "56:11: cannot refer to unexported field foo in struct literal of type q.A2",
            "57:11: unknown field Foo in struct literal of type q.A3",
            "58:11: unknown field foo in struct literal of type q.A4, but does have Foo",
            "59:11: unknown field foo in struct literal of type q.A1",
            "60:9: unknown field foo in struct literal of type L3, but does have Foo",
            "61:9: unknown field Foo in struct literal of type L2, but does have foo",
            "62:11: unknown field foo in struct literal of type q.SM",
            "63:10: unknown field Foo in struct literal of type q.E, but does have FoO",
            "64:12: unknown field Foo in struct literal of type q.A1, but does have FoO",
        ]
    );
}

#[test]
fn selector_on_builtin_is_reported_at_sel() {
    let src = "package p\n\nfunc _() {\n\t_ = len.x\n\t_ = (len).x\n}\n";
    let fset = FileSet::new();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![parse(&fset, "p.go", src)]);
    let got: Vec<String> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    assert_eq!(
        got,
        [
            "4:10: invalid use of len (built-in) in selector expression",
            "5:12: invalid use of (len) (built-in) in selector expression",
        ]
    );
}
