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

use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::{BlockStmt, Expr, Ident};
use guff::walk::{preorder_prune, NodeRef};

use guff::token::Token;
use guff_analysis::callcheck;
use guff_analysis::code;
use guff_analysis::passes::buildir;
use guff_analysis::passes::facts::nilness::{self, Nilness, NilnessResult};
use guff_analysis::is_nil_const;
use guff_analysis::{call_node_starts, AnalysisResult, Analyzer, RunError, RunFn, Pass};
use guff_ssa::function::Function;
use guff_ssa::ids::FuncId;
use guff_ssa::instr::{BinOp, CallCommon, InstrData};
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::arena::{TypeArena, TypeData, TypeId};
use guff_types::predicates::is_non_type_param_interface;
use guff_types::unalias_readonly;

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

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let ir = pass
        .result_of::<buildir::BuildIrResult>(buildir::analyzer())
        .ok_or_else(|| "SA4023 requires buildir analyzer".to_string())?;
    let nilness_res = pass
        .result_of::<NilnessResult>(nilness::analyzer())
        .ok_or_else(|| "SA4023 requires nilness analyzer".to_string())?;
    let mut pending: Vec<(u32, String)> = Vec::new();
    let mut blank_stores: Option<HashSet<u32>> = None;
    for &fid in ir.src_funcs_with_methods() {
        let func = ir.prog.functions.get(fid);
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                let InstrData::BinOp(BinOp { op, x, y, .. }) = func.instrs.get(iid) else {
                    continue;
                };
                if !matches!(*op, Token::EQL | Token::NEQ) {
                    continue;
                }
                // Upstream tests `binop.X.Type()`, not the `BinOp`'s own type.
                // guff records the type of the `BinaryExpr` node on the
                // instruction, and for a comparison that is `bool` — so asking
                // the instruction whether it is an interface made the whole IR
                // path unreachable, and the AST approximation below it was the
                // only thing that ever fired.
                let x_typ = value_type_of(&ir.prog, func, *x);
                if !is_non_type_param_interface(&ir.prog.type_arena, x_typ) {
                    continue;
                }
                if !is_nil_const(&ir.prog, func, *y) {
                    continue;
                }
                // Upstream has a "TODO support swapped X and Y": `nil != d` is
                // not reported, and is not reported here either — `x` is then
                // the nil constant and `y` the variable.
                let Some(Value::Instr(xid)) = callcheck::flatten_ir_value(func, *x) else {
                    continue;
                };
                let qualifier = if *op == Token::EQL { "never" } else { "always" };
                let (callee, idx) = match func.instrs.get(xid) {
                    InstrData::Call(c) => (static_callee(func, &c.call), 0),
                    InstrData::Extract(e) => {
                        let Some(Value::Instr(tid)) = callcheck::flatten_ir_value(func, e.tuple)
                        else {
                            continue;
                        };
                        let InstrData::Call(c) = func.instrs.get(tid) else {
                            continue;
                        };
                        (static_callee(func, &c.call), e.index)
                    }
                    InstrData::MakeInterface(mi) => {
                        let boxed = value_type_of(&ir.prog, func, mi.x);
                        if !has_structural_terms(&ir.prog.type_arena, boxed) {
                            continue;
                        }
                        // Upstream also attaches related information pointing
                        // at the concrete value; golangci-lint renders that as
                        // a separate `SA4023(related information)` row, which
                        // the compat tiers exclude from the set-diff on both
                        // sides.
                        pending.push((
                            func.pos(iid).0 as u32,
                            format!("this comparison is {qualifier} true"),
                        ));
                        continue;
                    }
                    _ => continue,
                };
                // `callee.Object().(*types.Func)`: a function literal has none.
                // A bound-method wrapper's object is the method; a generic
                // function's instance shares its origin's, an instantiated
                // method of a generic type has its own (no fact, like
                // upstream).
                let Some(obj) = callee.and_then(|c| ir.prog.functions.get(c).object) else {
                    continue;
                };
                let n = nilness_res.nilness(&ir.prog, obj, idx);
                // Upstream: report interface values that are never nil but
                // may hold a typed nil; a never-nil stored value (`errors.New`)
                // is more likely defensive code.
                if n.outer != Nilness::NeverNil
                    || !matches!(n.inner, Nilness::MaybeNil | Nilness::AlwaysNil)
                {
                    continue;
                }
                let pos = func.pos(iid).0 as u32;
                if code::is_in_test_at(pass, pos) {
                    continue;
                }
                // `irutil.IsTrivial(Prog.FuncValue(obj))`: the declared
                // function, not the wrapper or instance that was called. A
                // function of another package has no source in upstream's
                // IR, so it is never trivial — nor is one not found here.
                if let Some(f) = func_value(ir, obj) {
                    let blank = blank_stores.get_or_insert_with(|| blank_store_decls(pass));
                    if is_trivial(&ir.prog, ir.pkg, blank, f, &mut Vec::new()) {
                        continue;
                    }
                }
                // Related information (the call, the callee) is rendered by
                // golangci-lint as separate rows, excluded as above.
                pending.push((pos, format!("this comparison is {qualifier} true")));
                continue;
            }
        }
    }
    finish(pass, pending)
}

