//! SA5009 against golangci-lint's answers for the golden case
//! `staticcheck-sa5009`. The fixtures need the real `fmt`, `time`, …, so this
//! loads them with `go list` like `stdlib_e2e.rs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use guff::position::Pos;
use guff_packages::{go_available, load, Config, LoadMode};
use guff_runner::{run_on_packages, RunnerOptions};
use guff_staticcheck::sa5009;

/// Line → messages, sorted.
type Findings = BTreeMap<i64, Vec<String>>;

fn golden(root: &Path, file: &str) -> Findings {
    let path = root.join("compat/golden/cases/staticcheck-sa5009/expected.golden");
    let text = std::fs::read_to_string(path).expect("read golden");
    let mut out = Findings::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix(file).and_then(|r| r.strip_prefix(':')) else {
            continue;
        };
        let (n, _) = rest.split_once(':').expect("line number");
        let (_, msg) = rest.split_once("::SA5009: ").expect("message");
        out.entry(n.parse().expect("line number")).or_default().push(msg.replace(r"\\", r"\"));
    }
    out
}

fn run(src: &Path, pkg_path: &str) -> Findings {
    let cfg = Config { mode: LoadMode::LOAD_SYNTAX, ..Config::default() };
    let pkgs = load(&cfg, &[src.to_str().expect("utf-8 path").to_string()]).expect("go list");
    let pkg = pkgs.into_iter().next().expect("one package");
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let fset = pkg.fset.clone().expect("fset");
    let result = run_on_packages(
        &[sa5009::analyzer()],
        &[pkg],
        &RunnerOptions { sequential: true, ..RunnerOptions::default() },
    )
    .expect("run SA5009");
    let mut out = Findings::new();
    for action in result.graph.all_actions() {
        assert!(action.error().is_none(), "{}: {:?}", action.string_id(), action.error());
        for d in action.diagnostics() {
            let line = fset.position(Pos(d.pos as i64)).line;
            // `go list file.go` calls every package this.
            let msg = d.message.replace("command-line-arguments.", &format!("{pkg_path}."));
            out.entry(line).or_default().push(msg);
        }
    }
    // golangci-lint reports two equal diagnostics once.
    for msgs in out.values_mut() {
        msgs.sort();
        msgs.dedup();
    }
    out
}

#[test]
fn sa5009_matches_golangci_lint() {
    if !go_available() {
        eprintln!("skipping: go not found on PATH");
        return;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let testdata = root.join("crates/guff-staticcheck/tests/testdata");
    for (dest, src) in [
        (
            "CheckPrintf/CheckPrintf.go",
            "upstream-v0.8.2/sa5009/testdata/go1.0/CheckPrintf/CheckPrintf.go",
        ),
        ("types/types.go", "sa5009/types.go"),
        ("misc/misc.go", "sa5009/misc.go"),
        ("spread/spread.go", "sa5009/spread.go"),
        ("ir/ir.go", "sa5009/ir.go"),
    ] {
        let mut want = golden(&root, dest);
        want.values_mut().for_each(|v| v.sort());
        assert!(!want.is_empty(), "{dest}");
        let dir = dest.split('/').next().expect("directory");
        let got = run(&testdata.join(src), &format!("example.com/{dir}"));
        for line in want.keys().chain(got.keys()) {
            assert_eq!(got.get(line), want.get(line), "{dest}:{line}");
        }
    }
}
