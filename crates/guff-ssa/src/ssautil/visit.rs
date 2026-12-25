//! SSA program traversal utilities — port of go/ssa/ssautil/visit.go.

use crate::hash::HashSet;

use guff_types::{
    alias::unalias_readonly, is_interface, named, new_pointer, signature_type_params, struct_field,
    struct_num_fields, ObjectData, SelectionKind, TypeData, TypeId,
};

use crate::ids::{FuncId, PackageId};
use crate::member::MemberData;
use crate::program::Program;
use crate::value::Value;

/// Finds and returns the set of functions potentially needed by `prog`, using a
/// simple reachability walk from package members, exported-type methods, and
/// functions referenced as operands. (Go: `ssautil.AllFunctions`.)
///
/// Precondition: packages that should contribute have been built.
pub fn all_functions(prog: &mut Program) -> HashSet<FuncId> {
    walk_functions(prog, false)
}

/// [`all_functions`] for a caller that only asks which functions *call* which:
/// it leaves out methods that cannot call, or be the only route to, a function
/// with source. Those are the methods of a boxed type for which
/// [`methods_stay_external`] holds — `*http.Request`, `time.Time`, most of a
/// package's runtime types. Their declared methods have no body here, and the
/// wrappers around them call nothing but those, so for every function with a
/// body the set of callers is the same as in the full walk. One the source
/// itself refers to is still found, through the instruction that does.
///
/// Not a port: upstream always takes `AllFunctions`.
pub fn all_functions_reaching_source(prog: &mut Program) -> HashSet<FuncId> {
    walk_functions(prog, true)
}

fn walk_functions(prog: &mut Program, skip_external: bool) -> HashSet<FuncId> {
    let mut seen = HashSet::default();

    let pkg_ids = prog.all_packages();
    let mut root_fns = Vec::new();
    let mut exported_types = Vec::new();

    for pkg_id in pkg_ids {
        let mut member_pairs: Vec<_> = prog.packages.get(pkg_id).members.clone().into_iter().collect();
        // FxHash (and previously SipHash) iteration order must not affect the
        // order in which we seed reachability / lazily create methods.
        member_pairs.sort_by(|(a, _), (b, _)| a.cmp(b));
        for (_, mem) in member_pairs {
            match mem {
                MemberData::Function(fid) => root_fns.push(fid),
                MemberData::Type(t) => exported_types.push((pkg_id, t)),
                _ => {}
            }
        }
    }

    for fid in root_fns {
        visit_fn(prog, fid, &mut seen);
    }

    for (pkg_id, t) in exported_types {
        exported_type_hack(prog, pkg_id, t, &mut seen);
    }

    let runtime = prog.runtime_types();
    // `methods_of` drains the queue, but only for a type that is not skipped;
    // anything queued before this walk must be built either way.
    prog.drain_build_queue();
    for t in runtime {
        if skip_external && methods_stay_external(prog, t) {
            continue;
        }
        methods_of(prog, t, &mut seen);
    }

    seen
}

/// Returns the subset of `pkgs` named `main` that define a `main` function.
/// (Go: `ssautil.MainPackages`.)
pub fn main_packages(prog: &Program, pkgs: &[PackageId]) -> Vec<PackageId> {
    let mut mains = Vec::new();
    for &pkg_id in pkgs {
        let pkg = prog.packages.get(pkg_id);
        if pkg.name(prog) == "main" && pkg.func("main").is_some() {
            mains.push(pkg_id);
        }
    }
    mains
}

fn visit_fn(prog: &Program, fid: FuncId, seen: &mut HashSet<FuncId>) {
    if !seen.insert(fid) {
        return;
    }
    let f = prog.functions.get(fid);
    for (_, block) in f.blocks.iter() {
        for &instr_id in &block.instrs {
            let instr = f.instrs.get(instr_id);
            instr.for_each_operand(|op| {
                if let Value::Function(callee) = op {
                    visit_fn(prog, *callee, seen);
                }
            });
            // A closure's code is an operand upstream: `MakeClosure.Operands`
            // returns `&v.Fn` before the bindings, so `visitor.function`
            // descends into it. guff keeps it as a `FuncId` field rather than a
            // `Value`, so `for_each_operand` never offers it and the walk
            // stopped at every capturing closure — a function literal that
            // captures anything, and the bound-method thunk `x.M` compiles to.
            //
            // The thunk is what makes this visible: it is the only *bare*
            // function a method value produces, so it is what CHA's
            // `funcsBySig` matches when such a value is later called, and its
            // body's static call is the only edge the real method ever gets.
            // Missing, gosec's taint engine saw the method as a function with
            // no callers — an entry point, whose source-typed parameters are
            // auto-tainted.
            if let crate::instr::InstrData::MakeClosure(mc) = instr {
                visit_fn(prog, mc.fn_, seen);
            }
        }
    }
}

