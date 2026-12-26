//! SA4023 — impossible comparison of interface value with untyped nil.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4023` (v0.8.2).
//!
//! Upstream's rule is entirely an IR one: the left operand of an
//! interface-vs-untyped-nil comparison must *flatten* to a `MakeInterface`, a
//! `Call`, or an `Extract` of a call's tuple. `irutil.Flatten` walks `Phi`
//! edges and gives up when they disagree, which is what keeps a conditional
//! assignment (`var d I; if cond { d = &impl{} }`) quiet — one edge is the
//! zero value, so the interface really can be nil.
//!
//! The call cases read the callee's `nilness` fact: a result that is never a
//! nil interface but may hold a typed nil is reported, unless the comparison is
//! in a test file or the callee is `irutil.IsTrivial`.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::sync::OnceLock;

use guff::token::Token;
use guff_analysis::callcheck;
use guff_analysis::code;
use guff_analysis::irutil;
use guff_analysis::is_nil_const;
use guff_analysis::passes::buildir::{self, BuildIrResult};
use guff_analysis::passes::facts::nilness::{self, Nilness, NilnessResult};
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RelatedInformation, RunError, RunFn,
};
use guff_ssa::function::Function;
use guff_ssa::ids::{FuncId, InstrId};
use guff_ssa::instr::{BinOp, CallCommon, InstrData};
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::arena::{TypeArena, TypeData, TypeId};
use guff_types::predicates::is_non_type_param_interface;
use guff_types::{unalias_readonly, ObjectId};

use crate::irsource::Sources;

/// Upstream guards the report with
/// `terms, err := typeparams.NormalTerms(x.X.Type()); len(terms) == 0 || err != nil`.
///
/// For anything but a type parameter `NormalTerms` yields the single term
/// `typ`, so the guard only ever bites inside a generic body: a `T` whose
/// constraint has no *structural* terms (`any`, `comparable`, a method-only
/// interface) can still be nil once boxed, so the comparison is not always
/// true. `~int`, `int | string` and `*T` all have terms and are reported.
fn has_structural_terms(arena: &TypeArena, typ: TypeId) -> bool {
    let t = unalias_readonly(arena, typ);
    let TypeData::TypeParam(tp) = arena.get(t) else {
        return true;
    };
    let Some(bound) = tp.constraint() else {
        return false;
    };
    let u = bound.underlying(arena);
    let TypeData::Interface(iface) = arena.get(u) else {
        // A non-interface bound (`[T *impl]`) is the implicit interface with
        // that one embedded term — `type_param_iface`'s `wrap_in_implicit_interface`
        // — so it always has a term. Except an invalid bound, which stands for
        // the empty interface.
        return !matches!(
            arena.get(u),
            TypeData::Basic(b) if b.kind() == guff_types::BasicKind::Invalid
        );
    };
    // Read the cached type set rather than computing one: an analyzer only has
    // shared access to the arena, and the checker has already computed the set
    // for every constraint it resolved.
    let Some(tset) = iface.cached_typeset() else {
        return false;
    };
    let mut has_term = false;
    tset.is(|_tilde, term| {
        has_term |= term.is_some();
        true
    });
    has_term
}

/// Why a comparison with nil is decided.
enum Source {
    /// The left operand is this `MakeInterface`.
    Boxed(InstrId),
    /// It is this result of this function.
    Result(ObjectId, usize),
}

struct Checker<'a> {
    pass: &'a Pass<'a>,
    ir: &'a BuildIrResult,
    nilness: &'a NilnessResult,
    blank_stores: OnceCell<HashSet<u32>>,
}

