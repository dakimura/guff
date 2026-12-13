//! `len`/`cap` of an array, a pointer to an array, or a type parameter
//! whose terms are those.
//!
//! go/ssa folds `len(x)`/`cap(x)` to a constant when the length is known from
//! the type, still evaluating `x` for its effects (`builder.builtin`). x/tools
//! v0.53.0 (golangci-lint 2.16.0) decides that with `arrayLen`: every term of
//! the type set of `x`'s type, pointers stripped, is an array of one length.
//! v0.52.0 — and honnef go/ir v0.8.2, staticcheck's IR — instead require the
//! core type of the dereferenced type to be an array, so a type set mixing
//! `[N]T` and `*[N]T`, or arrays of one length with different elements, is
//! left as a `len` call there. (A `len` with no call or receive in its
//! operand is a go/types constant and never reaches the builder.)
//!
//! Expected lines are `ssadump -build=F` of x/tools v0.53.0 and v0.52.0
//! (built with go1.27.1), type column dropped and the `:type` suffix of
//! constants dropped.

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

type A [3]int
type PA *[3]int

func f() [3]int  { return [3]int{} }
func g() *[3]int { return nil }
func h() []int   { return nil }
func s() string  { return "" }
func pa() PA     { return nil }
func an() A      { return A{} }

func LenCall() int            { return len(f()) }
func CapCall() int            { return cap(f()) }
func LenPtrCall() int         { return len(g()) }
func CapPtrCall() int         { return cap(g()) }
func LenNamedPtrCall() int    { return len(pa()) }
func LenNamedCall() int       { return len(an()) }
func LenRecv(c chan [3]int) int { return len(<-c) }
func LenSliceCall() int       { return len(h()) }
func CapSliceCall() int       { return cap(h()) }
func LenStrCall() int         { return len(s()) }
func LenSlice(x []int) int    { return len(x) }
func LenMap(x map[int]int) int { return len(x) }
func LenChan(x chan int) int  { return len(x) }

func TArr[T ~[3]int](x T) int                     { return len(x) }
func TCapArr[T ~[3]int](x T) int                  { return cap(x) }
func TPtr[T ~*[3]int](x T) int                    { return len(x) }
func TCapPtr[T ~*[3]int](x T) int                 { return cap(x) }
func TArrPtr[T ~[3]int | ~*[3]int](x T) int       { return len(x) }
func TArrArr4[T ~[3]int | ~[4]int](x T) int       { return len(x) }
func TArrSlice[T ~[3]int | ~[]int](x T) int       { return len(x) }
func TArrElem[T ~[3]int | ~[3]int8](x T) int      { return len(x) }
func TNamed[T A | *A](x T) int                    { return len(x) }
func TNamedPtr[T PA](x T) int                     { return len(x) }
func TComp[T interface{ comparable; ~[3]int }](x T) int { return len(x) }
func TSlice[T ~[]int](x T) int                    { return len(x) }
func TStr[T ~string | ~[]byte](x T) int           { return len(x) }
func TCall[T ~[3]int](k func() T) int             { return len(k()) }
func TCallMix[T ~[3]int | ~*[3]int](k func() T) int { return cap(k()) }
type C interface{ ~[3]int | ~*[3]int }
func TNamedC[T C](x T) int                        { return len(x) }
func TArr2[T ~[2][3]int](x T) int                 { return len(x[0]) }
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
    ("LenCall", &["t0 = f()", "return 3"]),
    ("CapCall", &["t0 = f()", "return 3"]),
    ("LenPtrCall", &["t0 = g()", "return 3"]),
    ("CapPtrCall", &["t0 = g()", "return 3"]),
    ("LenNamedPtrCall", &["t0 = pa()", "return 3"]),
    ("LenNamedCall", &["t0 = an()", "return 3"]),
    ("LenRecv", &["t0 = <-c", "return 3"]),
    ("LenSliceCall", &["t0 = h()", "t1 = len(t0)", "return t1"]),
    ("CapSliceCall", &["t0 = h()", "t1 = cap(t0)", "return t1"]),
    ("LenStrCall", &["t0 = s()", "t1 = len(t0)", "return t1"]),
    ("LenSlice", &["t0 = len(x)", "return t0"]),
    ("LenMap", &["t0 = len(x)", "return t0"]),
    ("LenChan", &["t0 = len(x)", "return t0"]),
    ("TArr", &["return 3"]),
    ("TCapArr", &["return 3"]),
    ("TPtr", &["return 3"]),
    ("TCapPtr", &["return 3"]),
    ("TArrPtr", &["return 3"]),
    ("TArrArr4", &["t0 = len(x)", "return t0"]),
    ("TArrSlice", &["t0 = len(x)", "return t0"]),
    ("TArrElem", &["return 3"]),
    ("TNamed", &["return 3"]),
    ("TNamedPtr", &["return 3"]),
    ("TComp", &["return 3"]),
    ("TSlice", &["t0 = len(x)", "return t0"]),
    ("TStr", &["t0 = len(x)", "return t0"]),
    ("TCall", &["t0 = k()", "return 3"]),
    ("TCallMix", &["t0 = k()", "return 3"]),
    ("TNamedC", &["return 3"]),
    ("TArr2", &["return 3"]),
];

