//! Operand and result conversions of binary expressions.
//!
//! go/ssa's `emitArith` converts both operands of an arithmetic operation to the
//! type of the expression, and `emitCompare` boxes the concrete side of an
//! interface comparison (`err == ErrT{}` is a `MakeInterface` and a `BinOp`) or
//! retypes a constant. The result of a comparison is then converted to the type
//! of the expression. guff-ssa emitted the operands as they were, so an analysis
//! never saw the boxed value, and `p == nil` compared with an `untyped nil`.
//!
//! The expected lines are `ssadump -build=F` of x/tools v0.53.0 (built with
//! go1.27.5), type column dropped. guff's printer omits the `:type` suffix of
//! constants and writes any zero constant without a value as `nil`; the second
//! test checks the types.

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
use guff_types::typestring::type_string;
use guff_types::{Checker, Config};

const SRC: &str = r#"
package p

type E struct{}

func (*E) Error() string { return "" }

type V struct{ n int }

func (V) Error() string { return "" }

type N uint16

type MyBool bool

type MyErr interface{ Error() string }

type I interface{ M() }

func ifaceStruct(e any) bool { return e == V{} }

func structIface(e error, v V) bool { return v != e }

func ifacePtr(err error, e *E) bool { return err == e }

func ifaceConst(e any) bool { return e != 5 }

func constIface(e any) bool { return 5 == e }

func ifaceNamedConst(e any) bool { return e == N(5) }

func ifaceIface(err error, e any) bool { return err == e }

func ifaceIfaceSwap(err error, e any) bool { return e == err }

func ifaceSameShape(err error, e MyErr) bool { return err == e }

func ifaceNil(e any) bool { return e == nil }

func nilIface(e any) bool { return nil != e }

func ptrNil(p *int) bool { return p == nil }

func chanNil(c chan int) bool { return nil == c }

func funcNil(f func()) bool { return f != nil }

func namedConst(x N) bool { return x == 3 }

func constLess(x N) bool { return 3 < x }

func chanDir(a chan int, b <-chan int) bool { return a == b }

func stringConst(s string) bool { return s == "" }

func typeParamIface[T comparable](x T, e any) bool { return e == x }

func typeParamConst[T ~int8 | ~int16](x T) bool { return x == 1 }

func typeParamPtrNil[T *int | *string](x T) bool { return x == nil }

func resultNamed(x, y int) MyBool { return x == y }

func varNamed(x, y int) bool {
	var b MyBool = x < y
	return bool(b)
}

func resultAny(x, y int) any { return x == y }

func argNamed(x, y int) { takeBool(x == y) }

func takeBool(MyBool) {}

func switchIface(e any) int {
	switch e {
	case V{}, 1:
		return 1
	case nil:
		return 2
	}
	return 0
}

func switchConcrete(v V, e any) int {
	switch v {
	case e:
		return 1
	}
	return 0
}

func switchTagless(e any, b bool) int {
	switch {
	case e:
		return 1
	case b:
		return 2
	}
	return 0
}

func switchTypeNil(e any) int {
	switch e.(type) {
	case nil:
		return 1
	}
	return 0
}

func shlConst(x uint64) uint64 { return x << 3 }

func shlConstLeft(n uint) uint64 { return 1 << n }

func shlConstLeftSigned(n int) N { return 1 << n }

func shlNamedCount(x int, n N) int { return x >> n }

func shlTypeParam[T ~int8 | ~int16](x T) T { return x << 1 }

func addNamed(x N) N { return x + 1 }

func constSub(x N) N { return 1 - x }

func addConstFloat(x float32) float32 { return x*2 + 1 }

func addTypeParam[T ~int8 | ~float64](x T) T { return x + 1 }

func concat(s string) string { return "a" + s + "b" }

func condIface(e error) int {
	if e == (V{}) && e != nil {
		return 1
	}
	return 0
}
"#;

