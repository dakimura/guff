//! `missing function body`: the compile error `go list -export` gives a
//! package that declares a function without a body (`src/funcbody.rs`).

use std::fs;
use std::path::{Path, PathBuf};

use guff_golist::{list_packages, ListConfig};

/// Parallel tests share a process id, and the clock ticks in microseconds on
/// macOS: two modules made in the same tick were one directory, and a test
/// listed the other's files. The counter keeps every name apart.
fn unique_suffix() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

fn module(files: &[(&str, &str)]) -> PathBuf {
    let tmp = std::env::temp_dir().join(format!(
        "guff-funcbody-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    fs::create_dir_all(&tmp).unwrap();
    fs::write(tmp.join("go.mod"), "module example.com/m\n\ngo 1.22\n").unwrap();
    for (name, body) in files {
        let p = tmp.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
    tmp
}

/// `(package id, error text)` for every package with an error.
fn errors(dir: &Path, export: bool) -> Vec<(String, String)> {
    errors_of(dir, export, "./...")
}

fn errors_of(dir: &Path, export: bool, pattern: &str) -> Vec<(String, String)> {
    let cfg = ListConfig {
        dir: dir.to_path_buf(),
        tests: true,
        upstream_export_data: export,
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &[pattern.to_string()]).expect("list");
    let mut out: Vec<(String, String)> = resp
        .packages
        .iter()
        .flat_map(|p| p.errors.iter().map(|e| (p.id.clone(), e.msg.clone())))
        .collect();
    out.sort();
    out
}

#[test]
fn every_variant_that_compiles_the_file_fails() {
    let dir = module(&[
        ("a/a.go", "package a\n\nfunc f()\n"),
        ("a/a_test.go", "package a\n\nfunc g()\n"),
        ("b/b.go", "package b\n\nfunc h() {}\n"),
    ]);
    assert_eq!(
        errors(&dir, true),
        vec![
            (
                "example.com/m/a".to_string(),
                "# example.com/m/a\na/a.go:3:6: missing function body".to_string()
            ),
            (
                "example.com/m/a [example.com/m/a.test]".to_string(),
                "# example.com/m/a [example.com/m/a.test]\na/a.go:3:6: missing function body\na/a_test.go:3:6: missing function body".to_string()
            ),
        ]
    );
    // A syntax load asks go/packages for no export data: nothing is compiled.
    assert_eq!(errors(&dir, false), vec![]);
}

#[test]
fn a_non_go_file_exempts_all_but_the_external_test() {
    let dir = module(&[
        ("a/a.go", "package a\n\nfunc f()\n"),
        ("a/a.s", "\n"),
        ("a/a_x_test.go", "package a_test\n\nfunc g()\n"),
    ]);
    assert_eq!(
        errors(&dir, true),
        vec![(
            "example.com/m/a_test [example.com/m/a.test]".to_string(),
            "# example.com/m/a_test [example.com/m/a.test]\na/a_x_test.go:3:6: missing function body"
                .to_string()
        )]
    );
}

#[test]
fn a_file_for_another_arch_does_not_count() {
    let other = if cfg!(target_arch = "aarch64") { "amd64" } else { "arm64" };
    let dir = module(&[
        ("a.go", "package m\n\nfunc f()\n"),
        (&format!("a_{other}.s"), "\n"),
    ]);
    assert_eq!(
        errors(&dir, true),
        vec![(
            "example.com/m".to_string(),
            "# example.com/m\n./a.go:3:6: missing function body".to_string()
        )]
    );
}

#[test]
fn what_the_compiler_words_otherwise_is_left_alone() {
    for src in [
        // type errors
        "package a\n\nfunc f[T any]()\n",
        "package a\n\nfunc init()\n",
        // linkname errors
        "package a\n\n//go:linkname f runtime.f\nfunc f()\n",
        "package a\n\nimport _ \"unsafe\"\n\n//go:linkname c runtime.c\nconst c = 1\n\nfunc f()\n",
        "package a\n\nimport _ \"unsafe\"\n\nfunc f() //go:linkname f runtime.f\n",
        // moved positions
        "package a\n\n//line x.go:10\nfunc f()\n",
        // `misplaced compiler directive`
        "package a\n\nfunc f()\n\nfunc g() {} //go:noinline\n",
        // one error per line
        "package a\n\nfunc f(); func g()\n",
    ] {
        let dir = module(&[("a/a.go", src)]);
        assert_eq!(errors(&dir, true), vec![], "{src}");
    }
}

#[test]
fn declarations_around_the_function_do_not_hide_it() {
    let dir = module(&[(
        "a/a.go",
        "package a\n\ntype F func(int)\n\nvar (x int)\n\n// go:linkname g runtime.g\nfunc g()\n",
    )]);
    assert_eq!(
        errors(&dir, true),
        vec![(
            "example.com/m/a".to_string(),
            "# example.com/m/a\na/a.go:8:6: missing function body".to_string()
        )]
    );
}

/// `var A t` makes the writer emit `t` (and `t.m`'s error) before `b`: the
/// compiler prints `a.go` first, name order would print `b.go` first.
#[test]
fn a_referenced_name_leaves_a_multi_file_order_alone() {
    let dir = module(&[
        ("a/a.go", "package a\n\nfunc (t) m()\n"),
        ("a/b.go", "package a\n\nfunc b()\n"),
        ("a/c.go", "package a\n\ntype t int\n\nvar A t\n"),
    ]);
    assert_eq!(errors(&dir, true), vec![]);
    // In one file the order is the line order whatever refers to what.
    let dir = module(&[("a/a.go", "package a\n\nfunc z()\n\nfunc a() { z() }\n\nfunc y()\n")]);
    assert_eq!(
        errors(&dir, true),
        vec![(
            "example.com/m/a".to_string(),
            "# example.com/m/a\na/a.go:3:6: missing function body\na/a.go:7:6: missing function body"
                .to_string()
        )]
    );
}

#[test]
fn a_dependent_root_is_not_compiled() {
    let dir = module(&[
        ("a/a.go", "package a\n\nfunc F()\n"),
        ("b/b.go", "package b\n\nimport \"example.com/m/a\"\n\nfunc G() { a.F() }\n\nfunc h()\n"),
    ]);
    let got = errors(&dir, true);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "example.com/m/a");
}

/// `go list -test` builds `b` twice here, and each build fails under its own
/// name.
#[test]
fn a_package_recompiled_for_a_test_fails_under_its_own_name() {
    let dir = module(&[
        ("a/a.go", "package a\n"),
        ("a/a_test.go", "package a\n"),
        ("a/a_x_test.go", "package a_test\n\nimport _ \"example.com/m/b\"\n"),
        ("b/b.go", "package b\n\nimport _ \"example.com/m/a\"\n\nfunc f()\n"),
    ]);
    let error = |id: &str| (id.to_string(), format!("# {id}\nb/b.go:5:6: missing function body"));
    assert_eq!(
        errors(&dir, true),
        vec![error("example.com/m/b"), error("example.com/m/b [example.com/m/a.test]")]
    );
}

/// A dependency of the user's own is compiled as well, without its test files,
/// and what imports it is not.
#[test]
fn a_dependency_fails_where_it_is_not_a_root() {
    let dir = module(&[
        ("a/a.go", "package a\n\nfunc F()\n"),
        ("b/b.go", "package b\n\nimport _ \"example.com/m/a\"\n\nfunc h()\n"),
        ("c/c.go", "package c\n\nimport _ \"example.com/m/b\"\nimport _ \"example.com/m/ok\"\nimport _ \"example.com/m/asm\"\n"),
        ("ok/ok.go", "package ok\n"),
        ("ok/ok_test.go", "package ok\n\nfunc f()\n"),
        ("asm/asm.go", "package asm\n\nfunc F()\n"),
        ("asm/asm.s", ""),
    ]);
    let error = ("example.com/m/a".to_string(), "# example.com/m/a\na/a.go:3:6: missing function body".to_string());
    assert_eq!(errors_of(&dir, true, "./c"), vec![error]);
    assert_eq!(errors_of(&dir, false, "./c"), vec![]);
}
