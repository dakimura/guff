//! Slice-to-array and slice-to-array-pointer conversions.
//!
//! go/ssa's `emitConv` classifies `[]T -> *[N]T` as a `SliceToArrayPointer`,
//! `[]T -> [N]T` (N > 0) as a `SliceToArrayPointer` to `*[N]T` followed by a
//! load, and `[]T -> [0]T` as the zero constant. A nil slice constant is not
//! folded when the conversion may panic (`mayPanic`). guff-ssa emitted a
//! `Convert` for all of them.
//!
//! Expected lines are `ssadump -build=F` of x/tools v0.52.0 (built with
//! go1.27.1), type column dropped. guff's printer omits the `:type` suffix
//! of constants (`nil:[]int` reads `nil`, `[0]int{}:[0]int` reads
//! `[0]int{}`), a printer-wide difference not specific to these conversions.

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

type A5 [5]int
type P5 *[5]int

func toArr(s []int) [5]int { return [5]int(s) }

func toPtr(s []int) *[5]int { return (*[5]int)(s) }

func toZeroArr(s []int) [0]int { return [0]int(s) }

func toZeroPtr(s []int) *[0]int { return (*[0]int)(s) }

func toNamedArr(s []int) A5 { return A5(s) }

func toNamedPtr(s []int) P5 { return (P5)(s) }

func toPtrNamedElem(s []int) *A5 { return (*A5)(s) }

func nilToPtr() *[2]int { return (*[2]int)([]int(nil)) }

func nilToArr() [2]int { return [2]int([]int(nil)) }

func nilToZeroPtr() *[0]int { return (*[0]int)([]int(nil)) }

func nilToZeroArr() [0]int { return [0]int([]int(nil)) }

func callArg(s []int) int { return toArr(s)[0] + [3]int(s)[1] }

func genSrc[S ~[]int](s S) *[1]int { return (*[1]int)(s) }

func genSrcArr[S ~[]int](s S) [1]int { return [1]int(s) }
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
        "toArr",
        &["t0 = slice to array pointer *[5]int <- []int (s)", "t1 = *t0", "return t1"],
    ),
    (
        "toPtr",
        &["t0 = slice to array pointer *[5]int <- []int (s)", "return t0"],
    ),
    (
        "toZeroArr",
        &["return [0]int{}"],
    ),
    (
        "toZeroPtr",
        &["t0 = slice to array pointer *[0]int <- []int (s)", "return t0"],
    ),
    (
        "toNamedArr",
        &["t0 = slice to array pointer *A5 <- []int (s)", "t1 = *t0", "return t1"],
    ),
    (
        "toNamedPtr",
        &["t0 = slice to array pointer P5 <- []int (s)", "return t0"],
    ),
    (
        "toPtrNamedElem",
        &["t0 = slice to array pointer *A5 <- []int (s)", "return t0"],
    ),
    (
        "nilToPtr",
        &["t0 = slice to array pointer *[2]int <- []int (nil)", "return t0"],
    ),
    (
        "nilToArr",
        &["t0 = slice to array pointer *[2]int <- []int (nil)", "t1 = *t0", "return t1"],
    ),
    (
        "nilToZeroPtr",
        &["return nil"],
    ),
    (
        "nilToZeroArr",
        &["return [0]int{}"],
    ),
    (
        "callArg",
        &["t0 = toArr(s)", "t1 = t0[0]", "t2 = slice to array pointer *[3]int <- []int (s)", "t3 = *t2", "t4 = t3[1]", "t5 = t1 + t4", "return t5"],
    ),
    (
        "genSrc",
        &["t0 = slice to array pointer *[1]int <- S (s)", "return t0"],
    ),
    (
        "genSrcArr",
        &["t0 = slice to array pointer *[1]int <- S (s)", "t1 = *t0", "return t1"],
    ),
];

#[test]
fn slice_to_array_conversions_match_ssadump() {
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
