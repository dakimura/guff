//! Tests for `ssautil::visit` (Milestone F, chunk F02).

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_ssa::builder::build_package;
use guff_ssa::create::{create_function, create_package, populate_package_members};
use guff_ssa::ids::FuncId;
use guff_ssa::member::MemberData;
use guff_ssa::mode::BuilderMode;
use guff_ssa::program::Program;
use guff_ssa::ssautil::{all_functions, main_packages};
use guff_ssa::value::Value;
use guff_types::{Checker, Config};

const MAIN_PKG: &str = "package main\nfunc main() {}\nfunc helper() int { return 1 }\n";

#[test]
fn test_all_functions_reaches_closure_operand() {
    let fset = FileSet::new();
    let file = parse_file(&fset, "main.go", MAIN_PKG.as_bytes(), Mode::NONE).expect("parse");

    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);

    let mut prog = Program::new(
        BuilderMode::default(),
        check.info,
        check.types,
        check.objects,
        check.packages,
    );
    let ssa_pkg = create_package(&mut prog, check.pkg);
    populate_package_members(&mut prog, ssa_pkg, &[file.clone()]);
    build_package(&mut prog, ssa_pkg, &[file]);

    let fns = all_functions(&mut prog);
    let main_fid = prog.packages.get(ssa_pkg).func("main").unwrap();
    let helper_fid = prog.packages.get(ssa_pkg).func("helper").unwrap();
    assert!(fns.contains(&main_fid));
    assert!(fns.contains(&helper_fid));
}

/// A closure's code is an operand upstream (`MakeClosure.Operands` returns
/// `&v.Fn` first), so `visitor.function` descends into it. guff keeps it as a
/// `FuncId` field, so the walk used to stop at every capturing closure — and at
/// the bound-method thunk that `x.M` compiles to, which is the only *bare*
/// function a method value produces.
///
/// The thunk is what CHA's `funcsBySig` matches when such a value is later
/// called, and its body's static call is the only edge the real method ever
/// gets. Without it gosec's taint engine saw the method as a function with no
/// callers, i.e. an entry point, and auto-tainted its source-typed parameters.
const METHOD_VALUE: &str = "\
package p

type box struct{}

func (b box) redirect(s string) {}

type handler func(string)

func Dispatch() {
	var b box
	var h handler = b.redirect
	h(\"x\")
}
";

#[test]
fn test_all_functions_follows_a_make_closure_into_a_bound_thunk() {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", METHOD_VALUE.as_bytes(), Mode::NONE).expect("parse");

    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);

    let mut prog = Program::new(
        BuilderMode::default(),
        check.info,
        check.types,
        check.objects,
        check.packages,
    );
    let ssa_pkg = create_package(&mut prog, check.pkg);
    populate_package_members(&mut prog, ssa_pkg, &[file.clone()]);
    build_package(&mut prog, ssa_pkg, &[file]);

    let fns = all_functions(&mut prog);
    let mut names: Vec<&str> = fns
        .iter()
        .map(|&f| prog.functions.get(f).name.as_str())
        .collect();
    names.sort_unstable();
    // Counted, and the program has exactly these four functions: reachability
    // that misses the thunk answers `["Dispatch", "init"]` and still contains
    // everything a `contains` assertion would look for.
    assert_eq!(
        names,
        vec!["Dispatch", "init", "redirect", "redirect$bound"],
        "the walk must reach the bound thunk and, through its body, the method"
    );
}

#[test]
fn test_main_packages() {
    let fset = FileSet::new();
    let file = parse_file(&fset, "main.go", MAIN_PKG.as_bytes(), Mode::NONE).expect("parse");

    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);

    let mut prog = Program::new(
        BuilderMode::default(),
        check.info,
        check.types,
        check.objects,
        check.packages,
    );
    let ssa_pkg = create_package(&mut prog, check.pkg);
    populate_package_members(&mut prog, ssa_pkg, &[file.clone()]);
    build_package(&mut prog, ssa_pkg, &[file]);

    let mains = main_packages(&prog, &[ssa_pkg]);
    assert_eq!(mains.len(), 1);
    assert_eq!(mains[0], ssa_pkg);
}

#[test]
fn test_all_functions_follows_function_operand() {
    let (type_arena, universe) = guff_types::init_universe();
    let mut prog = Program::new(
        BuilderMode::default(),
        guff_types::Info::default(),
        type_arena,
        guff_types::ObjectArena::new(),
        guff_types::PackageArena::new(),
    );
    let pkg = create_package(&mut prog, unsafe {
        std::mem::transmute::<std::num::NonZeroU32, guff_types::PackageId>(
            std::num::NonZeroU32::new(1).unwrap(),
        )
    });

    let callee: FuncId = create_function(&mut prog, "callee".into(), None, Some(pkg));
    let caller: FuncId = create_function(&mut prog, "caller".into(), None, Some(pkg));
    prog.packages.get_mut(pkg).members.insert(
        "callee".into(),
        MemberData::Function(callee),
    );
    prog.packages.get_mut(pkg).members.insert(
        "caller".into(),
        MemberData::Function(caller),
    );
    prog.packages.get_mut(pkg).has_syntax = true;

    // caller: t0 = callee()
    let int_ty = universe[guff_types::BasicKind::Int as usize];
    {
        let mut b = guff_ssa::builder::Builder::new(&mut prog, caller);
        let entry = b.new_basic_block("entry".into());
        b.set_block(Some(entry));
        let call = b.emit(guff_ssa::instr::InstrData::Call(guff_ssa::instr::Call {
            call: guff_ssa::instr::CallCommon {
                value: Value::Function(callee),
                method: None,
                args: vec![],
                ellipsis: false,
            },
            typ: int_ty,
        }));
        b.emit(guff_ssa::instr::InstrData::Return(
            guff_ssa::instr::Return {
                results: vec![Value::Instr(call)],
            },
        ));
    }
    prog.finish_function(caller);

    let fns = all_functions(&mut prog);
    assert!(fns.contains(&caller));
    assert!(fns.contains(&callee));
}

