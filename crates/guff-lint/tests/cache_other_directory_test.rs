//! A text that names a file relative to the working directory must be right in
//! the directory of *this* run, not in that of the run that filled the cache.
//!
//! The compiler's report on a dependency that is not linted is cached with the
//! paths `go list` would print (`dep/dep.go`, `./dep.go`, `../dep/dep.go`), and
//! was given back as it was to a run in any other directory. goconst and
//! gochecksumtype put a shortened path in their message before that was cached.
//!
//! The expected value is a run with an empty cache, whose text is asserted too:
//! golangci-lint 2.16.0 prints the same, cold and warm.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

const A: &str = "package a\n\nimport \"example.com/m/dep\"\n\nfunc A() { dep.D() }\n";
const GOOD: &str = "package dep\n\nfunc D() {}\n";
const TYPE_ERROR: &str = "package dep\n\nfunc D() { var x int = \"s\"; _ = x }\n";
const SYNTAX_ERROR: &str = "package dep\n\nfunc D() {\n\tif {\n\t}\n}\n";
const LEXICAL_ERROR: &str = "package dep\n\nfunc D() { _ = 089 }\n";

const SUM_TYPE: &str = "package a

//sumtype:decl
type T interface{ sealed() }

type V1 struct{}

func (V1) sealed() {}

type V2 struct{}

func (V2) sealed() {}

func F(t T) {
	switch t.(type) {
	case V1:
	}
}
";

/// Where guff runs, the pattern for `a` there, and `dep/` as the compiler's
/// report names it.
const DIRS: [(&str, &str, &str); 5] = [
    ("", "./a", "dep/"),
    ("a", ".", "../dep/"),
    ("dep", "../a", "./"),
    ("dep/in", "../../a", "../"),
    ("c", "../a", "../dep/"),
];

struct Module {
    _tmp: TempDir,
    root: PathBuf,
    linter: &'static str,
}

impl Module {
    fn new(linter: &'static str, files: &[(&str, &str)]) -> Self {
        let tmp = TempDir::new().unwrap();
        // macOS: the temporary directory is behind a symlink.
        let root = tmp.path().canonicalize().unwrap().join("m");
        let m = Self { _tmp: tmp, root, linter };
        m.write("go.mod", "module example.com/m\n\ngo 1.22\n");
        m.write("dep/in/in.go", "package in\n");
        m.write("c/c.go", "package c\n");
        for (name, body) in files {
            m.write(name, body);
        }
        m
    }

