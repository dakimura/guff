//! `Checker.assignment`'s `cannot use x as T value in ctx: cause` names
//! imported types with the checker's qualifier (go/types' `check.sprintf`):
//! in the operand, the target, the `implements` cause (including the
//! `have`/`want` signatures) and the type-parameter `cannot assign … (in P)`
//! chain. An imported type prints as `q.T`, not by its import path.
//!
//! Expected lines are go1.27.1's go/types output (source importer, module
//! `example.com` with packages `q` and `p`), sorted by position.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const DEP: &str = r#"package q

type T struct{}

func (*T) M() {}

type U struct{}

func (U) M(x T) {}

type I interface{ M() }
"#;

const MAIN: &str = r#"package p

import "example.com/q"

type I interface{ M() }

type J interface{ M(int) }

func _(t q.T, u q.U, i q.I) {
	var _ I = t
	var _ J = u
	var _ *q.T = i
	var _ int = t
}

func _[P ~[]q.T](x []int) { var _ P = x }
"#;

#[test]
fn assignment_causes_use_the_checker_qualifier() {
    let parse = |fset: &std::sync::Arc<FileSet>, name: &str, src: &str| -> File {
        parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
    };
    let dep_fset = FileSet::new();
    let fset = FileSet::new();
    let mut check = Checker::new(Config::default());
    check.add_dependency_source("example.com/q", vec![parse(&dep_fset, "q.go", DEP)]);
    check.check_files(vec![parse(&fset, "p.go", MAIN)]);
    let mut got: Vec<(usize, usize, String)> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            (p.line as usize, p.column as usize, e.msg.clone())
        })
        .collect();
    got.sort();
    let got: Vec<String> = got
        .into_iter()
        .map(|(l, c, m)| format!("{}:{}: {}", l, c, m))
        .collect();
    let want = [
        "10:12: cannot use t (variable of struct type q.T) as I value in variable declaration: q.T does not implement I (method M has pointer receiver)",
        "11:12: cannot use u (variable of struct type q.U) as J value in variable declaration: q.U does not implement J (wrong type for method M)\n\t\thave M(q.T)\n\t\twant M(int)",
        "12:15: cannot use i (variable of interface type q.I) as *q.T value in variable declaration: need type assertion",
        "13:14: cannot use t (variable of struct type q.T) as int value in variable declaration",
        "16:39: cannot use x (variable of type []int) as P value in variable declaration: cannot assign []int to []q.T (in P)",
    ];
    assert_eq!(got, want);
}
