//! The arguments of a builtin are converted to the parameters of the signature
//! go/types recorded for the call, like those of any other call: a concrete
//! value passed to `panic`, or to a `delete` or `append` that takes interfaces,
//! is a `MakeInterface`.
//!
//! Expected lines are `ssadump -build=F` of x/tools v0.53.0 (built with
//! go1.27.5), type column and the `:type` suffix of constants dropped. An
//! `append` with elements is tested apart: go/ssa packs them into a slice, guff
//! keeps them as arguments. The `rundefers` of `deferPanic` is left out: guff
//! does not build that instruction. Its printer has no `...` for a spread either.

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
    let (prog, fid) = build_func(src, fname, mode);
    disassemble_function(prog.functions.get(fid), &prog)
}

fn build_func(src: &str, fname: &str, mode: BuilderMode) -> (Program, FuncId) {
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
    (prog, fid)
}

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

const SRC: &str = r#"
package p

type T struct{ f int }

type E struct{}

func (*E) Error() string { return "" }

func panicVal(t T) {
	panic(t)
}

func panicErr(err error) {
	panic(err)
}

func panicAny(e any) {
	panic(e)
}

func panicNil() {
	panic(nil)
}

func deferPanic(t T) {
	defer panic(t)
}

func deleteAny(m map[any]int, t T) {
	delete(m, t)
}

func deleteConst(m map[any]int) {
	delete(m, 1)
}

func deleteSame(m map[string]int, k string) {
	delete(m, k)
}

func spread(s []any, t []any) []any {
	return append(s, t...)
}

func spreadString(b []byte, s string) []byte {
	return append(b, s...)
}

func spreadNamed(s []int, t N) []int {
	return append(s, t...)
}

type N []int

func copyString(b []byte) int {
	return copy(b, "x")
}

func minConst(x uint8) uint8 {
	return min(x, 1)
}

func printVal(x int32, e error) {
	println(x, 1, e)
}

func deleteGen[K comparable, V any](m map[K]V, k K) {
	delete(m, k)
}

func appendElems(s []any, t T, n int) []any {
	return append(s, t, nil, n)
}
"#;

const CASES: &[(&str, &[&str])] = &[
    ("panicVal", &["t0 = make interface{} <- T (t)", "panic t0"]),
    ("panicErr", &["t0 = change interface interface{} <- error (err)", "panic t0"]),
    ("panicAny", &["panic e"]),
    ("panicNil", &["panic nil"]),
    ("deferPanic", &["t0 = make interface{} <- T (t)", "defer panic(t0)", "return"]),
    ("deleteAny", &["t0 = make any <- T (t)", "t1 = delete(m, t0)", "return"]),
    ("deleteConst", &["t0 = make any <- int (1)", "t1 = delete(m, t0)", "return"]),
    ("deleteSame", &["t0 = delete(m, k)", "return"]),
    ("spread", &["t0 = append(s, t)", "return t0"]),
    ("spreadString", &["t0 = append(b, s)", "return t0"]),
    ("spreadNamed", &["t0 = changetype []int <- N (t)", "t1 = append(s, t0)", "return t1"]),
    ("copyString", &["t0 = copy(b, \"x\")", "return t0"]),
    ("minConst", &["t0 = min(x, 1)", "return t0"]),
    ("printVal", &["t0 = println(x, 1, e)", "return"]),
    ("deleteGen", &["t0 = delete(m, k)", "return"]),
];

#[test]
fn builtin_arguments_are_converted_like_go_ssa() {
    for (fname, want) in CASES {
        assert_eq!(instrs(&build(SRC, fname, BuilderMode::default())), *want, "{fname}");
    }
}

#[test]
fn appended_elements_are_converted_to_the_element_type() {
    let got = instrs(&build(SRC, "appendElems", BuilderMode::default()));
    let want = [
        "t0 = make any <- T (t)",
        "t1 = make any <- int (n)",
        "t2 = append(s, t0, nil, t1)",
        "return t2",
    ];
    assert_eq!(got, want);
}
