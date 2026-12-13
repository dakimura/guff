//! Index expressions whose operand is a type parameter.
//!
//! x/tools v0.53.0 (golangci-lint 2.16.0) changed go/ssa's `indexType` for
//! type sets: the mode is now the **minimum** of the per-term modes within the
//! non-map chain `Value < ArrVar < Var` (v0.52.0's `meet` returned the
//! maximum despite its comment). So `~string | ~[]byte` is an `Index`
//! (ixValue) rather than `IndexAddr` + load, and `~[N]T | ~[]T` copies the
//! operand into a local and indexes its address (ixArrVar) rather than
//! indexing the value directly (ixVar). A map term makes the mode ixMap, and a
//! type set without specific terms is ixInvalid.
//!
//! Expected lines are `ssadump -build=F` of x/tools v0.53.0 (built with
//! go1.27.1), type column dropped and the `:type` suffix of constants dropped.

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

func StrBytesR[T ~string | ~[]byte](x T) byte { return x[1] }
func ArrSliceR[T ~[2]byte | ~[]byte](x T) byte { return x[1] }
func ArrSliceW[T ~[]byte | ~[2]byte](x T)      { x[1] = 0 }
func ArrSliceA[T ~[]byte | ~[2]byte](x T) *byte { return &x[1] }
func SlicePtrW[T ~[]byte | ~*[2]byte](x T)     { x[1] = 0 }
func SlicePtrR[T ~[]byte | ~*[2]byte](x T) byte { return x[1] }
func ArrPtrR[T ~[2]byte | ~*[2]byte](x T) byte  { return x[1] }
func ArrPtrW[T ~[2]byte | ~*[2]byte](x T)       { x[1] = 0 }
func AllR[T ~[2]byte | ~*[2]byte | ~[]byte](x T) byte { return x[1] }
func SliceR[T ~[]byte](x T) byte                { return x[1] }
func SliceW[T ~[]byte](x T)                     { x[1] = 0 }
func ArrR[T ~[2]byte](x T) byte                 { return x[1] }
func ArrW[T ~[2]byte](x T)                      { x[1] = 0 }
func StrR[T ~string](x T) byte                  { return x[1] }
func MapR[T ~map[int]byte](x T) byte            { return x[1] }
func MapW[T ~map[int]byte](x T)                 { x[1] = 0 }
func MapOK[T ~map[int]byte](x T) bool           { _, ok := x[1]; return ok }
func StrBytesCall[T ~string | ~[]byte](f func() T) byte { return f()[1] }
func ArrSliceCall[T ~[2]byte | ~[]byte](f func() T) byte { return f()[1] }
func ArrStrCall[T ~[2]byte | ~string](f func() T) byte { return f()[1] }
func ArrStrR[T ~[2]byte | ~string](x T) byte { return x[1] }
func ArrStrSliceR[T ~[2]byte | ~string | ~[]byte](x T) byte { return x[1] }
type C interface{ ~string | ~[]byte }
func NamedR[T C](x T) byte { return x[1] }
func CompR[T interface{ comparable; ~string | ~[2]byte }](x T) byte { return x[1] }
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
    ("StrBytesR", &["t0 = x[1]", "return t0"]),
    ("ArrSliceR", &["t0 = local T (x)", "*t0 = x", "t1 = &t0[1]", "t2 = *t1", "return t2"]),
    ("ArrSliceW", &["t0 = local T (x)", "*t0 = x", "t1 = &t0[1]", "*t1 = 0", "return"]),
    ("ArrSliceA", &["t0 = new T (x)", "*t0 = x", "t1 = &t0[1]", "return t1"]),
    ("SlicePtrW", &["t0 = &x[1]", "*t0 = 0", "return"]),
    ("SlicePtrR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("ArrPtrR", &["t0 = local T (x)", "*t0 = x", "t1 = &t0[1]", "t2 = *t1", "return t2"]),
    ("ArrPtrW", &["t0 = local T (x)", "*t0 = x", "t1 = &t0[1]", "*t1 = 0", "return"]),
    ("AllR", &["t0 = local T (x)", "*t0 = x", "t1 = &t0[1]", "t2 = *t1", "return t2"]),
    ("SliceR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("SliceW", &["t0 = &x[1]", "*t0 = 0", "return"]),
    ("ArrR", &["t0 = local T (x)", "*t0 = x", "t1 = &t0[1]", "t2 = *t1", "return t2"]),
    ("ArrW", &["t0 = local T (x)", "*t0 = x", "t1 = &t0[1]", "*t1 = 0", "return"]),
    ("StrR", &["t0 = x[1]", "return t0"]),
    ("MapR", &["t0 = x[1]", "return t0"]),
    ("MapW", &["x[1] = 0", "return"]),
    ("MapOK", &["t0 = x[1],ok", "t1 = extract t0 #0", "t2 = extract t0 #1", "return t2"]),
    ("StrBytesCall", &["t0 = f()", "t1 = t0[1]", "return t1"]),
    ("ArrSliceCall", &["t0 = f()", "t1 = t0[1]", "return t1"]),
    ("ArrStrCall", &["t0 = f()", "t1 = t0[1]", "return t1"]),
    ("ArrStrR", &["t0 = x[1]", "return t0"]),
    ("ArrStrSliceR", &["t0 = x[1]", "return t0"]),
    ("NamedR", &["t0 = x[1]", "return t0"]),
    ("CompR", &["t0 = x[1]", "return t0"]),
];

#[test]
fn type_param_index_matches_ssadump_v053() {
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
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
}

/// honnef go/ir v0.8.2 (staticcheck's IR) still folds the modes with a
/// `meet` that returns the maximum, as x/tools v0.52.0 did; `buildir` builds
/// under `IR_INDEX_MEET_MAX` to keep that shape. Expected lines are
/// `ssadump -build=F` of x/tools v0.52.0 (go/ir prints the same instructions
/// differently; the shapes are the same).
const CASES_MEET_MAX: &[(&str, &[&str])] = &[
    ("StrBytesR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("ArrSliceR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("ArrSliceW", &["t0 = &x[1]", "*t0 = 0", "return"]),
    ("ArrSliceA", &["t0 = &x[1]", "return t0"]),
    ("SlicePtrW", &["t0 = &x[1]", "*t0 = 0", "return"]),
    ("SlicePtrR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("ArrPtrR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("ArrPtrW", &["t0 = &x[1]", "*t0 = 0", "return"]),
    ("AllR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("SliceR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("SliceW", &["t0 = &x[1]", "*t0 = 0", "return"]),
    ("ArrR", &["t0 = local T (x)", "*t0 = x", "t1 = &t0[1]", "t2 = *t1", "return t2"]),
    ("ArrW", &["t0 = local T (x)", "*t0 = x", "t1 = &t0[1]", "*t1 = 0", "return"]),
    ("StrR", &["t0 = x[1]", "return t0"]),
    ("MapR", &["t0 = x[1]", "return t0"]),
    ("MapW", &["x[1] = 0", "return"]),
    ("MapOK", &["t0 = x[1],ok", "t1 = extract t0 #0", "t2 = extract t0 #1", "return t2"]),
    ("StrBytesCall", &["t0 = f()", "t1 = &t0[1]", "t2 = *t1", "return t2"]),
    ("ArrSliceCall", &["t0 = f()", "t1 = &t0[1]", "t2 = *t1", "return t2"]),
    ("ArrStrCall", &["t0 = f()", "t1 = t0[1]", "return t1"]),
    ("ArrStrR", &["t0 = x[1]", "return t0"]),
    ("ArrStrSliceR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("NamedR", &["t0 = &x[1]", "t1 = *t0", "return t1"]),
    ("CompR", &["t0 = x[1]", "return t0"]),
];

#[test]
fn type_param_index_meet_max_matches_ssadump_v052() {
    let mut failures = Vec::new();
    for base in [BuilderMode::default(), BuilderMode::GLOBAL_DEBUG] {
        let mode = base | BuilderMode::IR_INDEX_MEET_MAX;
        for (name, want) in CASES_MEET_MAX {
            let got: Vec<String> = instrs(&build(SRC, name, mode))
                .into_iter()
                .filter(|l| !l.starts_with("; "))
                .collect();
            let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            if got != want {
                failures.push(format!("{name} ({mode:?}):\n  got  {got:?}\n  want {want:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
}
