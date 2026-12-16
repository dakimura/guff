//! A warm issues cache must answer exactly what a cold run does — including
//! the parts of an issue that are not its position and text.
//!
//! golangci-lint caches issues after `goanalysis.buildIssues`, so a cache hit
//! there still carries `SuggestedFixes` and the extra `(related information)`
//! issues. guff's cache entries used to keep only the diagnostic itself: on a
//! warm run ST1019's related issue vanished, the json printer had no fixes to
//! show, and `--fix` silently changed nothing.
//!
//! End-to-end through the binary, because what matters is the whole path:
//! cache entry → issue → printer / fixer.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// ST1019 reports the first import with the second as related information;
/// misspell offers a fix; nolintlint's unused-directive fix is built from byte
/// offsets outside the analysis runner.
const SRC: &str = "package p

import (
\t\"fmt\"
\tf2 \"fmt\"
)

// The value is recieved here.
func F() { fmt.Println(); f2.Println() }

//nolint:misspell
func G() {}
";

const CONFIG: &str = "version: \"2\"
linters:
  default: none
  enable: [misspell, staticcheck, nolintlint]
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

/// The json issues with `Pos.Offset` removed: it is a `FileSet` position in
/// guff and differs between a cold and a warm run (a known, separate gap).
fn issues(stdout: &str) -> Vec<serde_json::Value> {
    let first = stdout.lines().next().expect("json line");
    let v: serde_json::Value = serde_json::from_str(first).expect("json");
    let mut out = v["Issues"].as_array().expect("Issues").clone();
    for i in &mut out {
        i["Pos"].as_object_mut().unwrap().remove("Offset");
    }
    out
}

fn write_module(root: &Path) {
    fs::write(root.join("go.mod"), "module example.com/p\n\ngo 1.22\n").unwrap();
    fs::write(root.join(".golangci.yml"), CONFIG).unwrap();
    fs::write(root.join("p.go"), SRC).unwrap();
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn a_warm_run_keeps_fixes_and_related_information() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("m");
    fs::create_dir_all(&root).unwrap();
    let cache = tmp.path().join("cache");
    fs::create_dir_all(&cache).unwrap();
    write_module(&root);

    let json = ["--out-format", "json"];
    let (cold, _) = run_guff(&root, &cache, &json);
    let (warm, warm_err) = run_guff(&root, &cache, &json);
    assert!(
        warm_err.contains("cache hits=1 misses=0"),
        "the second run must be served from the cache:\n{warm_err}"
    );
    let (cold, warm) = (issues(&cold), issues(&warm));
    assert_eq!(cold, warm, "warm-cache json diverged from the cold run");

    let texts: Vec<&str> = cold.iter().map(|i| i["Text"].as_str().unwrap()).collect();
    assert!(
        texts.contains(&"ST1019(related information): other import of \"fmt\""),
        "{texts:?}"
    );
    let fixes = |linter: &str| -> serde_json::Value {
        cold.iter()
            .find(|i| i["FromLinter"] == linter)
            .map(|i| i["SuggestedFixes"].clone())
            .unwrap_or_else(|| panic!("no {linter} issue in {cold:?}"))
    };
    // `recieved` starts at byte 56; `received` in base64. Measured against
    // golangci-lint 2.16.0's json output for the same file.
    assert_eq!(
        fixes("misspell"),
        serde_json::json!([{"Message": "", "TextEdits": [
            {"Pos": 56, "End": 64, "NewText": "cmVjZWl2ZWQ="}
        ]}])
    );
    // The whole directive line goes (column 1 takes the newline too), and a
    // nil `NewText` is json `null`.
    assert_eq!(
        fixes("nolintlint"),
        serde_json::json!([{"Message": "", "TextEdits": [
            {"Pos": 113, "End": 131, "NewText": null}
        ]}])
    );
    // ST1019 has no fix: the key is omitted, not `null`.
    assert!(cold
        .iter()
        .filter(|i| i["FromLinter"] == "staticcheck")
        .all(|i| i.get("SuggestedFixes").is_none()));

    // `--fix` served entirely from the cache must still write the fixes.
    let (_, fix_err) = run_guff(&root, &cache, &["--fix"]);
    assert!(
        fix_err.contains("cache hits=1 misses=0"),
        "the fix run must be served from the cache:\n{fix_err}"
    );
    let after = fs::read_to_string(root.join("p.go")).unwrap();
    assert!(after.contains("// The value is received here."), "{after}");
    assert!(!after.contains("//nolint:misspell"), "{after}");
}
