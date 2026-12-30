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

/// revive's non-default rules whose `Node` can span lines: a function
/// declaration, its signature, a statement, a call, a struct type, a tag
/// literal or the whole file. golangci-lint 2.16.0's values
/// (`GOLANGCI_LINT_CACHE` emptied, `uniq-by-line: false` because the rule
/// order upstream is a map iteration).
const SRC4: &str = "package x

import (
\t\"fmt\"
\t\"os\"
\t\"runtime\"
\t\"sort\"
\t\"sync/atomic\"
)

type Outer struct {
\tIn struct {
\t\tA int
\t}
\tL []struct {
\t\tB int
\t}
\tT int `json:\"t,
\tomitempty\"`
}

type V struct{ n int }

func (v V) Set(n int) {
\tv.n =
\t\tn
\tv.n++
}

func Long(a int,
\tb bool) (int,
\tint) {
\tif b {
\t\tfor a > 0 {
\t\t\tif a > 1 {
\t\t\t\ta--
\t\t\t}
\t\t}
\t}
\treturn a, 0
}

func GetIt() {
}

func Calls(n int64) {
\truntime.GC(
\t)
\tos.Exit(
\t\t1)
\tn = atomic.AddInt64(
\t\t&n, 1)
\tfmt.Fprintln(os.Stdout,
\t\t\"x\")
\t_ = fmt.Errorf(
\t\t\"x\")
\tsort.Ints(
\t\tnil)
\tfor {
\t\tdefer fmt.Println(
\t\t\t\"x\")
\t}
}

func Branches(x int, v any) bool {
\tif x > 0 {
\t\tx++
\t} else {
\t\tx++
\t}
\tif x > 1 {
\t\tx--
\t} else if x > 2 {
\t\tx--
\t} else if x > 1 {
\t\tx++
\t}
\tswitch x {
\tdefault:
\t\tx++
\tcase 1:
\t\tx--
\tcase 2:
\t\tx--
\t}
\tif y :=
\t\t1; y > x {
\t\t_ = v.(
\t\t\tint)
\t}
\treturn x > 0 &&
\t\ttrue
}

func Rec(x interface {
}) int {
\treturn Rec(
\t\tx)
}

func Bool(x int) bool {
\tif x > 0 {
\t\treturn true
\t} else {
\t\treturn false
\t}
}

func Concat(a, b []int) []int {
\treturn append(append([]int{}, a...),
\t\tb...)
}
";

const CONFIG4: &str = "version: \"2\"
linters:
  default: none
  enable: [revive]
  settings:
    revive:
      rules:
        - name: nested-structs
        - name: struct-tag
        - name: modifies-value-receiver
        - name: argument-limit
          arguments: [1]
        - name: function-result-limit
          arguments: [1]
        - name: function-length
          arguments: [1, 1]
        - name: cognitive-complexity
          arguments: [3]
        - name: cyclomatic
          arguments: [3]
        - name: max-control-nesting
          arguments: [2]
        - name: flag-parameter
        - name: get-return
        - name: call-to-gc
        - name: deep-exit
        - name: atomic
        - name: unhandled-error
          arguments: [\"fmt.Println\"]
        - name: use-errors-new
        - name: use-slices-sort
        - name: defer
        - name: identical-branches
        - name: identical-ifelseif-branches
        - name: identical-ifelseif-conditions
        - name: identical-switch-branches
        - name: enforce-switch-style
        - name: multiline-if-init
        - name: unchecked-type-assertion
        - name: bool-literal-in-expr
        - name: use-any
        - name: unconditional-recursion
        - name: unnecessary-if
        - name: unnecessary-stmt
        - name: use-slices-concat
        - name: max-public-structs
          arguments: [1]
        - name: comments-density
          arguments: [50]
issues:
  max-same-issues: 0
  max-issues-per-linter: 0
  uniq-by-line: false
";

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn node_spans_of_non_default_rules_match_golangci_cold_and_warm() {
    let tmp = TempDir::new().unwrap();
    let (root, cache) = module(&tmp, CONFIG4, "x/a.go", SRC4);
    let json_args = ["--out-format", "json"];
    let (cold, _) = run_guff(&root, &cache, &json_args);
    let (warm, warm_err) = run_guff(&root, &cache, &json_args);
    assert!(warm_err.contains("cache hits=1 misses=0"), "{warm_err}");

    let (cold, warm) = (spans(&cold, SRC4), spans(&warm, SRC4));
    assert_eq!(cold, warm, "warm-cache LineRange diverged from the cold run");

    let expected: Vec<(i64, i64, String, i64, i64)> = [
        (1, 1, "comments-density", 1, 112),
        (1, 1, "max-public-structs", 1, 112),
        (12, 5, "nested-structs", 12, 14),
        (15, 4, "nested-structs", 15, 17),
        (18, 8, "struct-tag", 18, 19),
        (24, 1, "function-length", 24, 28),
        (24, 1, "function-length", 24, 28),
        (25, 2, "modifies-value-receiver", 25, 26),
        (27, 2, "modifies-value-receiver", 27, 27),
        (30, 1, "argument-limit", 30, 32),
        (30, 1, "cognitive-complexity", 30, 41),
        (30, 1, "cyclomatic", 30, 41),
        (30, 1, "function-length", 30, 41),
        (30, 1, "function-length", 30, 41),
        (30, 1, "function-result-limit", 30, 32),
        (30, 10, "flag-parameter", 30, 31),
        (35, 4, "max-control-nesting", 35, 37),
        (43, 1, "get-return", 43, 44),
        (46, 1, "function-length", 46, 63),
        (46, 1, "function-length", 46, 63),
        (47, 2, "call-to-gc", 47, 48),
        (49, 2, "deep-exit", 49, 50),
        (51, 2, "atomic", 51, 52),
        (53, 2, "unhandled-error", 53, 54),
        (55, 6, "use-errors-new", 55, 56),
        (57, 2, "use-slices-sort", 57, 58),
        (60, 3, "defer", 60, 61),
        (65, 1, "argument-limit", 65, 65),
        (65, 1, "cognitive-complexity", 65, 93),
        (65, 1, "cyclomatic", 65, 93),
        (65, 1, "function-length", 65, 93),
        (65, 1, "function-length", 65, 93),
        (66, 2, "identical-branches", 66, 70),
        (71, 11, "identical-ifelseif-branches", 71, 73),
        (75, 9, "identical-ifelseif-conditions", 75, 77),
        (75, 9, "max-control-nesting", 75, 77),
        (78, 2, "identical-switch-branches", 78, 85),
        (79, 2, "enforce-switch-style", 79, 80),
        (86, 2, "multiline-if-init", 86, 90),
        (88, 7, "unchecked-type-assertion", 88, 89),
        (91, 9, "bool-literal-in-expr", 91, 92),
        (95, 1, "function-length", 95, 99),
        (95, 12, "use-any", 95, 96),
        (97, 9, "unconditional-recursion", 97, 98),
        (101, 1, "function-length", 101, 107),
        (101, 1, "function-length", 101, 107),
        (102, 2, "unnecessary-if", 102, 106),
        (109, 1, "argument-limit", 109, 109),
        (109, 1, "function-length", 109, 112),
        (110, 9, "use-slices-concat", 110, 111),
    ]
    .into_iter()
    .map(|(l, c, rule, from, to)| (l, c, rule.to_string(), from, to))
    .collect();
    assert_eq!(cold, expected);
}

/// `(line, column, rule, From, To)` of every issue, sorted: several rules
/// report the same position with different spans. Each issue's
/// `SourceLines` must be exactly the lines of its range.
fn spans(stdout: &str, src: &str) -> Vec<(i64, i64, String, i64, i64)> {
    let first = stdout.lines().next().expect("json line");
    let v: serde_json::Value = serde_json::from_str(first).expect("json");
    let mut out: Vec<(i64, i64, String, i64, i64)> = v["Issues"]
        .as_array()
        .expect("Issues")
        .iter()
        .map(|i| {
            let from = i["LineRange"]["From"].as_i64().unwrap();
            let to = i["LineRange"]["To"].as_i64().unwrap();
            assert_eq!(i["SourceLines"], lines_of(src, from as usize, to as usize), "{i}");
            let text = i["Text"].as_str().unwrap();
            (
                i["Pos"]["Line"].as_i64().unwrap(),
                i["Pos"]["Column"].as_i64().unwrap(),
                text[..text.find(':').unwrap()].to_string(),
                from,
                to,
            )
        })
        .collect();
    out.sort();
    out
}

/// More of revive's rules whose node can span lines: an expression, a
/// literal, a comment, a block, a parameter. golangci-lint 2.16.0's values.
const SRC5: &str = "package x

import (
\t\"context\"
\t\"fmt\"
\t\"sync\"
\t\"time\"
)

func Logic(x int) bool {
\treturn x > 0 &&
\t\tx > 0
}

func EmptyLines() {

\tfmt.Println()

}

func Styles() {
\t_ = map[string]int{
\t}
\t_ = []int{
\t}
}

type R struct{}

func (r *R) MarshalJSON() (
\t[]byte, error) {
\treturn nil, nil
}

func StrInt(x int) string {
\treturn string(
\t\tx)
}

func Ctx(a int, ctx context.
\tContext) {
\t_, _ = a, ctx
}

func Prints() {
\tprint(
\t\t\"x\")
}

/*no space
here*/
var url = `http://
example.com`

func Fmt() string {
\treturn fmt.
\t\tSprintf(\"x\")
}

func Buf(wg sync.
\tWaitGroup) {
\t_ = wg
}

func Lookup(m map[string]int) {
\tfor k := range m {
\t\tv := m[k]
\t\t_ = v
\t}
}

func WGs() {
\tvar wg sync.WaitGroup
\twg.Add(
\t\t1)
\tgo func() {
\t\tdefer wg.Done()
\t\t_ = 0
\t}()
\twg.Wait()
}

func Eq(a, b time.Time) bool {
\treturn a ==
\t\tb
}

func Dates() time.Time {
\treturn time.Date(2020, 1, 1, 0, 0, 0, +
\t\t1, time.UTC)
}

func Errs() error {
\treturn fmt.Errorf(`Bad
thing %d`, 1)
}

func Sw(x int) {
\tswitch {
\tcase x > 0:
\t\tPrints()
\tcase x > 0:
\t\tPrints()
\t\tPrints()
\t}
}

func Rep(a, b func(
\tx int,
)) {
\t_, _ = a, b
}
";

const CONFIG5: &str = "version: \"2\"
linters:
  default: none
  enable: [revive]
  settings:
    revive:
      rules:
        - name: constant-logical-expr
        - name: empty-lines
        - name: enforce-map-style
          arguments: [\"make\"]
        - name: enforce-slice-style
          arguments: [\"make\"]
        - name: marshal-receiver
        - name: string-of-int
        - name: context-as-argument
        - name: use-fmt-print
        - name: comment-spacings
        - name: unsecure-url-scheme
        - name: unnecessary-format
        - name: waitgroup-by-value
        - name: inefficient-map-lookup
        - name: use-waitgroup-go
        - name: time-equal
        - name: time-date
        - name: identical-switch-conditions
        - name: enforce-repeated-arg-type-style
          arguments: [\"full\"]
        - name: string-format
          arguments:
            - [\"fmt.Errorf[0]\", \"/^[^A-Z]/\", \"must not start with a capital letter\"]
issues:
  max-same-issues: 0
  max-issues-per-linter: 0
  uniq-by-line: false
";

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn node_spans_of_expression_rules_match_golangci() {
    let tmp = TempDir::new().unwrap();
    let (root, cache) = module(&tmp, CONFIG5, "x/a.go", SRC5);
    let (out, _) = run_guff(&root, &cache, &["--out-format", "json"]);
    let expected: Vec<(i64, i64, String, i64, i64)> = [
        (11, 9, "constant-logical-expr", 11, 12),
        (15, 19, "empty-lines", 15, 19),
        (15, 19, "empty-lines", 15, 19),
        (22, 6, "enforce-map-style", 22, 23),
        (24, 6, "enforce-slice-style", 24, 25),
        (30, 1, "marshal-receiver", 30, 33),
        (36, 9, "string-of-int", 36, 37),
        (40, 17, "context-as-argument", 40, 41),
        (46, 2, "use-fmt-print", 46, 47),
        (50, 1, "comment-spacings", 50, 51),
        (52, 11, "unsecure-url-scheme", 52, 53),
        (56, 9, "unnecessary-format", 56, 57),
        (60, 10, "waitgroup-by-value", 60, 61),
        (83, 9, "enforce-repeated-arg-type-style", 83, 83),
        (84, 9, "time-equal", 84, 85),
        (89, 40, "time-date", 89, 90),
        (94, 20, "string-format", 94, 95),
        (102, 2, "identical-switch-conditions", 102, 104),
        (108, 10, "enforce-repeated-arg-type-style", 108, 110),
    ]
    .into_iter()
    .map(|(l, c, rule, from, to)| (l, c, rule.to_string(), from, to))
    .collect();
    assert_eq!(spans(&out, SRC5), expected);
}

/// revive's comment and declaration rules, and gosec's G402 on a value:
/// golangci-lint 2.16.0's values (`GOLANGCI_LINT_CACHE` emptied). `file-header`
/// spans the whole file, and `time-naming` reports the spec, so both names of
/// one `var` are at the first.
const SRC_COMMENTS: &str = "// Not the form
// revive wants.
package p

import (
\t\"crypto/tls\"
\t\"time\"
)

var aSecs,
\tbSecs time.Duration = 1,
\t2

func results() (int, struct {
\ta int
}, struct {
\ta int
}) {
\treturn 0, struct{ a int }{}, struct{ a int }{}
}

func f(err error, a []int, g func() error) error {
\ta[1+
\t\t2] += 1
\t_ = tls.Config{InsecureSkipVerify: !
\t!true}
\t_ = tls.Config{CipherSuites: []uint16{tls.
\t\tTLS_RSA_WITH_RC4_128_SHA}}
\tif err := g(); err != nil {
\t\treturn err
\t}
\treturn nil
}
";

/// The span ends with the package's name.
const SRC_NO_DOC: &str = "package /*
*/ q

var X = 1
";

const SRC_DETACHED: &str = "// Package r is detached.


package r
";

const CONFIG_COMMENTS: &str = "version: \"2\"
linters:
  default: none
  enable: [revive, gosec]
  settings:
    gosec:
      includes: [G402]
    revive:
      rules:
        - name: file-header
          arguments: [\"^Copyright\"]
        - name: package-comments
        - name: confusing-results
        - name: if-return
        - name: increment-decrement
        - name: time-naming
  exclusions:
    generated: disable
issues:
  max-same-issues: 0
  max-issues-per-linter: 0
  uniq-by-line: false
";

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn whole_file_doc_and_spec_spans_match_golangci() {
    let r = |from: i64, to: i64| json!({"From": from, "To": to});
    let cases: [(&str, &[(&str, i64, i64, i64, i64)]); 3] = [
        (
            SRC_COMMENTS,
            &[
                ("gosec", 25, 37, 25, 26),
                ("gosec", 27, 40, 27, 28),
                ("revive", 1, 1, 1, 2),
                ("revive", 3, 1, 3, 33),
                ("revive", 10, 5, 10, 12),
                ("revive", 10, 5, 10, 12),
                ("revive", 16, 4, 16, 18),
                ("revive", 23, 2, 23, 24),
                ("revive", 29, 2, 29, 31),
            ],
        ),
        (SRC_NO_DOC, &[("revive", 1, 1, 1, 2), ("revive", 1, 1, 1, 4)]),
        (SRC_DETACHED, &[("revive", 2, 1, 2, 2), ("revive", 4, 1, 4, 4)]),
    ];
    for (src, want) in cases {
        let tmp = TempDir::new().unwrap();
        let (root, cache) = module(&tmp, CONFIG_COMMENTS, "p/a.go", src);
        let (out, _) = run_guff(&root, &cache, &["--out-format", "json"]);
        let mut got = ranges(&out);
        got.sort_by_key(|g| (g.0.clone(), g.1, g.2, g.3["To"].as_i64()));
        let want: Vec<_> = want
            .iter()
            .map(|&(linter, line, column, from, to)| {
                let lines = lines_of(src, from as usize, to as usize);
                (linter.to_string(), line, column, r(from, to), lines)
            })
            .collect();
        assert_eq!(got, want);
    }
}
