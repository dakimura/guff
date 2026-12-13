//! Composite literals of type-parameter type (`T{1: 2}` with
//! `T ~map[int]int`).
//!
//! go/ssa's `builder.compLit` switches on `typeparams.CoreType(typ)`, so a
//! literal of type-parameter type is built like a literal of its core type:
//! `make T`, a `slicelit` array resliced to `T`, or field/index stores into a
//! `T` allocation. x/tools v0.52.0 and v0.53.0 print the same code for every
//! form below, and honnef go/ir v0.8.2 (staticcheck's IR) switches on
//! `typeutil.CoreType` the same way.
//!
//! Expected lines are `ssadump -build=F` / `-build=DF` of x/tools v0.53.0
//! (built with go1.27.1), type column dropped, `example.com/p.` dropped and
//! the `:int` suffix of constants dropped.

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

var sink any

type S struct{ a, b int }

func MapLit[T ~map[int]int]() T            { return T{1: 2} }
func MapEmpty[T ~map[int]int]() T          { return T{} }
func MapKV[K comparable, V any, T ~map[K]V](k K, v V) T { return T{k: v} }
func SliceLit[T ~[]int]() T                { return T{1, 2} }
func SliceIdx[T ~[]int]() T                { return T{3: 1} }
func SliceEmpty[T ~[]int]() T              { return T{} }
func ArrLit[T ~[2]int]() T                 { return T{1, 2} }
func ArrPartial[T ~[3]int]() T             { return T{1: 5} }
func StructKey[T ~struct{ a int }]() T     { return T{a: 1} }
func StructPos[T ~struct{ a int }]() T     { return T{1} }
func StructNamed[T S]() T                  { return T{a: 1, b: 2} }
func Nested[T ~map[int]int]() []T          { return []T{{1: 2}} }
func Addr[T ~[]int]() *T                   { return &T{4} }
func AddrStruct[T ~struct{ a int }]() *T   { return &T{a: 3} }
func Assign[T ~[3]int](x T) T              { x = T{x[2]}; return x }
func Escape[T ~struct{ a int }]()          { v := T{a: 1}; sink = &v }
func Inst() map[int]int                    { return MapLit[map[int]int]() }

type PS struct{ a int }

func PtrElem[P ~*PS]() []P             { return []P{{a: 1}} }
func PtrKey[P ~*PS]() map[P]int        { return map[P]int{{a: 2}: 1} }
func PtrEmpty[P ~*PS]() []P            { return []P{{}} }
func PtrArr[P ~*[2]int]() []P          { return []P{{1, 2}} }
func PtrAssign[P ~*PS](xs []P)         { xs[0] = P(&PS{a: 3}); sink = xs }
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
    ("MapLit", &["t0 = make T 1", "t0[1] = 2", "return t0"]),
    ("MapEmpty", &["t0 = make T 0", "return t0"]),
    ("MapKV", &["t0 = make T 1", "t0[k] = v", "return t0"]),
    ("SliceLit", &["t0 = new [2]int (slicelit)", "t1 = &t0[0]", "*t1 = 1", "t2 = &t0[1]", "*t2 = 2", "t3 = slice t0[:]", "return t3"]),
    ("SliceIdx", &["t0 = new [4]int (slicelit)", "t1 = &t0[3]", "*t1 = 1", "t2 = slice t0[:]", "return t2"]),
    ("SliceEmpty", &["t0 = new [0]int (slicelit)", "t1 = slice t0[:]", "return t1"]),
    ("ArrLit", &["t0 = local T (complit)", "t1 = &t0[0]", "*t1 = 1", "t2 = &t0[1]", "*t2 = 2", "t3 = *t0", "return t3"]),
    ("ArrPartial", &["t0 = local T (complit)", "t1 = &t0[1]", "*t1 = 5", "t2 = *t0", "return t2"]),
    ("StructKey", &["t0 = local T (complit)", "t1 = &t0.a [#0]", "*t1 = 1", "t2 = *t0", "return t2"]),
    ("StructPos", &["t0 = local T (complit)", "t1 = &t0.a [#0]", "*t1 = 1", "t2 = *t0", "return t2"]),
    ("StructNamed", &["t0 = local T (complit)", "t1 = &t0.a [#0]", "*t1 = 1", "t2 = &t0.b [#1]", "*t2 = 2", "t3 = *t0", "return t3"]),
    ("Nested", &["t0 = new [1]T (slicelit)", "t1 = &t0[0]", "t2 = make T 1", "t2[1] = 2", "*t1 = t2", "t3 = slice t0[:]", "return t3"]),
    ("Addr", &["t0 = new T (complit)", "t1 = new [1]int (slicelit)", "t2 = &t1[0]", "*t2 = 4", "t3 = slice t1[:]", "*t0 = t3", "return t0"]),
    ("AddrStruct", &["t0 = new T (complit)", "t1 = &t0.a [#0]", "*t1 = 3", "return t0"]),
    ("Assign", &["t0 = local T (x)", "*t0 = x", "t1 = local T (complit)", "t2 = &t1[0]", "t3 = &t0[2]", "t4 = *t3", "*t2 = t4", "t5 = *t1", "*t0 = t5", "t6 = *t0", "return t6"]),
    ("Escape", &["t0 = new T (v)", "t1 = local T (complit)", "t2 = &t1.a [#0]", "*t2 = 1", "t3 = *t1", "*t0 = t3", "t4 = make any <- *T (t0)", "*sink = t4", "return"]),
    ("Inst", &["t0 = MapLit[map[int]int]()", "return t0"]),
    ("PtrElem", &["t0 = new [1]P (slicelit)", "t1 = &t0[0]", "t2 = new PS (complit)", "t3 = &t2.a [#0]", "*t3 = 1", "t4 = changetype P <- *PS (t2)", "*t1 = t4", "t5 = slice t0[:]", "return t5"]),
    ("PtrKey", &["t0 = make map[P]int 1", "t1 = new PS (complit)", "t2 = &t1.a [#0]", "*t2 = 2", "t3 = changetype P <- *PS (t1)", "t0[t3] = 1", "return t0"]),
    ("PtrEmpty", &["t0 = new [1]P (slicelit)", "t1 = &t0[0]", "t2 = new PS (complit)", "t3 = changetype P <- *PS (t2)", "*t1 = t3", "t4 = slice t0[:]", "return t4"]),
    ("PtrArr", &["t0 = new [1]P (slicelit)", "t1 = &t0[0]", "t2 = new [2]int (complit)", "t3 = &t2[0]", "*t3 = 1", "t4 = &t2[1]", "*t4 = 2", "t5 = changetype P <- *[2]int (t2)", "*t1 = t5", "t6 = slice t0[:]", "return t6"]),
    ("PtrAssign", &["t0 = new PS (complit)", "t1 = &t0.a [#0]", "*t1 = 3", "t2 = changetype P <- *PS (t0)", "t3 = &xs[0]", "*t3 = t2", "t4 = make any <- []P (xs)", "*sink = t4", "return"]),
];

