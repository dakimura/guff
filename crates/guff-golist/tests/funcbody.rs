//! `missing function body`: the compile error `go list -export` gives a root
//! that declares a function without a body (`src/funcbody.rs`).

use std::fs;
use std::path::{Path, PathBuf};

use guff_golist::{list_packages, ListConfig};

fn module(files: &[(&str, &str)]) -> PathBuf {
    let tmp = std::env::temp_dir().join(format!(
        "guff-funcbody-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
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
    let cfg = ListConfig {
        dir: dir.to_path_buf(),
        tests: true,
        upstream_export_data: export,
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &["./...".to_string()]).expect("list");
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
    ] {
        let dir = module(&[("a/a.go", src)]);
        assert_eq!(errors(&dir, true), vec![], "{src}");
    }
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
