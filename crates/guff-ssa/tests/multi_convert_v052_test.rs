//! Conversions whose operand or destination is a type parameter.
//!
//! go/ssa's `emitConv` classifies a conversion per pair of type-set terms
//! (`underIs` over source and destination): when every pair is the same case
//! it emits that one instruction (`changetype int <- T` for `T ~int`), and a
//! mix of cases is a `MultiConvert` that prints the term cross product.
//! honnef go/ir v0.8.2 classifies the same way. guff-ssa compared the
//! constraint interfaces instead, so `int(x)` for `T ~int | ~int8` was a
//! `Convert` and for `T ~int` a `Convert` too. A conversion between struct
//! types that differ only in tags is a `changetype` (tags are ignored).
//!
//! Expected lines are `ssadump -build=F` of x/tools v0.52.0 (built with
//! go1.27.1), type column dropped and the `:type` suffix of constants dropped.
//! A line too long for the column keeps its type after a single space, in
//! ssadump and in guff alike (`[…] float64`).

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

type I interface{ ~int | ~int8 }
type F interface{ ~int | ~float64 }
type OnlyInt interface{ ~int }
type MyInt int
type Str interface{ ~string | ~[]byte }
type SA interface{ ~[]int | ~*[1]int }

func multi[T I](x T) int            { return int(x) }
func mixed[T F](x T) float64        { return float64(x) }
func single[T OnlyInt](x T) int     { return int(x) }
func toMy[T OnlyInt](x T) MyInt     { return MyInt(x) }
func fromInt[T I](x int) T          { return T(x) }
func tp2tp[T I, U F](x T) U         { return U(x) }
func str[T Str](x T) string         { return string(x) }
func strConst[T Str]() T            { return T("abc") }
func intConst[T I]() T              { return T(3) }
func sa[T ~[]int](x T) *[1]int      { return (*[1]int)(x) }
func mixSA[T ~[]int | ~[]int8](x T) []int8 { _ = x; return nil }
func idx[T I](a []int, i T) int     { return a[int(i)] }
func any1[T any](x T) any           { return any(x) }

type Tagged struct {
	X int `json:"x"`
}
type Plain struct{ X int }

func tags(a Tagged) Plain { return Plain(a) }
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
    ("multi", &["t0 = multiconvert int <- T (x) [int <- ~int | int <- ~int8]", "return t0"]),
    ("mixed", &["t0 = multiconvert float64 <- T (x) [float64 <- ~int | float64 <- ~float64] float64", "return t0"]),
    ("single", &["t0 = changetype int <- T (x)", "return t0"]),
    ("toMy", &["t0 = changetype MyInt <- T (x)", "return t0"]),
    ("fromInt", &["t0 = multiconvert T <- int (x) [~int <- int | ~int8 <- int]", "return t0"]),
    ("tp2tp", &["t0 = multiconvert U <- T (x) [~int <- ~int | ~float64 <- ~int | ~int <- ~int8 | ~float64 <- ~int8] U", "return t0"]),
    ("str", &["t0 = multiconvert string <- T (x) [string <- ~string | string <- ~[]byte] string", "return t0"]),
    ("strConst", &["t0 = multiconvert T <- string (\"abc\") [~string <- string | ~[]byte <- string] T", "return t0"]),
    ("intConst", &["t0 = multiconvert T <- int (3) [~int <- int | ~int8 <- int]", "return t0"]),
    ("sa", &["t0 = slice to array pointer *[1]int <- T (x)", "return t0"]),
    ("idx", &["t0 = multiconvert int <- T (i) [int <- ~int | int <- ~int8]", "t1 = &a[t0]", "t2 = *t1", "return t2"]),
    ("any1", &["t0 = changetype any <- T (x)", "return t0"]),
    // Struct tags are ignored (Go: `types.IdenticalIgnoreTags` in
    // `isValuePreserving`).
    ("tags", &["t0 = changetype Plain <- Tagged (a)", "return t0"]),
];

#[test]
fn type_param_conversions_match_ssadump() {
    let mut failures = Vec::new();
    for mode in [BuilderMode::default(), BuilderMode::GLOBAL_DEBUG] {
        for (name, want) in CASES {
            let got: Vec<String> = instrs(&build(SRC, name, mode))
                .into_iter()
                // GLOBAL_DEBUG adds DebugRefs, which ssadump -build=F omits.
                .filter(|l| !l.starts_with("; "))
                .collect();
            let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            if got != want {
                failures.push(format!("{name} ({mode:?}):\n  got  {got:?}\n  want {want:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
