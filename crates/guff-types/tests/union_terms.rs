//! Union terms of a type-constraint element: go/types' `parseUnion`
//! (union.go) rejects a type parameter as a term (`parseTilde`), more than
//! 100 terms, and — in a `later` action, once the term types are set up —
//! `~` on an interface or on a type that is not its own underlying type,
//! interfaces with methods / `comparable` in a union, and overlapping
//! (non-disjoint) terms. A `*Term` is rendered by `Term.String()`, without
//! the checker's qualifier (`p.A`); a bare type argument (`I is an
//! interface`) is qualified.
//!
//! Every expectation was measured with go1.27.1's go/types (a small main that
//! prints every `types.Error` of `conf.Check("p", …)`), in order.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

/// Every error as `line:col: msg`, checking the file as package path `p`.
fn errors(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    let pkg = check.pkg;
    check.packages.get_mut(pkg).set_path("p");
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

#[test]
fn union_term_checks() {
    let src = r#"package p

type A int
type B A
type S []int
type I interface{ M() }
type E interface{}
type C interface{ comparable }
type U interface{ ~int | ~string }

type _ interface{ ~int | ~int }
type _ interface{ int | int }
type _ interface{ int | ~int }
type _ interface{ ~int | int }
type _ interface{ ~int | A }
type _ interface{ A | ~int }
type _ interface{ A | A }
type _ interface{ A | B }
type _ interface{ ~[]int | ~[]int }
type _ interface{ ~[]int | S }
type _ interface{ ~I | int }
type _ interface{ ~E }
type _ interface{ ~A | int }
type _ interface{ ~S }
type _ interface{ ~int }
type _ interface{ I | int }
type _ interface{ comparable | int }
type _ interface{ C | int }
type _ interface{ E | E | int }
type _ interface{ U | int }
type _ interface{ U | U }
type _ interface{ int | string | int | ~string }
type _ interface{ ~A | ~A | int }
type _ interface{ interface{ M() } | int }
type _ interface{ interface{ comparable } | int }
type _ interface{ int | ~F }
type F float64
type _ interface{ ~int | X }
type X = int
type _ interface{ ~map[string]int | map[string]int }
type _ interface{ undefined | int | int }
type _ interface{ *int | *int }

func f[T ~int | ~int]() {}
func g[T interface{ ~I }]() {}
type G[T any] interface{ ~int | T }
type H[T any] interface{ T }
type K[T any] interface{ ~T | int }
type _ interface{ G[int] | int }
type _ interface{ int; ~string | ~string }
var _ interface{ ~int | ~int }
"#;
    let want = [
        "41:19: undefined: undefined",
        "46:33: term cannot be a type parameter",
        "47:26: term cannot be a type parameter",
        "48:27: type in term ~T cannot be a type parameter",
        "11:26: overlapping terms ~int and ~int",
        "12:25: overlapping terms int and int",
        "13:25: overlapping terms ~int and int",
        "14:26: overlapping terms int and ~int",
        "15:26: overlapping terms p.A and ~int",
        "16:23: overlapping terms ~int and p.A",
        "17:23: overlapping terms p.A and p.A",
        "19:28: overlapping terms ~[]int and ~[]int",
        "20:28: overlapping terms p.S and ~[]int",
        "21:19: invalid use of ~ (I is an interface)",
        "22:19: invalid use of ~ (E is an interface)",
        "23:19: invalid use of ~ (underlying type of A is int)",
        "24:19: invalid use of ~ (underlying type of S is []int)",
        "26:19: cannot use p.I in union (p.I contains methods)",
        "27:19: cannot use comparable in union",
        "28:19: cannot use p.C in union (p.C embeds comparable)",
        "32:34: overlapping terms int and int",
        "32:40: overlapping terms ~string and string",
        "33:19: invalid use of ~ (underlying type of A is int)",
        "33:24: invalid use of ~ (underlying type of A is int)",
        "34:19: cannot use interface{M()} in union (interface{M()} contains methods)",
        "35:19: cannot use interface{comparable} in union (interface{comparable} embeds comparable)",
        "36:25: invalid use of ~ (underlying type of F is float64)",
        "38:26: overlapping terms p.X and ~int",
        "40:37: overlapping terms map[string]int and ~map[string]int",
        "41:37: overlapping terms int and int",
        "42:26: overlapping terms *int and *int",
        "50:34: overlapping terms ~string and ~string",
        "44:17: overlapping terms ~int and ~int",
        "45:21: invalid use of ~ (I is an interface)",
        "51:25: overlapping terms ~int and ~int",
        "51:7: cannot use type interface{~int | ~int} outside a type constraint: interface contains type constraints",
    ];
    assert_eq!(errors(src), want);
}

/// More than 100 terms: one error at the 101st term, and the union becomes
/// invalid (no term checks, no overlap report for a repeated term).
#[test]
fn union_term_limit() {
    let terms = |n: usize| (0..n).map(|i| format!("[{i}]int")).collect::<Vec<_>>().join(" | ");
    let src = format!(
        "package p\n\ntype _ interface{{ {} }}\ntype _ interface{{ int | {} | int }}\ntype _ interface{{ {} }}\ntype _ interface{{ {} | undefined }}\n",
        terms(102),
        terms(99),
        terms(100),
        terms(100),
    );
    let want = [
        "3:1009: cannot handle more than 100 union terms (implementation limitation)",
        "4:1005: cannot handle more than 100 union terms (implementation limitation)",
        "6:1009: undefined: undefined",
        "6:1009: cannot handle more than 100 union terms (implementation limitation)",
    ];
    assert_eq!(errors(&src), want);
}

/// Aliases keep their name in the messages (`p.Cmp` is not the universe
/// `comparable`), and a term whose underlying is invalid reports nothing
/// beyond the `undefined` (the `invalid type` message is a follow-on).
#[test]
fn union_term_aliases_and_invalid() {
    let src = r#"package p

type Cmp = comparable
type _ interface{ Cmp | int }
type B undefined
type _ interface{ ~B }
type _ interface{ ~B | int }
type IA = interface{ M() }
type _ interface{ IA | int }
type _ interface{ ~IA }
"#;
    let want = [
        "5:8: undefined: undefined",
        "4:19: cannot use p.Cmp in union (p.Cmp embeds comparable)",
        "9:19: cannot use p.IA in union (p.IA contains methods)",
        "10:19: invalid use of ~ (IA is an interface)",
    ];
    assert_eq!(errors(src), want);
}
