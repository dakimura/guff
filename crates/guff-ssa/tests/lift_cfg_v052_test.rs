//! After `lift`, the CFG is the one `optimize_blocks` produced before
//! lifting, and every φ the builder made for `&&`/`||` survives.
//!
//! go/ssa x/tools v0.52 `finishBody` (func.go) runs `optimizeBlocks` and
//! `buildDomTree` once, *before* `lift`, and never again; honnef go/ir
//! v0.8.2 `finishBody` does the same. `lift` does not change the CFG, so a
//! block that lifting leaves empty (`if c { x = 2 }; x = 3`) stays, and so
//! does the `if` that jumps to it. guff used to run `optimize_blocks` a
//! second time after a successful `lift` and fold those blocks away.
//!
//! go/ssa lift.go `removeDeadPhis` (and honnef lift.go `markLiveNodes`)
//! treat the pre-existing φs of `&&`/`||` as live unconditionally (Go issue
//! 19622); only φs that lifting created need a non-φ referrer. guff kept an
//! existing φ only when something other than a φ read it, so `_ = a && b`
//! lost its φ — and only in functions where some Alloc was lifted.
//!
//! Expected lines are `ssadump -build=F` / `-build=DF` of x/tools v0.52.0
//! (built with go1.27.1), with the `:type` suffix of constants and the `p.`
//! qualifier dropped; the right-hand type column and DebugRef lines are left
//! out.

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

const SRC: &str = r#"package p

func g() bool { return false }
func h(int) {}

func emptyThen(c bool) int {
	x := 1
	if c {
		x = 2
	}
	x = 3
	return x
}

func discardAnd(a, b bool) {
	_ = a && b
}

func forAnd(a, b bool) {
	for a && b {
	}
}

func unusedOr(a, b bool) {
	x := a || b
	x = true
	_ = x
}

func constCond(a bool) {
	const k = false
	if a && k {
		h(1)
	}
}

func nested(a, b, c bool) bool {
	return (a && b) || c
}

func nestedDiscard(a, b, c bool) {
	_ = (a && g()) || (b && c)
}

func switchCase(a, b bool) int {
	switch {
	case a && b:
		return 1
	}
	return 0
}

func selectCase(ch chan int, a, b bool) {
	select {
	case v := <-ch:
		_ = v
	default:
	}
	if a || b {
		h(2)
	}
}

func phiDeadOr(a, b bool) {
	x := a || b
	for {
		if x {
			break
		}
	}
}

func loopEmpty(n int) {
	for i := 0; i < n; i++ {
		if i > 2 {
		}
	}
}

func assignOnly(c bool) {
	var y int
	if c {
		y = 1
	} else {
		y = 2
	}
	_ = y
}

func discardAndLifted(a, b bool) int {
	x := 1
	_ = a && b
	if a {
		x = 2
	}
	return x
}

func andIntoDeadPhi(a, b, c bool) {
	x := a && b
	if c {
		x = true
	}
	_ = x
}

func orIntoLoopPhi(a, b bool, n int) {
	x := a || b
	for i := 0; i < n; i++ {
		x = !x
	}
}

func andOfPhi(a, c bool) {
	x := a
	if c {
		x = !a
	}
	_ = c && x
}

func orOfPhiNested(a, b, c bool) {
	x := a
	if c {
		x = b
	}
	_ = (c || x) && b
}
"#;

/// `ssadump -build=F` (no DebugRefs).
const PLAIN: &[(&str, &[&str])] = &[
        ("emptyThen", &["if c goto 1 else 2", "jump 2", "return 3"]),
        ("discardAnd", &["if a goto 1 else 2", "jump 2", "t0 = phi [0: false, 1: b] #&&", "return"]),
        ("forAnd", &["jump 2", "return", "if a goto 3 else 1", "if b goto 2 else 1"]),
        ("unusedOr", &["if a goto 2 else 1", "jump 2", "t0 = phi [0: true, 1: b] #||", "return"]),
        ("constCond", &["if a goto 3 else 2", "t0 = h(1)", "jump 2", "return", "if false goto 1 else 2"]),
        ("nested", &["if a goto 3 else 1", "jump 2", "t0 = phi [3: true, 1: c] #||", "return t0", "if b goto 2 else 1"]),
        ("nestedDiscard", &["if a goto 3 else 1", "if b goto 4 else 5", "t0 = phi [3: true, 5: t2] #||", "return", "t1 = g()", "if t1 goto 2 else 1", "jump 5", "t2 = phi [1: false, 4: c] #&&", "jump 2"]),
        ("switchCase", &["if a goto 3 else 2", "return 1", "return 0", "if b goto 1 else 2"]),
        ("selectCase", &["t0 = select nonblocking [<-ch]", "t1 = extract t0 #0", "t2 = t1 == 0", "if t2 goto 2 else 1", "if a goto 3 else 5", "t3 = extract t0 #2", "jump 1", "t4 = h(2)", "jump 4", "return", "if b goto 3 else 4"]),
        ("phiDeadOr", &["if a goto 2 else 1", "jump 2", "t0 = phi [0: true, 1: b] #||", "jump 3", "if t0 goto 4 else 3", "return"]),
        ("loopEmpty", &["jump 1", "t0 = phi [0: 0, 2: t3] #i", "t1 = t0 < n", "if t1 goto 2 else 3", "t2 = t0 > 2", "t3 = t0 + 1", "jump 1", "return"]),
        ("assignOnly", &["if c goto 1 else 3", "jump 2", "return", "jump 2"]),
        ("discardAndLifted", &["if a goto 1 else 2", "jump 2", "t0 = phi [0: false, 1: b] #&&", "if a goto 3 else 4", "jump 4", "t1 = phi [2: 1, 3: 2] #x", "return t1"]),
        ("andIntoDeadPhi", &["if a goto 1 else 2", "jump 2", "t0 = phi [0: false, 1: b] #&&", "if c goto 3 else 4", "jump 4", "return"]),
        ("orIntoLoopPhi", &["if a goto 2 else 1", "jump 2", "t0 = phi [0: true, 1: b] #||", "jump 3", "t1 = phi [2: t0, 4: t4] #x", "t2 = phi [2: 0, 4: t5] #i", "t3 = t2 < n", "if t3 goto 4 else 5", "t4 = !t1", "t5 = t2 + 1", "jump 3", "return"]),
        ("andOfPhi", &["if c goto 1 else 2", "t0 = !a", "jump 2", "t1 = phi [0: a, 1: t0] #x", "if c goto 3 else 4", "jump 4", "t2 = phi [2: false, 3: t1] #&&", "return"]),
        ("orOfPhiNested", &["if c goto 1 else 2", "jump 2", "t0 = phi [0: a, 1: b] #x", "if c goto 3 else 5", "jump 4", "t1 = phi [5: false, 3: b] #&&", "return", "if t0 goto 3 else 4"]),
];