const CASES: &[(&str, &[&str])] = &[
    (
        "ifaceStruct",
        &[
            "t0 = make any <- V (V{})",
            "t1 = e == t0",
            "return t1",
        ],
    ),
    (
        "structIface",
        &[
            "t0 = make error <- V (v)",
            "t1 = t0 != e",
            "return t1",
        ],
    ),
    (
        "ifacePtr",
        &[
            "t0 = make error <- *E (e)",
            "t1 = err == t0",
            "return t1",
        ],
    ),
    (
        "ifaceConst",
        &[
            "t0 = make any <- int (5)",
            "t1 = e != t0",
            "return t1",
        ],
    ),
    (
        "constIface",
        &[
            "t0 = make any <- int (5)",
            "t1 = t0 == e",
            "return t1",
        ],
    ),
    (
        "ifaceNamedConst",
        &[
            "t0 = make any <- N (5)",
            "t1 = e == t0",
            "return t1",
        ],
    ),
    (
        "ifaceIface",
        &[
            "t0 = change interface error <- any (e)",
            "t1 = err == t0",
            "return t1",
        ],
    ),
    (
        "ifaceIfaceSwap",
        &[
            "t0 = change interface any <- error (err)",
            "t1 = e == t0",
            "return t1",
        ],
    ),
    (
        "ifaceSameShape",
        &[
            "t0 = err == e",
            "return t0",
        ],
    ),
    (
        "ifaceNil",
        &[
            "t0 = e == nil",
            "return t0",
        ],
    ),
    (
        "nilIface",
        &[
            "t0 = nil != e",
            "return t0",
        ],
    ),
    (
        "ptrNil",
        &[
            "t0 = p == nil",
            "return t0",
        ],
    ),
    (
        "chanNil",
        &[
            "t0 = nil == c",
            "return t0",
        ],
    ),
    (
        "funcNil",
        &[
            "t0 = f != nil",
            "return t0",
        ],
    ),
    (
        "namedConst",
        &[
            "t0 = x == 3",
            "return t0",
        ],
    ),
    (
        "constLess",
        &[
            "t0 = 3 < x",
            "return t0",
        ],
    ),
    (
        "chanDir",
        &[
            "t0 = a == b",
            "return t0",
        ],
    ),
    (
        "stringConst",
        &[
            "t0 = s == \"\"",
            "return t0",
        ],
    ),
    (
        "typeParamIface",
        &[
            "t0 = make any <- T (x)",
            "t1 = e == t0",
            "return t1",
        ],
    ),
    (
        "typeParamConst",
        &[
            "t0 = x == 1",
            "return t0",
        ],
    ),
    (
        "typeParamPtrNil",
        &[
            "t0 = x == nil",
            "return t0",
        ],
    ),
    (
        "resultNamed",
        &[
            "t0 = x == y",
            "t1 = changetype MyBool <- bool (t0)",
            "return t1",
        ],
    ),
    (
        "varNamed",
        &[
            "t0 = x < y",
            "t1 = changetype MyBool <- bool (t0)",
            "t2 = changetype bool <- MyBool (t1)",
            "return t2",
        ],
    ),
    (
        "resultAny",
        &[
            "t0 = x == y",
            "t1 = make any <- bool (t0)",
            "return t1",
        ],
    ),
    (
        "argNamed",
        &[
            "t0 = x == y",
            "t1 = changetype MyBool <- bool (t0)",
            "t2 = takeBool(t1)",
            "return",
        ],
    ),
    (
        "switchIface",
        &[
            "t0 = make any <- V (V{})",
            "t1 = e == t0",
            "if t1 goto 1 else 3",
            "return 1",
            "return 2",
            "t2 = make any <- int (1)",
            "t3 = e == t2",
            "if t3 goto 1 else 4",
            "t4 = e == nil",
            "if t4 goto 2 else 5",
            "return 0",
        ],
    ),
    (
        "switchConcrete",
        &[
            "t0 = make any <- V (v)",
            "t1 = t0 == e",
            "if t1 goto 1 else 2",
            "return 1",
            "return 0",
        ],
    ),
    (
        "switchTagless",
        &[
            "t0 = make any <- bool (true)",
            "t1 = t0 == e",
            "if t1 goto 1 else 3",
            "return 1",
            "return 2",
            "if b goto 2 else 4",
            "return 0",
        ],
    ),
    (
        "switchTypeNil",
        &[
            "t0 = e == nil",
            "if t0 goto 1 else 2",
            "return 1",
            "return 0",
        ],
    ),
    (
        "shlConst",
        &[
            "t0 = x << 3",
            "return t0",
        ],
    ),
    (
        "shlConstLeft",
        &[
            "t0 = 1 << n",
            "return t0",
        ],
    ),
    (
        "shlConstLeftSigned",
        &[
            "t0 = 1 << n",
            "return t0",
        ],
    ),
    (
        "shlNamedCount",
        &[
            "t0 = x >> n",
            "return t0",
        ],
    ),
    (
        "shlTypeParam",
        &[
            "t0 = x << 1",
            "return t0",
        ],
    ),
    (
        "addNamed",
        &[
            "t0 = x + 1",
            "return t0",
        ],
    ),
    (
        "constSub",
        &[
            "t0 = 1 - x",
            "return t0",
        ],
    ),
    (
        "addConstFloat",
        &[
            "t0 = x * 2",
            "t1 = t0 + 1",
            "return t1",
        ],
    ),
    (
        "addTypeParam",
        &[
            "t0 = x + 1",
            "return t0",
        ],
    ),
    (
        "concat",
        &[
            "t0 = \"a\" + s",
            "t1 = t0 + \"b\"",
            "return t1",
        ],
    ),
    (
        "condIface",
        &[
            "t0 = make error <- V (V{})",
            "t1 = e == t0",
            "if t1 goto 3 else 2",
            "return 1",
            "return 0",
            "t2 = e != nil",
            "if t2 goto 1 else 2",
        ],
    ),
];

