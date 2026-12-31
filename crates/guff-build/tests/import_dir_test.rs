//! Integration tests for [`guff_build::Context::import_dir`].

use std::path::PathBuf;

use guff_build::{BuildError, Context};

fn testdata(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata")
        .join(path)
}

fn ctx(goos: &str) -> Context {
    Context {
        goos: goos.to_string(),
        goarch: "amd64".to_string(),
        ..Context::default()
    }
}

#[test]
fn import_dir_classifies_files_on_linux() {
    let dir = testdata("simple");
    let pkg = ctx("linux").import_dir(&dir).unwrap();
    assert_eq!(pkg.name, "foo");
    assert_eq!(pkg.go_files, vec!["bar_linux.go", "foo.go"]);
    assert_eq!(pkg.test_go_files, vec!["foo_test.go"]);
    assert!(pkg.ignored_go_files.is_empty());
}

#[test]
fn import_dir_with_skips_tests_without_opening() {
    let dir = testdata("simple");
    let pkg = ctx("linux").import_dir_with(&dir, false).unwrap();
    assert_eq!(pkg.go_files, vec!["bar_linux.go", "foo.go"]);
    assert!(pkg.test_go_files.is_empty());
    assert!(pkg.test_imports.is_empty());
}

/// `scan_dir` reads the same files; it only leaves out who owns them.
#[test]
fn scan_dir_is_import_dir_without_the_owner() {
    for dir in ["simple", "module/pkg/sub"] {
        for include_tests in [true, false] {
            let mut want = ctx("linux").import_dir_with(testdata(dir), include_tests).unwrap();
            assert_ne!((want.import_path.as_str(), want.root.as_str()), (".", ""), "{dir}");
            want.import_path = ".".into();
            want.root = String::new();
            want.goroot = false;
            assert_eq!(ctx("linux").scan_dir(testdata(dir), include_tests).unwrap(), want, "{dir}");
        }
    }
}

#[test]
fn import_dir_ignores_linux_file_on_darwin() {
    let dir = testdata("simple");
    let pkg = ctx("darwin").import_dir(&dir).unwrap();
    assert_eq!(pkg.go_files, vec!["foo.go"]);
    assert_eq!(pkg.ignored_go_files, vec!["bar_linux.go"]);
}

#[test]
fn import_dir_no_go_when_only_tagged_out_files() {
    let base = std::env::temp_dir().join(format!("guff_build_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(
        base.join("bar_linux.go"),
        include_str!("testdata/simple/bar_linux.go"),
    )
    .unwrap();

    let err = ctx("darwin").import_dir(&base).unwrap_err();
    let _ = std::fs::remove_dir_all(&base);
    assert!(matches!(err, BuildError::NoGo(_)));
}

#[test]
fn import_dir_reads_past_large_leading_block_comment() {
    // math/big/natdiv.go places `package` past 24 KiB; shrinking the header
    // read below that silently dropped production files and broke verify.
    let base = std::env::temp_dir().join(format!("guff_build_hdr_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let mut src = String::from("/*\n");
    src.push_str(&"x".repeat(30_000));
    src.push_str("\n*/\npackage hdrtest\n");
    std::fs::write(base.join("bigcomment.go"), src).unwrap();

    let pkg = ctx("darwin").import_dir_with(&base, false).unwrap();
    let _ = std::fs::remove_dir_all(&base);
    assert_eq!(pkg.name, "hdrtest");
    assert_eq!(pkg.go_files, vec!["bigcomment.go"]);
}

/// `badGoFile`: a file whose imports do not parse is listed all the same, one
/// without a package clause cannot be.
#[test]
fn import_dir_names_the_files_it_could_not_read() {
    let dir = std::env::temp_dir().join(format!("guff-build-invalid-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("a.go", "pakage p\n");
    match ctx("linux").import_dir(&dir) {
        Err(BuildError::InvalidGoFiles(_, files)) => assert_eq!(files, ["a.go"]),
        other => panic!("{other:?}"),
    }
    write("b.go", "package p\n\nimport (\n");
    write("c.go", "package p\n");
    write("c_test.go", "package p\n\nimport \"C\"\n");
    let pkg = ctx("linux").import_dir(&dir).unwrap();
    assert_eq!(pkg.invalid_go_files, ["a.go", "b.go", "c_test.go"]);
    assert_eq!(pkg.go_files, ["b.go", "c.go"]);
    // A constraint does not hide what is wrong with the header.
    write("d.go", "//go:build ignore\n\nfunc\n");
    write("e.go", "\x0c//go:build ignore\n\npackage p\n");
    write("f.go", "//go:build ignore\n\npackage p\n");
    let pkg = ctx("linux").import_dir(&dir).unwrap();
    assert_eq!(pkg.invalid_go_files, ["a.go", "b.go", "c_test.go", "d.go", "e.go"]);
    assert_eq!(pkg.ignored_go_files, ["d.go", "e.go", "f.go"]);
}

/// The header is read 64 KiB at first, which a cgo preamble can exceed.
#[test]
fn import_dir_reads_a_header_of_any_length() {
    let dir = std::env::temp_dir().join(format!("guff-build-long-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let long = "// int x;\n".repeat(8000);
    let write = |name: &str, text: String| std::fs::write(dir.join(name), text).unwrap();
    write("a.go", format!("{long}\npackage p\n\nimport \"os\"\n"));
    write("b.go", format!("package p\n\n/*\n{long}*/\nimport \"io\"\n"));
    write("c.go", format!("package p\n\n{long}import \"fmt\"\n"));
    // Cut after `imp`.
    let fill = "// int x;\n".repeat((65536 - 14) / 10);
    let pad = " ".repeat(65536 - 3 - 11 - fill.len());
    write("d.go", format!("package p\n\n{fill}{pad}import \"sort\"\n"));
    write("e.go", format!("{long}\n//go:build ignore\n\npackage main\n"));
    let pkg = ctx("linux").import_dir(&dir).unwrap();
    assert_eq!(pkg.go_files, ["a.go", "b.go", "c.go", "d.go"]);
    assert_eq!(pkg.ignored_go_files, ["e.go"]);
    assert_eq!(pkg.imports, ["os", "io", "fmt", "sort"]);
    assert!(pkg.invalid_go_files.is_empty());
}

#[test]
fn import_dir_skips_directories_and_takes_one_test_suffix_off() {
    let dir = std::env::temp_dir().join(format!("guff-build-names-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("x.go")).unwrap();
    std::fs::write(dir.join("a.go"), "package a\n").unwrap();
    assert_eq!(ctx("linux").import_dir(&dir).unwrap().go_files, ["a.go"]);
    std::fs::write(dir.join("a_test.go"), "package a_test_test\n").unwrap();
    match ctx("linux").import_dir(&dir) {
        Err(BuildError::MultiplePackages(e)) => assert_eq!(e.packages, ["a", "a_test"]),
        other => panic!("{other:?}"),
    }
}