/// `ssadump -build=DF`: the same as PLAIN except where a DebugRef keeps a
/// lifted φ alive (`_ = y` reads the join of `assignOnly`).
const DEBUG: &[(&str, &[&str])] = &[
        ("emptyThen", &["if c goto 1 else 2", "jump 2", "return 3"]),
        ("discardAnd", &["if a goto 1 else 2", "jump 2", "t0 = phi [0: false, 1: b] #&&", "return"]),
        ("forAnd", &["jump 2", "return", "if a goto 3 else 1", "if b goto 2 else 1"]),
        ("unusedOr", &["if a goto 2 else 1", "jump 2", "t0 = phi [0: true, 1: b] #||", "return"]),
        ("constCond", &["if a goto 3 else 2", "t0 = h(1)", "jump 2", "return", "if false goto 1 else 2"]),
        ("nested", &["if a goto 3 else 1", "jump 2", "t0 = phi [3: true, 1: c] #||", "return t0", "if b goto 2 else 1"]),
        ("nestedDiscard", &["if a goto 3 else 1", "if b goto 4 else 5", "t0 = phi [3: true, 5: t2] #||", "return", "t1 = g()", "if t1 goto 2 else 1", "jump 5", "t2 = phi [1: false, 4: c] #&&", "jump 2"]),
        ("switchCase", &["if a goto 3 else 2", "return 1", "return 0", "if b goto 1 else 2"]),
        ("selectCase", &["t0 = select nonblocking [<-ch]", "t1 = extract t0 #0", "t2 = t1 == 0", "if t2 goto 2 else 1", "if a goto 3 else 5", "t3 = extract t0 #2", "jump 1", "t4 = h(2)", "jump 4", "return", "if b goto 3 else 4"]),
        ("phiDeadOr", &["if a goto 2 else 1", "jump 2", "t0 = phi [0: true, 1: b] #||", "jump 3", "if t0 goto 4 else 3", "return"]),
        ("loopEmpty", &["jump 1", "t0 = phi [0: 0, 2: t3] #i", "t1 = t0 < n", "if t1 goto 2 else 3", "t2 = t0 > 2", "t3 = t0 + 1", "jump 1", "return"]),
        ("assignOnly", &["if c goto 1 else 3", "jump 2", "t0 = phi [1: 1, 3: 2] #y", "return", "jump 2"]),
        ("discardAndLifted", &["if a goto 1 else 2", "jump 2", "t0 = phi [0: false, 1: b] #&&", "if a goto 3 else 4", "jump 4", "t1 = phi [2: 1, 3: 2] #x", "return t1"]),
        ("andIntoDeadPhi", &["if a goto 1 else 2", "jump 2", "t0 = phi [0: false, 1: b] #&&", "if c goto 3 else 4", "jump 4", "t1 = phi [2: t0, 3: true] #x", "return"]),
        ("orIntoLoopPhi", &["if a goto 2 else 1", "jump 2", "t0 = phi [0: true, 1: b] #||", "jump 3", "t1 = phi [2: t0, 4: t4] #x", "t2 = phi [2: 0, 4: t5] #i", "t3 = t2 < n", "if t3 goto 4 else 5", "t4 = !t1", "t5 = t2 + 1", "jump 3", "return"]),
        ("andOfPhi", &["if c goto 1 else 2", "t0 = !a", "jump 2", "t1 = phi [0: a, 1: t0] #x", "if c goto 3 else 4", "jump 4", "t2 = phi [2: false, 3: t1] #&&", "return"]),
        ("orOfPhiNested", &["if c goto 1 else 2", "jump 2", "t0 = phi [0: a, 1: b] #x", "if c goto 3 else 5", "jump 4", "t1 = phi [5: false, 3: b] #&&", "return", "if t0 goto 3 else 4"]),
];

#[test]
fn test_lift_keeps_cfg_and_logical_phis_v052() {
    let mut bad = Vec::new();
    for (mode, cases) in [(BuilderMode::default(), PLAIN), (BuilderMode::GLOBAL_DEBUG, DEBUG)] {
        for (fname, want) in cases {
            let asm = build(SRC, fname, mode);
            if instrs(&asm) != *want {
                bad.push(format!("{fname} ({mode:?}):\nwant {want:#?}\n{asm}"));
            }
        }
    }
    assert!(bad.is_empty(), "{} of {} differ:\n{}", bad.len(), PLAIN.len() + DEBUG.len(), bad.join("\n"));
}