fn methods_of(prog: &mut Program, t: TypeId, seen: &mut HashSet<FuncId>) {
    if is_interface(&prog.type_arena, t) {
        return;
    }
    let sels: Vec<_> = prog.method_set(t).to_vec();
    for sel in sels {
        if sel.kind() != SelectionKind::MethodVal {
            continue;
        }
        let obj = sel.obj();
        if let Some(sig) = obj.typ(&prog.object_arena) {
            if signature_type_params(&prog.type_arena, sig)
                .map(|p| !p.list().is_empty())
                .unwrap_or(false)
            {
                continue;
            }
        }
        if let Some(callee) = prog.method_value(&sel) {
            // `MethodValue` builds the wrapper it creates before returning
            // (`b.iterate()`); guff's only queues it. Visited unbuilt, a
            // promotion wrapper has no blocks, so the walk never reaches the
            // embedded type's method it forwards to — an unexported type's
            // methods are reachable through nothing else.
            prog.drain_build_queue();
            visit_fn(prog, callee, seen);
        }
    }
}

/// Reports whether every method in the method set of `t` is declared, without a
/// body, in a package that was not built from source.
///
/// True of a non-generic named type of such a package, or a pointer to one,
/// whose embedded fields — the only other source of methods — all qualify in
/// turn. An embedded interface does not: its promoted methods are invokes,
/// which CHA resolves to methods of the source package. Generic instances are
/// not looked into; their arguments may be the source package's types.
fn methods_stay_external(prog: &Program, t: TypeId) -> bool {
    let mut seen: Vec<TypeId> = Vec::new();
    let mut pending = vec![t];
    while let Some(t) = pending.pop() {
        let mut t = unalias_readonly(&prog.type_arena, t);
        if let TypeData::Pointer(p) = prog.type_arena.get(t) {
            t = unalias_readonly(&prog.type_arena, p.elem());
        }
        if seen.contains(&t) {
            continue;
        }
        seen.push(t);
        let TypeData::Named(n) = prog.type_arena.get(t) else {
            return false;
        };
        if n.instance().is_some() || n.type_params().is_some_and(|p| !p.list().is_empty()) {
            return false;
        }
        let Some(pkg) = named::named_obj(&prog.type_arena, t).pkg(&prog.object_arena) else {
            return false;
        };
        if prog.package_map.get(&pkg).is_some_and(|&p| prog.packages.get(p).is_syntactic()) {
            return false;
        }
        let Some(under) = named::named_underlying(&prog.type_arena, t) else {
            return false;
        };
        match prog.type_arena.get(under) {
            // An unresolved chain is `Named` here: nothing is known about it.
            TypeData::Interface(_) | TypeData::Named(_) | TypeData::Alias(_) => return false,
            TypeData::Struct(_) => {
                for i in 0..struct_num_fields(&prog.type_arena, under) {
                    let field = struct_field(&prog.type_arena, under, i);
                    if !matches!(prog.object_arena.get(field), ObjectData::Var(v) if v.embedded()) {
                        continue;
                    }
                    let Some(ft) = field.typ(&prog.object_arena) else {
                        return false;
                    };
                    pending.push(ft);
                }
            }
            _ => {}
        }
    }
    true
}

fn exported_type_hack(prog: &mut Program, pkg_id: PackageId, typ: TypeId, seen: &mut HashSet<FuncId>) {
    let pkg = prog.packages.get(pkg_id);
    if !pkg.is_syntactic() {
        return;
    }
    let name = type_export_name(prog, typ);
    if name.is_empty() || !is_exported(&name) || is_interface(&prog.type_arena, typ) {
        return;
    }
    if let TypeData::Named(n) = prog.type_arena.get(typ) {
        if n.type_params().map(|p| !p.list().is_empty()).unwrap_or(false) {
            return;
        }
        methods_of(prog, typ, seen);
        let ptr = new_pointer(&mut prog.type_arena, typ);
        methods_of(prog, ptr, seen);
    }
}

fn is_exported(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_uppercase())
}

fn type_export_name(prog: &Program, t: TypeId) -> String {
    match prog.type_arena.get(t) {
        TypeData::Named(_) => named::named_obj(&prog.type_arena, t)
            .name(&prog.object_arena)
            .to_string(),
        _ => String::new(),
    }
}