impl Checker<'_> {
    /// The upstream switch over `irutil.Flatten(binop.X)`; `v` is a value of
    /// `func`, the function `orig` or go/ir's view of it.
    fn source(&self, orig: &Function, func: &Function, v: Value) -> Option<Source> {
        let prog = &self.ir.prog;
        let Value::Instr(id) = callcheck::flatten_ir_value(func, v)? else {
            return None;
        };
        let (callee, idx) = match func.instrs.get(id) {
            InstrData::Call(c) => (static_callee(func, &c.call), 0),
            InstrData::Extract(e) => {
                let Value::Instr(tuple) = callcheck::flatten_ir_value(func, e.tuple)? else {
                    return None;
                };
                let InstrData::Call(c) = func.instrs.get(tuple) else {
                    return None;
                };
                (static_callee(func, &c.call), e.index)
            }
            InstrData::MakeInterface(_) => {
                // The view keeps the instruction and may give it an operand of
                // its own; the type is the same, and known for the original's.
                let InstrData::MakeInterface(mi) = orig.instrs.get(id) else {
                    return None;
                };
                let boxed = value_type_of(prog, orig, mi.x);
                return has_structural_terms(&prog.type_arena, boxed).then_some(Source::Boxed(id));
            }
            _ => return None,
        };
        // `callee.Object().(*types.Func)`: a function literal has none.
        // A bound-method wrapper's object is the method; a generic function's
        // instance shares its origin's, an instantiated method of a generic
        // type has its own (no fact, like upstream).
        let obj = prog.functions.get(callee?).object?;
        if let Some(TypeData::Signature(sig)) =
            obj.typ(&prog.object_arena).map(|t| prog.type_arena.get(t))
        {
            // guff-ssa records the origin for those.
            if sig.recv_type_params().is_some_and(|p| p.len() != 0) {
                return None;
            }
        }
        // Upstream: report interface values that are never nil but may hold a
        // typed nil; a never-nil stored value (`errors.New`) is more likely
        // defensive code.
        let n = self.nilness.nilness(prog, obj, idx);
        (n.outer == Nilness::NeverNil && matches!(n.inner, Nilness::MaybeNil | Nilness::AlwaysNil))
            .then_some(Source::Result(obj, idx))
    }

    /// `irutil.IsTrivial(Prog.FuncValue(obj))`: the declared function, not the
    /// wrapper or instance that was called. A function of another package has
    /// no source in upstream's IR, so it is never trivial — nor is one not
    /// found here.
    fn trivial(&self, obj: ObjectId) -> bool {
        func_value(self.ir, obj).is_some_and(|f| {
            let blank = self.blank_stores.get_or_init(|| irutil::blank_store_funcs(self.pass));
            is_trivial(&self.ir.prog, self.ir.pkg, blank, f, &mut Vec::new())
        })
    }

    /// Whether `v` is a load of a variable that is only partly in memory for
    /// go/ir (`err := f(); _ = err != nil; defer func() { err = nil }()`) and
    /// that was assigned something this check reports.
    fn may_be_split(&self, func: &Function, v: Value) -> bool {
        let Value::Instr(id) = v else { return false };
        let InstrData::UnOp(u) = func.instrs.get(id) else {
            return false;
        };
        let Value::Instr(cell) = u.x else { return false };
        u.op == Token::MUL
            && matches!(func.instrs.get(cell), InstrData::Alloc(_))
            && func.referrers.as_ref().and_then(|r| r.get(&u.x)).is_some_and(|refs| {
                refs.iter().any(|&r| match func.instrs.get(r) {
                    InstrData::Store(s) => {
                        s.addr == u.x && self.source(func, func, s.val).is_some()
                    }
                    _ => false,
                })
            })
    }
}

