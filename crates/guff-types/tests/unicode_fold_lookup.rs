//! Name lookups that ignore case use `strings.EqualFold` upstream —
//! `Object.sameId` with foldCase (lookupError's alternative spelling, for
//! fields and methods, selectors and struct literal keys), `Named.lookupMethod`
//! and `Scope.lookupIgnoringCase` (`undefined: q.x (but have X)`). That is
//! simple Unicode case folding: É/é, Σ/σ/ς, ſ/s and the Kelvin sign
//! (U+212A, in `Ky` below) / k all match, while İ/i do not although
//! `ToLower(İ)` is `i`. Also: `invalid field name %s in struct literal` for
//! every key shape that is not an identifier. Expected lines are go1.27.1's
//! go/types output for these sources.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const DEP: &str = r#"package q

type A struct {
	Éte  int
	σx   int
	İx   int
	ſo   int
	Kelvin int
	Ky   int
}

type M int

func (M) Σa() {}
func (M) ςb() {}

func Stuff() {}

var Σigma int
"#;

const MAIN: &str = r#"package p

import (
	"q"
	r "q"
)

type L struct {
	Éte int
	σx  int
	İx  int
}

type N int

func (N) Σa() {}

func _() {
	var a q.A
	var l L
	var m q.M
	var n N
	_ = a.éte
	_ = a.Σx
	_ = a.ix
	_ = a.So
	_ = a.kelvin
	_ = a.ky
	_ = a.KY
	_ = l.éte
	_ = l.ςx
	_ = l.ix
	_ = l.Ix
	_ = m.σa
	_ = m.Σb
	_ = n.σa
	_ = N.ςa
	_ = q.ſtuff
	_ = q.σigma
	_ = r.ſtuff
	_ = q.İgma
	_ = q.A{éte: 1}
	_ = L{ςx: 1}
	_ = L{ix: 1}
	_ = L{(x): 1}
	_ = L{a.b: 1}
	_ = L{a[0]: 1}
	_ = L{1: 1}
	_ = L{f(): 1}
	_ = L{*p: 1}
	_ = L{"Éte": 1}
	_ = L{[]int{1}[0]: 1}
}
"#;

fn parse(fset: &std::sync::Arc<FileSet>, name: &str, src: &str) -> File {
    parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
}

#[test]
fn case_folded_lookups_use_unicode_simple_folding() {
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
            "23:8: a.éte undefined (type q.A has no field or method éte, but does have field Éte)",
            "24:8: a.Σx undefined (type q.A has no field or method Σx, but does have unexported field σx)",
            "25:8: a.ix undefined (type q.A has no field or method ix)",
            "26:8: a.So undefined (type q.A has no field or method So, but does have unexported field ſo)",
            "27:8: a.kelvin undefined (type q.A has no field or method kelvin, but does have field Kelvin)",
            "28:8: a.ky undefined (type q.A has no field or method ky, but does have field Ky)",
            "29:8: a.KY undefined (type q.A has no field or method KY, but does have field Ky)",
            "30:8: l.éte undefined (type L has no field or method éte, but does have field Éte)",
            "31:8: l.ςx undefined (type L has no field or method ςx, but does have field σx)",
            "32:8: l.ix undefined (type L has no field or method ix)",
            "33:8: l.Ix undefined (type L has no field or method Ix)",
            "34:8: m.σa undefined (type q.M has no field or method σa, but does have method Σa)",
            "35:8: m.Σb undefined (type q.M has no field or method Σb, but does have unexported method ςb)",
            "36:8: n.σa undefined (type N has no field or method σa, but does have method Σa)",
            "37:8: N.ςa undefined (type N has no field or method ςa, but does have method Σa)",
            "38:8: undefined: q.ſtuff (but have Stuff)",
            "39:8: undefined: q.σigma (but have Σigma)",
            "40:8: undefined: r.ſtuff (but have Stuff)",
            "41:8: undefined: q.İgma",
            "42:10: unknown field éte in struct literal of type q.A, but does have Éte",
            "43:8: unknown field ςx in struct literal of type L, but does have σx",
            "44:8: unknown field ix in struct literal of type L",
            "45:8: invalid field name (x) in struct literal",
            "46:8: invalid field name a.b in struct literal",
            "47:8: invalid field name a[0] in struct literal",
            "48:8: invalid field name 1 in struct literal",
            "49:8: invalid field name f() in struct literal",
            "50:8: invalid field name *p in struct literal",
            "51:8: invalid field name \"Éte\" in struct literal",
            "52:8: invalid field name []int{…}[0] in struct literal",
        ]
    );
}
