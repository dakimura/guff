//! `gofmt -r` parity: upstream's own testdata, plus the shapes it does not have.
//!
//! The `.input`/`.golden` pairs are the ones in golangci-lint's fork of gofmt
//! (`internal/testdata/rewrite*`); the rule is on the first line of the input.
//! Every other expectation was taken from that fork's `Source` as well.
//! `compat/fmt/cases/gofmt-rewrite-shapes` covers one rule per kind of place.

use std::path::{Path, PathBuf};

use guff::rewrite::Rule;

fn rewrite(src: &str, rules: &[(&str, &str)]) -> Result<String, String> {
    let rules: Vec<Rule> = rules
        .iter()
        .map(|(p, r)| Rule::parse(p, r).expect("rule"))
        .collect();
    let out = guff::format::source_rewritten(src.as_bytes(), &rules, false).expect("parse")?;
    Ok(String::from_utf8(out).expect("utf-8"))
}

#[test]
fn upstream_gofmt_r_testdata() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/gofmt_rewrite");
    let mut inputs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("testdata dir")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "input"))
        .collect();
    inputs.sort();
    assert_eq!(inputs.len(), 10);
    for input in &inputs {
        let read = |p: &Path| std::fs::read_to_string(p).expect("read").replace("\r\n", "\n");
        let src = read(input);
        let rule = src.lines().next().and_then(|l| l.strip_prefix("//gofmt -r="));
        let (pattern, replacement) = rule.and_then(|r| r.split_once("->")).expect("rule line");
        assert_eq!(
            rewrite(&src, &[(pattern, replacement)]).unwrap(),
            read(&input.with_extension("golden")),
            "{}",
            input.display()
        );
    }
}

/// A comment goes away with the node it belongs to, and only then. The doc
/// comment of an embedded type belongs to the field, not to the type.
#[test]
fn comments_follow_their_node() {
    let src = "package p\n\ntype I interface {\n\tA()\n\n\t// doc\n\tinterface{ M() }\n\n\tN() // n\n}\n";
    assert_eq!(
        rewrite(src, &[("interface{ M() }", "any")]).unwrap(),
        "package p\n\ntype I interface {\n\tA()\n\n\t// doc\n\tany\n\n\tN() // n\n}\n"
    );
    // When none is left, the `Doc`/`Comment` fields do not bring them back.
    let src = "package p\n\ntype T struct {\n\tA int // a\n\t// b\n\tB int\n}\n";
    assert_eq!(
        rewrite(src, &[("a", "(a)")]).unwrap(),
        "package p\n\ntype T (struct {\n\tA (int)\n\n\tB (int)\n})\n"
    );
}

/// The nodes of a replacement share a position, so nothing the printer
/// remembers about one of them may answer for another.
#[test]
fn nodes_at_one_position_are_sized_separately() {
    assert_eq!(
        rewrite("package p\n\nvar c struct{ S string }\n", &[("string", "interface{ M() }")]).unwrap(),
        "package p\n\nvar c struct{ S interface{ M() } }\n"
    );
}

/// The header of a function literal can have a negative width, and upstream
/// adds it to the width of the body as it is.
#[test]
fn a_header_broken_by_its_own_type_is_narrower_than_nothing() {
    let src = "package p\n\nvar v = once(func() *a.// d\nLayer {\n\treturn a.Bindata(\"builtin(bindata)\", \
               a.NewEmbeddedFS(bindata), a.NewEmbeddedFS(bindata), more)\n})\n";
    assert_eq!(
        rewrite(src, &[("a", "(a)")]).unwrap(),
        "package p\n\nvar v = ((once)((func() *((a).\n\tLayer) { return (((a).Bindata)((\"builtin(bindata)\"), \
         (((a).NewEmbeddedFS)((bindata))), (((a).NewEmbeddedFS)((bindata))), (more))) })))\n"
    );
}

/// `f(a) -> x.a` needs a name where `a` stands for a call. Upstream panics;
/// here the file is left alone with the text of that panic.
#[test]
fn a_wildcard_that_does_not_fit_is_an_error() {
    let rule = [("f(a)", "x.a")];
    assert_eq!(rewrite("package p\n\nvar v = f(b)\n", &rule).unwrap(), "package p\n\nvar v = x.b\n");
    assert_eq!(
        rewrite("package p\n\nvar v = f(g())\n", &rule).unwrap_err(),
        "reflect.Set: value of type *ast.CallExpr is not assignable to type *ast.Ident"
    );
}

/// A named interface method must keep a function type. Upstream panics while
/// printing; writing the file would turn the method into an embedded type.
#[test]
fn a_method_without_a_signature_is_an_error() {
    let src = "package p\n\ntype T interface{ Close() error }\n";
    let to = |r| rewrite(src, &[("func() error", r)]);
    assert_eq!(
        to("Callback").unwrap_err(),
        "interface conversion: ast.Expr is *ast.Ident, not *ast.FuncType"
    );
    assert_eq!(to("func(int)").unwrap(), "package p\n\ntype T interface{ Close(int) }\n");
    // Only what is left after the last rule counts.
    assert_eq!(
        rewrite(src, &[("func() error", "Callback"), ("Callback", "func()")]).unwrap(),
        "package p\n\ntype T interface{ Close() }\n"
    );
}

/// `unicode.IsLower` is category Ll: a modifier letter is an ordinary name.
#[test]
fn a_wildcard_is_a_lower_case_letter() {
    let f = |p, r| rewrite("package p\n\nvar v = f(1)\n", &[(p, r)]).unwrap();
    assert_eq!(f("f(ʰ)", "g(ʰ)"), "package p\n\nvar v = f(1)\n");
    assert_eq!(f("f(é)", "g(é)"), "package p\n\nvar v = g(1)\n");
}

#[test]
fn rules_that_do_not_parse() {
    let err = |p: &str, r: &str| Rule::parse(p, r).unwrap_err();
    assert_eq!(err("a[", "b"), "parsing pattern \"a[\" at 1:3: expected operand, found 'EOF'\n");
    assert_eq!(err("a", ""), "parsing replacement \"\" at 1:1: expected operand, found 'EOF'\n");
    assert_eq!(err("a:b", "b"), "parsing pattern \"a:b\" at 1:2: expected 'EOF', found ':'\n");
}

/// golangci-lint does not accept a file without a package clause here.
#[test]
fn a_fragment_is_an_error() {
    assert!(guff::format::source_rewritten(b"x := 1\n", &[], false).is_err());
}
