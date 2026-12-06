//! Composite literals whose type has no common underlying type: go/types'
//! `default:` arm (`literals.go`) appends the cause
//! ` (no common underlying type)` when `commonUnder(base, nil)` returns nil —
//! type sets with different underlyings (`*S1 | S1`, issue51335), no specific
//! type (`any`), an empty type set, conflicting channel directions — and
//! omits it when there is a common underlying type that is not a literal
//! type (`~int`, `~chan int | ~<-chan int`, `[]int | L`, `int`). The error is
//! reported at the literal: its type, or the `{` when the type is elided.
//!
//! Every expectation was measured with go1.27.1's go/types (a small main that
//! prints every `types.Error`; first line of each message).

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

/// Every error as `line:col: msg` (first line of the message).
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
            format!("{}:{}: {}", p.line, p.column, e.msg.split('\n').next().unwrap())
        })
        .collect()
}

/// Each way `commonUnder` can fail (and the neighbours where it succeeds),
/// as a direct literal (`P{}`) and as an elided element type (`[]P{{}}`,
/// map value).
#[test]
fn no_common_underlying_type_cause() {
    let src = r#"package p

type S1 struct{}
type S2 struct{}

func _[P *S1 | *S2]() {
	_ = []P{{}}
}

func _[P *S1 | S1]() {
	_ = []P{{}}
}

func _[P ~int | ~string]() {
	_ = P{}
	_ = []P{{}}
}

func _[P ~[]int | ~[]string]() {
	_ = P{}
	_ = P{1}
}

func _[P any]() {
	_ = P{}
	_ = []P{{}}
}

func _[P interface{ ~chan int | ~<-chan int }]() {
	_ = P{}
}

func _[P interface{ ~chan<- int | ~<-chan int }]() {
	_ = P{}
}

type L []int

func _[P []int | L]() {
	_ = P{}
	_ = P{1}
}

func _[P ~int]() {
	_ = P{}
}

func _[P interface{ ~int; ~string }]() {
	_ = P{}
}

type M struct{ f int }

func _[P *M | *S1]() {
	_ = []P{{}}
	_ = map[int]P{1: {}}
}

func _() {
	_ = int{}
	_ = []int{{}}
}
"#;
    let want = [
        "7:10: invalid composite literal element type P (no common underlying type)",
        "11:10: invalid composite literal element type P (no common underlying type)",
        "15:6: invalid composite literal type P (no common underlying type)",
        "16:10: invalid composite literal element type P (no common underlying type)",
        "20:6: invalid composite literal type P (no common underlying type)",
        "21:6: invalid composite literal type P (no common underlying type)",
        "25:6: invalid composite literal type P (no common underlying type)",
        "26:10: invalid composite literal element type P (no common underlying type)",
        "30:6: invalid composite literal type P",
        "34:6: invalid composite literal type P (no common underlying type)",
        "45:6: invalid composite literal type P",
        "49:6: invalid composite literal type P (no common underlying type)",
        "55:10: invalid composite literal element type P (no common underlying type)",
        "56:19: invalid composite literal element type P (no common underlying type)",
        "60:6: invalid composite literal type int",
        "61:12: invalid composite literal element type int",
    ];
    assert_eq!(errors(src), want);
}
