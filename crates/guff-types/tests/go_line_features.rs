//! Language features that need a newer `go` line than the module has.
//!
//! Each `testdata/go_line_features/<name>_go<N>.go` is checked as go1.N against
//! `<name>_go<N>.errs`: what go1.27.5's compiler reports for it (`go list
//! -export` on a module with that `go` line), less the `# pkg` line, the file
//! name and the `(-lang was set to …)` hint. An empty `.errs` is a file that
//! compiles.

use std::path::PathBuf;

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

/// The one thing the fixtures import.
const CMP: &str = "package cmp\n\ntype Ordered interface{ ~int | ~string }\n";

fn check(src: &str, version: &str) -> Vec<String> {
    let fset = FileSet::new();
    let dep_fset = FileSet::new();
    let mut check = Checker::new(Config { go_version: version.to_string(), ..Config::default() });
    let mut cmp = parse_file(&dep_fset, "cmp.go", CMP.as_bytes(), Mode::NONE).expect("parse cmp");
    // The import is another module's, not held to this one's `go` line.
    cmp.go_version = "go1.27".to_string();
    check.add_dependency_source("cmp", vec![cmp]);
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    check.check_files(vec![file]);
    let mut got: Vec<(usize, usize, String)> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            (p.line as usize, p.column as usize, e.msg.clone())
        })
        .collect();
    got.sort();
    // The compiler reports a message once per line (`base.ErrorfAt`).
    got.dedup_by(|b, a| a.0 == b.0 && a.2 == b.2);
    got.into_iter().map(|(l, c, m)| format!("{l}:{c}: {m}")).collect()
}

#[test]
fn features_above_the_go_line_are_reported_like_the_compiler() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/go_line_features");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.unwrap().file_name().to_str()?.strip_suffix(".go").map(str::to_string))
        .collect();
    names.sort();
    assert_eq!(names.len(), 24, "{names:?}");
    let mut failed = Vec::new();
    for name in &names {
        let minor = name.rsplit_once("_go1").unwrap().1;
        let src = std::fs::read_to_string(dir.join(format!("{name}.go"))).unwrap().replace("\r\n", "\n");
        let want = std::fs::read_to_string(dir.join(format!("{name}.errs"))).unwrap();
        let want: Vec<&str> = want.lines().collect();
        let got = check(&src, &format!("go1.{minor}"));
        if got != want {
            failed.push(format!("{name}\n  got  {got:#?}\n  want {want:#?}"));
        }
        // The same file is fine once the version allows all of it.
        // (`var c comparable` stays an error of another kind.)
        let newest = check(&src, "go1.27");
        assert!(!newest.iter().any(|e| e.contains("requires go")), "{name} at go1.27: {newest:?}");
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
