//! `infer`'s simplify step substitutes the inferred types into each other
//! until nothing changes. A chain of core types (`B = []A`, `C = map[int]B`)
//! needs one round per level; guff once stopped after the first round because
//! every entry of the chain changed in it, leaving `C = map[int][]A` and
//! "cannot infer C".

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

#[test]
fn core_type_chain_is_simplified_to_the_end() {
    let msgs = check(
        r#"package p

func chain[A any, B interface{ []A }, C interface{ map[int]B }](a A) C { return nil }

func deeper[A any, B interface{ []A }, C interface{ map[int]B }, D interface{ chan C }](a A) D {
	return nil
}

var g = chain[int]
var _ int = g
var _ map[int][]int = chain[int](1)
var d = deeper[string]
var _ int = d
"#,
    );
    assert_eq!(
        msgs,
        vec![
            "cannot use g (variable of type func(a int) map[int][]int) as int value in variable declaration"
                .to_string(),
            "cannot use d (variable of type func(a string) chan map[int][]string) as int value in variable declaration"
                .to_string(),
        ]
    );
}
