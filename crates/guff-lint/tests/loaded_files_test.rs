//! `guff run` lints and formats the files of the packages `go list` loads for
//! the arguments, and no others.
//!
//! Every expectation is what golangci-lint 2.16.0 does with the same tree and
//! arguments. The golden case `formatters-loaded-files` has the shapes of a
//! plain `./...`; here are the arguments, the failing trees and `--fix`.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const GO_MOD: &str = "module example.com/m\n\ngo 1.24\n";
/// Not formatted, and a misspelling on another line.
const BAD: &str = "package p\n\n// X is what we recieve.\nvar X  = 1\n";
const BROKEN: &str = "package p\n\nfunc {\n";

struct Module(tempfile::TempDir);

impl Module {
    fn new(files: &[(&str, &str)]) -> Self {
        let m = Self(tempfile::tempdir().unwrap());
        m.write(
            ".golangci.yml",
            "version: \"2\"\nlinters: {default: none, enable: [misspell]}\nformatters: {enable: [gofmt]}\nissues: {max-same-issues: 0}\n",
        );
        for (path, text) in files {
            m.write(path, text);
        }
        m
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.path().join(path)).unwrap()
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_guff"))
            .args([&["run", "--show-stats=false"], args].concat())
            .current_dir(self.0.path())
            .env("PWD", self.0.path())
            .env("GUFF_CACHE", self.0.path().join(".cache"))
            .output()
            .unwrap()
    }

    /// The exit code and the files with a finding of `gofmt` (each has one of
    /// `misspell` too, or the two disagree about what was loaded).
    #[track_caller]
    fn check(&self, args: &[&str], code: i32, files: &str) {
        for pass in ["cold", "warm"] {
            let out = self.run(args);
            let stdout = String::from_utf8_lossy(&out.stdout).replace('\\', "/");
            let of = |linter: &str| {
                let mut files: Vec<&str> = stdout
                    .lines()
                    .filter(|l| l.ends_with(&format!("({linter})")))
                    .filter_map(|l| l.split(".go:").next())
                    .collect();
                files.sort_unstable();
                files.join(" ")
            };
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(of("gofmt"), files, "gofmt, {args:?} {pass}\n{stdout}\n{stderr}");
            assert_eq!(of("misspell"), files, "misspell, {args:?} {pass}\n{stdout}\n{stderr}");
            assert_eq!(out.status.code(), Some(code), "{args:?} {pass}\n{stdout}\n{stderr}");
        }
    }
}

fn tree() -> Module {
    Module::new(&[
        ("go.mod", GO_MOD),
        ("a.go", BAD),
        ("ok/a.go", BAD),
        ("ok/tagged.go", &format!("//go:build never\n\n{}", BAD.replace('X', "T"))),
        ("ok/in/a.go", BAD),
        ("oz/a.go", BAD),
        ("_u/a.go", BAD),
        ("testdata/a.go", BAD),
        ("node_modules/n/a.go", BAD),
        ("nested/go.mod", "module example.com/nested\n\ngo 1.24\n"),
        ("nested/a.go", BAD),
    ])
}

#[test]
fn arguments_name_packages_not_directory_trees() {
    let m = tree();
    m.check(&[], 1, "a node_modules/n/a ok/a ok/in/a oz/a");
    m.check(&["."], 1, "a");
    m.check(&["./ok"], 1, "ok/a");
    m.check(&["./ok/..."], 1, "ok/a ok/in/a");
    // `...` is a wildcard anywhere, also inside a name.
    m.check(&["./o..."], 1, "ok/a ok/in/a oz/a");
    m.check(&["./ok/../oz"], 1, "oz/a");
    // Named, such a directory is a package; as the start of a walk it is not.
    m.check(&["./_u"], 1, "_u/a");
    m.check(&["./_u/..."], 5, "");
    m.check(&["./testdata/..."], 5, "");
    // A named file is loaded whatever its build constraints say.
    m.check(&["./ok/tagged.go"], 1, "ok/tagged");
    // Not in the main module, `go list` says (`typechecking error`).
    m.check(&["./nested"], 7, "");
    m.check(&["./nested/..."], 7, "");
}

/// The cached listing of a pattern goes with the directories it can match.
#[test]
fn a_new_package_is_seen_by_a_partial_pattern() {
    let m = tree();
    m.check(&["./o..."], 1, "ok/a ok/in/a oz/a");
    m.write("other/a.go", BAD);
    m.check(&["./o..."], 1, "ok/a ok/in/a other/a oz/a");
}

