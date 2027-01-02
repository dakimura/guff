//! `LiftNotes::go_ssa_body`: a buildir program assigns a partial array literal
//! in place (honnef's go/ir), and keeps go/ssa's body next to it. The oracle is
//! the same source built without the buildir modes, which is go/ssa's form.

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_ssa::builder::build_package;
use guff_ssa::create::{create_package, populate_package_members};
use guff_ssa::member::MemberData;
use guff_ssa::mode::BuilderMode;
use guff_ssa::print::disassemble_function;
use guff_ssa::program::Program;
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

type Arr [3]int
type S struct{ f int }
type U struct{ f int }

func num() int
func cond() bool
func b2i(bool) int
func use(any)

func local() [3]int                 { x := [3]int{num()}; return x }
func reassigned(x [3]int) [3]int    { x = [3]int{num(), 2}; return x }
func selfRead(x [3]int) [3]int      { x = [3]int{x[2]}; return x }
func keyed() [3]int                 { var x = [3]int{1: num()}; return x }
func nested() [2][3]int             { x := [2][3]int{{num()}}; return x }
func nestedTwice() [2][2][3]int     { x := [2][2][3]int{{{num()}}}; return x }
func nestedFull() [2][1]int         { x := [2][1]int{{1}}; return x }
func inSlice() [][3]int             { return [][3]int{2: {num()}} }
func parallel(x, y [3]int) [3]int   { x, y = [3]int{y[0]}, [3]int{x[0]}; return x }
func sameTwice(x [3]int) [3]int     { x, x = [3]int{1}, [3]int{num()}; return x }
func conv() [3]any                  { x := [3]any{num(), "a"}; return x }
func convParallel() ([3]any, int)   { x, i := [3]any{num()}, num(); return x, i }
func named(x Arr) Arr               { x = [3]int{num()}; return x }
func zeroNamed() Arr                { var x Arr = [3]int{}; return x }
func zeroStruct(u U) U              { u = struct{ f int }{}; return u }
func through(p *[3]int)             { *p = [3]int{num()} }
func branch() [3]int                { x := [3]int{b2i(cond() && cond()), num()}; return x }
func phi(x [3]int) [3]int           { if cond() { x = [3]int{1} }; return x }
func loop(x [3]int) [3]int          { for cond() { x = [3]int{x[1]} }; return x }
func thenWritten(x [3]int)          { x = [3]int{1}; x[0] = 2 }
func sameAfter(x, y [3]int) [3]int  { x, x = y, [3]int{num()}; return x }
func sameZero(x, y Arr) Arr         { x, x = y, [3]int{}; return x }
func pointerElem() [3]*[3]Arr       { x := [3]*[3]Arr{{2: [3]int{}}}; return x }
func pointerElem2() [3]*[3][2]int   { x := [3]*[3][2]int{{2: {num()}}}; return x }
func namedElem() [2]Arr             { x := [2]Arr{1: [3]int{}}; return x }
func deadZero(x, y Arr) Arr         { if cond() { return y; x = [3]int{} }; y[0] = num(); x = y; var z Arr = [3]int{}; use(z); return x }
func dead(x [3]int)                 { return; x = [3]int{1} }
func free(x [3]int)                 { use(&x); x = [3]int{num()} }
"#;

const FUNCS: &[&str] = &[
    "local", "reassigned", "selfRead", "keyed", "nested", "nestedTwice", "nestedFull", "inSlice",
    "parallel", "sameTwice", "conv", "convParallel", "named", "zeroNamed", "zeroStruct", "through",
    "branch", "phi", "loop", "thenWritten", "free",
    "sameAfter", "sameZero", "pointerElem", "pointerElem2", "namedElem", "deadZero",
];

fn build(mode: BuilderMode) -> (Program, Box<dyn Fn(&Program, &str) -> guff_ssa::ids::FuncId>) {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", SRC.as_bytes(), Mode::NONE).expect("parse failed");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);
    let type_pkg_id = check.pkg;
    let mut prog = Program::new(mode, check.info, check.types, check.objects, check.packages);
    prog.set_fset(fset.clone());
    let pkg = create_package(&mut prog, type_pkg_id);
    populate_package_members(&mut prog, pkg, &[file.clone()]);
    build_package(&mut prog, pkg, &[file]);
    let find = move |prog: &Program, name: &str| match prog.packages.get(pkg).members.get(name) {
        Some(MemberData::Function(fid)) => *fid,
        other => panic!("expected {name} to be a Function member, got {other:?}"),
    };
    (prog, Box::new(find))
}

/// As the `buildir` pass sets it when unusedwrite is enabled; `GLOBAL_DEBUG` is
/// on only with some staticcheck checks.
fn buildir() -> BuilderMode {
    BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS
        | BuilderMode::IR_COMPLIT_STOREBUF
        | BuilderMode::KEEP_GO_SSA_BODY
}

/// The instruction lines, without the right-aligned type column.
fn instrs(asm: &str) -> Vec<String> {
    let lines = asm.lines().filter(|l| l.starts_with('\t')).map(str::trim);
    lines.map(|l| l.split("  ").next().unwrap().trim_end().to_string()).collect()
}

#[test]
fn go_ssa_body_matches_a_go_ssa_build() {
    check_bodies(buildir());
}

#[test]
fn go_ssa_body_matches_a_go_ssa_build_with_debug_refs() {
    check_bodies(buildir() | BuilderMode::GLOBAL_DEBUG);
}

fn check_bodies(mode: BuilderMode) {
    let (plain, plain_find) = build(BuilderMode::default());
    let (mut shared, shared_find) = build(mode);
    let mut bad = Vec::new();
    for name in FUNCS {
        let want = instrs(&disassemble_function(plain.functions.get(plain_find(&plain, name)), &plain));
        let fid = shared_find(&shared, name);
        let notes = shared.functions.get_mut(fid).lift_notes.as_mut();
        let mut body = notes
            .and_then(|n| n.go_ssa_body.take())
            .unwrap_or_else(|| panic!("{name} has no go/ssa body"));
        body.number_registers();
        let got = instrs(&disassemble_function(&body, &shared));
        if got != want {
            bad.push(format!("{name}:\nwant {want:#?}\ngot {got:#?}"));
        }
    }
    assert!(bad.is_empty(), "{} of {} differ:\n{}", bad.len(), FUNCS.len(), bad.join("\n"));
}

/// The shared body stays go/ir's, and the second one is only kept on request.
#[test]
fn shared_body_is_still_filled_in_place() {
    let (shared, find) = build(buildir());
    let asm = disassemble_function(shared.functions.get(find(&shared, "reassigned")), &shared);
    assert!(!asm.contains("(complit)"), "{asm}");
    for mode in [BuilderMode::default(), BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS] {
        let (prog, find) = build(mode);
        let f = prog.functions.get(find(&prog, "reassigned"));
        assert!(f.lift_notes.is_none(), "{mode:?} keeps two bodies");
    }
}
