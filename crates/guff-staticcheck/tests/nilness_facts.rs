//! The nilness fact (`honnef.co/go/tools/analysis/facts/nilness` v0.8.2)
//! against the `// want fnN:` annotations of upstream's own testdata, vendored
//! unchanged under `testdata/nilness/upstream-0.8.2/`.
//!
//! Every function with a `want` must export exactly that fact, and every
//! function without one must export none (upstream's `analysistest` fails on
//! an unexpected fact too). Each file is type-checked as its own package: the
//! three files share no declarations. `bytes`, `errors` and `io` are stubs
//! whose bodies panic; the facts of `errors.New` and `bytes.NewReader` come
//! from the std table, as upstream's comes from analysing
//! the real package.

mod support;

use std::collections::BTreeMap;
use std::sync::OnceLock;

use guff_analysis::passes::buildir;
use guff_analysis::passes::facts::{nilness_analyzer, NilnessFact, NilnessResult};
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};

use support::{assert_well_typed, run_analyzer, testdata, typecheck_with_deps};

/// Reports `name\tfact` at every function of the package that has a fact.
fn report_facts(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let ir = pass
        .result_of::<buildir::BuildIrResult>(buildir::analyzer())
        .ok_or("buildir")?;
    let res = pass
        .result_of::<NilnessResult>(nilness_analyzer())
        .ok_or("nilness")?;
    let prog = ir.prog.clone();
    if let Ok(want) = std::env::var("NILNESS_DUMP") {
        for &fid in ir.src_funcs_with_methods() {
            let f = prog.functions.get(fid);
            if want.split(',').any(|w| w == f.name) {
                eprintln!("{}", guff_ssa::print::disassemble_function(f, &prog));
            }
        }
    }
    let mut out = Vec::new();
    for (&obj, rets) in &res.m {
        let name = guff_analysis::code::type_func_name(
            &prog.type_arena,
            &prog.object_arena,
            &prog.package_arena,
            obj,
        );
        let name = name.rsplit('.').next().unwrap_or(&name).to_string();
        let fact = NilnessFact { rets: rets.clone() };
        out.push((obj.pos(&prog.object_arena), format!("{name}\t{fact}")));
    }
    for (pos, msg) in out {
        pass.reportf(pos, msg);
    }
    Ok(None)
}

fn reporter() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "nilness_fact_reporter",
        doc: "test only",
        url: "",
        run: report_facts as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer(), nilness_analyzer()],
        fact_types: vec![],
    })
}

/// `// want NAME:`PATTERN`` → (NAME, PATTERN). `// would want` lines are
/// upstream's wish list, not expectations.
fn wants(src: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in src.lines() {
        let Some(idx) = line.find("// want ") else { continue };
        let rest = &line[idx + "// want ".len()..];
        let Some((name, pat)) = rest.split_once(':') else { continue };
        let pat = pat.trim().trim_matches('`');
        out.insert(name.trim().to_string(), pat.to_string());
    }
    out
}

/// A tiny matcher for the regexps upstream writes: literal text with `\[`,
/// `\{`, `\}`, `\]` escapes, and `[^ ]+` / `[^}]+` (one or more of anything
/// but the given byte).
fn matches(pat: &str, s: &str) -> bool {
    fn go(p: &[u8], s: &[u8]) -> bool {
        if p.is_empty() {
            return s.is_empty();
        }
        if p.starts_with(b"[^") {
            let excl = p[2];
            assert_eq!(&p[3..5], b"]+", "unsupported pattern");
            let rest = &p[5..];
            let mut i = 0;
            while i < s.len() && s[i] != excl {
                i += 1;
                if go(rest, &s[i..]) {
                    return true;
                }
            }
            return false;
        }
        let (lit, rest) = if p[0] == b'\\' { (p[1], &p[2..]) } else { (p[0], &p[1..]) };
        !s.is_empty() && s[0] == lit && go(rest, &s[1..])
    }
    go(pat.as_bytes(), s.as_bytes())
}

/// Functions whose fact is known to differ from upstream. Recorded in
/// `docs/PHASE9-LEDGER.md` (staticcheck 0.8.2 #2). Each must *still* differ:
/// once one matches, the test fails so the entry gets removed.
const KNOWN_GAPS: &[(&str, &str)] = &[
    // DEFERRED in nilness.rs: honnef's TypeSwitch learns only through the
    // per-case Extract of a bound switch, and never from `case nil`. guff-ssa
    // lowers a type switch to comma-ok TypeAsserts and `x == nil`.
    ("ts1", "type switch: guff learns x != nil from the `case nil` test"),
    ("ts2", "type switch: guff misses x != nil inside a bound case"),
    // The rest are guff-ssa building a different body, not the port.
    // `type T *[5]int; return (T)(x)` inside the function: guff-ssa builds the
    // conversion to a function-local named type as a *call* of a nil value
    // (`t0 = nil(nil)`), so the result is {MaybeNil MaybeNil} and no fact is
    // exported. Upstream: SliceToArrayPointer → NeverNil (len 5) / the nil
    // slice → AlwaysNil (len 0).
    ("fn25", "local named type conversion built as a call"),
    ("fn26", "local named type conversion built as a call"),
    // `func fn29[T []int]() T { return T{} }`: guff-ssa's comp_lit does not
    // take the core type of a type parameter and returns the zero constant
    // (nil); upstream allocates the empty slice → NeverNil.
    ("fn29", "type-parameter composite literal is the zero constant"),
];

