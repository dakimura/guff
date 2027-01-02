//! A package error (`typecheck`) must be reported on every run, not only the
//! one that listed the packages.
//!
//! The package list is cached. The cached graph had no place for an error, so
//! a missing `//go:embed` target, a function without a body or an invalid
//! `//go:debug` was a lone `typecheck` issue once and gone from the second run
//! on; and an error that something other than a `.go` header decides — the
//! embedded files, a function body, an assembly file — was not noticed when it
//! appeared later.
//!
//! The expected value is always a run with an empty cache. What each step
//! reports is asserted as well, so that two runs agreeing on nothing cannot
//! pass.

use std::fs;
use std::process::Command;

use tempfile::TempDir;

/// One errcheck finding.
const B: &str = "package b\n\nimport \"errors\"\n\nfunc F() error { return errors.New(\"x\") }\n\nfunc G() { F() }\n";
const B_IMPORTS_A: &str = "package b\n\nimport (\n\t\"errors\"\n\n\t\"example.com/m/a\"\n)\n\nfunc F() error { return errors.New(\"x\") }\n\nfunc G() { F(); a.A() }\n";
const PLAIN: &str = "package a\n\nfunc A() {}\n";
const EMBED: &str = "package a\n\nimport \"embed\"\n\n//go:embed dist\nvar FS embed.FS\n\nfunc A() {}\n";
const BODYLESS: &str = "package a\n\nfunc A() {}\n\nfunc N()\n";

const NO_MATCH: &str = "pattern dist: no matching files found (typecheck)";
const NO_BODY: &str = "missing function body (typecheck)";
const FINDING: &str = "(errcheck)";

struct Module {
    tmp: TempDir,
    pattern: &'static str,
    /// `GUFF_NATIVE_LIST`. `off` leaves the listing to `go list`, as a request
    /// guff cannot list itself does.
    lister: &'static str,
}

impl Module {
    fn new(files: &[(&str, &str)]) -> Self {
        let m = Self {
            tmp: TempDir::new().unwrap(),
            pattern: "./...",
            lister: "on",
        };
        m.write("go.mod", "module example.com/m\n\ngo 1.22\n");
        m.write("b/b.go", B);
        for (name, body) in files {
            m.write(name, body);
        }
        m
    }

    fn write(&self, name: &str, body: &str) {
        let p = self.tmp.path().join("m").join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn remove(&self, name: &str) {
        fs::remove_file(self.tmp.path().join("m").join(name)).unwrap();
    }

    fn run(&self, cache: &std::path::Path, linter: &str) -> (Vec<String>, bool) {
        let out = Command::new(env!("CARGO_BIN_EXE_guff"))
            .current_dir(self.tmp.path().join("m"))
            .env("GUFF_CACHE", cache)
            .env("GUFF_NATIVE_LIST", self.lister)
            .env("GUFF_DEBUG_CACHE", "2")
            .args(["run", "--no-config", "--default", "none", "-E", linter])
            .args(["--issues-exit-code", "0", self.pattern])
            .output()
            .expect("run guff");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{:?}\n{stderr}", out.status.code());
        let mut issues: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.ends_with(')'))
            .map(str::to_string)
            .collect();
        issues.sort();
        let hit = stderr.contains("native list cache hit")
            || stderr.lines().any(|l| l.contains("golist cache probe") && l.contains("(hit"));
        (issues, hit)
    }

    /// Two runs with the cache every earlier step filled and one with an
    /// empty cache report the same single issue, which ends in `want`.
    fn check(&self, step: &str, want: &str) {
        let cache = self.tmp.path().join("cache");
        let empty = TempDir::new().unwrap();
        let (cold, _) = self.run(empty.path(), "errcheck");
        assert!(cold.len() == 1 && cold[0].ends_with(want), "{step}: {cold:?}");
        for run in ["first", "second"] {
            let (warm, _) = self.run(&cache, "errcheck");
            assert_eq!(warm, cold, "{step}, {run} warm run");
        }
    }

