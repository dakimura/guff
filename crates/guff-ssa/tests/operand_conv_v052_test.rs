//! Implicit conversions of statement operands: `x op= y`, `x++`, sends, map
//! keys and values, and `range n`.
//!
//! go/ssa routes every one of them through `emitConv` (`emitArith` for the
//! assignment operations), so a constant stays a constant of the destination
//! type and a concrete value stored where an interface is expected is a
//! `MakeInterface`. guff-ssa used `emitTypeCoercion` — which go/ssa keeps for
//! synthetic wrappers — and emitted a `ChangeType` for all of them.
//!
//! Expected lines are `ssadump -build=F` of x/tools v0.52.0 (built with
//! go1.27.5), type column dropped. guff's printer omits the `:type` suffix of
//! constants, so their types are checked by the second test.

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_ssa::builder::build_package;
use guff_ssa::create::{create_package, populate_package_members};
use guff_ssa::ids::FuncId;
use guff_ssa::instr::InstrData;
use guff_ssa::member::MemberData;
use guff_ssa::mode::BuilderMode;
use guff_ssa::print::disassemble_function;
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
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

type E struct{}

func (*E) Error() string { return "" }

type N uint16

func shrAssign(x uint64) uint64 {
	x >>= 8
	return x
}

func shlVar(x uint64, n int) uint64 {
	x <<= n
	return x
}

func shlTyped(x uint64) uint64 {
	const c uint8 = 3
	x <<= c
	return x
}

func inc(x uint16) uint16 {
	x++
	return x
}

func decNamed(x N) N {
	x--
	return x
}

func addFloat(x float64) float64 {
	x += 1
	return x
}

func addString(s string) string {
	s += "a"
	return s
}

func incField(p *struct{ n uint32 }) {
	p.n++
}

func incGen[T ~int8 | ~int16](x T) T {
	x++
	return x
}

func send(ch chan error, e *E) {
	ch <- e
}

func sendNil(ch chan error) {
	ch <- nil
}

func sendConst(ch chan any) {
	ch <- 1
}

func sendDir(ch chan (<-chan int), c chan int) {
	ch <- c
}

func sel(ch chan error, e *E) {
	select {
	case ch <- e:
	}
}

func selShort(ch chan bool, a, b bool) {
	select {
	case ch <- a && b:
	}
}

func mapStore(m map[any]error, k string, e *E) {
	m[k] = e
}

func mapLoad(m map[any]int, k string) int {
	return m[k]
}

func mapLoadOk(m map[any]int) bool {
	_, ok := m["k"]
	return ok
}

func mapLit(k string, e *E) map[any]error {
	return map[any]error{k: e, 1: nil}
}

func rangeUint(n uint8) {
	for range n {
	}
}

func rangeConst() {
	for range 3 {
	}
}
"#;

const CASES: &[(&str, &[&str])] = &[
    (
        "shrAssign",
        &["t0 = x >> 8", "return t0"],
    ),
    (
        "shlVar",
        &["t0 = x << n", "return t0"],
    ),
    (
        "shlTyped",
        &["t0 = x << 3", "return t0"],
    ),
    (
        "inc",
        &["t0 = x + 1", "return t0"],
    ),
    (
        "decNamed",
        &["t0 = x - 1", "return t0"],
    ),
    (
        "addFloat",
        &["t0 = x + 1", "return t0"],
    ),
    (
        "addString",
        &["t0 = s + \"a\"", "return t0"],
    ),
    (
        "incField",
        &["t0 = &p.n [#0]", "t1 = *t0", "t2 = t1 + 1", "t3 = &p.n [#0]", "*t3 = t2", "return"],
    ),
    (
        "incGen",
        &["t0 = x + 1", "return t0"],
    ),
    (
        "send",
        &["t0 = make error <- *E (e)", "send ch <- t0", "return"],
    ),
    (
        "sendNil",
        &["send ch <- nil", "return"],
    ),
    (
        "sendConst",
        &["t0 = make any <- int (1)", "send ch <- t0", "return"],
    ),
    (
        "sendDir",
        &["t0 = changetype <-chan int <- chan int (c)", "send ch <- t0", "return"],
    ),
    (
        "sel",
        &["t0 = make error <- *E (e)", "send ch <- t0", "return"],
    ),
    (
        "selShort",
        &["if a goto 1 else 2", "jump 2", "t0 = phi [0: false, 1: b] #&&", "send ch <- t0", "return"],
    ),
    (
        "mapStore",
        &["t0 = make any <- string (k)", "t1 = make error <- *E (e)", "m[t0] = t1", "return"],
    ),
    (
        "mapLoad",
        &["t0 = make any <- string (k)", "t1 = m[t0]", "return t1"],
    ),
    (
        "mapLoadOk",
        &["t0 = make any <- string (\"k\")", "t1 = m[t0],ok", "t2 = extract t1 #0", "t3 = extract t1 #1", "return t3"],
    ),
    (
        "mapLit",
        &["t0 = make map[any]error 2", "t1 = make any <- string (k)", "t2 = make error <- *E (e)", "t0[t1] = t2", "t3 = make any <- int (1)", "t0[t3] = nil", "return t0"],
    ),
    (
        "rangeUint",
        &["t0 = 0 < n", "if t0 goto 1 else 2", "t1 = phi [0: 0, 1: t2] #rangeint.iter", "t2 = t1 + 1", "t3 = t2 < n", "if t3 goto 1 else 2", "return"],
    ),
    (
        "rangeConst",
        &["t0 = 0 < 3", "if t0 goto 1 else 2", "t1 = phi [0: 0, 1: t2] #rangeint.iter", "t2 = t1 + 1", "t3 = t2 < 3", "if t3 goto 1 else 2", "return"],
    ),
];

#[test]
fn operand_conversions_match_ssadump() {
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

/// The constant operand is typed as in ssadump: the location's type, except a
/// shift count, which keeps its own type and is `uint` when it has none.
#[test]
fn constant_operands_have_the_destination_type() {
    for (name, want) in [
        ("shrAssign", "uint"),
        ("shlTyped", "uint8"),
        ("inc", "uint16"),
        ("decNamed", "N"),
        ("addFloat", "float64"),
        ("addString", "string"),
        ("incField", "uint32"),
        ("incGen", "T"),
        ("rangeUint", "uint8"),
        ("rangeConst", "int"),
    ] {
        let (prog, fid) = build_func(SRC, name, BuilderMode::default());
        let f = prog.functions.get(fid);
        let types: Vec<String> = f
            .live_blocks()
            .flat_map(|(_, b)| b.instrs.iter())
            .filter_map(|&i| match f.instrs.get(i) {
                InstrData::BinOp(b) if matches!(b.y, Value::Const(_)) => Some(b.y),
                _ => None,
            })
            .map(|y| {
                let t = value_type_of(&prog, f, y);
                guff_types::typestring::type_string(
                    &prog.type_arena,
                    &prog.object_arena,
                    &prog.package_arena,
                    t,
                    None,
                )
            })
            .collect();
        assert!(!types.is_empty(), "{name}: no BinOp with a constant operand");
        assert!(types.iter().all(|t| t.rsplit('.').next() == Some(want)), "{name}: {types:?}");
    }
}