struct Found {
    func: FuncId,
    binop: InstrId,
    /// Its left operand in go/ir's view.
    x: Value,
    source: Source,
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let ir = pass
        .result_of::<BuildIrResult>(buildir::analyzer())
        .ok_or_else(|| "SA4023 requires buildir analyzer".to_string())?;
    let nilness = pass
        .result_of::<NilnessResult>(nilness::analyzer())
        .ok_or_else(|| "SA4023 requires nilness analyzer".to_string())?;
    let checker = Checker { pass, ir, nilness, blank_stores: OnceCell::new() };
    let mut found: Vec<Found> = Vec::new();
    for &fid in ir.ir_src_funcs() {
        let func = ir.prog.functions.get(fid);
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                let InstrData::BinOp(BinOp { op: Token::EQL | Token::NEQ, x, y, .. }) =
                    func.instrs.get(iid)
                else {
                    continue;
                };
                // Upstream tests `binop.X.Type()`, not the `BinOp`'s own type,
                // which for a comparison is `bool`.
                let x_typ = value_type_of(&ir.prog, func, *x);
                if !is_non_type_param_interface(&ir.prog.type_arena, x_typ) {
                    continue;
                }
                // Upstream has a "TODO support swapped X and Y": `nil != d` is
                // not reported, and is not reported here either — `x` is then
                // the nil constant and `y` the variable.
                if !is_nil_const(&ir.prog, func, *y) {
                    continue;
                }
                // go/ir's own function is only worth building where it can
                // say something else than the shared one.
                if checker.source(func, func, *x).is_none() && !checker.may_be_split(func, *x) {
                    continue;
                }
                let view = ir.view(fid);
                let split = view.func(func);
                let InstrData::BinOp(b) = split.instrs.get(iid) else { continue };
                let x = view.resolve(b.x);
                let Some(source) = checker.source(func, split, x) else {
                    continue;
                };
                if let Source::Result(obj, _) = source {
                    if code::is_in_test_at(pass, func.pos(iid).0 as u32) || checker.trivial(obj) {
                        continue;
                    }
                }
                found.push(Found { func: fid, binop: iid, x, source });
            }
        }
    }
    if found.is_empty() {
        return Ok(None);
    }
    let sources = Sources::new(pass);
    found.retain(|f| {
        let pos = ir.prog.functions.get(f.func).pos(f.binop);
        !sources.from_type_switch(ir, f.func, pos.0 as u32, f.x)
    });
    let pending: Vec<Diagnostic> = found.iter().map(|f| diagnostic(ir, &sources, f)).collect();
    drop(sources);
    for d in pending {
        pass.report(d);
    }
    Ok(None)
}

fn diagnostic(ir: &BuildIrResult, sources: &Sources<'_>, found: &Found) -> Diagnostic {
    let prog = &ir.prog;
    let orig = prog.functions.get(found.func);
    let view = ir.view(found.func);
    let func = view.func(orig);
    let pos = sources.start(orig.pos(found.binop).0 as u32);
    let qualifier = match orig.instrs.get(found.binop) {
        InstrData::BinOp(b) if b.op == Token::EQL => "never",
        _ => "always",
    };
    let mut message = format!("this comparison is {qualifier} true");
    let related = |pos: u32, message: String| RelatedInformation { pos, end: 0, message };
    let related = match found.source {
        Source::Boxed(id) => {
            let x = match func.instrs.get(id) {
                InstrData::MakeInterface(mi) => view.resolve(mi.x),
                _ => unreachable!("Source::Boxed is a MakeInterface"),
            };
            let written = sources
                .boxed(func, Value::Instr(id))
                .or_else(|| sources.boxed_by_comparison(orig.pos(found.binop).0 as u32));
            match sources.of_value(prog, orig, func, x, written) {
                Some(at) => vec![related(
                    at,
                    "the lhs of the comparison gets its value from here and has a concrete type"
                        .into(),
                )],
                // "we can't generate related information for this, so make the
                // diagnostic itself slightly more useful"
                None => {
                    message
                        .push_str("; the lhs of the comparison has been assigned a concretely typed value");
                    Vec::new()
                }
            }
        }
        Source::Result(obj, idx) => {
            let name = code::type_func_name(
                &prog.type_arena,
                &prog.object_arena,
                &prog.package_arena,
                obj,
            );
            let own = obj.pkg(&prog.object_arena) == Some(prog.packages.get(ir.pkg).pkg);
            // golangci-lint moves a related row of another file to the
            // comparison; the position of an imported object is no use here.
            let decl = if own { obj.pos(&prog.object_arena) as u32 } else { pos };
            let call = sources.of_value(prog, orig, func, found.x, None);
            call.map(|at| {
                related(
                    at,
                    format!(
                        "the lhs of the comparison is the {} return value of this function call",
                        ordinal(idx + 1)
                    ),
                )
            })
            .into_iter()
            .chain([related(decl, format!("{name} never returns a nil interface value"))])
            .collect()
        }
    };
    Diagnostic { pos, message, related, ..Diagnostic::default() }
}