fn finish(pass: &mut Pass<'_>, pending: Vec<(u32, String)>) -> Result<Option<AnalysisResult>, RunError> {
    if pending.is_empty() {
        return Ok(None);
    }
    // A `BinOp` carries the operator position; upstream reports the
    // `ast.BinaryExpr`, whose `Pos()` is the start of the left operand. Build
    // the map only when there is something to report: SA4023 used to be 57% of
    // all AST scanning in a prometheus run, and almost every package has no
    // finding at all.
    let starts = call_node_starts(pass);
    for (pos, msg) in pending {
        pass.reportf(starts.get(&pos).copied().unwrap_or(pos), msg);
    }
    Ok(None)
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
fn func_value(ir: &buildir::BuildIrResult, obj: guff_types::ObjectId) -> Option<FuncId> {
    ir.src_funcs_with_methods().iter().copied().find(|&f| {
        let func = ir.prog.functions.get(f);
        func.object == Some(obj)
            && func.pkg == Some(ir.pkg)
            && func.synthetic.is_none()
            && func.parent.is_none()
    })
}

/// `Type.Pos()` (the `func` keyword) of every function declaration and
/// literal whose own body assigns to `_`.
///
/// honnef's IR keeps `_ = x` as a `BlankStore`, which `irutil.IsTrivial` does
/// not allow — upstream's own testdata relies on it (`_ = x // not a trivial
/// function`). go/ssa, and so guff-ssa, emit nothing for a store to the blank
/// identifier, so the body is read instead. Nested literals are functions of
/// their own and are judged separately. An `_ =` in unreachable code counts
/// here although honnef drops the block — rare enough to leave.
///
/// `_, _ = f()` is also a `BlankStore` upstream, but both sides already see
/// the `Extract` first, which is not trivial either.
fn blank_store_decls(pass: &Pass<'_>) -> HashSet<u32> {
    fn stores_to_blank(body: &BlockStmt) -> bool {
        let is_blank = |e: &Expr| matches!(e, Expr::Ident(Ident { name, .. }) if name == "_");
        let mut found = false;
        preorder_prune(NodeRef::BlockStmt(body), |n| match n {
            _ if found => false,
            NodeRef::FuncLit(_) => false,
            NodeRef::AssignStmt(a) => {
                found |= !a.rhs.is_empty() && a.lhs.iter().any(is_blank);
                true
            }
            // A local `const _ = …` stores nothing.
            NodeRef::GenDecl(g) => g.tok == Some(Token::VAR),
            // `var _, _ = f()` (n:1) stores only the named results; `var _ =
            // x` (1:1) is a `BlankStore`.
            NodeRef::ValueSpec(v) => {
                found |= v.names.len() == v.values.len() && v.names.iter().any(|n| n.name == "_");
                true
            }
            _ => true,
        });
        found
    }
    let mut out = HashSet::new();
    for file in pass.files() {
        preorder_prune(NodeRef::File(file), |n| {
            let (ty, body) = match n {
                NodeRef::FuncDecl(fd) => match &fd.body {
                    Some(body) => (&fd.ty, body),
                    None => return false,
                },
                NodeRef::FuncLit(fl) => (&fl.ty, &fl.body),
                _ => return true,
            };
            if stores_to_blank(body) {
                out.insert(ty.pos().0 as u32);
            }
            true
        });
    }
    out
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
/// [`blank_store_decls`].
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
