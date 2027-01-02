//! After an edit, a warm run over a cgo package must report what a cold one
//! does.
//!
//! `CompiledGoFiles` of a cgo package comes from a second `go list -compiled`
//! whose answer is cached. The entry used to be valid for as long as the files
//! it names exist, and cgo's output for the old source stays in GOCACHE after
//! an edit — so from the second run on guff analyzed the code the package had
//! when it was first linted: new findings missing, fixed ones still reported.
//!
//! The expected value is always a run with an empty cache. The counts are
//! asserted as well, so that two runs agreeing on nothing cannot pass.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const A: &str = r#"package a

// #include "a.h"
import "C"

import "errors"

func F() error { return errors.New("x") }

func G() int {
	F()
	return int(C.val())
}

func X() {}
"#;

/// One finding.
const OTHER: &str = r#"package a

import "errors"

func other() error { return errors.New("x") }

func Use() { other() }
"#;

struct Module {
    tmp: TempDir,
    native_list: &'static str,
}

impl Module {
    fn new(native_list: &'static str) -> Self {
        let m = Self {
            tmp: TempDir::new().unwrap(),
            native_list,
        };
        m.write("m/go.mod", "module example.com/cgoedit\n\ngo 1.22\n");
        m.write("m/a/a.go", A);
        m.write("m/a/a.h", "static int val(void) { return 1; }\n");
        // A cgo package that never fails: its answer must not carry a failed
        // one into the cache.
        m.write(
            "m/c/c.go",
            "package c\n\n// static int one(void) { return 1; }\nimport \"C\"\n\nfunc One() int { return int(C.one()) }\n",
        );
        m.write(
            "m/u/u.go",
            "package u\n\nimport \"example.com/cgoedit/a\"\n\nfunc U() { a.X() }\n",
        );
        m
    }

    fn write(&self, name: &str, body: &str) {
        let p = self.tmp.path().join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn run(&self, cache: &Path) -> (Vec<String>, bool) {
        let out = Command::new(env!("CARGO_BIN_EXE_guff"))
            .current_dir(self.tmp.path().join("m"))
            .env("GUFF_CACHE", cache)
            .env("GUFF_NATIVE_LIST", self.native_list)
            .env("GUFF_DEBUG_CACHE", "1")
            .args(["run", "--no-config", "--default", "none", "-E", "errcheck"])
            .args(["--issues-exit-code", "0", "./..."])
            .output()
            .expect("run guff");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{:?}\n{stderr}", out.status.code());
        let mut issues: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.contains(".go:"))
            .map(str::to_string)
            .collect();
        issues.sort();
        (issues, stderr.contains("compiled-files cache hit"))
    }

    /// Run with the cache every earlier step filled, and with an empty one.
    fn same(&self, step: &str) -> Vec<String> {
        let (warm, _) = self.run(&self.tmp.path().join("cache"));
        let empty = TempDir::new().unwrap();
        let (cold, _) = self.run(empty.path());
        assert_eq!(warm, cold, "{} list, {step}", self.native_list);
        cold
    }

    fn check(&self, step: &str, want: usize) {
        let got = self.same(step);
        assert_eq!(got.len(), want, "{} list, {step}: {got:?}", self.native_list);
    }
}

fn cgo_available() -> bool {
    Command::new("go")
        .args(["env", "CGO_ENABLED"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "1")
}

fn edits(native_list: &'static str) {
    if !cgo_available() {
        eprintln!("skipping: cgo is not available");
        return;
    }
    let m = Module::new(native_list);
    m.check("first run", 1);
    let (_, hit) = m.run(&m.tmp.path().join("cache"));
    assert!(hit, "an unedited package must not ask `go list` again");

    m.write("m/a/a.go", &A.replace("func X() {}", "func X() { F() }"));
    m.check("body edited", 2);
    m.write("m/a/a.go", &A.replace("\tF()\n", ""));
    m.check("finding fixed", 0);
    m.write("m/a/a.go", &A.replace("func X() {}", "func X() error { return F() }"));
    m.check("signature edited, finding in the importer", 2);
    m.write("m/a/other.go", OTHER);
    m.check("file added", 3);
    m.write("m/a/a_test.go", "package a\n\nfunc init() { F() }\n");
    m.check("in-package test added", 4);
    fs::remove_file(m.tmp.path().join("m/a/other.go")).unwrap();
    m.check("file removed", 3);

    // cgo fails, then the header is repaired: the failure must not stick.
    m.write("m/a/a.h", "static int gone(void) { return 1; }\n");
    let failed = m.same("cgo fails");
    // On the first of `GoFiles` then `CgoFiles`: the test file.
    assert!(failed.iter().any(|l| l == "a/a_test.go:1: : # example.com/cgoedit/a"), "{failed:?}");
    assert!(failed.iter().any(|l| l.contains("could not determine what C.val refers to (typecheck)")), "{failed:?}");
    assert_eq!(failed.len(), 2, "{failed:?}");
    m.write("m/a/a.h", "static int val(void) { return 2; }\n");
    m.check("header repaired", 3);
}

#[test]
#[ignore = "requires go (and a C toolchain) on PATH; run with cargo test -p guff-lint -- --ignored"]
fn warm_cgo_package_follows_edits() {
    edits("on");
}

#[test]
#[ignore = "requires go (and a C toolchain) on PATH; run with cargo test -p guff-lint -- --ignored"]
fn warm_cgo_package_follows_edits_with_go_list() {
    edits("off");
}