fn check(dir: &str, file: &str) {
    let dir = testdata(dir);
    let src = std::fs::read_to_string(dir.join(file)).expect("read");
    // upstream's `analysistest` loads the files in GOPATH mode, where a
    // `//go:build go1.17` line does not lower the language version below the
    // generics the same file uses; drop the constraint lines instead.
    let scratch = std::env::temp_dir().join(format!("guff-nilness-{}-{file}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("scratch dir");
    let copy = scratch.join(file);
    let body: String = src
        .lines()
        .filter(|l| !l.starts_with("//go:build") && !l.starts_with("// +build"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&copy, body).expect("write copy");
    let stubs: Vec<(&str, std::path::PathBuf)> = ["bytes", "errors", "io"]
        .into_iter()
        .map(|p| (p, testdata(&format!("nilness/stub/{p}/{p}.go"))))
        .collect();
    let deps: Vec<(&str, &std::path::Path)> = stubs.iter().map(|(p, f)| (*p, f.as_path())).collect();
    let pkg = typecheck_with_deps("example.com/Nilness", &copy, &deps);
    assert_well_typed(&pkg);
    let got: BTreeMap<String, String> = run_analyzer(reporter(), &pkg)
        .into_iter()
        .map(|m| {
            let (n, f) = m.split_once('\t').expect("tab");
            (n.to_string(), f.to_string())
        })
        .collect();
    let want = wants(&src);
    let mut errs = Vec::new();
    for (name, pat) in &want {
        if let Some((_, gap)) = KNOWN_GAPS.iter().find(|(n, _)| n == name) {
            // Still diverging (and only because of the SSA): once guff-ssa is
            // fixed this fires and the entry must go.
            let got_s = got.get(name).map(String::as_str);
            assert!(
                got_s.is_none_or(|f| !matches(pat, f)),
                "{name} now matches upstream — remove it from KNOWN_GAPS ({gap})"
            );
            continue;
        }
        match got.get(name) {
            Some(f) if matches(pat, f) => {}
            Some(f) => errs.push(format!("{name}: got {f:?}, want /{pat}/")),
            None => errs.push(format!("{name}: no fact, want /{pat}/")),
        }
    }
    for (name, gap) in KNOWN_GAPS {
        // A gap without a `want` is a fact upstream does not export.
        if src.contains(&format!("func {name}(")) && !want.contains_key(*name) {
            assert!(got.contains_key(*name), "{name} now matches upstream — remove it from KNOWN_GAPS ({gap})");
        }
    }
    for (name, f) in &got {
        if !want.contains_key(name) && !KNOWN_GAPS.iter().any(|(n, _)| n == name) {
            errs.push(format!("{name}: unexpected fact {f:?}"));
        }
    }
    assert!(errs.is_empty(), "{file}:\n{}", errs.join("\n"));
}

#[test]
fn pattern_matcher_handles_upstreams_regexps() {
    assert!(matches(r"nilness: \[\{[^ ]+ NeverNil\}\]", "nilness: [{MaybeNil NeverNil}]"));
    assert!(!matches(r"nilness: \[\{[^ ]+ NeverNil\}\]", "nilness: [{MaybeNil MaybeNil}]"));
    assert!(matches(
        r"nilness: \[\{[^ ]+ MaybeNil\} \{[^ ]+ NeverNil\} \{[^}]+ MaybeNil\}\]",
        "nilness: [{MaybeNil MaybeNil} {MaybeNil NeverNil} {MaybeNil MaybeNil}]"
    ));
}

#[test]
fn nilness_facts_match_upstream_testdata() {
    check("nilness/upstream-0.8.2", "Nilness.go");
}

#[test]
fn nilness_facts_match_upstream_testdata_go17() {
    check("nilness/upstream-0.8.2", "Nilness_go17.go");
}

#[test]
fn nilness_facts_match_upstream_testdata_go118() {
    check("nilness/upstream-0.8.2", "Nilness_go118.go");
}

/// `testdata/nilness/extra`: globals, map lookups, type assertions, φ merges
/// of interface values, Extract, closures, channels, recursion, a type
/// switch, stores and slicing — measured against upstream on the same file.
#[test]
fn nilness_facts_match_upstream_on_extra_shapes() {
    check("nilness/extra", "extra.go");
}