/// `Program.RuntimeTypes` is `typesinternal.ForEachElement` from every boxed
/// type, and that recurses into the parameters and results of each method in
/// each visited type's method set. Boxing `box` therefore makes `*viaResult`,
/// `*viaParam`, `*viaFunc` (inside a `func` result), `*viaIface` (through an
/// interface field's method), `*viaPtr` (a method of `*box` only) and
/// `*viaInst` (an instance method returning `*T`) runtime types, so their
/// methods are roots. `unboxed` is reached by nothing, and `generic[notArg]`'s
/// methods never mention `T`, so `notArg` is not reached either. `inst`
/// appears only as a field type, so nothing has expanded its methods: its
/// method set has to come from the origin, and `Get`'s `*T` has to be
/// substituted, for `f` to be reached.
const RUNTIME_SIGS: &str = "\
package p

type viaResult struct{}
func (*viaResult) a() {}
type viaParam struct{}
func (*viaParam) b() {}
type viaFunc struct{}
func (*viaFunc) c() {}
type viaIface struct{}
func (*viaIface) d() {}
type viaPtr struct{}
func (*viaPtr) e() {}
type viaInst struct{}
func (*viaInst) f() {}
type notArg struct{}
func (*notArg) g() {}
type unboxed struct{}
func (*unboxed) h() {}

type iface interface{ M() *viaIface }
type inst[T any] struct{}
func (inst[T]) Get() *T { return nil }
type generic[T any] struct{}
func (generic[T]) N() int { return 0 }

type box struct {
	i  iface
	in inst[viaInst]
	g  generic[notArg]
}
func (box) res() *viaResult { return nil }
func (box) par(*viaParam) {}
func (box) fn() func(*viaFunc) { return nil }
func (*box) ptr() *viaPtr { return nil }

func Box() any { return box{} }
func noBox() *box { return nil }
";

#[test]
fn test_runtime_types_walk_method_signatures() {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", RUNTIME_SIGS.as_bytes(), Mode::NONE).expect("parse");

    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);

    let mut prog = Program::new(
        BuilderMode::default(),
        check.info,
        check.types,
        check.objects,
        check.packages,
    );
    let ssa_pkg = create_package(&mut prog, check.pkg);
    populate_package_members(&mut prog, ssa_pkg, &[file.clone()]);
    build_package(&mut prog, ssa_pkg, &[file]);

    let fns = all_functions(&mut prog);
    let mut names: Vec<&str> = fns
        .iter()
        .map(|&f| prog.functions.get(f).name.as_str())
        .filter(|n| n.len() == 1)
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names,
        vec!["a", "b", "c", "d", "e", "f"],
        "methods of types reached only through a boxed type's method signatures"
    );
}

/// A generic method whose signature mentions its own type. Substituting the
/// instance's arguments builds a fresh `list[inner]` each time, and without
/// canonicalizing it the walk fed itself a new one forever, ran into the
/// closure's size cap and dropped every type it had not reached yet — in gin's
/// `binding` package that was the `Bind` methods, so gosec's call graph lost
/// them and G120 reported a handler upstream does not.
const RECURSIVE_GENERIC: &str = "\
package p

type inner struct{}
func (*inner) z() {}

type list[T any] struct{}
func (l list[T]) Next() list[T] { return l }
func (l list[T]) Prev() (list[T], *T) { return l, nil }

type box struct{ l list[inner] }

func Box() any { return box{} }
";

#[test]
fn test_runtime_types_terminate_on_a_self_referential_generic_method() {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", RECURSIVE_GENERIC.as_bytes(), Mode::NONE).expect("parse");

    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);

    let mut prog = Program::new(
        BuilderMode::default(),
        check.info,
        check.types,
        check.objects,
        check.packages,
    );
    let ssa_pkg = create_package(&mut prog, check.pkg);
    populate_package_members(&mut prog, ssa_pkg, &[file.clone()]);
    build_package(&mut prog, ssa_pkg, &[file]);

    // box, *box, list[inner], *list[inner], the tuples' element types, inner,
    // *inner: a handful, not the 100 000 of the cap.
    let n = prog.runtime_types().len();
    assert!(n < 50, "runtime_types should close over a few types, got {n}");

    let fns = all_functions(&mut prog);
    assert!(
        fns.iter().any(|&f| prog.functions.get(f).name == "z"),
        "(*inner).z is reached through Prev's *T"
    );
}