#[test]
fn type_param_composite_literals_match_ssadump_v053() {
    let mut failures = Vec::new();
    for mode in [BuilderMode::default(), BuilderMode::GLOBAL_DEBUG] {
        for (name, want) in CASES {
            let got: Vec<String> = instrs(&build(SRC, name, mode));
            let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            if got != want {
                failures.push(format!("{name} ({mode:?}):\n  got  {got:?}\n  want {want:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
}

const DEBUG_CASES: &[(&str, &[&str])] = &[
    ("MapLit", &["; *ast.CompositeLit @ 7:53 is t0", "; *ast.CompositeLit @ 7:53 is t0"]),
    ("MapEmpty", &["; *ast.CompositeLit @ 8:53 is t0", "; *ast.CompositeLit @ 8:53 is t0"]),
    ("MapKV", &["; var k K @ 9:68 is k", "; var v V @ 9:71 is v", "; *ast.CompositeLit @ 9:66 is t0", "; *ast.CompositeLit @ 9:66 is t0"]),
    ("SliceLit", &["; *ast.BasicLit @ 10:55 is 1", "; *ast.BasicLit @ 10:58 is 2", "; *ast.CompositeLit @ 10:53 is t3", "; *ast.CompositeLit @ 10:53 is t3"]),
    ("SliceIdx", &["; *ast.BasicLit @ 11:58 is 1", "; *ast.CompositeLit @ 11:53 is t2", "; *ast.CompositeLit @ 11:53 is t2"]),
    ("SliceEmpty", &["; *ast.CompositeLit @ 12:53 is t1", "; *ast.CompositeLit @ 12:53 is t1"]),
    ("ArrLit", &["; *ast.BasicLit @ 13:55 is 1", "; *ast.BasicLit @ 13:58 is 2", "; *ast.CompositeLit @ 13:53 is t3"]),
    ("ArrPartial", &["; *ast.BasicLit @ 14:58 is 5", "; *ast.CompositeLit @ 14:53 is t2"]),
    ("StructKey", &["; *ast.BasicLit @ 15:58 is 1", "; *ast.CompositeLit @ 15:53 is t2"]),
    ("StructPos", &["; *ast.BasicLit @ 16:55 is 1", "; *ast.CompositeLit @ 16:53 is t2"]),
    ("StructNamed", &["; *ast.BasicLit @ 17:58 is 1", "; *ast.BasicLit @ 17:64 is 2", "; *ast.CompositeLit @ 17:53 is t3"]),
    ("Nested", &["; *ast.CompositeLit @ 18:57 is t2", "; *ast.CompositeLit @ 18:57 is t2", "; *ast.CompositeLit @ 18:57 is t2", "; *ast.CompositeLit @ 18:53 is t3", "; *ast.CompositeLit @ 18:53 is t3"]),
    ("Addr", &["; *ast.BasicLit @ 19:56 is 4", "; *ast.CompositeLit @ 19:54 is t3", "; address of *ast.CompositeLit @ 19:54 is t0", "; *ast.UnaryExpr @ 19:53 is t0"]),
    ("AddrStruct", &["; *ast.BasicLit @ 20:59 is 3", "; address of *ast.CompositeLit @ 20:54 is t0", "; *ast.UnaryExpr @ 20:53 is t0"]),
    ("Assign", &["; address of var x T @ 21:52 is t0", "; *ast.IndexExpr @ 21:52 is t4", "; *ast.IndexExpr @ 21:52 is t4", "; *ast.CompositeLit @ 21:50 is t5", "; var x T @ 21:46 is t5", "; var x T @ 21:66 is t6"]),
    ("Escape", &["; *ast.BasicLit @ 22:56 is 1", "; *ast.CompositeLit @ 22:51 is t3", "; var v T @ 22:46 is t3", "; address of var v T @ 22:68 is t0", "; *ast.UnaryExpr @ 22:67 is t0", "; var sink any @ 22:60 is t4"]),
    ("Inst", &["; *ast.IndexExpr @ 23:53 is MapLit[map[int]int]", "; *ast.CallExpr @ 23:53 is t0"]),
    ("PtrElem", &["; *ast.BasicLit @ 27:57 is 1", "; address of *ast.CompositeLit @ 27:53 is t2", "; *ast.CompositeLit @ 27:53 is t2", "; *ast.CompositeLit @ 27:53 is t4", "; *ast.CompositeLit @ 27:49 is t5", "; *ast.CompositeLit @ 27:49 is t5"]),
    ("PtrKey", &["; *ast.BasicLit @ 28:63 is 2", "; address of *ast.CompositeLit @ 28:59 is t1", "; *ast.CompositeLit @ 28:59 is t1", "; *ast.CompositeLit @ 28:49 is t0", "; *ast.CompositeLit @ 28:49 is t0"]),
    ("PtrEmpty", &["; address of *ast.CompositeLit @ 29:53 is t2", "; *ast.CompositeLit @ 29:53 is t2", "; *ast.CompositeLit @ 29:53 is t3", "; *ast.CompositeLit @ 29:49 is t4", "; *ast.CompositeLit @ 29:49 is t4"]),
    ("PtrArr", &["; *ast.BasicLit @ 30:54 is 1", "; *ast.BasicLit @ 30:57 is 2", "; address of *ast.CompositeLit @ 30:53 is t2", "; *ast.CompositeLit @ 30:53 is t2", "; *ast.CompositeLit @ 30:53 is t5", "; *ast.CompositeLit @ 30:49 is t6", "; *ast.CompositeLit @ 30:49 is t6"]),
    ("PtrAssign", &["; var xs []P @ 31:42 is xs", "; *ast.BasicLit @ 31:59 is 3", "; address of *ast.CompositeLit @ 31:53 is t0", "; *ast.UnaryExpr @ 31:52 is t0", "; *ast.CallExpr @ 31:50 is t2", "; *ast.IndexExpr @ 31:42 is t2", "; var xs []P @ 31:71 is xs", "; var sink any @ 31:64 is t4"]),
];

#[test]
fn type_param_composite_literals_debug_refs_match_ssadump_v053() {
    let mut failures = Vec::new();
    for (name, want) in DEBUG_CASES {
        let got: Vec<String> = build(SRC, name, BuilderMode::GLOBAL_DEBUG)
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

/// buildir's modes (honnef go/ir order: buffered stores, in-place partial
/// arrays) build every form through the same core type: each literal's
/// stores are present and the `FieldAddr`s of a `T` print their field.
#[test]
fn type_param_composite_literals_build_under_buildir_modes() {
    let mode = BuilderMode::GLOBAL_DEBUG
        | BuilderMode::IR_COMPLIT_STOREBUF
        | BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS
        | BuilderMode::IR_LEN_CORE_TYPE;
    for (name, want) in CASES {
        let got = instrs(&build(SRC, name, mode));
        let stores = |v: &[String]| v.iter().filter(|l| l.starts_with('*') || l.contains("] = ")).count();
        let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        assert_eq!(stores(&got), stores(&want), "{name}: got {got:?}");
    }
    let asm = build(SRC, "StructNamed", mode);
    assert!(asm.contains("&t0.a [#0]") && asm.contains("&t0.b [#1]"), "{asm}");
}
