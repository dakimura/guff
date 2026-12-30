//! SA6001 — map indexing with `string(key)` should inline conversion.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa6001`: a `[]byte` to `string`
//! conversion whose every referrer is a map lookup written `m[k]`. Referrers
//! are those of honnef's view of the IR ([`guff_ssa::irview`]), so a map write,
//! a closure capturing `k`, a φ and `_ = k` all count against it, and code that
//! is never reached does not count at all.

use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::Expr;
use guff::walk::{preorder, NodeRef};
use guff_analysis::passes::buildir;
use guff_analysis::{referrers, AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_ssa::function::Function;
use guff_ssa::ids::InstrId;
use guff_ssa::instr::InstrData;
use guff_ssa::irview::survives;
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::arena::{TypeData, TypeId};
use guff_types::basic::BasicKind;

/// Whether the operand of a conversion has a byte slice among its type-set
/// terms. Upstream asks
///
/// ```go
/// tset := typeutil.NewTypeSet(fromType)
/// tset.Any(func(term *types.Term) bool {
///     s, ok := term.Type().Underlying().(*types.Slice)
///     return ok && s.Elem().Underlying() == types.Universe.Lookup("byte").Type()
/// })
/// ```
///
/// so a type parameter `T ~string | ~[]byte` counts (its conversion is a
/// `MultiConvert`, which upstream accepts beside `Convert`). A type parameter
/// without specific terms has none.
fn has_byte_slice(prog: &Program, t: TypeId) -> bool {
    let arena = &prog.type_arena;
    // `== types.Universe.Lookup("byte").Type()` is pointer equality with the
    // predeclared `byte` basic, which is not `Typ[Uint8]`: `[]byte` and
    // `[]B` for `type B byte` match, `[]uint8` does not.
    let is_byte_slice = |t: TypeId| {
        let TypeData::Slice(s) = arena.get(t.underlying(arena)) else {
            return false;
        };
        let elem = s.elem().underlying(arena);
        matches!(arena.get(elem), TypeData::Basic(b) if b.kind() == BasicKind::Uint8 && b.name() == "byte")
    };
    let t = guff_types::alias::unalias_readonly(arena, t);
    let TypeData::TypeParam(tp) = arena.get(t) else {
        return is_byte_slice(t);
    };
    let Some(c) = tp.constraint() else {
        return false;
    };
    match arena.get(c.underlying(arena)) {
        TypeData::Interface(i) => i
            .cached_typeset()
            .and_then(|ts| ts.term_types())
            .unwrap_or_default()
            .into_iter()
            .any(is_byte_slice),
        _ => false,
    }
}

/// `toType == types.Universe.Lookup("string").Type()`: neither a named string
/// type nor an alias of `string`.
fn is_predeclared_string(prog: &Program, t: TypeId) -> bool {
    matches!(prog.type_arena.get(t), TypeData::Basic(b) if b.kind() == BasicKind::String)
}

/// Whether `r` looks `v` up in a map.
fn is_lookup_of(f: &Function, r: InstrId, v: Value) -> bool {
    matches!(f.instrs.get(r), InstrData::Lookup(l) if l.index == v)
}

/// The `[` of every index expression whose index is a plain identifier.
fn ident_indexes(pass: &Pass<'_>) -> HashSet<u32> {
    let mut out = HashSet::new();
    for file in pass.files() {
        preorder(NodeRef::File(file), |n| {
            if let NodeRef::IndexExpr(ix) = n {
                if matches!(ix.index.as_ref(), Expr::Ident(_)) {
                    out.insert(ix.lbrack.0 as u32);
                }
            }
            true
        });
    }
    out
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let ir = pass
        .result_of::<buildir::BuildIrResult>(buildir::analyzer())
        .ok_or_else(|| "SA6001 requires buildir analyzer".to_string())?;
    let prog = &ir.prog;
    // The conversion and the `[` of each lookup of it.
    let mut candidates: Vec<(u32, Vec<u32>)> = Vec::new();
    for &fid in ir.ir_src_funcs() {
        let orig = prog.functions.get(fid);
        for (_, block) in orig.live_blocks() {
            for &iid in &block.instrs {
                let (x, typ) = match orig.instrs.get(iid) {
                    InstrData::Convert(c) => (c.x, c.typ),
                    InstrData::MultiConvert(c) => (c.x, c.typ),
                    _ => continue,
                };
                if !is_predeclared_string(prog, typ)
                    || !has_byte_slice(prog, value_type_of(prog, orig, x))
                {
                    continue;
                }
                let v = Value::Instr(iid);
                if referrers(orig, v)
                    .iter()
                    .any(|&r| survives(orig, r) && !is_lookup_of(orig, r, v))
                {
                    continue; // used by something else in any view
                }
                let view = ir.view(fid);
                let func = view.func(orig);
                if func
                    .lift_notes
                    .as_ref()
                    .is_some_and(|n| n.useless_phi_uses.contains(&v))
                {
                    continue;
                }
                let mut lookups = Vec::new();
                let only_lookups = referrers(func, v).iter().all(|&r| {
                    if matches!(func.instrs.get(r), InstrData::DebugRef(d) if !d.blank_store) {
                        return true; // not an instruction of honnef's IR
                    }
                    lookups.push(func.pos(r).0 as u32);
                    is_lookup_of(func, r, v)
                });
                if only_lookups && !lookups.is_empty() {
                    candidates.push((orig.pos(iid).0 as u32, lookups));
                }
            }
        }
    }
    if candidates.is_empty() {
        return Ok(None);
    }
    // `m[string(b)]` and `m[(k)]` are not what the check is about.
    let by_ident = ident_indexes(pass);
    candidates.retain(|(_, lookups)| lookups.iter().all(|l| by_ident.contains(l)));
    let call_starts = (!candidates.is_empty())
        .then(|| guff_analysis::call_node_starts(pass))
        .unwrap_or_default();
    for (pos, _) in candidates {
        pass.reportf(
            call_starts.get(&pos).copied().unwrap_or(pos),
            "m[string(key)] would be more efficient than k := string(key); m[k]",
        );
    }
    Ok(None)
}

fn sa6001_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA6001",
        doc: "missing an optimization opportunity when indexing maps by byte slices",
        url: "https://staticcheck.dev/docs/checks/#SA6001",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa6001_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa6001_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
