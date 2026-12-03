//! `(T)(x)` is a conversion, whatever scope `T` is declared in.
//!
//! go/types records the `T` inside `(T)` in `Info.Types` as a type expression
//! (go1.27.1 typexpr.go: `case *ast.ParenExpr: return check.declaredType(e.X,
//! def)`, and `declaredType` calls `recordTypeAndValue`). guff-types recursed
//! through `typ_internal` and recorded only the `ParenExpr`, so the builder —
//! which unparens the callee and asks `IsType()` of what is inside — took
//! `(T)(x)` for a call of a nil function (`t0 = nil(x)`). `(*T)(x)` was never
//! affected: the `*` records its operand through `typ`.
//!
//! Expected lines are `ssadump -build=F` of x/tools v0.52.0 (built with
//! go1.27.1), type column dropped. One known difference is normalised: guff
//! has no `SliceToArrayPointer` and emits a `Convert` (DEFERRED in
//! `emit_conv`), so `slice to array pointer` reads `convert` here.

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_ssa::builder::build_package;
use guff_ssa::create::{create_package, populate_package_members};
use guff_ssa::ids::FuncId;
use guff_ssa::member::MemberData;
use guff_ssa::mode::BuilderMode;
use guff_ssa::print::disassemble_function;
use guff_ssa::program::Program;
use guff_types::{Checker, Config};

fn build(src: &str, fname: &str, mode: BuilderMode) -> String {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse failed");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);
    let type_pkg_id = check.pkg;
    let mut prog = Program::new(mode, check.info, check.types, check.objects, check.packages);
    prog.set_fset(fset.clone());
    let ssa_pkg_id = create_package(&mut prog, type_pkg_id);
    populate_package_members(&mut prog, ssa_pkg_id, &[file.clone()]);
    build_package(&mut prog, ssa_pkg_id, &[file]);
    let fid: FuncId = match prog.packages.get(ssa_pkg_id).members.get(fname) {
        Some(MemberData::Function(fid)) => *fid,
        other => panic!("expected {fname} to be a Function member, got {other:?}"),
    };
    disassemble_function(prog.functions.get(fid), &prog)
}

const SRC: &str = r#"package p

type G int

func parenPtr(x []int) *[5]int {
	type T *[5]int
	return (T)(x)
}

func bare(x []int) *[5]int {
	type T *[5]int
	return T(x)
}

func basic(i int) int {
	type T int
	return int(T(i))
}

func starPtr(x []int) *[0]int {
	type T [0]int
	ret := (*T)(x)
	return (*[0]int)(ret)
}

func shadow(i int) int {
	type G int64
	return int(G(i))
}

func inBlock(i int) int {
	{
		type T int
		return int(T(i))
	}
}

func alias(i int) int {
	type T = int8
	return int(T(i))
}
"#;

/// instrs returns the instruction lines of a function, with the
/// right-aligned type column stripped.
fn instrs(asm: &str) -> Vec<String> {
    asm.lines()
        .filter(|l| l.starts_with('\t') && !l.starts_with("\t;"))
        .map(|l| {
            let l = l.trim();
            match l.find("  ") {
                Some(i) => l[..i].trim_end().to_string(),
                None => l.to_string(),
            }
        })
        .collect()
}

const CASES: &[(&str, &[&str])] = &[
    (
        "parenPtr",
        &["t0 = convert T <- []int (x)", "t1 = changetype *[5]int <- T (t0)", "return t1"],
    ),
    (
        "bare",
        &["t0 = convert T <- []int (x)", "t1 = changetype *[5]int <- T (t0)", "return t1"],
    ),
    ("basic", &["t0 = changetype T <- int (i)", "t1 = changetype int <- T (t0)", "return t1"]),
    (
        "starPtr",
        &["t0 = convert *T <- []int (x)", "t1 = changetype *[0]int <- *T (t0)", "return t1"],
    ),
    ("shadow", &["t0 = convert G <- int (i)", "t1 = convert int <- G (t0)", "return t1"]),
    ("inBlock", &["t0 = changetype T <- int (i)", "t1 = changetype int <- T (t0)", "return t1"]),
    ("alias", &["t0 = convert T <- int (i)", "t1 = convert int <- T (t0)", "return t1"]),
];

#[test]
fn parenthesised_conversions_match_ssadump() {
    let mut failures = Vec::new();
    for mode in [BuilderMode::default(), BuilderMode::GLOBAL_DEBUG] {
        for (name, want) in CASES {
            let got = instrs(&build(SRC, name, mode));
            let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            if got != want {
                failures.push(format!("{name} ({mode:?}):\n  got  {got:?}\n  want {want:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
