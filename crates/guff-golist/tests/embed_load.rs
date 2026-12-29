//! A `//go:embed` that matches nothing, in a load with export data and in one
//! without. `go list` resolves the patterns outside test files only for the
//! first (`PackageOpts.SuppressEmbedFiles`), the test files' for both.
//!
//! The expectations are golangci-lint 2.16.0's: `errcheck` for the load with
//! export data, `godox` for the one without.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use guff_golist::{list_packages, ListConfig, ListPackage};

/// A module whose package `ui` holds `files` of `testdata/embed_syntax_load`.
fn module(files: &[&str]) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp = std::env::temp_dir().join(format!(
        "guff-embed-load-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(tmp.join("ui")).unwrap();
    fs::write(tmp.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/embed_syntax_load");
    for f in files {
        fs::copy(src.join(f), tmp.join("ui").join(f)).unwrap();
    }
    tmp
}

fn list(dir: &Path, export: bool, tests: bool) -> Vec<ListPackage> {
    let cfg = ListConfig {
        dir: dir.to_path_buf(),
        tests,
        upstream_export_data: export,
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &["./...".to_string()]).expect("list");
    resp.packages.into_iter().filter(|p| !p.standard).collect()
}

/// `(package id, first line of the error)`, sorted.
fn errors(dir: &Path, export: bool, tests: bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = list(dir, export, tests)
        .iter()
        .flat_map(|p| p.errors.iter().map(|e| (p.id.clone(), e.msg.clone())))
        .map(|(id, msg)| (id, msg.lines().next().unwrap_or_default().to_string()))
        .collect();
    out.sort();
    out
}

fn row(id: &str, msg: &str) -> (String, String) {
    (id.to_string(), msg.to_string())
}

const P: &str = "example.com/m/ui";
const PTEST: &str = "example.com/m/ui [example.com/m/ui.test]";
const XTEST: &str = "example.com/m/ui_test [example.com/m/ui.test]";
const PROD: &str = "pattern dist/*: no matching files found";
const TEST: &str = "pattern tdist/*: no matching files found";

#[test]
fn a_production_pattern_is_only_resolved_with_export_data() {
    let dir = module(&["ui.go", "plain_test.go"]);
    assert_eq!(errors(&dir, true, true), vec![row(P, PROD), row(PTEST, PROD)]);
    assert_eq!(errors(&dir, false, true), vec![]);
    assert_eq!(errors(&dir, false, false), vec![]);
}

#[test]
fn the_files_of_a_pattern_that_matches_follow_the_same_rule() {
    let dir = module(&["ui.go", "plain_test.go"]);
    fs::create_dir_all(dir.join("ui/dist")).unwrap();
    fs::write(dir.join("ui/dist/a.txt"), "a\n").unwrap();
    for (export, want) in [(true, vec!["dist/a.txt".to_string()]), (false, vec![])] {
        let pkgs = list(&dir, export, true);
        let ours: Vec<&ListPackage> = pkgs.iter().filter(|p| p.id == P || p.id == PTEST).collect();
        assert_eq!(ours.len(), 2);
        for p in ours {
            assert_eq!(p.embed_files, want, "{} export={export}", p.id);
            assert_eq!(p.embed_patterns, vec!["dist/*".to_string()]);
        }
    }
}

#[test]
fn a_test_pattern_is_always_resolved() {
    let dir = module(&["ui.go", "embed_test.go"]);
    assert_eq!(errors(&dir, true, true), vec![row(P, PROD), row(PTEST, PROD)]);
    assert_eq!(errors(&dir, false, true), vec![row(PTEST, TEST)]);
    assert_eq!(errors(&dir, false, false), vec![]);
}

#[test]
fn an_external_test_pattern_is_always_resolved() {
    let dir = module(&["ui.go", "external_test.go"]);
    assert_eq!(errors(&dir, true, true), vec![row(P, PROD), row(XTEST, TEST)]);
    assert_eq!(errors(&dir, false, true), vec![row(XTEST, TEST)]);
    assert_eq!(errors(&dir, false, false), vec![]);
}

/// `checkDirectives` runs for a package that loaded cleanly, which the
/// unresolved pattern now lets this one do.
#[test]
fn an_unresolved_pattern_does_not_hide_an_invalid_godebug() {
    let dir = module(&["debug.go"]);
    assert_eq!(errors(&dir, true, false), vec![row(P, PROD)]);
    assert_eq!(errors(&dir, false, false), vec![row(P, "# example.com/m/ui")]);
}