/// x/tools v0.52.0's `CoreType(Deref(t))` check, which honnef go/ir v0.8.2
/// shares; `buildir` builds under `IR_LEN_CORE_TYPE` to keep it.
const CASES_CORE_TYPE: &[(&str, &[&str])] = &[
    ("LenCall", &["t0 = f()", "return 3"]),
    ("CapCall", &["t0 = f()", "return 3"]),
    ("LenPtrCall", &["t0 = g()", "return 3"]),
    ("CapPtrCall", &["t0 = g()", "return 3"]),
    ("LenNamedPtrCall", &["t0 = pa()", "return 3"]),
    ("LenNamedCall", &["t0 = an()", "return 3"]),
    ("LenRecv", &["t0 = <-c", "return 3"]),
    ("LenSliceCall", &["t0 = h()", "t1 = len(t0)", "return t1"]),
    ("CapSliceCall", &["t0 = h()", "t1 = cap(t0)", "return t1"]),
    ("LenStrCall", &["t0 = s()", "t1 = len(t0)", "return t1"]),
    ("LenSlice", &["t0 = len(x)", "return t0"]),
    ("LenMap", &["t0 = len(x)", "return t0"]),
    ("LenChan", &["t0 = len(x)", "return t0"]),
    ("TArr", &["return 3"]),
    ("TCapArr", &["return 3"]),
    ("TPtr", &["return 3"]),
    ("TCapPtr", &["return 3"]),
    ("TArrPtr", &["t0 = len(x)", "return t0"]),
    ("TArrArr4", &["t0 = len(x)", "return t0"]),
    ("TArrSlice", &["t0 = len(x)", "return t0"]),
    ("TArrElem", &["t0 = len(x)", "return t0"]),
    ("TNamed", &["t0 = len(x)", "return t0"]),
    ("TNamedPtr", &["return 3"]),
    ("TComp", &["return 3"]),
    ("TSlice", &["t0 = len(x)", "return t0"]),
    ("TStr", &["t0 = len(x)", "return t0"]),
    ("TCall", &["t0 = k()", "return 3"]),
    ("TCallMix", &["t0 = k()", "t1 = cap(t0)", "return t1"]),
    ("TNamedC", &["t0 = len(x)", "return t0"]),
    ("TArr2", &["return 3"]),
];

