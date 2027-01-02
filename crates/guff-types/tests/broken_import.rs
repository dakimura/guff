//! An import the importer fails on (`Checker::broken_imports`): go/types binds a
//! fake package, reports the import alone, and checks the rest of the file.
//! Expected lines are golangci-lint 2.16.0's for a root with such an import.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Code, Config};

/// `line:col: message` of each error, the import's own left out.
fn errors(src: &str, broken: &[&str], go_types_positions: bool) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    let dep = parse_file(&fset, "a.go", b"package a\n\ntype T struct{}\n\nfunc F() int { return 1 }\n", Mode::NONE);
    let mut check = Checker::new(Config { go_types_positions, ..Config::default() });
    // It could be resolved: the failure is the caller's to know.
    check.add_dependency_source("m/a", vec![dep.expect("parse")]);
    for path in broken {
        check.broken_imports.insert((*path).to_string(), "why".to_string());
    }
    check.check_files(vec![file]);
    let imports = check.errors.iter().filter(|e| e.code == Code::BrokenImport).count();
    assert_eq!(imports, broken.len(), "one error for each path: {:?}", check.errors);
    check
        .errors
        .iter()
        .filter(|e| e.code != Code::BrokenImport)
        .map(|e| {
            let pos = fset.position(Pos(e.pos.into()));
            format!("{}:{}: {}", pos.line, pos.column, e.msg)
        })
        .collect()
}

#[test]
fn nothing_follows_from_a_failed_import() {
    let src = "package p\nimport \"m/a\"\nimport again \"m/a\"\nimport \"m/unused\"\n\
               var t a.T\nvar n string = a.F()\n\
               var m = map[a.T]int{t: \"s\"}\n\
               func f() { t.X(); a.F(1); a.None(); again.None(); _ = a.T{Z: 1} }\n";
    assert_eq!(errors(src, &["m/a", "m/unused"], true), Vec::<String>::new());
}

#[test]
fn other_errors_are_reported() {
    let src = "package p\nimport . \"m/a\"\nimport \"m/b.v3\"\nfunc f() { F(); b.F(); g() }\n";
    assert_eq!(
        errors(src, &["m/a", "m/b.v3"], true),
        ["4:12: undefined: F", "4:17: undefined: b", "4:24: undefined: g"]
    );
}

#[test]
fn the_import_counts_as_the_first_error() {
    // A message with `invalid type` in it is dropped once there was an error.
    let src = "package p\nimport \"m/a\"\nfunc g(f func(a.T)) {}\nfunc f() { g(1) }\n";
    assert_eq!(errors(src, &["m/a"], true), Vec::<String>::new());
}

#[test]
fn init_is_no_package_name() {
    let src = "package p\nimport init \"m/a\"\n";
    assert_eq!(errors(src, &[], false), ["2:8: cannot import package as init - init must be a func"]);
}

#[test]
fn positions_are_those_asked_for() {
    let src = "package p\nfunc two(a, b int) {}\nfunc id[P ~int](p P) {}\nfunc f(s []int) {\n\
               two(1)\nid(\"x\")\nvar _ string = s[1:]\n}\n";
    let at = |go_types| -> Vec<String> {
        errors(src, &[], go_types).iter().map(|e| e.splitn(3, ':').take(2).collect::<Vec<_>>().join(":")).collect()
    };
    let (go_types, compiler) = (at(true), at(false));
    assert_eq!(go_types, ["5:6", "6:1", "7:16"]);
    assert_eq!(compiler, ["5:5", "6:3", "7:17"]);
}