const CONST_TYPES: &[(&str, &[&str])] = &[
    ("ifaceNil", &["any"]),
    ("nilIface", &["any"]),
    ("ptrNil", &["*int"]),
    ("chanNil", &["chan int"]),
    ("funcNil", &["func()"]),
    ("namedConst", &["N"]),
    ("constLess", &["N"]),
    ("stringConst", &["string"]),
    ("typeParamConst", &["T"]),
    ("typeParamPtrNil", &["T"]),
    ("switchIface", &["any"]),
    ("switchTypeNil", &["any"]),
    ("shlConst", &["uint"]),
    ("shlConstLeft", &["uint64"]),
    ("shlConstLeftSigned", &["N"]),
    ("shlTypeParam", &["uint"]),
    ("addNamed", &["N"]),
    ("constSub", &["N"]),
    ("addConstFloat", &["float32", "float32"]),
    ("addTypeParam", &["T"]),
    ("concat", &["string", "string"]),
    ("condIface", &["error"]),
];

fn build(mode: BuilderMode) -> (Program, Vec<(&'static str, FuncId)>) {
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
    let funcs = CASES
        .iter()
        .map(|&(name, _)| match prog.packages.get(pkg).members.get(name) {
            Some(&MemberData::Function(fid)) => (name, fid),
            _ => panic!("{name} is not a function"),
        })
        .collect();
    (prog, funcs)
}

/// The instruction lines of every function in `SRC`, type column stripped.
fn disassemble(mode: BuilderMode) -> Vec<(&'static str, Vec<String>)> {
    let (prog, funcs) = build(mode);
    funcs
        .into_iter()
        .map(|(name, fid)| {
            let lines = disassemble_function(prog.functions.get(fid), &prog)
                .lines()
                .filter(|l| l.starts_with('\t'))
                .map(str::trim)
                .filter(|l| !l.starts_with(';'))
                .map(|l| l.split("  ").next().unwrap_or(l).to_string())
                .collect();
            (name, lines)
        })
        .collect()
}

#[test]
fn binary_expressions_match_ssadump() {
    let mut failures = Vec::new();
    // GLOBAL_DEBUG adds DebugRefs, which `ssadump -build=F` omits.
    for mode in [BuilderMode::default(), BuilderMode::GLOBAL_DEBUG] {
        for ((name, got), (_, want)) in disassemble(mode).into_iter().zip(CASES) {
            if got != *want {
                failures.push(format!("{name} ({mode:?}):\n  got  {got:#?}\n  want {want:#?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The type `ssadump` prints after each constant operand of a `BinOp`.
#[test]
fn constant_operands_are_typed_as_in_ssadump() {
    let (prog, funcs) = build(BuilderMode::default());
    for (name, want) in CONST_TYPES {
        let &(_, fid) = funcs.iter().find(|(n, _)| n == name).expect("listed in CASES");
        let f = prog.functions.get(fid);
        let got: Vec<String> = f
            .live_blocks()
            .flat_map(|(_, b)| b.instrs.iter())
            .filter_map(|&i| match f.instrs.get(i) {
                InstrData::BinOp(b) => Some([b.x, b.y]),
                _ => None,
            })
            .flatten()
            .filter(|v| matches!(v, Value::Const(_)))
            .map(|v| {
                let t = value_type_of(&prog, f, v);
                type_string(&prog.type_arena, &prog.object_arena, &prog.package_arena, t, None)
                    .replace("p.", "")
            })
            .collect();
        assert_eq!(got, *want, "{name}");
    }
}
