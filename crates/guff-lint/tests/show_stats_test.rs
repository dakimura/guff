//! `output.show-stats` — golangci's `runCommand.printStats`.
//!
//! After the report, `golangci-lint run` prints `0 issues.`, or `N issues:`
//! and one `* <linter>: <count>` line per linter in name order. It goes to
//! stdout whatever `output.formats` says (a JSON report on stdout is followed
//! by it too), it counts what was printed (after `nolint`, `max-same-issues`
//! and the fixes `--fix` applied), and `show-stats: false` or
//! `--show-stats=false` turns it off. Every expectation below is what
//! golangci-lint 2.15.0 printed for the same tree.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn write(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

/// Five unchecked calls — one `nolint`ed, and `max-same-issues: 3` (the
/// default) keeps three of the other four — and one S1021.
const A_GO: &str = "package s

import \"os\"

func F() {
\tos.Remove(\"a\")
\tos.Remove(\"b\")
\tos.Remove(\"c\")
\tos.Remove(\"d\")
\tos.Remove(\"e\") //nolint:errcheck
\tvar x int
\tx = 1
\t_ = x
}
";

/// Not gofmt-formatted.
const B_GO: &str = "package s\n\nfunc  G() {}\n";

const CLEAN_GO: &str = "package s\n\nfunc G() {}\n";

fn module(name: &str, linters: &str, extra: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("guff-show-stats-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    write(&root, "go.mod", "module example.com/s\n\ngo 1.24\n");
    write(
        &root,
        ".golangci.yml",
        &format!(
            "version: \"2\"\nlinters:\n  default: none\n  enable: [{linters}]\nformatters:\n  enable: [gofmt]\n{extra}"
        ),
    );
    for (rel, body) in files {
        write(&root, rel, body);
    }
    root
}

/// stdout of `guff run` in `root`, minus the issue lines themselves (the
/// position lines, the source lines and their carets).
fn summary(root: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_guff"))
        .args(["run", "--no-cache", "--issues-exit-code", "0"])
        .args(args)
        .arg("./...")
        .env("GUFF_CACHE", root.join(".cache"))
        .current_dir(root)
        .output()
        .expect("spawn guff");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "status={:?}\nstdout={stdout}\nstderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
        .lines()
        .filter(|l| !l.starts_with("a.go:") && !l.starts_with("b.go:") && !l.starts_with(['\t', ' ']))
        .filter(|l| !l.starts_with("func ") && !l.starts_with('^'))
        .map(|l| format!("{l}\n"))
        .collect()
}

const ALL: &str = "5 issues:\n* errcheck: 3\n* gofmt: 1\n* staticcheck: 1\n";

#[test]
fn counts_per_linter_in_name_order_after_nolint_and_max_same_issues() {
    let root = module("default", "errcheck, staticcheck", "", &[("a.go", A_GO), ("b.go", B_GO)]);
    assert_eq!(summary(&root, &[]), ALL);
}

#[test]
fn no_issues_prints_zero_issues() {
    let root = module("clean", "errcheck, staticcheck", "", &[("b.go", CLEAN_GO)]);
    assert_eq!(summary(&root, &[]), "0 issues.\n");
}

#[test]
fn show_stats_false_in_config_or_flag_turns_it_off() {
    let off = "output:\n  show-stats: false\n";
    let files = [("a.go", A_GO), ("b.go", B_GO)];
    let root = module("config-off", "errcheck, staticcheck", off, &files);
    assert_eq!(summary(&root, &[]), "");
    // pflag: a flag that was given wins over the config key, both ways.
    assert_eq!(summary(&root, &["--show-stats"]), ALL);
    assert_eq!(summary(&root, &["--show-stats=true"]), ALL);
    let root = module("flag-off", "errcheck, staticcheck", "", &files);
    assert_eq!(summary(&root, &["--show-stats=false"]), "");
    let clean = module("clean-off", "errcheck", off, &[("b.go", CLEAN_GO)]);
    assert_eq!(summary(&clean, &[]), "");
}

#[test]
fn json_on_stdout_is_followed_by_the_summary() {
    let json = "output:\n  formats:\n    json:\n      path: stdout\n";
    let root = module("json", "errcheck, staticcheck", json, &[("a.go", A_GO), ("b.go", B_GO)]);
    let out = Command::new(env!("CARGO_BIN_EXE_guff"))
        .args(["run", "--no-cache", "--issues-exit-code", "0", "./..."])
        .env("GUFF_CACHE", root.join(".cache"))
        .current_dir(&root)
        .output()
        .expect("spawn guff");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (doc, rest) = stdout.split_once('\n').expect("JSON line");
    assert!(doc.starts_with("{\"Issues\":["), "{stdout}");
    assert_eq!(rest, ALL);
}

#[test]
fn report_written_to_a_file_still_prints_the_summary_on_stdout() {
    let root = std::env::temp_dir().join(format!("guff-show-stats-file-{}", std::process::id()));
    let report = root.join("report.txt");
    let text = format!("output:\n  formats:\n    text:\n      path: {}\n", report.display());
    let root = module("file", "errcheck, staticcheck", &text, &[("a.go", A_GO), ("b.go", B_GO)]);
    let out = Command::new(env!("CARGO_BIN_EXE_guff"))
        .args(["run", "--no-cache", "--issues-exit-code", "0", "./..."])
        .env("GUFF_CACHE", root.join(".cache"))
        .current_dir(&root)
        .output()
        .expect("spawn guff");
    assert_eq!(String::from_utf8_lossy(&out.stdout), ALL);
    let written = fs::read_to_string(&report).expect("report file");
    assert!(written.contains("(errcheck)") && !written.contains("issues:"), "{written}");
}

#[test]
fn fix_counts_what_is_left_after_fixing() {
    let root = module("fix", "errcheck", "", &[("a.go", A_GO), ("b.go", B_GO)]);
    assert_eq!(summary(&root, &["--fix"]), "3 issues:\n* errcheck: 3\n");
    assert_eq!(fs::read_to_string(root.join("b.go")).unwrap(), CLEAN_GO);
}
