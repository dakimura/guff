//! go/ssa builds `for i := …` and `for k, v := range …` per file Go version:
//! from go1.22 every iteration gets its own variables (`forStmtGo122`, and
//! `createVars` inside the range body); before go1.22 there is one variable,
//! created once before the loop. A file's version is its `//go:build go1.N`
//! raised to at least go1.21, or else the module's `go` line. (Go:
//! `versions.AtLeast(fn.goversion, versions.Go1_22)` in `forStmt` and
//! `rangeStmt`, x/tools v0.52.0 builder.go:1797 and :2303; honnef go/ir v0.8.2
//! builder.go:2122 and :2616 are the same; `fn.goversion` comes from
//! `versions.FileVersion` in `CreatePackage`, create.go:223.) The pre-go1.22
//! `for` also has no `for.loop` block when there is no condition: the
//! back-edge goes to the body.
//!
//! guff-ssa used to build every loop the go1.22 way, so on a `go 1.21` module
//! a captured loop variable got per-iteration cells and a φ that upstream does
//! not have, and the block and register numbers drifted.
//!
//! `testdata/goversion_v052/{F,DF}.txt` are `ssadump -build=F` / `-build=DF`
//! of the package `{p,q,r}.go` in a module whose go.mod says `go 1.21`, x/tools
//! v0.52.0 built with go1.27.1 (the `# Location` lines dropped). `p.go` has no
//! build tag (go1.21), `q.go` is `//go:build go1.22` (go1.22 semantics), and
//! `r.go` is `//go:build go1.18` (raised to go1.21: still the old loops). The
//! comparison strips the type column, the `:type` suffix of constants and the
//! `example.com/p.` qualifier, writes `rune` as `int32` on both sides, and leaves out the `; func`
//! DebugRefs of called functions (memory: ssadump-vs-guff-disasm-normalization).

use std::collections::BTreeMap;

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_ssa::builder::{build_package, file_before_go122};
use guff_ssa::create::{create_package, populate_package_members};
use guff_ssa::mode::BuilderMode;
use guff_ssa::print::disassemble_function;
use guff_ssa::program::Program;
use guff_types::{Checker, Config};

const SRC_P: &str = include_str!("testdata/goversion_v052/p.go");
const SRC_Q: &str = include_str!("testdata/goversion_v052/q.go");
const SRC_R: &str = include_str!("testdata/goversion_v052/r.go");
const UPSTREAM_F: &str = include_str!("testdata/goversion_v052/F.txt");
const UPSTREAM_DF: &str = include_str!("testdata/goversion_v052/DF.txt");

fn build_all(mode: BuilderMode, go_version: &str) -> String {
    let fset = FileSet::new();
    let files: Vec<_> = [("p.go", SRC_P), ("q.go", SRC_Q), ("r.go", SRC_R)]
        .into_iter()
        .map(|(name, src)| parse_file(&fset, name, src.as_bytes(), Mode::NONE).expect("parse failed"))
        .collect();
    let mut check = Checker::new(Config::default());
    check.check_files(files.clone());
    assert!(check.errors.is_empty(), "{:?}", check.errors);
    let type_pkg_id = check.pkg;
    let mut prog = Program::new(mode, check.info, check.types, check.objects, check.packages);
    prog.set_fset(fset.clone());
    prog.go_version = go_version.to_string();
    let ssa_pkg_id = create_package(&mut prog, type_pkg_id);
    populate_package_members(&mut prog, ssa_pkg_id, &files);
    build_package(&mut prog, ssa_pkg_id, &files);
    let mut out = String::new();
    for (_, f) in prog.functions.iter() {
        out.push_str(&disassemble_function(f, &prog));
        out.push('\n');
    }
    out
}

/// Drops the `:T` suffix Go prints after a constant (`0:int`, `nil:*int`).
fn strip_const_types(s: &str) -> String {
    let mut out = s.to_string();
    for t in [
        ":[]func() string",
        ":[]func() int",
        ":[]*int",
        ":[]*int32",
        ":[]*T",
        ":int",
        ":bool",
    ] {
        let mut res = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(i) = rest.find(t) {
            let after = &rest[i + t.len()..];
            let delimited = after.is_empty() || after.starts_with([',', ']', ')', ' ']);
            res.push_str(&rest[..i]);
            if !delimited {
                res.push_str(t);
            }
            rest = after;
        }
        res.push_str(rest);
        out = res;
    }
    out
}

