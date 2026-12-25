//! Tests for `ssautil::visit` (Milestone F, chunk F02).

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_ssa::builder::build_package;
use guff_ssa::create::{create_function, create_package, populate_package_members};
use guff_ssa::ids::FuncId;
use guff_ssa::member::MemberData;
use guff_ssa::mode::BuilderMode;
use guff_ssa::program::Program;
use guff_ssa::ssautil::{all_functions, all_functions_reaching_source, main_packages};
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
/// substituted, for `f` to be reached. `generic[notArg]` is a field type of
/// `box` too, so its method `N` is itself a root (its method set is the
/// expanded origin's), while `notArg`'s `g` still is not.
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
        vec!["N", "a", "b", "c", "d", "e", "f"],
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

/// A generic instance that is only a field type of a boxed struct, or is
/// boxed straight into `any`: the checker never expands its methods (it only
/// does when it checks the instance against an interface with methods), yet
/// go/types' `NewMethodSet` does, so upstream's `AllFunctions` reaches the
/// instance's methods and through their bodies everything they call.
const FIELD_INSTANCE: &str = "\
package p

type s1 struct{}
func (s1) a() {}
type w1[T any] struct{}
func (w1[T]) M() { s1{}.a() }
type box1 struct{ in w1[int] }
func Box1() any { return box1{} }

type s2 struct{}
func (s2) b() {}
type w2[T any] struct{}
func (*w2[T]) M() { s2{}.b() }
type box2 struct{ in *w2[int] }
func Box2() any { return box2{} }

type s3 struct{}
func (s3) c() {}
type w3[T any] struct{}
func (w3[T]) M() { s3{}.c() }
type box3 struct{ w3[int] }
func Box3() any { return box3{} }

type s4 struct{}
func (s4) d() {}
type w4[T any] struct{}
func (w4[T]) M() { s4{}.d() }
func Box4() any { return w4[int]{} }

type s5 struct{}
func (s5) e() {}
type w5[T any] struct{}
func (w5[T]) M() { s5{}.e() }
type box5 struct{ in w5[int] }
func use5() { _ = box5{} }
";

#[test]
fn test_all_functions_reaches_methods_of_unexpanded_instances() {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", FIELD_INSTANCE.as_bytes(), Mode::NONE).expect("parse");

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
        .filter(|n| n.len() == 1 && *n != "M")
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names, vec!["a", "b", "c", "d"], "e is never boxed");

    // The expanded copy's receiver is the instance (`expandMethod`), so go/ssa's
    // `receiverTypeArgs` reads `[int]`, not the origin's own `[T]`.
    let Some(MemberData::Type(box1)) = prog.packages.get(ssa_pkg).members.get("box1").cloned() else {
        panic!("box1 is a type member");
    };
    let st = guff_types::named::named_underlying(&prog.type_arena, box1).expect("box1 underlying");
    let field = guff_types::struct_field(&prog.type_arena, st, 0);
    let inst = field.typ(&prog.object_arena).expect("field type");
    let sels = prog.method_set(inst).to_vec();
    assert_eq!(sels.len(), 1, "w1[int] has M");
    let rtargs = guff_ssa::methods::receiver_type_args(&prog, sels[0].obj());
    assert_eq!(rtargs.len(), 1);
    assert!(
        matches!(prog.type_arena.get(rtargs[0]), guff_types::TypeData::Basic(_)),
        "receiver type argument is int, not a type parameter"
    );
}

const DEP: &str = "\
package dep

type Iface interface{ Hook() }

type Plain struct{ inner }
func (*Plain) SkipPlain() {}
type inner struct{}
func (*inner) SkipInner() {}
type Level int
func (Level) SkipLevel() {}

type Wrap struct{ Iface }
func (Wrap) KeepWrap() {}
type Nested struct{ *Wrap }
func (Nested) KeepNested() {}
type Generic[T any] struct{}
func (Generic[T]) KeepGeneric() {}

type Named struct{}
func (Named) KeepNamed() {}
";

const DEP_USER: &str = "\
package p

import \"dep\"

type local struct{ dep.Plain }
func (local) KeepLocal() {}
type arg struct{}

func Box() []any {
	return []any{
		&dep.Plain{}, dep.Level(1), dep.Wrap{}, dep.Nested{}, dep.Generic[arg]{},
		local{}, struct{ dep.Named }{},
	}
}
func Direct(l dep.Level) { l.SkipLevel() }
";

/// `all_functions_reaching_source` leaves out the methods of another package's
/// type, unless an embedded interface lets one of them call back into the
/// source, or the type is an instance. A type of the source package and an
/// unnamed struct are kept whatever they embed, and so is a method the source
/// calls itself.
#[test]
fn test_all_functions_reaching_source_skips_external_methods() {
    let fset = FileSet::new();
    let dep = parse_file(&fset, "dep.go", DEP.as_bytes(), Mode::NONE).expect("parse dep");
    let file = parse_file(&fset, "p.go", DEP_USER.as_bytes(), Mode::NONE).expect("parse");

    let mut check = Checker::new(Config::default());
    check.add_dependency_source("dep", vec![dep]);
    check.check_files(vec![file.clone()]);
    assert!(check.errors.is_empty(), "{:?}", check.errors);

    let mut built = guff_ssa::ssautil::build_package_for_analysis(
        guff_packages::TypecheckArtifacts {
            type_pkg: check.pkg,
            types: check.types,
            objects: check.objects,
            scopes: check.scopes,
            packages: check.packages,
            info: std::sync::Arc::new(check.info).into(),
        },
        std::slice::from_ref(&file),
        fset,
        BuilderMode::SANITY_CHECK_FUNCTIONS,
        Default::default(),
        "",
    )
    .expect("ssa build");

    let prog = &mut built.prog;
    let some = all_functions_reaching_source(prog);
    let all = all_functions(prog);
    let names = |fns: &mut dyn Iterator<Item = FuncId>| {
        let mut v: Vec<String> = fns
            .map(|f| prog.functions.get(f).name.clone())
            .filter(|n| n.starts_with("Keep") || n.starts_with("Skip") || n == "Hook")
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    assert_eq!(
        names(&mut some.iter().copied()),
        // `local` promotes both of Plain's; Direct calls SkipLevel.
        vec![
            "Hook", "KeepGeneric", "KeepLocal", "KeepNamed", "KeepNested", "KeepWrap", "SkipInner",
            "SkipLevel", "SkipPlain",
        ],
    );
    let left_out = |name: &str| {
        all.iter()
            .filter(|&&f| !some.contains(&f) && prog.functions.get(f).name == name)
            .count()
    };
    assert!(left_out("SkipInner") > 0, "(*dep.Plain).SkipInner is a wrapper of its own");
    assert!(left_out("SkipLevel") > 0, "(*dep.Level).SkipLevel is a wrapper");
    // Not KeepNamed: `dep.Named` on its own qualifies, only the unnamed struct
    // around it does not.
    for kept in ["Hook", "KeepLocal", "KeepNested", "KeepWrap"] {
        assert_eq!(left_out(kept), 0, "{kept}");
    }
}
