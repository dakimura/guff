//! `LineRange` and multi-line `SourceLines`, cold and warm.
//!
//! golangci-lint's revive, dupl and gosec wrappers build `result.Issue` by hand
//! and set `LineRange`; the `SourceCode` processor then reads every line of it
//! into `SourceLines`, which the json, text, junit-xml and html printers show.
//! guff used to keep one source line and no `LineRange` for every issue.
//!
//! The expected values are golangci-lint 2.16.0's json output for this module
//! (`GOLANGCI_LINT_CACHE` emptied before the run).

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::json;
use tempfile::TempDir;

const SRC: &str = "// Package p is a test.
package p

import (
\t\"crypto/md5\"
\t\"os\"
\t\"os/exec\"
)

// Foo_bar is bad.
var Foo_bar = 1

func Exported() {
\tfor {
\t}
}

func Run(name string) {
\t_ = exec.Command(
\t\tname,
\t\t\"x\",
\t)
\t_ = exec.Command(name)
\t_ = md5.New()
\tos.Chmod(\"/tmp/x\",
\t\t0777)
}

func dupA(xs []int) int {
\ts := 0
\tfor _, x := range xs {
\t\tif x > 0 {
\t\t\ts += x
\t\t} else {
\t\t\ts -= x
\t\t}
\t}
\treturn s
}

func dupB(xs []int) int {
\ts := 0
\tfor _, x := range xs {
\t\tif x > 0 {
\t\t\ts += x
\t\t} else {
\t\t\ts -= x
\t\t}
\t}
\treturn s
}
";

const CONFIG: &str = "version: \"2\"
linters:
  default: none
  enable: [revive, dupl, gosec]
  settings:
    dupl:
      threshold: 20
    revive:
      rules:
        - name: empty-block
        - name: var-naming
        - name: exported
issues:
  max-same-issues: 0
  max-issues-per-linter: 0
";

fn run_guff(root: &Path, cache: &Path, extra: &[&str]) -> (String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_guff"))
        .current_dir(root)
        .env("GUFF_CACHE", cache)
        .env("GUFF_DEBUG_CACHE", "1")
        .args(["run", "--issues-exit-code", "0"])
        .args(extra)
        .arg("./...")
        .output()
        .expect("run guff");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "guff exited {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status.code(),
    );
    (stdout, stderr)
}

/// `(linter, line, column) → (LineRange, SourceLines)` from the json output.
fn ranges(stdout: &str) -> Vec<(String, i64, i64, serde_json::Value, serde_json::Value)> {
    let first = stdout.lines().next().expect("json line");
    let v: serde_json::Value = serde_json::from_str(first).expect("json");
    let mut out: Vec<_> = v["Issues"]
        .as_array()
        .expect("Issues")
        .iter()
        .map(|i| {
            (
                i["FromLinter"].as_str().unwrap().to_string(),
                i["Pos"]["Line"].as_i64().unwrap(),
                i["Pos"]["Column"].as_i64().unwrap(),
                i.get("LineRange").cloned().unwrap_or(serde_json::Value::Null),
                i["SourceLines"].clone(),
            )
        })
        .collect();
    out.sort_by(|a, b| (&a.0, a.1, a.2).cmp(&(&b.0, b.1, b.2)));
    out
}

fn lines_of(src: &str, from: usize, to: usize) -> serde_json::Value {
    let src: Vec<&str> = src.split('\n').collect();
    json!(src[from - 1..to])
}

fn lines(from: usize, to: usize) -> serde_json::Value {
    lines_of(SRC, from, to)
}