/// Function name → its normalized lines (block headers, instructions and
/// DebugRefs, type column stripped). The package initializer is left out.
fn functions(asm: &str, upstream: bool) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut cur: Option<String> = None;
    for line in asm.lines() {
        if let Some(sig) = line.strip_prefix("func ") {
            let name = sig.split(['(', '[']).next().unwrap_or(sig).to_string();
            cur = (name != "init").then_some(name);
            if let Some(c) = &cur {
                out.insert(c.clone(), Vec::new());
            }
            continue;
        }
        let Some(c) = &cur else { continue };
        if line.trim().is_empty() || line.starts_with("# ") || line.starts_with("\t; func ") {
            continue;
        }
        let s = line.trim();
        let s = match s.find("  ") {
            Some(i) => s[..i].trim_end(),
            None => s,
        };
        let s = s.replace("rune", "int32");
        let s = if upstream {
            strip_const_types(&s.replace("example.com/p.", "")).replace("p.", "")
        } else {
            s
        };
        out.get_mut(c).unwrap().push(s);
    }
    out
}

fn assert_matches_upstream(mode: BuilderMode, upstream: &str, what: &str) {
    let want = functions(upstream, true);
    let got = functions(&build_all(mode, "go1.21"), false);
    assert_eq!(want.len(), 43, "{what}: fixture functions");
    let mut bad = Vec::new();
    for (name, lines) in &want {
        if got.get(name) != Some(lines) {
            bad.push(format!(
                "{name}:\n  want {lines:#?}\n  got  {:#?}",
                got.get(name)
            ));
        }
    }
    assert!(bad.is_empty(), "{what}: {} of {} functions differ\n{}", bad.len(), want.len(), bad.join("\n"));
}

#[test]
fn test_goversion_matches_ssadump_f_v052() {
    assert_matches_upstream(BuilderMode::default(), UPSTREAM_F, "-build=F");
}

#[test]
fn test_goversion_matches_ssadump_df_v052() {
    assert_matches_upstream(BuilderMode::GLOBAL_DEBUG, UPSTREAM_DF, "-build=DF");
}

#[test]
fn test_goversion_pre_go122_shares_one_cell() {
    // A go1.21 file: the closure captures the one `i` the whole loop shares.
    let old = functions(&build_all(BuilderMode::default(), "go1.21"), false);
    let capture = &old["capture"];
    assert_eq!(capture.iter().filter(|l| l.contains("= new int (i)")).count(), 1, "{capture:#?}");
    assert!(!capture.iter().any(|l| l.ends_with("#i")), "{capture:#?}");
    // The same package with no module version (or go1.22) is built the go1.22
    // way: a fresh cell per iteration and a φ over them.
    for v in ["", "go1.22", "go1.22.3"] {
        let new = functions(&build_all(BuilderMode::default(), v), false);
        let capture = &new["capture"];
        assert_eq!(capture.iter().filter(|l| l.contains("= new int (i)")).count(), 2, "{v}: {capture:#?}");
        let range = &new["rangeAddr"];
        assert!(range.iter().any(|l| l.contains("= new int (x)")), "{v}: {range:#?}");
    }
    // A `//go:build go1.22` file keeps go1.22 loops in a go1.21 module.
    let q = &old["captureQ"];
    assert_eq!(q.iter().filter(|l| l.contains("= new int (i)")).count(), 2, "{q:#?}");
}

#[test]
fn test_file_before_go122() {
    // No build tag: the module's version decides; unknown is the future.
    assert!(file_before_go122("", "go1.21"));
    assert!(file_before_go122("", "go1.21.5"));
    assert!(file_before_go122("", "go1.16"));
    assert!(!file_before_go122("", "go1.22"));
    assert!(!file_before_go122("", ""));
    assert!(!file_before_go122("", "1.21"), "not a go version: unknown");
    // A build tag wins over the module, raised to at least go1.21.
    assert!(!file_before_go122("go1.22", "go1.16"));
    assert!(!file_before_go122("go1.23", "go1.21"));
    assert!(file_before_go122("go1.18", "go1.25"));
    assert!(file_before_go122("go1.21", "go1.25"));
}
