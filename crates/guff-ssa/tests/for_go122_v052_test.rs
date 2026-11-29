//! A `for` loop whose init defines its variables (`for i := 0; …`) gets a
//! fresh copy of them per iteration (go1.22 semantics). go/ssa builds it with
//! `forStmtGo122` (x/tools v0.52.0 builder.go:1861; honnef go/ir v0.8.2
//! builder.go:2185 is the same algorithm): blocks `for.loop`, `for.body`,
//! `for.post`, `for.done` in that order, an outer cell plus a φ over
//! per-iteration cells, and — for a variable that does not escape — the cells
//! fused back into one. Before this guff-ssa built every such loop the
//! pre-go1.22 way (body, done, loop[, post]), so block numbers and register
//! numbers drifted, and a captured loop variable was one shared cell.
//!
//! `testdata/for_go122_v052/{F,DF}.txt` are `ssadump -build=F` / `-build=DF`
//! of `p.go`, x/tools v0.52.0 built with go1.27.1 (the `# Location` lines
//! dropped). The comparison strips the type column, the `:type` suffix of
//! constants and the `p.` qualifier, and leaves out the `; func` DebugRefs of
//! called functions (memory: ssadump-vs-guff-disasm-normalization).

use std::collections::BTreeMap;

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_ssa::builder::build_package;
use guff_ssa::create::{create_package, populate_package_members};
use guff_ssa::mode::BuilderMode;
use guff_ssa::print::disassemble_function;
use guff_ssa::program::Program;
use guff_types::{Checker, Config};

const SRC: &str = include_str!("testdata/for_go122_v052/p.go");
const UPSTREAM_F: &str = include_str!("testdata/for_go122_v052/F.txt");
const UPSTREAM_DF: &str = include_str!("testdata/for_go122_v052/DF.txt");

fn build_all(mode: BuilderMode) -> String {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", SRC.as_bytes(), Mode::NONE).expect("parse failed");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);
    let type_pkg_id = check.pkg;
    let mut prog = Program::new(mode, check.info, check.types, check.objects, check.packages);
    prog.set_fset(fset.clone());
    let ssa_pkg_id = create_package(&mut prog, type_pkg_id);
    populate_package_members(&mut prog, ssa_pkg_id, &[file.clone()]);
    build_package(&mut prog, ssa_pkg_id, &[file]);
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
    for t in [":*int", ":int", ":any", ":bool", ":func() int"] {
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
            let name = sig.split('(').next().unwrap_or(sig).to_string();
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
        let s = if upstream { strip_const_types(s).replace("p.", "") } else { s.to_string() };
        out.get_mut(c).unwrap().push(s);
    }
    out
}

fn assert_matches_upstream(mode: BuilderMode, upstream: &str, what: &str) {
    let want = functions(upstream, true);
    let got = functions(&build_all(mode), false);
    assert_eq!(want.len(), 26, "{what}: fixture functions");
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
fn test_for_go122_matches_ssadump_f_v052() {
    assert_matches_upstream(BuilderMode::default(), UPSTREAM_F, "-build=F");
}

#[test]
fn test_for_go122_matches_ssadump_df_v052() {
    assert_matches_upstream(BuilderMode::GLOBAL_DEBUG, UPSTREAM_DF, "-build=DF");
}

#[test]
fn test_for_go122_captured_var_gets_per_iteration_cells() {
    // The heart of go1.22 loops: a closure captures the iteration's own `i`
    // (a φ over `new int (i)` cells), not one cell shared by every iteration.
    let got = functions(&build_all(BuilderMode::default()), false);
    let capture = &got["capture"];
    assert_eq!(capture.iter().filter(|l| l.contains("= new int (i)")).count(), 2, "{capture:#?}");
    assert!(capture.iter().any(|l| l.contains("phi [0: t") && l.ends_with("#i")), "{capture:#?}");
    // A variable that does not escape is fused back into one lifted value.
    let simple = &got["simple"];
    assert!(!simple.iter().any(|l| l.contains("local int") || l.contains("new int")), "{simple:#?}");
}