/// So does one with its `ignore`, in whichever module of a workspace.
#[test]
fn a_new_ignore_directive_is_seen() {
    let m = Module::new(&[
        ("go.work", "go 1.25\n\nuse (\n\t./x\n\t./y\n)\n"),
        ("x/go.mod", "module example.com/x\n\ngo 1.25\n\nignore sub\n"),
        ("x/sub/a.go", BAD),
        ("x/keep/a.go", BAD),
        ("y/go.mod", "module example.com/y\n\ngo 1.25\n"),
        ("y/in/a.go", BAD),
        ("y/gen/a.go", BAD),
    ]);
    m.check(&["./x/...", "./y/..."], 1, "x/keep/a y/gen/a y/in/a");
    m.write("y/go.mod", "module example.com/y\n\ngo 1.25\n\nignore gen\n");
    m.check(&["./x/...", "./y/..."], 1, "x/keep/a y/in/a");
    m.check(&["./x/sub/../keep/..."], 1, "x/keep/a");
    m.write("x/keep/new/a.go", BAD);
    m.check(&["./x/sub/../keep/..."], 1, "x/keep/a x/keep/new/a");
}

#[test]
fn without_a_module_nothing_is_formatted() {
    let m = Module::new(&[("a.go", BAD), ("b/a.go", BAD)]);
    m.check(&[], 7, "");
    m.check(&["./a.go"], 1, "a");
}

#[test]
fn fix_leaves_files_outside_the_packages_alone() {
    let m = tree();
    let out = m.run(&["--fix"]);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    for file in ["_u/a.go", "testdata/a.go", "nested/a.go"] {
        assert_eq!(m.read(file), BAD, "{file}");
    }
    for file in ["a.go", "ok/a.go", "node_modules/n/a.go"] {
        assert_eq!(m.read(file), "package p\n\n// X is what we receive.\nvar X = 1\n", "{file}");
    }
}

/// A file no formatter can parse ended the run with exit 3, wherever it was.
#[test]
fn a_syntax_error_does_not_end_the_run() {
    let m = Module::new(&[("go.mod", GO_MOD), ("a.go", BAD), ("_u/a.go", BROKEN)]);
    m.check(&[], 1, "a");
    // In a package it is `typecheck`'s, and then the only finding.
    m.write("b/b.go", BROKEN);
    m.check(&[], 1, "");
    let out = m.run(&[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("expected 'IDENT', found '{'"), "{stdout}");
}

/// A directory with two package names vanished from the run.
#[test]
fn two_packages_in_a_directory_are_reported() {
    let m = Module::new(&[("go.mod", GO_MOD), ("a.go", BAD), ("b/b.go", BAD), ("b/c.go", "package c\n")]);
    m.check(&[], 1, "");
    let out = m.run(&[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("found packages p (b.go) and c (c.go) in"), "{stdout}");
    m.write("b/c.go", "package p\n");
    m.check(&[], 1, "a b/b");
    m.write("b/c.go", "package c\n");
    m.check(&[], 1, "");
}

/// pnpm and yarn link a workspace's packages into each other's `node_modules`.
#[cfg(unix)]
#[test]
fn linked_node_modules_are_not_followed() {
    let m = Module::new(&[("go.mod", GO_MOD), ("a.go", BAD)]);
    let names = ["p", "q", "r", "s"];
    for from in names {
        let dir = m.0.path().join("packages").join(from).join("node_modules");
        fs::create_dir_all(&dir).unwrap();
        for to in names {
            std::os::unix::fs::symlink(format!("../../{to}"), dir.join(to)).unwrap();
        }
    }
    m.check(&[], 1, "a");
    // The same through `go list`, which has its own cache key.
    m.write("b/b.go", BAD);
    m.write("b/c.go", "package c\n");
    m.check(&[], 1, "");
}

#[cfg(unix)]
#[test]
fn a_symlinked_file_is_part_of_its_package() {
    let m = Module::new(&[("go.mod", GO_MOD), ("a.txt", BAD)]);
    std::os::unix::fs::symlink("a.txt", m.0.path().join("a.go")).unwrap();
    assert!(Path::new(&m.0.path().join("a.go")).exists());
    m.check(&[], 1, "a");
}
