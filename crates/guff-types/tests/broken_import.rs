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

#[test]
fn the_compiler_drops_the_parentheses_of_an_address() {
    let src = "package p\nfunc f(n int) { _ = &(n + 1) }\n";
    let text = "invalid operation: cannot take address of";
    assert_eq!(errors(src, &[], true), [format!("2:22: {text} (n + 1) (value of type int)")]);
    assert_eq!(errors(src, &[], false), [format!("2:23: {text} n + 1 (value of type int)")]);
}

#[test]
fn an_embedded_field_of_invalid_type_may_have_the_method() {
    let decls = "package p\nimport \"m/a\"\ntype I interface{ M() }\ntype E struct{ a.T }\n\
                 type E2 struct{ *E }\ntype N struct{ t a.T }\nfunc g[P I](P) {}\n\
                 type H[P I] struct{ p P }\n";
    let silent = "var _ I = E{}\nvar _ I = &E{}\nvar _ = I(E2{})\nvar _ H[E]\n\
                  func f() error { g(E{}); g[E](E{}); return &E2{} }\n";
    assert_eq!(errors(&format!("{decls}{silent}"), &["m/a"], true), Vec::<String>::new());
    // A field that is not embedded promotes nothing.
    assert_eq!(
        errors(&format!("{decls}var _ I = N{{}}\n"), &["m/a"], true),
        ["9:11: cannot use N{} (value of struct type N) as I value in variable declaration: \
          N does not implement I (missing method M)"]
    );
}

#[test]
fn init_and_main_take_and_return_nothing() {
    let src = "package main\nfunc init() int { return 1 }\nfunc init(a int) {}\nfunc init[P any]() {}\n\
               func init() () {}\nfunc main() int { return 1 }\n";
    let want = [
        "2:6: func init must have no arguments and no return values",
        "3:6: func init must have no arguments and no return values",
        "4:11: func init must have no type parameters",
        "5:6: func init must have no arguments and no return values",
        "6:6: func main must have no arguments and no return values",
    ];
    assert_eq!(errors(src, &[], true), want);
    // The compiler takes an empty result list for none.
    let compiler: Vec<_> = want.iter().filter(|w| !w.starts_with("5:")).collect();
    assert_eq!(errors(src, &[], false).iter().collect::<Vec<_>>(), compiler);
}

#[test]
fn an_argument_that_does_not_unify_is_named() {
    let src = "package p\nfunc one[P any](p, q P) P { return p }\nfunc sl[P any](p []P) {}\n\
               func ap[A, B any](a []A, f func(A) B) {}\nfunc pre[A, B any](a A, b []B) {}\n\
               func f(n int, s string) {\none(n, s)\nsl(n)\nap(n, nil)\npre(n, n)\n}\n";
    assert_eq!(
        errors(src, &[], false),
        [
            "7:8: in call to one, type string of s does not match inferred type int for P",
            "8:4: in call to sl, type int of n does not match []P (cannot infer P)",
            "9:4: in call to ap, type int of n does not match []A (cannot infer A and B)",
            "10:8: in call to pre, type int of n does not match []B",
        ]
    );
}