    fn assert_hit(&self, step: &str) {
        let (_, hit) = self.run(&self.tmp.path().join("cache"), "errcheck");
        assert!(hit, "{step}: the package list must come from the cache");
    }
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn embed_targets_come_and_go() {
    let m = Module::new(&[("a/a.go", EMBED)]);
    m.check("no target", NO_MATCH);
    m.write("a/dist/x", "1");
    m.check("target created", FINDING);
    m.assert_hit("target created");
    m.write("a/dist/y", "1");
    m.assert_hit("another target");
    m.remove("a/dist/y");
    m.remove("a/dist/x");
    m.check(
        "directory emptied",
        "pattern dist: cannot embed directory dist: contains no embeddable files (typecheck)",
    );
    m.write("a/dist/x", "1");
    m.check("target back", FINDING);
    m.write("a/dist/go.mod", "module x\n");
    m.check(
        "target in a module of its own",
        "pattern dist: cannot embed directory dist: in different module (typecheck)",
    );
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn embed_targets_of_tests_and_dependencies() {
    for test_package in ["package a\n", "package a_test\n"] {
        let test = EMBED.replace("package a\n", test_package).replace("func A() {}\n", "");
        let m = Module::new(&[("a/a.go", PLAIN), ("a/a_test.go", &test), ("a/dist", "1")]);
        m.check("target of the test", FINDING);
        m.assert_hit("target of the test");
        m.remove("a/dist");
        m.check("target of the test gone", NO_MATCH);
    }

    let mut m = Module::new(&[("a/a.go", EMBED), ("a/dist", "1"), ("b/b.go", B_IMPORTS_A)]);
    m.pattern = "./b";
    m.check("dependency's target", FINDING);
    m.assert_hit("dependency's target");
    m.remove("a/dist");
    m.check(
        "dependency's target gone",
        "could not import example.com/m/a (a/a.go:5:12: pattern dist: no matching files found) (typecheck)",
    );

    // A file the build leaves out embeds nothing, whatever its pattern says.
    let ignored = format!("//go:build ignore\n\n{EMBED}");
    let m = Module::new(&[("a/a.go", PLAIN), ("a/i.go", &ignored)]);
    m.check("excluded file", FINDING);
    m.assert_hit("excluded file");
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn functions_without_a_body() {
    std::thread::scope(|s| {
        for lister in ["on", "off"] {
            s.spawn(move || functions_without_a_body_with(lister, false));
            s.spawn(move || functions_without_a_body_with(lister, true));
        }
    });
}

/// `dependency`: the package is not linted, and one that imports it is.
fn functions_without_a_body_with(lister: &'static str, dependency: bool) {
    let mut m = Module::new(&[("a/a.go", BODYLESS)]);
    m.lister = lister;
    let no_body = if dependency {
        m.write("b/b.go", B_IMPORTS_A);
        m.pattern = "./b";
        // The last line of `could not import example.com/m/a (…`.
        "a/a.go:5:6: missing function body) (typecheck)"
    } else {
        NO_BODY
    };
    m.check("no body", no_body);
    m.write("a/a.go", PLAIN);
    m.check("function removed", FINDING);
    m.assert_hit("function removed");
    // Only the body of a declaration changes from here on.
    m.write("a/a.go", &BODYLESS.replace("func N()", "func N() {}"));
    m.check("body present", FINDING);
    m.write("a/a.go", BODYLESS);
    m.check("body removed", no_body);
    m.write("a/a.s", "\n");
    m.check("assembly added", FINDING);
    m.assert_hit("assembly added");
    m.remove("a/a.s");
    m.check("assembly removed", no_body);

    let link = "package a\n\nimport _ \"unsafe\"\n";
    m.write("a/l.go", &format!("{link}\n//go:linkname N runtime.GC\n"));
    m.check("linkname in another file", FINDING);
    m.assert_hit("linkname in another file");
    m.write("a/l.go", link);
    m.check("linkname removed", no_body);

    // The compiler stops at the syntax error, whatever the assembly file says.
    if dependency {
        m.write("a/l.go", "package a\n\nvar x = = 1\n");
        let syntax_error = "a/l.go:3:9: syntax error: unexpected =, expected expression) (typecheck)";
        m.check("syntax error", syntax_error);
        m.write("a/a.s", "\n");
        m.check("syntax error and assembly", syntax_error);
    }
}

/// Only a load with export data compiles the packages: a list made for a
/// syntax-only linter knows nothing of a missing body.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn a_syntax_only_list_does_not_answer_for_a_typed_run() {
    let m = Module::new(&[("a/a.go", BODYLESS)]);
    let cache = m.tmp.path().join("cache");
    let (issues, _) = m.run(&cache, "misspell");
    assert!(issues.is_empty(), "{issues:?}");
    let (_, hit) = m.run(&cache, "misspell");
    assert!(hit, "the syntax-only list must be in the cache");
    m.check("typed run", NO_BODY);
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn invalid_godebug() {
    let bad = format!("//go:debug nosuch=1\n{PLAIN}");
    let want = "invalid //go:debug: unknown //go:debug setting \"nosuch\" (typecheck)";
    for lister in ["on", "off"] {
        let mut m = Module::new(&[("a/a.go", &bad)]);
        m.lister = lister;
        m.check("bad setting", want);
        m.write("a/a.go", PLAIN);
        m.check("setting removed", FINDING);
        m.assert_hit("setting removed");
        m.write("a/a.go", &bad);
        m.check("setting back", want);
    }
}

/// What is on disk is not always what is built, and the runtime has the bodies
/// some standard packages leave out. Both are for `go list` to list.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn errors_no_build_would_have() {
    let run = |dir: &std::path::Path, go_flags: &str, pattern: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_guff"))
            .current_dir(dir)
            .env("GUFF_NATIVE_LIST", "off")
            .env("GOFLAGS", go_flags)
            .args(["run", "--no-config", "--no-cache", "--default", "none", "-E", "errcheck"])
            .args(["--issues-exit-code", "0", pattern])
            .output()
            .expect("run guff");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    let m = Module::new(&[("a/a.go", &format!("//go:debug nosuch=1\n{BODYLESS}")), ("good.txt", PLAIN)]);
    let root = m.tmp.path().join("m");
    assert!(run(&root, "", "./...").contains("nosuch"), "without the overlay it is an error");
    let replace = std::collections::HashMap::from([(root.join("a/a.go"), root.join("good.txt"))]);
    m.write("overlay.json", &serde_json::json!({ "Replace": replace }).to_string());
    let out = run(&root, &format!("-overlay={}", root.join("overlay.json").display()), "./...");
    assert!(out.contains(FINDING) && !out.contains("(typecheck)"), "{out}");

    let goroot = Command::new("go").args(["env", "GOROOT"]).output().expect("go env");
    let src = std::path::PathBuf::from(String::from_utf8_lossy(&goroot.stdout).trim()).join("src");
    let out = run(&src, "", "./time");
    assert!(out.contains(FINDING) && !out.contains("(typecheck)"), "{out}");
}
