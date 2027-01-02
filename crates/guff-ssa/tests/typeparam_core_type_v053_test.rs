//! Values of type-parameter type in `range`, `make`, slicing, send and call.
//!
//! go/ssa looks at the core type there (`typeparams.CoreType`). guff-ssa looked
//! at the underlying type, which for a type parameter is an interface: it built
//! no body for such a `range`, dropped the operands of `make`, and sliced a
//! copy of the array.
//!
//! Expected lines are `ssadump -build=F` of x/tools v0.53.0 (built with
//! go1.27.5), type column and the `:type` suffix of constants dropped.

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

type Ints interface{ ~[]int }

func Slice[S ~[]string](s S) { for i, v := range s { println(i, v) } }
func Array[A ~[3]string](a A) { for i, v := range a { println(i, v) } }
func Ptr[P ~*[3]string](p P) { for i, v := range p { println(i, v) } }
func Map[M ~map[string]int](m M) { for k, v := range m { println(k, v) } }
func Str[S ~string](s S) { for i, r := range s { println(i, r) } }
func Int[N ~int64](n N) { for i := range n { println(i) } }
func Chans[C ~chan int | ~<-chan int](c C) { for v := range c { println(v) } }
func Func[F ~func(func(int) bool)](f F) { for v := range f { println(v) } }
func MakeSlice[S ~[]int](n int) S { return make(S, n) }
func MakeBranch[S ~[]int](f func(bool) int, a, b bool) S { return make(S, f(a && b)) }
func MakeMap[M ~map[int]int](n int) M { return make(M, n) }
func MakeChan[C ~chan int](n int) C { return make(C, n) }
func SliceArray[A ~[3]int](a A) []int { return a[:1] }
func Send[C ~chan any](c C) { c <- 1 }
func Call[F ~func(any)](f F) { f(1) }
"#;

/// The instructions of each function of `SRC`.
fn build() -> impl Fn(&str) -> String {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", SRC.as_bytes(), Mode::NONE).expect("parse failed");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);
    let type_pkg_id = check.pkg;
    let mode = BuilderMode::SANITY_CHECK_FUNCTIONS;
    let mut prog = Program::new(mode, check.info, check.types, check.objects, check.packages);
    prog.set_fset(fset.clone());
    let ssa_pkg_id = create_package(&mut prog, type_pkg_id);
    populate_package_members(&mut prog, ssa_pkg_id, &[file.clone()]);
    build_package(&mut prog, ssa_pkg_id, &[file]);
    move |name| {
        let Some(MemberData::Function(fid)) = prog.packages.get(ssa_pkg_id).members.get(name) else {
            panic!("no function {name}");
        };
        let asm = disassemble_function(prog.functions.get(*fid), &prog);
        asm.lines()
            .filter(|l| l.starts_with('\t'))
            // The type column is right-aligned.
            .map(|l| format!("{}\n", l.trim().split("  ").next().unwrap()))
            .collect()
    }
}

#[test]
fn type_parameter_values_are_built_like_their_core_type() {
    let asm = build();
    for (name, want) in WANT {
        assert_eq!(asm(name), want.trim_start(), "{name}");
    }
}

/// The body is a function of its own, called through the iterator. (Not
/// compared line by line.)
#[test]
fn range_over_a_type_parameter_function_calls_it_with_the_body() {
    let asm = build()("Func");
    assert!(asm.contains("make closure Func$1 [t0]"), "{asm}");
    assert!(asm.contains("f(t1)"), "{asm}");
}

const WANT: &[(&str, &str)] = &[
    (
        "Slice",
        r#"
t0 = len(s)
jump 1
t1 = phi [0: -1, 2: t2] #rangeindex
t2 = t1 + 1
t3 = t2 < t0
if t3 goto 2 else 3
t4 = &s[t2]
t5 = *t4
t6 = println(t2, t5)
jump 1
return
"#,
    ),
    (
        "Array",
        r#"
jump 1
t0 = phi [0: -1, 2: t1] #rangeindex
t1 = t0 + 1
t2 = t1 < 3
if t2 goto 2 else 3
t3 = a[t1]
t4 = println(t1, t3)
jump 1
return
"#,
    ),
    (
        "Ptr",
        r#"
jump 1
t0 = phi [0: -1, 2: t1] #rangeindex
t1 = t0 + 1
t2 = t1 < 3
if t2 goto 2 else 3
t3 = &p[t1]
t4 = *t3
t5 = println(t1, t4)
jump 1
return
"#,
    ),
    (
        "Map",
        r#"
t0 = range m
jump 1
t1 = next t0
t2 = extract t1 #0
if t2 goto 2 else 3
t3 = extract t1 #1
t4 = extract t1 #2
t5 = println(t3, t4)
jump 1
return
"#,
    ),
    (
        "Str",
        r#"
t0 = range s
jump 1
t1 = next t0
t2 = extract t1 #0
if t2 goto 2 else 3
t3 = extract t1 #1
t4 = extract t1 #2
t5 = println(t3, t4)
jump 1
return
"#,
    ),
    (
        "Int",
        r#"
t0 = 0 < n
if t0 goto 1 else 2
t1 = phi [0: 0, 1: t4] #rangeint.iter
t2 = println(t1)
t3 = convert N <- int (1)
t4 = t1 + t3
t5 = t4 < n
if t5 goto 1 else 2
return
"#,
    ),
    (
        "Chans",
        r#"
jump 1
t0 = <-c,ok
t1 = extract t0 #1
if t1 goto 2 else 3
t2 = extract t0 #0
t3 = println(t2)
jump 1
return
"#,
    ),
    (
        "MakeSlice",
        r#"
t0 = make S n n
return t0
"#,
    ),
    (
        // The size is computed in a later block than the one `make` starts in.
        "MakeBranch",
        r#"
if a goto 1 else 2
jump 2
t0 = phi [0: false, 1: b] #&&
t1 = f(t0)
t2 = make S t1 t1
return t2
"#,
    ),
    (
        "MakeMap",
        r#"
t0 = make M n
return t0
"#,
    ),
    (
        "MakeChan",
        r#"
t0 = make C n
return t0
"#,
    ),
    (
        "SliceArray",
        r#"
t0 = new A (a)
*t0 = a
t1 = slice t0[:1]
return t1
"#,
    ),
    (
        "Send",
        r#"
t0 = make any <- int (1)
send c <- t0
return
"#,
    ),
    (
        "Call",
        r#"
t0 = make any <- int (1)
t1 = f(t0)
return
"#,
    ),
];
