//! `output.sort-order` — golangci's `SortResults`, the last processor.
//!
//! The golden tier keys findings as a multiset, so it cannot see the order
//! they are printed in; this test does. Every expectation is what
//! golangci-lint 2.15.0 printed for the same tree (`print-issued-lines: false`).
//!
//! The tree is built so that no two findings tie under any order tested here:
//! upstream sorts with `slices.SortFunc`, which is unstable, so a tie would be
//! printed in whatever order the linters happened to produce it.
//!
//! The order guff produced before `SortResults` was ported is the linter order
//! with each linter's findings in package-graph order — `z` (imported by `a`)
//! ahead of `a`, and within a file in the order the checks ran.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn write(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

const A_GO: &str = "package a

import (
\t\"os\"

\t\"example.com/s/z\"
)

func F() {
\tvar x int
\tx = 1
\t_ = x
\tos.Remove(\"x\")
\tz.Z()
\tvar p *int
\t_ = *p
\tif p == nil {
\t}
}
";

const Z_GO: &str = "package z

import \"os\"

func Z() {
\tos.Chdir(\"y\")
\tvar y int
\ty = 2
\t_ = y
}
";

const B_GO: &str = "package z

import \"os\"

func B() { os.Remove(\"b\") }
";

/// errcheck is `error`, staticcheck's SA checks `info` (not a classic name,
/// so it sorts below all of them) and everything else `medium`.
const CONFIG: &str = "version: \"2\"
linters:
  default: none
  enable: [errcheck, staticcheck]
issues:
  max-same-issues: 0
  max-issues-per-linter: 0
severity:
  default: medium
  rules:
    - linters: [errcheck]
      severity: error
    - linters: [staticcheck]
      text: \"SA\"
      severity: info
";

fn module(name: &str, sort_order: Option<&str>) -> PathBuf {
    let root = std::env::temp_dir().join(format!("guff-sort-order-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    write(&root, "go.mod", "module example.com/s\n\ngo 1.24\n");
    let output = sort_order.map_or(String::new(), |o| format!("output:\n  sort-order: {o}\n"));
    write(&root, ".golangci.yml", &format!("{CONFIG}{output}"));
    write(&root, "a/a.go", A_GO);
    write(&root, "z/z.go", Z_GO);
    write(&root, "z/b.go", B_GO);
    root
}

/// `file:line:col (linter)` of each printed diagnostic, in printed order.
fn printed(name: &str, sort_order: Option<&str>) -> Vec<String> {
    let root = module(name, sort_order);
    let out = Command::new(env!("CARGO_BIN_EXE_guff"))
        .args(["run", "--no-cache", "--issues-exit-code", "0", "./..."])
        .env("GUFF_CACHE", root.join(".cache"))
        .current_dir(&root)
        .output()
        .expect("spawn guff");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "status={:?}\nstdout={stdout}\nstderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
        .lines()
        .filter(|l| l.starts_with("a/") || l.starts_with("z/"))
        .map(|l| {
            let pos: String = l.split(": ").next().unwrap().trim_end_matches(':').to_string();
            let linter = l.rsplit('(').next().unwrap().trim_end_matches(')');
            format!("{pos} ({linter})")
        })
        .collect()
}

#[test]
fn default_order_is_linter_then_file() {
    assert_eq!(
        printed("default", None),
        [
            "a/a.go:13:11 (errcheck)",
            "z/b.go:5:21 (errcheck)",
            "z/z.go:6:10 (errcheck)",
            "a/a.go:10:2 (staticcheck)",
            "a/a.go:17:2 (staticcheck)",
            "z/z.go:7:2 (staticcheck)",
        ]
    );
}

#[test]
fn file_order_ignores_the_linter() {
    let want = [
        "a/a.go:10:2 (staticcheck)",
        "a/a.go:13:11 (errcheck)",
        "a/a.go:17:2 (staticcheck)",
        "z/b.go:5:21 (errcheck)",
        "z/z.go:6:10 (errcheck)",
        "z/z.go:7:2 (staticcheck)",
    ];
    assert_eq!(printed("file", Some("[file]")), want);
    // No two findings share a position, so `severity` after `file` never decides.
    assert_eq!(printed("file-severity", Some("[file, severity]")), want);
}

#[test]
fn severity_orders_unknown_names_first_then_classic_importance() {
    assert_eq!(
        printed("severity-file", Some("[severity, file]")),
        [
            "a/a.go:17:2 (staticcheck)",
            "a/a.go:10:2 (staticcheck)",
            "z/z.go:7:2 (staticcheck)",
            "a/a.go:13:11 (errcheck)",
            "z/b.go:5:21 (errcheck)",
            "z/z.go:6:10 (errcheck)",
        ]
    );
    assert_eq!(
        printed("linter-severity-file", Some("[linter, severity, file]")),
        [
            "a/a.go:13:11 (errcheck)",
            "z/b.go:5:21 (errcheck)",
            "z/z.go:6:10 (errcheck)",
            "a/a.go:17:2 (staticcheck)",
            "a/a.go:10:2 (staticcheck)",
            "z/z.go:7:2 (staticcheck)",
        ]
    );
}