fn check(cases: &[(&str, &[&str])], modes: &[BuilderMode]) {
    let mut failures = Vec::new();
    for &mode in modes {
        for (name, want) in cases {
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

#[test]
fn len_cap_of_arrays_match_ssadump_v053() {
    check(CASES, &[BuilderMode::default(), BuilderMode::GLOBAL_DEBUG]);
}

#[test]
fn len_cap_of_arrays_under_core_type_match_ssadump_v052() {
    let ir = BuilderMode::IR_LEN_CORE_TYPE;
    check(CASES_CORE_TYPE, &[ir, BuilderMode::GLOBAL_DEBUG | ir]);
}

/// The DebugRefs of `ssadump -build=DF` (x/tools v0.53.0), function-reference
/// lines dropped (their format differs). go/ssa records the folded constant
/// for the `len`/`cap` call itself, after the operand's own DebugRef.
const DEBUG_CASES: &[(&str, &[&str])] = &[
    ("LenCall", &["; *ast.CallExpr @ 13:44 is t0", "; *ast.CallExpr @ 13:40 is 3"]),
    ("CapCall", &["; *ast.CallExpr @ 14:44 is t0", "; *ast.CallExpr @ 14:40 is 3"]),
    ("LenPtrCall", &["; *ast.CallExpr @ 15:44 is t0", "; *ast.CallExpr @ 15:40 is 3"]),
    ("CapPtrCall", &["; *ast.CallExpr @ 16:44 is t0", "; *ast.CallExpr @ 16:40 is 3"]),
    ("LenNamedPtrCall", &["; *ast.CallExpr @ 17:44 is t0", "; *ast.CallExpr @ 17:40 is 3"]),
    ("LenNamedCall", &["; *ast.CallExpr @ 18:44 is t0", "; *ast.CallExpr @ 18:40 is 3"]),
    ("LenRecv", &["; var c chan [3]int @ 19:48 is c", "; *ast.UnaryExpr @ 19:46 is t0", "; *ast.CallExpr @ 19:42 is 3"]),
    ("LenSliceCall", &["; *ast.CallExpr @ 20:44 is t0", "; *ast.CallExpr @ 20:40 is t1"]),
    ("CapSliceCall", &["; *ast.CallExpr @ 21:44 is t0", "; *ast.CallExpr @ 21:40 is t1"]),
    ("LenStrCall", &["; *ast.CallExpr @ 22:44 is t0", "; *ast.CallExpr @ 22:40 is t1"]),
    ("LenSlice", &["; var x []int @ 23:44 is x", "; *ast.CallExpr @ 23:40 is t0"]),
    ("LenMap", &["; var x map[int]int @ 24:45 is x", "; *ast.CallExpr @ 24:41 is t0"]),
    ("LenChan", &["; var x chan int @ 25:44 is x", "; *ast.CallExpr @ 25:40 is t0"]),
    ("TArr", &["; var x T @ 27:64 is x", "; *ast.CallExpr @ 27:60 is 3"]),
    ("TCapArr", &["; var x T @ 28:64 is x", "; *ast.CallExpr @ 28:60 is 3"]),
    ("TPtr", &["; var x T @ 29:64 is x", "; *ast.CallExpr @ 29:60 is 3"]),
    ("TCapPtr", &["; var x T @ 30:64 is x", "; *ast.CallExpr @ 30:60 is 3"]),
    ("TArrPtr", &["; var x T @ 31:64 is x", "; *ast.CallExpr @ 31:60 is 3"]),
    ("TArrArr4", &["; var x T @ 32:64 is x", "; *ast.CallExpr @ 32:60 is t0"]),
    ("TArrSlice", &["; var x T @ 33:64 is x", "; *ast.CallExpr @ 33:60 is t0"]),
    ("TArrElem", &["; var x T @ 34:64 is x", "; *ast.CallExpr @ 34:60 is 3"]),
    ("TNamed", &["; var x T @ 35:64 is x", "; *ast.CallExpr @ 35:60 is 3"]),
    ("TNamedPtr", &["; var x T @ 36:64 is x", "; *ast.CallExpr @ 36:60 is 3"]),
    ("TComp", &["; var x T @ 37:70 is x", "; *ast.CallExpr @ 37:66 is 3"]),
    ("TSlice", &["; var x T @ 38:64 is x", "; *ast.CallExpr @ 38:60 is t0"]),
    ("TStr", &["; var x T @ 39:64 is x", "; *ast.CallExpr @ 39:60 is t0"]),
    ("TCall", &["; var k func() T @ 40:64 is k", "; *ast.CallExpr @ 40:64 is t0", "; *ast.CallExpr @ 40:60 is 3"]),
    ("TCallMix", &["; var k func() T @ 41:66 is k", "; *ast.CallExpr @ 41:66 is t0", "; *ast.CallExpr @ 41:62 is 3"]),
    ("TNamedC", &["; var x T @ 43:64 is x", "; *ast.CallExpr @ 43:60 is 3"]),
    ("TArr2", &[]),
];

/// As [`DEBUG_CASES`], x/tools v0.52.0 (go/ir's shapes).
const DEBUG_CASES_CORE_TYPE: &[(&str, &[&str])] = &[
    ("LenCall", &["; *ast.CallExpr @ 13:44 is t0", "; *ast.CallExpr @ 13:40 is 3"]),
    ("CapCall", &["; *ast.CallExpr @ 14:44 is t0", "; *ast.CallExpr @ 14:40 is 3"]),
    ("LenPtrCall", &["; *ast.CallExpr @ 15:44 is t0", "; *ast.CallExpr @ 15:40 is 3"]),
    ("CapPtrCall", &["; *ast.CallExpr @ 16:44 is t0", "; *ast.CallExpr @ 16:40 is 3"]),
    ("LenNamedPtrCall", &["; *ast.CallExpr @ 17:44 is t0", "; *ast.CallExpr @ 17:40 is 3"]),
    ("LenNamedCall", &["; *ast.CallExpr @ 18:44 is t0", "; *ast.CallExpr @ 18:40 is 3"]),
    ("LenRecv", &["; var c chan [3]int @ 19:48 is c", "; *ast.UnaryExpr @ 19:46 is t0", "; *ast.CallExpr @ 19:42 is 3"]),
    ("LenSliceCall", &["; *ast.CallExpr @ 20:44 is t0", "; *ast.CallExpr @ 20:40 is t1"]),
    ("CapSliceCall", &["; *ast.CallExpr @ 21:44 is t0", "; *ast.CallExpr @ 21:40 is t1"]),
    ("LenStrCall", &["; *ast.CallExpr @ 22:44 is t0", "; *ast.CallExpr @ 22:40 is t1"]),
    ("LenSlice", &["; var x []int @ 23:44 is x", "; *ast.CallExpr @ 23:40 is t0"]),
    ("LenMap", &["; var x map[int]int @ 24:45 is x", "; *ast.CallExpr @ 24:41 is t0"]),
    ("LenChan", &["; var x chan int @ 25:44 is x", "; *ast.CallExpr @ 25:40 is t0"]),
    ("TArr", &["; var x T @ 27:64 is x", "; *ast.CallExpr @ 27:60 is 3"]),
    ("TCapArr", &["; var x T @ 28:64 is x", "; *ast.CallExpr @ 28:60 is 3"]),
    ("TPtr", &["; var x T @ 29:64 is x", "; *ast.CallExpr @ 29:60 is 3"]),
    ("TCapPtr", &["; var x T @ 30:64 is x", "; *ast.CallExpr @ 30:60 is 3"]),
    ("TArrPtr", &["; var x T @ 31:64 is x", "; *ast.CallExpr @ 31:60 is t0"]),
    ("TArrArr4", &["; var x T @ 32:64 is x", "; *ast.CallExpr @ 32:60 is t0"]),
    ("TArrSlice", &["; var x T @ 33:64 is x", "; *ast.CallExpr @ 33:60 is t0"]),
    ("TArrElem", &["; var x T @ 34:64 is x", "; *ast.CallExpr @ 34:60 is t0"]),
    ("TNamed", &["; var x T @ 35:64 is x", "; *ast.CallExpr @ 35:60 is t0"]),
    ("TNamedPtr", &["; var x T @ 36:64 is x", "; *ast.CallExpr @ 36:60 is 3"]),
    ("TComp", &["; var x T @ 37:70 is x", "; *ast.CallExpr @ 37:66 is 3"]),
    ("TSlice", &["; var x T @ 38:64 is x", "; *ast.CallExpr @ 38:60 is t0"]),
    ("TStr", &["; var x T @ 39:64 is x", "; *ast.CallExpr @ 39:60 is t0"]),
    ("TCall", &["; var k func() T @ 40:64 is k", "; *ast.CallExpr @ 40:64 is t0", "; *ast.CallExpr @ 40:60 is 3"]),
    ("TCallMix", &["; var k func() T @ 41:66 is k", "; *ast.CallExpr @ 41:66 is t0", "; *ast.CallExpr @ 41:62 is t1"]),
    ("TNamedC", &["; var x T @ 43:64 is x", "; *ast.CallExpr @ 43:60 is t0"]),
    ("TArr2", &[]),
];

fn check_debug(cases: &[(&str, &[&str])], mode: BuilderMode) {
    let mut failures = Vec::new();
    for (name, want) in cases {
        let got: Vec<String> = build(SRC, name, mode)
            .lines()
            .filter(|l| l.starts_with("\t; ") && !l.starts_with("\t; func "))
            .map(|l| {
                let l = l.trim();
                match l.find("  ") {
                    Some(i) => l[..i].trim_end().to_string(),
                    None => l.to_string(),
                }
            })
            .collect();
        let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        if got != want {
            failures.push(format!("{name}:\n  got  {got:?}\n  want {want:?}"));
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn len_cap_of_arrays_debug_refs_match_ssadump_v053() {
    check_debug(DEBUG_CASES, BuilderMode::GLOBAL_DEBUG);
}

#[test]
fn len_cap_of_arrays_debug_refs_under_core_type_match_ssadump_v052() {
    check_debug(DEBUG_CASES_CORE_TYPE, BuilderMode::GLOBAL_DEBUG | BuilderMode::IR_LEN_CORE_TYPE);
}

/// Other values the builder folds to a constant itself — conversions of
/// `nil` — get a DebugRef in go/ssa too; only expressions go/types folded
/// return before it. `ssadump -build=DF` of x/tools v0.53.0, the `:type`
/// suffix dropped.
const SRC_NIL: &str = r#"package p

type E error
type S struct{ a int }

func NilSlice() []int        { return []int(nil) }
func NilPtr() *int           { return (*int)(nil) }
func NilNamed() E            { return E(nil) }
func NilAny() any            { return any(nil) }
func NilMap() map[int]int    { m := map[int]int(nil); return m }
func ZeroLit() S             { return S{} }
func ArrLit() [2]int         { return [2]int{} }
func NilFunc() func()        { return (func())(nil) }
func NilAssign() (x []int)   { x = nil; return }
func NilArg(f func([]int))   { f(nil) }
func NilCmp(p *int) bool     { return p == nil }
func ConstVar() int          { const c = 3; v := c; return v }
"#;

const DEBUG_CASES_NIL: &[(&str, &[&str])] = &[
    ("NilSlice", &["; *ast.CallExpr @ 6:39 is nil"]),
    ("NilPtr", &["; *ast.CallExpr @ 7:39 is nil"]),
    ("NilNamed", &["; *ast.CallExpr @ 8:39 is nil"]),
    ("NilAny", &["; *ast.CallExpr @ 9:39 is nil"]),
    ("NilMap", &["; *ast.CallExpr @ 10:37 is nil", "; var m map[int]int @ 10:32 is nil", "; var m map[int]int @ 10:62 is nil"]),
    ("ZeroLit", &["; *ast.CompositeLit @ 11:39 is S{}"]),
    ("ArrLit", &["; *ast.CompositeLit @ 12:39 is [2]int{}"]),
    ("NilFunc", &["; *ast.CallExpr @ 13:39 is nil"]),
    ("NilAssign", &["; var x []int @ 14:32 is nil"]),
    ("NilArg", &["; var f func([]int) @ 15:32 is f", "; *ast.CallExpr @ 15:32 is t0"]),
    ("NilCmp", &["; var p *int @ 16:39 is p", "; *ast.BinaryExpr @ 16:39 is t0"]),
    ("ConstVar", &["; var v int @ 17:45 is 3", "; var v int @ 17:60 is 3"]),
];

#[test]
fn builder_folded_constants_get_debug_refs_like_ssadump_v053() {
    let mut failures = Vec::new();
    for (name, want) in DEBUG_CASES_NIL {
        let got: Vec<String> = build(SRC_NIL, name, BuilderMode::GLOBAL_DEBUG)
            .lines()
            .filter(|l| l.starts_with("\t; ") && !l.starts_with("\t; func "))
            .map(|l| l.trim().to_string())
            .collect();
        let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        if got != want {
            failures.push(format!("{name}:\n  got  {got:?}\n  want {want:?}"));
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
}