    fn write(&self, name: &str, body: &str) {
        let p = self.root.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn run(&self, cache: &Path, dir: &str, pattern: &str) -> String {
        let wd = if dir.is_empty() { self.root.clone() } else { self.root.join(dir) };
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_guff"));
        cmd.current_dir(&wd).env("PWD", &wd).env("GUFF_CACHE", cache);
        cmd.args(["run", "--default", "none", "-E", self.linter, "--issues-exit-code", "0"]);
        let config = self.root.join(".golangci.yml");
        if config.exists() {
            cmd.arg("-c").arg(config);
        } else {
            cmd.arg("--no-config");
        }
        let out = cmd.arg(pattern).output().expect("run guff");
        assert!(
            out.status.success(),
            "{dir}: {:?}\n{}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// Runs in every directory, twice around with one cache, and compares each
    /// with a run there that has an empty cache. `want` is given the name of
    /// the directory's `dep/`, and its path to `a` (empty in `a` itself).
    fn check(&self, want: impl Fn(&str, &str) -> String) {
        let shared = TempDir::new().unwrap();
        let cold: Vec<String> = DIRS
            .iter()
            .map(|(dir, pattern, dep)| {
                let empty = TempDir::new().unwrap();
                let out = self.run(empty.path(), dir, pattern);
                let a = pattern.trim_start_matches("./").trim_end_matches('.');
                let want = want(dep, a);
                assert!(out.contains(&want), "{dir}: want {want:?} in\n{out}");
                out
            })
            .collect();
        for round in 1..=2 {
            for ((dir, pattern, _), cold) in DIRS.iter().zip(&cold) {
                let warm = self.run(shared.path(), dir, pattern);
                assert_eq!(&warm, cold, "round {round}, in {dir:?}");
            }
        }
    }
}

fn report_of_dep(dep: &str, body: &str) {
    Module::new("govet", &[("a/a.go", A), ("dep/dep.go", dep)])
        .check(|dir, _| format!("could not import example.com/m/dep (-: # example.com/m/dep\n{dir}{body}"));
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn dependency_with_a_type_error() {
    report_of_dep(TYPE_ERROR, "dep.go:3:24: cannot use \"s\"");
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn dependency_with_a_syntax_error() {
    report_of_dep(SYNTAX_ERROR, "dep.go:4:5: syntax error: missing condition");
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn dependency_with_a_lexical_error() {
    report_of_dep(LEXICAL_ERROR, "dep.go:3:17: invalid digit '8' in octal literal");
}

/// A package between the root and the broken one.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn broken_dependency_of_a_dependency() {
    Module::new(
        "govet",
        &[
            ("a/a.go", "package a\n\nimport \"example.com/m/mid\"\n\nfunc A() { mid.M() }\n"),
            ("mid/mid.go", "package mid\n\nimport \"example.com/m/dep\"\n\nfunc M() { dep.D() }\n"),
            ("dep/dep.go", TYPE_ERROR),
        ],
    )
    .check(|dir, _| format!("(-: # example.com/m/dep\n{dir}dep.go:3:24: cannot use"));
}

/// That a dependency compiles is true in every directory: nothing is checked
/// again, and nothing is reported.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn dependency_that_compiles() {
    Module::new("govet", &[("a/a.go", A), ("dep/dep.go", GOOD)]).check(|_, _| "0 issues.".to_string());
}

/// `PathShortener` cuts only the working directory off: the other file is
/// named in full from a directory that does not hold it.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn goconst_names_the_other_constant() {
    let m = Module::new(
        "goconst",
        &[
            ("a/a.go", "package a\n\nconst XA = \"some long value\"\n"),
            ("a/b.go", "package a\n\nconst XB = \"some long value\"\n"),
            (
                ".golangci.yml",
                "version: \"2\"\nlinters:\n  settings:\n    goconst:\n      find-duplicates: true\n",
            ),
        ],
    );
    let full = m.root.join("a/a.go");
    m.check(|_, a| {
        let other = match a {
            "" => "a.go".to_string(),
            "a" => "a/a.go".to_string(),
            _ => full.display().to_string(),
        };
        format!("This constant is a duplicate of `XA` at {other}:3:7 (goconst)")
    });
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn gochecksumtype_names_the_declaration() {
    let m = Module::new("gochecksumtype", &[("a/a.go", SUM_TYPE)]);
    let full = m.root.join("a/a.go");
    m.check(|_, a| {
        let decl = match a {
            "" => "a.go".to_string(),
            "a" => "a/a.go".to_string(),
            _ => full.display().to_string(),
        };
        format!("for sum type \"T\" (from {decl}:4:6): missing cases for V2 (gochecksumtype)")
    });
}

/// dupl's own `ShortestRelPath` goes up with `..`. No warm run here: upstream
/// caches the text with the path in it, and prints it in the next directory.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn dupl_names_the_other_file_outside_the_directory() {
    let body = |name: &str| {
        let ifs: String = (0..12)
            .map(|i| format!("\tif a > {i} {{\n\t\tprintln(a, b, {i})\n\t\tb += a * {i}\n\t}}\n"))
            .collect();
        format!("package a\n\nfunc {name}(a, b int) int {{\n{ifs}\treturn b\n}}\n")
    };
    let m = Module::new("dupl", &[("a/a.go", &body("A")), ("a/b.go", &body("B"))]);
    for (dir, pattern, other) in [
        ("", "./a", "a/b.go"),
        ("a", ".", "b.go"),
        ("dep", "../a", "../a/b.go"),
        ("dep/in", "../../a", "../../a/b.go"),
    ] {
        let empty = TempDir::new().unwrap();
        let out = m.run(empty.path(), dir, pattern);
        let want = format!("lines are duplicate of `{other}:");
        assert!(out.contains(&want), "{dir}: want {want:?} in\n{out}");
    }
}