/// `report.Ordinal`.
fn ordinal(n: usize) -> String {
    let suffix = match n % 10 {
        _ if (10..=20).contains(&n) => "th",
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// `CallCommon.StaticCallee` in honnef's IR: a function value, or the
/// function of a `MakeClosure` (a method value's bound-method wrapper).
fn static_callee(func: &Function, call: &CallCommon) -> Option<FuncId> {
    callcheck::static_callee(call).or_else(|| match call.value {
        Value::Instr(i) if call.method.is_none() => match func.instrs.get(i) {
            InstrData::MakeClosure(mc) => Some(mc.fn_),
            _ => None,
        },
        _ => None,
    })
}

/// `Prog.FuncValue(obj)`, restricted to what upstream can see the source of:
/// the declared functions and methods of the package being analysed.
/// Instances, wrappers and literals are not declarations.
fn func_value(ir: &BuildIrResult, obj: ObjectId) -> Option<FuncId> {
    ir.ir_src_funcs().iter().copied().find(|&f| {
        let func = ir.prog.functions.get(f);
        func.object == Some(obj)
            && func.pkg == Some(ir.pkg)
            && func.synthetic.is_none()
            && func.parent.is_none()
    })
}

/// Port of `irutil.IsTrivial` (honnef v0.8.2): a stub (only panics, returns,
/// jumps, interface boxing and allocations), possibly also loading globals and
/// calling other trivial functions. Mutual recursion is not trivial, and a
/// function without source is never trivial — upstream builds another
/// package's functions from export data, so only `pkg`'s own count.
///
/// honnef's `Load` is go/ssa's `UnOp` `*`; constants are operands here, not
/// instructions, so they need no case. honnef's IR has no `DebugRef` at these
/// points, and its `BlankStore` has no guff-ssa counterpart — see
/// [`irutil::blank_store_funcs`].
fn is_trivial(
    prog: &Program,
    pkg: guff_ssa::ids::PackageId,
    blank_stores: &HashSet<u32>,
    fid: FuncId,
    seen: &mut Vec<FuncId>,
) -> bool {
    let func = prog.functions.get(fid);
    // `fn.Source() != nil`: a declaration (or an instance of one), or a
    // literal, whose `decl_pos` is its `func` keyword.
    let source_pos = match func.syntax_pos {
        Some(p) => p,
        None if func.parent.is_some() && func.synthetic.is_none() => func.decl_pos,
        None => return false,
    };
    // A generic instance has no package of its own; it is built from (and
    // judged by) its origin's syntax.
    let owner = match func.top_level_origin {
        Some(origin) => prog.functions.get(origin).pkg,
        None => func.pkg,
    };
    if owner != Some(pkg) || seen.contains(&fid) || blank_stores.contains(&(source_pos.0 as u32)) {
        return false;
    }
    for (_, block) in func.live_blocks() {
        for &iid in &block.instrs {
            match func.instrs.get(iid) {
                InstrData::Panic(_)
                | InstrData::Return(_)
                | InstrData::Jump(_)
                | InstrData::MakeInterface(_)
                | InstrData::Alloc(_)
                | InstrData::DebugRef(_) => {}
                InstrData::UnOp(u) if u.op == Token::MUL && matches!(u.x, Value::Global(_)) => {}
                InstrData::Call(c) => {
                    seen.push(fid);
                    match static_callee(func, &c.call) {
                        Some(callee) if is_trivial(prog, pkg, blank_stores, callee, seen) => {}
                        _ => return false,
                    }
                }
                _ => return false,
            }
        }
    }
    true
}

fn sa4023_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4023",
        doc: "impossible comparison of interface value with untyped nil",
        url: "https://staticcheck.dev/docs/checks/#SA4023",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer(), nilness::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4023_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4023_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