fn module(tmp: &TempDir, config: &str, file: &str, src: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let root = tmp.path().join("m");
    let dir = root.join(Path::new(file).parent().unwrap());
    fs::create_dir_all(&dir).unwrap();
    let cache = tmp.path().join("cache");
    fs::create_dir_all(&cache).unwrap();
    fs::write(root.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    fs::write(root.join(".golangci.yml"), config).unwrap();
    fs::write(root.join(file), src).unwrap();
    (root, cache)
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn line_ranges_and_source_lines_match_golangci_cold_and_warm() {
    let tmp = TempDir::new().unwrap();
    let (root, cache) = module(&tmp, CONFIG, "p/a.go", SRC);

    let json_args = ["--out-format", "json"];
    let (cold, _) = run_guff(&root, &cache, &json_args);
    let (warm, warm_err) = run_guff(&root, &cache, &json_args);
    assert!(
        warm_err.contains("cache hits=1 misses=0"),
        "the second run must be served from the cache:\n{warm_err}"
    );
    let (cold, warm) = (ranges(&cold), ranges(&warm));
    assert_eq!(cold, warm, "warm-cache LineRange/SourceLines diverged from the cold run");

    let r = |from: i64, to: i64| json!({"From": from, "To": to});
    let expected = vec![
        // dupl: always, the fragment's lines.
        ("dupl".to_string(), 29, 0, r(29, 39), lines(29, 39)),
        ("dupl".to_string(), 41, 0, r(41, 51), lines(41, 51)),
        // gosec: only when the node spans lines (G104's call does).
        ("gosec".to_string(), 5, 2, serde_json::Value::Null, lines(5, 5)),
        ("gosec".to_string(), 24, 6, serde_json::Value::Null, lines(24, 24)),
        ("gosec".to_string(), 25, 2, r(25, 26), lines(25, 26)),
        // revive: always; `exported` stops at the start line.
        ("revive".to_string(), 11, 5, r(11, 11), lines(11, 11)),
        ("revive".to_string(), 13, 1, r(13, 13), lines(13, 13)),
        ("revive".to_string(), 14, 6, r(14, 15), lines(14, 15)),
        ("revive".to_string(), 18, 1, r(18, 18), lines(18, 18)),
    ];
    assert_eq!(cold, expected);

    // The text printer shows every line of a range and drops the caret.
    let (text, _) = run_guff(&root, &cache, &[]);
    assert!(
        text.contains(
            "p/a.go:14:6: empty-block: this block is empty, you can remove it (revive)\n\tfor {\n\t}\np/a.go:"
        ),
        "{text}"
    );
}

/// The node spans upstream reports for revive's other default rules, gosec's
/// G402 (`checkVersion` reports on the whole literal or assignment, which also
/// decides `#nosec`), and `file-length-limit`, whose hand-built position has
/// no `End` (`"To":0`, no `SourceLines`). golangci-lint 2.16.0's values.
const SRC3: &str = "package r

import (
\t\"crypto/tls\"
\t\"errors\"
\t\"os\"
)

type T struct{}

func (this T) M() int {
\tx := 1
\treturn x
}

func k() (
\tint,
\terror,
\tint,
) {
\treturn 0, nil, 0
}

func r() int {
\tos.Exit(
\t\t1,
\t)
\treturn 0
}

func r2() int {
\treturn int(
\t\t1,
\t)
\t_ = 2
\treturn 3
}

var y int = int(
\t1,
)

type u struct{}

func Exp() *struct {
\ta u
} {
\treturn nil
}

var e = errors.New(`Bad
thing.`)

func lenx() {
\tlen := func() int {
\t\treturn 0
\t}()
\t_ = len
}

var c1 = &tls.Config{
\tMinVersion: tls.VersionTLS10,
}

var c2 = &tls.Config{
\tMinVersion: tls.VersionTLS10, // #nosec G402
}

func setc(c *tls.Config) {
\tc.MinVersion = tls.VersionTLS10
\tc.MaxVersion = (tls.
\t\tVersionTLS10)
}
";

const CONFIG3: &str = "version: \"2\"
linters:
  default: none
  enable: [revive, gosec]
  settings:
    gosec:
      includes: [G402]
    revive:
      rules:
        - name: receiver-naming
        - name: error-return
        - name: unreachable-code
        - name: var-declaration
        - name: unexported-return
        - name: error-strings
        - name: redefines-builtin-id
        - name: file-length-limit
          arguments: [{max: 5}]
issues:
  max-same-issues: 0
  max-issues-per-linter: 0
";

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn node_spans_of_other_rules_match_golangci_cold_and_warm() {
    let tmp = TempDir::new().unwrap();
    let (root, cache) = module(&tmp, CONFIG3, "r/a.go", SRC3);
    let json_args = ["--out-format", "json"];
    let (cold, _) = run_guff(&root, &cache, &json_args);
    let (warm, warm_err) = run_guff(&root, &cache, &json_args);
    assert!(warm_err.contains("cache hits=1 misses=0"), "{warm_err}");
    let (cold, warm) = (ranges(&cold), ranges(&warm));
    assert_eq!(cold, warm, "warm-cache LineRange/SourceLines diverged from the cold run");

    let r = |from: i64, to: i64| json!({"From": from, "To": to});
    let l = |from, to| lines_of(SRC3, from, to);
    let expected = vec![
        ("gosec".to_string(), 61, 11, r(61, 63), l(61, 63)),
        // The literal with `#nosec` inside it is suppressed; a one-line
        // assignment has no range.
        ("gosec".to_string(), 70, 2, serde_json::Value::Null, l(70, 70)),
        ("revive".to_string(), 11, 1, r(11, 14), l(11, 14)),
        ("revive".to_string(), 16, 1, r(16, 22), l(16, 22)),
        ("revive".to_string(), 32, 2, r(32, 34), l(32, 34)),
        ("revive".to_string(), 39, 7, r(39, 39), l(39, 39)),
        ("revive".to_string(), 51, 20, r(51, 52), l(51, 52)),
        ("revive".to_string(), 55, 2, r(55, 57), l(55, 57)),
        ("revive".to_string(), 73, 0, r(73, 0), serde_json::Value::Null),
    ];
    assert_eq!(cold, expected);
}
